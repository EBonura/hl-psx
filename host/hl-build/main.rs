use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

mod cook_provenance;
mod intro;
/// The code kits (game/src/kit.rs), shared with the game and its build script by path.
#[path = "../../shared/kits.rs"]
mod kits;

// The bit order is the on-disc overlay table order. A misplaced constant
// would dispatch an actor through the wrong code slot.
const _: () = {
    use kits::*;
    let bits = [
        APACHE, OSPREY, TANK, LEECH, GONARCH, GARG, NIHILANTH, GRUNT, TENTACLE, HOUND, SEATED,
        FLYER, ALIEN, MORTAR, PUSH, ROACH, SQUID, ZOMBIE, CRAB, RADIO, BEAM, SUIT, FUNNEL, RIDE,
    ];
    assert!(bits.len() == KITS.len());
    let mut i = 0;
    while i < bits.len() {
        assert!(bits[i] == 1 << i);
        i += 1;
    }
};
mod layout_variant;
mod model_audit;
mod model_variants;
mod pack_order;
mod pack_slices;
mod ram_report;
mod regression;
mod room_world;
mod sort_bias;
mod stack_gate;
mod stack_static;
mod tram_cells;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const BUILDER_MANIFEST: &str = include_str!("Cargo.toml");
const MAP_LIST: &str = include_str!("../hl-content/map-list.txt");
const COOK_MANIFEST_SCHEMA: u32 = 1;
const COOK_MANIFEST_PATH: &str = "data/.hlpsx-cook.json";

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
struct CookManifest {
    schema: u32,
    hl_psx_revision: String,
    hl_psx_tree_sha256: String,
    /// Digest of what the cooker reads (`cook_inputs_digest`). Empty in a manifest written
    /// before the field existed: such a cook cannot be trusted and is refused.
    #[serde(default)]
    cook_inputs_sha256: String,
    psoxide_source: String,
    psoxide_revision: String,
    psoxide_tree_sha256: String,
    half_life_input_sha256: String,
    cooked_tree_sha256: String,
}

fn hex_sha256(digest: impl AsRef<[u8]>) -> String {
    digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn collect_files(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            collect_files(root, &path, files)?;
        } else if metadata.is_file() {
            files.push(path.strip_prefix(root)?.to_path_buf());
        }
    }
    Ok(())
}

fn collect_files_skipping(
    root: &Path,
    directory: &Path,
    files: &mut Vec<PathBuf>,
    skipped_directories: &[&str],
) -> Result<()> {
    let mut entries = fs::read_dir(directory)?.collect::<std::result::Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            if !skipped_directories.contains(&name) {
                collect_files_skipping(root, &path, files, skipped_directories)?;
            }
        } else if metadata.is_file() {
            files.push(path.strip_prefix(root)?.to_path_buf());
        }
    }
    Ok(())
}

fn digest_files(root: &Path, files: Vec<PathBuf>) -> Result<String> {
    digest_with_originals(root, files, &BTreeMap::new())
}

fn digest_with_originals(
    root: &Path,
    mut files: Vec<PathBuf>,
    originals: &BTreeMap<PathBuf, Vec<u8>>,
) -> Result<String> {
    files.sort();
    files.dedup();
    let mut digest = Sha256::new();
    digest.update(b"hl-psx-tree-v1\0");
    // On the heap: Windows gives the main thread a 1 MiB stack.
    let mut buffer = vec![0u8; 1024 * 1024];
    for relative in files {
        let path = root.join(&relative);
        if !path.is_file() {
            return Err(format!("provenance input is missing: {}", path.display()).into());
        }
        let normalized = relative.to_string_lossy().replace('\\', "/");
        digest.update((normalized.len() as u64).to_le_bytes());
        digest.update(normalized.as_bytes());
        if let Some(bytes) = originals.get(&relative) {
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
            continue;
        }
        digest.update(path.metadata()?.len().to_le_bytes());
        let mut stream = fs::File::open(&path)?;
        loop {
            let count = stream.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
    }
    Ok(hex_sha256(digest.finalize()))
}

fn tree_digest(root: &Path, excluded: Option<&Path>) -> Result<String> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    if let Some(excluded) = excluded {
        files.retain(|path| path != excluded);
    }
    digest_files(root, files)
}

fn git_output(repository: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(repository)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed for {}: {}",
            args.join(" "),
            repository.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(output.stdout)
}

fn git_revision(repository: &Path) -> Result<String> {
    if let Ok(output) = git_output(repository, &["rev-parse", "--verify", "HEAD^{commit}"]) {
        let revision = String::from_utf8(output)?.trim().to_ascii_lowercase();
        if revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(revision);
        }
    }
    Ok(format!("tree:{}", source_tree_digest(repository)?))
}

fn source_tree_digest(repository: &Path) -> Result<String> {
    let files = match git_output(repository, &["ls-files", "-z"]) {
        Ok(listed) => listed
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8(path.to_vec()).map(PathBuf::from))
            .collect::<std::result::Result<Vec<_>, _>>()?,
        Err(_) => {
            let mut files = Vec::new();
            collect_files_skipping(
                repository,
                repository,
                &mut files,
                &[
                    ".git",
                    ".psoxide",
                    ".hlpsx",
                    "target",
                    "data",
                    "assets",
                    "dist",
                    "captures",
                    "graphify-out",
                    "docs",
                    "reference",
                    "tools",
                    "build",
                    "tmp",
                    "__pycache__",
                ],
            )?;
            files.retain(|path| {
                !matches!(
                    path.file_name().and_then(OsStr::to_str),
                    Some(".DS_Store" | "config.mk")
                )
            });
            files
        }
    };
    // The shipped profile shapes only the guest compile, never cooked data;
    // neither does the intro stage, which has its own cooker and output
    // (.hlpsx/intro).
    let files = files
        .into_iter()
        .filter(|path| {
            !(path.starts_with("game/pgo")
                || path.starts_with("intro")
                || path.starts_with("host/hl-intro-cook"))
        })
        .collect();
    digest_files(repository, files)
}

fn psoxide_tree_digest(psoxide: &Path) -> Result<String> {
    digest_files(psoxide, platform_files(psoxide)?)
}

fn platform_files(psoxide: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_files_skipping(
        psoxide,
        psoxide,
        &mut files,
        &[
            ".git",
            "target",
            "build",
            "dist",
            "baked",
            "cooked",
            "node_modules",
            "captures",
            "graphify-out",
            ".web",
            "__pycache__",
        ],
    )?;
    files.retain(|path| path.file_name().and_then(OsStr::to_str) != Some(".DS_Store"));
    Ok(files)
}

/// The host profiler runs after the cook. For a local SDK, prove that
/// restoring just the edited profiler sources in memory reproduces the
/// recorded full SDK digest. The receipt and hydrated files stay untouched.
fn profiler_only_change(
    platform: &Path,
    source: &str,
    before: &str,
    after: &str,
    expected: &str,
) -> Result<bool> {
    let Some(path) = source.strip_prefix("local:") else {
        return Ok(false);
    };
    let commit = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !commit(before) || !commit(after) || before == after {
        return Ok(false);
    }
    let repo = Path::new(path);
    let changed = git_output(
        repo,
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "-z",
            before,
            after,
            "--",
        ],
    )?;
    let mut originals = BTreeMap::new();
    for entry in changed.split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let name = std::str::from_utf8(entry)?;
        let file = Path::new(name);
        if !file.starts_with("tools/psoxide-pgo/src")
            || file.extension() != Some(OsStr::new("rs"))
            || !platform.join(file).is_file()
        {
            return Ok(false);
        }
        let blob = |rev| git_output(repo, &["cat-file", "blob", &format!("{rev}:{name}")]);
        if fs::read(platform.join(file))? != blob(after)? {
            return Ok(false);
        }
        originals.insert(file.to_owned(), blob(before)?);
    }
    Ok(!originals.is_empty()
        && digest_with_originals(platform, platform_files(platform)?, &originals)? == expected)
}

fn psoxide_source(psoxide: &Path) -> Result<String> {
    let marker = psoxide.join(".psoxide-source");
    let source = fs::read_to_string(&marker)
        .map_err(|error| format!("cannot read {}: {error}", marker.display()))?;
    let source = source.trim();
    if source.is_empty() {
        return Err(format!("{} is empty", marker.display()).into());
    }
    Ok(source.to_string())
}

fn psoxide_revision(psoxide: &Path) -> Result<String> {
    let source = psoxide_source(psoxide)?;
    if let Some(revision) = source.strip_prefix("git:") {
        if revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(revision.to_ascii_lowercase());
        }
    }
    if let Some(path) = source.strip_prefix("local:") {
        return git_revision(Path::new(path));
    }
    Ok(format!("tree:{}", psoxide_tree_digest(psoxide)?))
}

fn cook_manifest_path(repository: &Path) -> PathBuf {
    repository.join(COOK_MANIFEST_PATH)
}

/// Cooker sources: the BSP cooker, the content cooker, the shared format crate and the
/// model-variant planner of the build driver.
const COOK_INPUT_ROOTS: [&str; 4] = [
    "host/hl-bsp",
    "host/hl-content",
    "shared/hl-format",
    "shared/room_effects",
];
/// Single files the cook reads: the driver's model-variant planner, the game sources the
/// cooker includes by path (`#[path]` in hl-bsp, `include_str!`) and the toolchain pins.
const COOK_INPUT_FILES: [&str; 12] = [
    "host/hl-build/model_variants.rs",
    "host/hl-build/room_world.rs",
    "host/hl-build/sort_bias.rs",
    "host/hl-build/tram_cells.rs",
    "shared/tram_cells.rs",
    "shared/logic_nest.rs",
    "shared/trace_depth.rs",
    "game/src/env_bubbles.rs",
    "game/src/weaponbox.rs",
    "game/src/map_catalog.rs",
    "rust-toolchain.toml",
    ".cargo/config.toml",
];

/// Digest of every file the cooker reads, so a recook is demanded exactly when the
/// cooked bytes could differ. Unlike `source_tree_digest` it ignores game code, tests and
/// the pack step, which never change cooked data; unlike a hand-edited manifest it
/// cannot be made to agree by copying the current revision in.
fn cook_inputs_digest(repository: &Path) -> Result<String> {
    let mut files = Vec::new();
    for root in COOK_INPUT_ROOTS {
        let before = files.len();
        let mut found = Vec::new();
        collect_files_skipping(
            &repository.join(root),
            &repository.join(root),
            &mut found,
            &["target", ".git", "__pycache__"],
        )?;
        files.extend(found.into_iter().map(|path| Path::new(root).join(path)));
        if files.len() == before {
            return Err(format!("cook input root is empty: {root}").into());
        }
    }
    files.extend(COOK_INPUT_FILES.iter().map(PathBuf::from));
    files.retain(|path| path.file_name().and_then(OsStr::to_str) != Some(".DS_Store"));
    digest_files(repository, files)
}

fn cooked_tree_digest(repository: &Path) -> Result<String> {
    tree_digest(
        &repository.join("data"),
        Some(Path::new(".hlpsx-cook.json")),
    )
}

fn current_cook_manifest(repository: &Path, valve: &Path, psoxide: &Path) -> Result<CookManifest> {
    Ok(CookManifest {
        schema: COOK_MANIFEST_SCHEMA,
        hl_psx_revision: git_revision(repository)?,
        hl_psx_tree_sha256: source_tree_digest(repository)?,
        cook_inputs_sha256: cook_inputs_digest(repository)?,
        psoxide_source: psoxide_source(psoxide)?,
        psoxide_revision: psoxide_revision(psoxide)?,
        psoxide_tree_sha256: psoxide_tree_digest(psoxide)?,
        half_life_input_sha256: tree_digest(valve, None)?,
        cooked_tree_sha256: cooked_tree_digest(repository)?,
    })
}

fn invalidate_cook_manifest(repository: &Path) -> Result<()> {
    let path = cook_manifest_path(repository);
    if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn write_cook_manifest(repository: &Path, valve: &Path, psoxide: &Path) -> Result<()> {
    check_saved_map_ids(&repository.join("data/rooms"))?;
    let manifest = current_cook_manifest(repository, valve, psoxide)?;
    let path = cook_manifest_path(repository);
    let temporary = path.with_extension("json.tmp");
    let mut serialized = serde_json::to_vec_pretty(&manifest)?;
    serialized.push(b'\n');
    fs::write(&temporary, serialized)?;
    fs::rename(&temporary, &path)?;
    println!("Cook provenance -> {}", path.display());
    println!("  HL-PSX  : {}", manifest.hl_psx_revision);
    println!(
        "  PSoXide : {} ({})",
        manifest.psoxide_revision, manifest.psoxide_source
    );
    println!("  cooked  : {}", manifest.cooked_tree_sha256);
    Ok(())
}

fn verify_cook_manifest(repository: &Path, psoxide: &Path) -> Result<CookManifest> {
    if let Some(manifest) = cook_provenance::verify_reuse(repository, psoxide)? {
        return Ok(manifest);
    }
    let path = cook_manifest_path(repository);
    let manifest: CookManifest = serde_json::from_slice(&fs::read(&path).map_err(|error| {
        format!(
            "cooked-asset provenance is missing at {} ({error}); run `cargo hl-build assets --half-life PATH --psoxide PATH` before packing",
            path.display()
        )
    })?)?;
    if manifest.schema != COOK_MANIFEST_SCHEMA {
        return Err(format!(
            "unsupported cooked-asset provenance schema {} at {}; run a fresh full asset cook",
            manifest.schema,
            path.display()
        )
        .into());
    }
    let cook_inputs = cook_inputs_digest(repository)?;
    if manifest.cook_inputs_sha256.is_empty() {
        return Err(format!(
            "stale cooked assets: the manifest at {} predates the cooker-input digest, so nothing says which cooker wrote data/; run `cargo hl-build assets --half-life PATH --psoxide PATH` (the cooker-input digest is {cook_inputs})",
            path.display()
        )
        .into());
    }
    let psoxide_source = psoxide_source(psoxide)?;
    let psoxide_revision = psoxide_revision(psoxide)?;
    let psoxide_tree = psoxide_tree_digest(psoxide)?;
    let cooked_tree = cooked_tree_digest(repository)?;
    let checks = [
        (
            "cooker inputs (extractor, content cooker, format crate)",
            manifest.cook_inputs_sha256.as_str(),
            cook_inputs.as_str(),
        ),
        (
            "PSoXide source",
            manifest.psoxide_source.as_str(),
            psoxide_source.as_str(),
        ),
        (
            "cooked asset tree",
            manifest.cooked_tree_sha256.as_str(),
            cooked_tree.as_str(),
        ),
    ];
    if let Some((label, expected, actual)) = checks
        .into_iter()
        .find(|(_, expected, actual)| expected != actual)
    {
        return Err(format!(
            "stale cooked assets: {label} does not match the full cook (manifest {expected}, current {actual}); run `cargo hl-build assets --half-life PATH --psoxide PATH`",
        )
        .into());
    }
    if manifest.psoxide_revision != psoxide_revision || manifest.psoxide_tree_sha256 != psoxide_tree
    {
        let reusable = profiler_only_change(
            psoxide,
            &psoxide_source,
            &manifest.psoxide_revision,
            &psoxide_revision,
            &manifest.psoxide_tree_sha256,
        );
        if !matches!(reusable, Ok(true)) {
            if let Err(error) = reusable {
                eprintln!("Cannot prove profiler-only change: {error}");
            }
            return Err(format!(
                "stale cooked assets: PSoXide revision or hydrated tree changed (manifest {} {}, current {psoxide_revision} {psoxide_tree}); run `cargo hl-build assets --half-life PATH --psoxide PATH`",
                manifest.psoxide_revision, manifest.psoxide_tree_sha256
            ).into());
        }
        println!(
            "  verified host profiler changes since cook {}",
            manifest.psoxide_revision
        );
    }
    println!("Cook provenance verified: {}", path.display());
    println!("  cooker  : {cook_inputs}");
    println!("  PSoXide : {psoxide_revision} ({psoxide_source})");
    println!("  cooked  : {cooked_tree}");
    Ok(manifest)
}

fn manifest_dependency_rev<'a>(manifest: &'a str, dependency: &str) -> Option<&'a str> {
    manifest.lines().find_map(|line| {
        let (name, specification) = line.split_once('=')?;
        if name.trim() != dependency {
            return None;
        }
        let marker = "rev = \"";
        let start = specification.find(marker)? + marker.len();
        let end = specification[start..].find('"')? + start;
        Some(&specification[start..end])
    })
}

/// The builder manifest is the single authoritative PSoXide pin.
///
/// Both git dependencies must resolve to the same checkout. Deriving the
/// hydration marker from that manifest prevents the build driver from silently
/// copying a stale SDK after a dependency bump.
fn psoxide_rev() -> &'static str {
    let link = manifest_dependency_rev(BUILDER_MANIFEST, "psoxide-link")
        .expect("host/hl-build/Cargo.toml must pin psoxide-link by rev");
    let pack = manifest_dependency_rev(BUILDER_MANIFEST, "psx-pack")
        .expect("host/hl-build/Cargo.toml must pin psx-pack by rev");
    assert_eq!(link, pack, "psoxide-link and psx-pack revs must match");
    link
}
struct WeaponModel {
    name: &'static str,
    // Runtime clip order is model-specific; game/src/main.rs maps the common
    // idle/fire/alt/reload/draw states onto these compact source clips.
    sequences: &'static str,
    // Share of the pruned triangles psoxide-vmcook keeps (`--decimate`);
    // 1.0 keeps the mesh. Each is the lowest of 0.9..0.3 whose worst
    // reachable pose changes at most 200 px of the weapon's 320x240
    // coverage and whose average pose changes at most 60 px.
    decimate: f32,
}

const WEAPON_MODELS: [WeaponModel; 15] = [
    WeaponModel {
        name: "v_9mmhandgun",
        // Nine samples land on the sharp recoil/recovery quality knee while
        // leaving the slower idle/reload clips at their existing budgets.
        sequences: "idle1:5,shoot:9,reload:12,draw:5,shoot_empty:9,reload_noshot:12,idle2:4,idle3:5",
        decimate: 0.8,
    },
    WeaponModel {
        name: "v_357",
        sequences: "idle1:1,fire1:5,reload:9,draw:2",
        decimate: 0.7,
    },
    WeaponModel {
        name: "v_9mmar",
        sequences: "longidle:2,shoot:7,grenade:6,reload:15,deploy:6",
        decimate: 0.7,
    },
    WeaponModel {
        name: "v_crossbow",
        sequences: "idle1:1,fire1:8,reload:10,draw1:4",
        decimate: 0.8,
    },
    WeaponModel {
        name: "v_crowbar",
        // This small mesh fits every authored source pose losslessly.
        sequences: "idle1:36,attack1miss:11,draw:13,attack2:11,attack3:11,attack2hit:11,attack3hit:11",
        decimate: 0.4,
    },
    WeaponModel {
        name: "v_egon",
        sequences: "idle1:4,fire3:8,altfirecycle:8,draw:6",
        decimate: 0.8,
    },
    WeaponModel {
        name: "v_gauss",
        // Secondary fire is a real hold/release charge: retain the authored
        // coil spin-up and looping spin instead of jumping straight to fire2.
        sequences: "idle:4,spinup:6,spin:6,fire:6,fire2:10,draw:4",
        decimate: 0.6,
    },
    WeaponModel {
        name: "v_grenade",
        // Redistribute the pose budget toward the fast release arc.
        // The throw has a sharp quality knee at 14 poses (3.37 -> 0.87 RMS);
        // a static idle tolerates two. Two extra pin-pull samples halve that
        // clip's peak reconstruction error without affecting render cost.
        sequences: "idle:2,throw1:14,pinpull:7,draw:5,throw2:14,throw3:14,fidget:76",
        decimate: 0.7,
    },
    WeaponModel {
        name: "v_hgun",
        // All three clips fit at their complete source-pose counts.
        sequences: "idle1:31,Shoot:11,up:31",
        decimate: 0.7,
    },
    WeaponModel {
        name: "v_rpg",
        sequences: "idle:3,fire:6,reload:16,draw1:5",
        decimate: 0.6,
    },
    WeaponModel {
        name: "v_satchel",
        sequences: "idle1:4,drop:16,draw:25",
        decimate: 0.8,
    },
    WeaponModel {
        name: "v_satchel_radio",
        // Fire and draw retain every authored source pose.
        sequences: "idle1:4,fire:31,draw:19",
        decimate: 0.4,
    },
    WeaponModel {
        name: "v_shotgun",
        // Shotgun reloads are staged in the SDK: move aside, insert each
        // shell, then pump.  Keep all three authored clips; treating `reload`
        // as a magazine swap both looked wrong and filled the tube at once.
        // The double-shot recoil has a second quality knee at 15 poses.
        sequences: "sm_idle:3,shoot:9,shoot_big:15,reload:10,pump:9,start_reload:6,draw:5,idle4:21,deepidle:61",
        decimate: 0.7,
    },
    WeaponModel {
        name: "v_squeak",
        sequences: "idle1:3,throw:14,up:20",
        decimate: 0.6,
    },
    WeaponModel {
        name: "v_tripmine",
        sequences: "idle1:4,place:11,arm1:30,draw:8",
        decimate: 0.8,
    },
];

// Keep these synchronized with game/src/main.rs. The audit below derives the
// projected-vertex scratch and the viewmodel reserve itself from the cooked
// roster, just like game/build.rs, so growth in either a weapon or an enemy
// cannot silently squeeze live weapon geometry out of the shared reserve.
const VIEWMODEL_SORT_TRIS: usize = 1_152;
const VIEWMODEL_SLOT_CAP: usize = 40;
const MODEL_INDEX_VERTEX_LIMIT: usize = 1_024;
const HMD_FLAG_PACKED_NORMALS: u16 = 1 << 2;
const CARRY_MODEL_CHUNK_BASE: usize = 1500;
const CARRY_MODEL_TEXTURE_CHUNK_BASE: usize = 1700;
// Gargantua quality variants for the two rooms whose other live models leave
// less RAM than the ordinary enhanced stream. c4a1b keeps the former baseline;
// c4a3 contains a distant Garg alongside Nihilanth and uses one pose per state.
const C4A1B_GARG_MODEL_CHUNK: usize = 1817;
const C4A1B_GARG_TEXTURE_CHUNK: usize = 1917;
const C4A1B_GARG_SEQUENCES: &str = "2:2,5:2,7:2,12:3,14:4,attack:2,stomp:2";
const C4A3_GARG_MODEL_CHUNK: usize = 1816;
const C4A3_GARG_TEXTURE_CHUNK: usize = 1916;
const C4A3_GARG_SEQUENCES: &str = "2:1,5:1,7:1,12:1,14:1,attack:1,stomp:1";
const C4A3_ICKY_MODEL_CHUNK: usize = 1819;
const C4A3_ICKY_TEXTURE_CHUNK: usize = 1919;
// This incidental c4a3 actor yields its animation RAM to the actual boss.
const C4A3_ICKY_SEQUENCES: &str = "0:1,1:1,8:1,5:1,3:1";
const C1A2B_ZOMBIE_MODEL_CHUNK: usize = 1818;
const C1A2B_ZOMBIE_TEXTURE_CHUNK: usize = 1918;
// c1a2b is the campaign's crowded transient-stream peak. Keep its former
// five-pose attack while other rooms use the smoother six-pose stream.
const C1A2B_ZOMBIE_SEQUENCES: &str = "0:4,10:4,8:5,3:2,17:3,eatbody:2";
const PRESSURE_ISLAVE_MODEL_CHUNK: usize = 1820;
const PRESSURE_ISLAVE_TEXTURE_CHUNK: usize = 1920;
const PRESSURE_ISLAVE_SEQUENCES: &str = "0:4,4:4,12:4,13:2,19:3,grab:2";

fn carry_model_type(model_type: usize) -> bool {
    model_type < 56 && !matches!(model_type, 3 | 4 | 16 | 26..=50)
}

/// Carried actors resume ordinary AI after a changelevel; scripted work is
/// deliberately reset by restore_transition_actors. Preserve the five common
/// idle/move/attack/death states, with two poses per animated state. This is a
/// map-specific residency variant, not a replacement for the full map model.
fn carry_model_sequences(sequences: &str) -> String {
    sequences
        .split(',')
        .take(5)
        .map(|field| {
            let Some((sequence, samples)) = field.rsplit_once(':') else {
                return field.to_string();
            };
            let samples = samples.parse::<usize>().unwrap_or(1).clamp(1, 2);
            format!("{sequence}:{samples}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn read_u16_le(data: &[u8], offset: usize, what: &str) -> Result<u16> {
    let bytes: [u8; 2] = data
        .get(offset..offset + 2)
        .ok_or_else(|| format!("{what}: truncated u16 at byte {offset}"))?
        .try_into()?;
    Ok(u16::from_le_bytes(bytes))
}

fn read_u32_le(data: &[u8], offset: usize, what: &str) -> Result<usize> {
    let bytes: [u8; 4] = data
        .get(offset..offset + 4)
        .ok_or_else(|| format!("{what}: truncated u32 at byte {offset}"))?
        .try_into()?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

fn round_up(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn audit_viewmodels(model_pack: &Path) -> Result<()> {
    let mut max_model_verts = 0usize;
    for entry in fs::read_dir(model_pack)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if !name.starts_with("chunk_") || path.extension() != Some(OsStr::new("psxm")) {
            continue;
        }
        let data = fs::read(&path)?;
        if data.get(0..4) == Some(b"HMRG") && data.len() >= 16 {
            max_model_verts = max_model_verts.max(read_u32_le(&data, 12, name)?);
        }
    }
    let projected_verts = round_up(max_model_verts + 16, 16).min(MODEL_INDEX_VERTEX_LIMIT);
    let projected_words = (projected_verts * 6).div_ceil(4);
    // The runtime's VM_CACHE_WORDS: projected vertices, then one sort record
    // and one packed-index word per authored triangle, at the pool's top.
    let scratch_words = projected_words + 2 * VIEWMODEL_SORT_TRIS;
    let pool_words = model_audit::viewmodel_pool_words(model_pack)?;
    let geometry_limit_words = pool_words
        .checked_sub(scratch_words)
        .ok_or("viewmodel scratch exceeds the viewmodel pool")?;

    let mut glock_textures = 0usize;
    println!(
        "viewmodel RAM audit: pool={} B, geometry_end<={} B, projected_verts={}",
        pool_words * 4,
        geometry_limit_words * 4,
        projected_verts
    );
    for (index, model) in WEAPON_MODELS.iter().enumerate() {
        let path = model_pack.join(format!("chunk_{}.psxm", 1000 + index));
        let data = fs::read(&path)?;
        if data.get(0..4) != Some(b"HMRG") || data.get(8..12) != Some(b"HMD8") {
            return Err(format!("{}: expected merged HMD8 viewmodel", path.display()).into());
        }
        let clips = read_u32_le(&data, 28, model.name)?;
        let expected = model.sequences.split(',').count();
        if clips != expected {
            return Err(format!(
                "{}: expected {expected} weapon clips, found {clips}",
                model.name
            )
            .into());
        }
        // CShotgun and CHandGrenade use authored holds to align the next
        // idle with the attack, draw and reload clocks. Keep clip numbers
        // and HMD8 duration quanta in sync with combat_defs.
        let ticks: &[u16] = match model.name {
            "v_shotgun" => &[46, 20, 32, 12, 16, 14, 10, 46, 100],
            "v_grenade" => &[60, 28, 12, 10, 18, 12, 50],
            _ => &[],
        };
        for (clip, &expected) in ticks.iter().enumerate() {
            let at = 44 + clip * 4;
            let count = read_u16_le(&data, at + 2, model.name)?;
            let first = read_u16_le(&data, at, model.name)?;
            let actual = ((count >> 8) | ((first >> 15) << 8)) * 2;
            if actual != expected {
                return Err(format!(
                    "{} clip {clip}: {actual} ticks, expected {expected}",
                    model.name
                )
                .into());
            }
        }
        if read_u16_le(&data, 38, model.name)? & HMD_FLAG_PACKED_NORMALS == 0 {
            return Err(format!(
                "{}: compact viewmodel is missing packed normals",
                model.name
            )
            .into());
        }
        let geometry_bytes = read_u32_le(&data, 4, model.name)?;
        let n_verts = read_u32_le(&data, 12, model.name)?;
        let n_tris = read_u32_le(&data, 16, model.name)?;
        // HMD8 stores studio-hitbox count in the high half of its otherwise
        // geometry-only texture word; actual texture count remains low 16.
        let n_textures = read_u32_le(&data, 20, model.name)? & 0xffff;
        if geometry_bytes + 8 > data.len() {
            return Err(format!("{}: merged geometry exceeds chunk", model.name).into());
        }
        let geometry_end_words = 2 + geometry_bytes.div_ceil(4);
        if data.len().div_ceil(4) > pool_words {
            return Err(format!(
                "{}: merged {} B exceeds {} B viewmodel staging pool",
                model.name,
                data.len(),
                pool_words * 4
            )
            .into());
        }
        if geometry_end_words > geometry_limit_words {
            return Err(format!(
                "{}: geometry end {} B overlaps scratch beginning at {} B",
                model.name,
                geometry_end_words * 4,
                geometry_limit_words * 4
            )
            .into());
        }
        if n_verts > projected_verts || n_tris > VIEWMODEL_SORT_TRIS {
            return Err(format!(
                "{}: {} verts / {} tris exceeds {} verts / {} tris runtime scratch",
                model.name, n_verts, n_tris, projected_verts, VIEWMODEL_SORT_TRIS
            )
            .into());
        }
        if index == 0 {
            glock_textures = n_textures;
        }
        let live_slots = if index == 0 {
            n_textures
        } else {
            glock_textures + n_textures
        };
        if live_slots > VIEWMODEL_SLOT_CAP {
            return Err(format!(
                "{}: Glock prefix + selected textures need {} of {} slots",
                model.name, live_slots, VIEWMODEL_SLOT_CAP
            )
            .into());
        }
        println!(
            "  {:<18} merged={:>5} B geom={:>5} B verts={:>3} tris={:>4} tex={:>2}",
            model.name,
            data.len(),
            geometry_bytes,
            n_verts,
            n_tris,
            n_textures
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Sdk,
    Build,
    Assets,
    Models,
    Audit,
    Regress,
    Compile,
    Ram,
    Stack,
    Pack,
    Disc,
    Install,
    Pgo,
    RungLink,
    Check,
}

#[derive(Debug)]
struct Options {
    action: Action,
    half_life: Option<PathBuf>,
    psoxide_source: Option<PathBuf>,
    features: Option<String>,
    regression_scenario: Option<String>,
    games_dir: Option<PathBuf>,
    tapes: Vec<PathBuf>,
    /// The gameplay window, in port-1 polls, of each tape (same order), for
    /// the layout; a tape without one adds only to the profile.
    polls: Vec<Option<(u64, u64)>>,
    /// `ram`: report this existing link map instead of linking.
    map: Option<PathBuf>,
    /// `ram`: list every placed section (kind, size, crate, name) instead of the summary.
    items: bool,
    /// `stack`: play-order indices to run, or `all` (default: the gate's own list).
    maps: Option<String>,
    /// `stack`: only analyse this `llvm-objdump -d` listing statically, at `reserve`.
    dis: Option<PathBuf>,
    /// `stack --dis`: the stack reserve to price it at (default `game/stack-reserve`).
    reserve: Option<u32>,
    /// `stack --dis`: a cook chain report to price on the listing's frames.
    chains: Option<PathBuf>,
    /// `pgo`: scripted scenarios (play-order, port-1 polls) profiled beside the tapes.
    scripts: Vec<(usize, u32)>,
    /// Pack the game alone, without the intro stage (`--without-intro`; `--no-intro` is the same).
    no_intro: bool,
}

/// The library name before the canonical one (flat `hl-psx.bin`); an install removes a stale pair.
const LEGACY_GAME_STEM: &str = "hl-psx";
const CANONICAL_GAME_NAME: &str = "Half-Life (hl-psx)";
/// The GitHub repository recorded in the installed provenance.
const GAME_REPOSITORY: &str = "EBonura/hl-psx";

const HELP: &str = "hl-psx Rust build\n\n\
         USAGE:\n\
           cargo hl-build [sdk|build|assets|models|audit|regress|compile|ram|stack|pack|disc|install|pgo|check] [OPTIONS]\n\
         from the repository root; `cargo hl-build` is an alias for\n\
           cargo run --release --manifest-path host/hl-build/Cargo.toml --\n\n\
         ACTIONS:\n\
           sdk        hydrate the exact pinned PSoXide SDK only\n\
           build      extract/cook and create dist/hl-psx.bin/.cue (default)\n\
           assets     extract and cook all Half-Life assets, including music\n\
           models     recook model streams, then run the full RAM audit\n\
           audit      verify every cooked map/transition model RAM residency\n\
           regress    run deterministic PSoXide visual/performance scenarios\n\
           compile    compile only the PS1 executable (requires cooked assets)\n\
           ram        compile, then print the free RAM and where the rest went;\n\
                      fails under the floor in game/ram-budget\n\
           stack      pack the shipping disc, walk maps in PSoXide and fail when a stack\n\
                      watermark comes within 25% of game/stack-reserve\n\
           pack       compile and pack dist/hl-psx.bin/.cue\n\
           disc       compile, pack, and copy the disc to --games-dir\n\
           install    copy the disc the last build/pack/disc made (dist/) and its link map\n\
                      to --games-dir; it never cooks or links again\n\
           pgo        profile-guided pack: replay --tape in PSoXide, feed its\n\
                      instruction counts back into the compiler, pack again\n\
           check      locate and validate the Half-Life installation\n\n\
         OPTIONS:\n\
           --half-life PATH   Half-Life directory, or its valve directory\n\
           --psoxide PATH     optional local PSoXide source override\n\
           --features LIST    comma-separated hl-psx Cargo features\n\
           --scenario NAME    regress only one named deterministic scenario\n\
           --games-dir PATH   destination required by disc/install; optional after regress/pgo\n\
           --tape PATH        input tape for pgo to profile; repeat for more routes\n\
           --script MAP:POLLS pgo: also profile this play-order map, entered through the menu and\n\
                              walked, for that many port-1 polls (repeatable; set HLPSX_COLLECT_MAPS\n\
                              to the maps' room ids so the collect build holds them)\n\
           --maps LIST|all    stack: play-order indices to run (default: a representative set)\n\
           --items            ram: list every placed section instead of the summary\n\
           --without-intro    leave the startup-movie stage off the disc, so the game boots\n\
                              directly (stack, regress and the journeys' disc are built so);\n\
                              without it a missing ffmpeg (it decodes the movie) or a missing\n\
                              startup movie stops the build (--no-intro: same)\n\
           --map PATH         ram: report this link map (default .hlpsx/hl-psx.map) without linking\n\
           --dis PATH         stack: only bound this `llvm-objdump -d` listing statically and print\n\
                              the map-logic guard (no build, no emulator)\n\
           --reserve N        stack --dis: the stack reserve to price it at (decimal or 0x hex;\n\
                              default game/stack-reserve)\n\
           --chains PATH      stack --dis: also price this cook chain report (logic-chains.txt) and\n\
                              print every map's margin inside the guard, worst first\n\
           --polls FROM..TO   gameplay window (port-1 polls) of the preceding --tape; with one pgo\n\
                              also collects the I-cache layout (game/pgo/hl-psx.layout)\n\n\
         HL_DIR, PSOXIDE, and GAMES_DIR provide environment defaults.\n\
         Nothing is copied outside this repository unless --games-dir is supplied.";

fn usage() -> ! {
    eprintln!("{HELP}");
    std::process::exit(2);
}

fn help() -> ! {
    println!("{HELP}");
    std::process::exit(0);
}

fn parse_args() -> Options {
    let mut args = env::args_os().skip(1).peekable();
    let action = match args.peek().and_then(|s| s.to_str()) {
        Some("sdk") => {
            args.next();
            Action::Sdk
        }
        Some("build") => {
            args.next();
            Action::Build
        }
        Some("assets") => {
            args.next();
            Action::Assets
        }
        Some("models") => {
            args.next();
            Action::Models
        }
        Some("audit") => {
            args.next();
            Action::Audit
        }
        Some("regress") => {
            args.next();
            Action::Regress
        }
        Some("compile") => {
            args.next();
            Action::Compile
        }
        Some("ram") => {
            args.next();
            Action::Ram
        }
        Some("stack") => {
            args.next();
            Action::Stack
        }
        Some("pack") => {
            args.next();
            Action::Pack
        }
        Some("disc") => {
            args.next();
            Action::Disc
        }
        Some("install") => {
            args.next();
            Action::Install
        }
        Some("pgo") => {
            args.next();
            Action::Pgo
        }
        Some("rung-link") => {
            args.next();
            Action::RungLink
        }
        Some("check") => {
            args.next();
            Action::Check
        }
        Some("help" | "-h" | "--help") => help(),
        Some(value) if !value.starts_with('-') => usage(),
        _ => Action::Build,
    };

    let mut options = Options {
        action,
        half_life: env::var_os("HL_DIR").map(PathBuf::from),
        psoxide_source: env::var_os("PSOXIDE").map(PathBuf::from),
        features: None,
        regression_scenario: None,
        games_dir: env::var_os("GAMES_DIR").map(PathBuf::from),
        tapes: Vec::new(),
        polls: Vec::new(),
        map: None,
        items: false,
        maps: None,
        dis: None,
        reserve: None,
        chains: None,
        scripts: Vec::new(),
        no_intro: false,
    };
    while let Some(arg) = args.next() {
        let Some(flag) = arg.to_str() else { usage() };
        let value = |args: &mut std::iter::Peekable<std::iter::Skip<env::ArgsOs>>| {
            args.next().unwrap_or_else(|| usage())
        };
        match flag {
            "--half-life" => options.half_life = Some(PathBuf::from(value(&mut args))),
            "--psoxide" => options.psoxide_source = Some(PathBuf::from(value(&mut args))),
            "--features" => {
                options.features = Some(value(&mut args).to_string_lossy().into_owned())
            }
            "--scenario" => {
                options.regression_scenario = Some(value(&mut args).to_string_lossy().into_owned())
            }
            "--items" => options.items = true,
            "--without-intro" | "--no-intro" => options.no_intro = true,
            "--script" => {
                let text = value(&mut args).to_string_lossy().into_owned();
                match text
                    .split_once(':')
                    .and_then(|(map, polls)| Some((map.parse().ok()?, polls.parse().ok()?)))
                {
                    Some(script) => options.scripts.push(script),
                    None => usage(),
                }
            }
            "--maps" => options.maps = Some(value(&mut args).to_string_lossy().into_owned()),
            "--map" => options.map = Some(PathBuf::from(value(&mut args))),
            "--dis" => options.dis = Some(PathBuf::from(value(&mut args))),
            "--chains" => options.chains = Some(PathBuf::from(value(&mut args))),
            "--reserve" => {
                let text = value(&mut args).to_string_lossy().into_owned();
                let parsed = match text.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => text.parse().ok(),
                };
                match parsed {
                    Some(reserve) => options.reserve = Some(reserve),
                    None => usage(),
                }
            }
            "--games-dir" => options.games_dir = Some(PathBuf::from(value(&mut args))),
            "--tape" => {
                options.tapes.push(PathBuf::from(value(&mut args)));
                options.polls.push(None);
            }
            "--polls" => {
                let text = value(&mut args).to_string_lossy().into_owned();
                let window = text
                    .split_once("..")
                    .and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)))
                    .filter(|(from, to): &(u64, u64)| from < to);
                match (window, options.polls.last_mut()) {
                    (Some(window), Some(slot)) if slot.is_none() => *slot = Some(window),
                    _ => usage(),
                }
            }
            "-h" | "--help" => help(),
            _ => usage(),
        }
    }
    options
}

fn cargo() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"))
}

fn run(command: &mut Command, label: &str) -> Result<()> {
    println!("\n==> {label}");
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{label} failed with {status}").into());
    }
    Ok(())
}

/// `run` for a guest compile: the compiler's stderr is still echoed as it
/// arrives, and a link that overflowed RAM puts the linker's own words in the
/// error, so a caller can size a retry from them (`overflowed_by`).
fn run_compile(command: &mut Command, label: &str) -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    println!("\n==> {label}");
    let mut child = command.stderr(Stdio::piped()).spawn()?;
    let mut overflow = None;
    if let Some(stderr) = child.stderr.take() {
        for line in BufReader::new(stderr).lines() {
            let line = line?;
            let _ = writeln!(std::io::stderr(), "{line}");
            if line.contains("will not fit in region") {
                overflow = Some(line);
            }
        }
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(match overflow {
            Some(line) => format!("{label} failed with {status}: {}", line.trim()),
            None => format!("{label} failed with {status}"),
        }
        .into());
    }
    Ok(())
}

/// Bytes a failed link overflowed its RAM region by, from the error
/// `run_compile` made of the linker's message.
fn overflowed_by(error: &str) -> Option<u32> {
    let tail = error.split("overflowed by ").nth(1)?;
    tail.split_whitespace().next()?.parse().ok()
}

/// One of the SDK's post-link checks (`tools/psoxide-hazard`: `hazard-patch`,
/// `hazard-scan`, `stack-guard`), built from the hydrated tree against its
/// imported lockfile; append the tool's own arguments.
fn hazard_tool(psoxide: &Path, bin: &str) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["run", "--quiet", "--release", "--locked", "--manifest-path"])
        .arg(psoxide.join("tools/psoxide-hazard/Cargo.toml"))
        .args(["--bin", bin, "--"]);
    command
}

/// Write the architecture gate receipt into a finished executable (`psx-gate --receipt`, the one place
/// the SDK writes it; `psoxide-pgo apply` does the same for a game built through it). It runs the
/// gate on the program at `crate_dir` first, so a program that breaks the architecture gets no
/// receipt and the disc builder refuses it. The receipt sits in the PSX-EXE header, outside the
/// payload the intro checksums.
fn stamp_receipt(
    psoxide: &Path,
    crate_dir: &Path,
    exe: &Path,
    features: Option<&str>,
) -> Result<()> {
    let mut command = hazard_tool(psoxide, "psx-gate");
    command
        .arg("--sdk")
        .arg(psoxide)
        .arg("--crate")
        .arg(crate_dir)
        .arg("--receipt")
        .arg(exe)
        .args(["--", "build", "--release"]);
    if let Some(features) = features.filter(|value| !value.trim().is_empty()) {
        command.args(["--features", features]);
    }
    run(&mut command, "write the gate receipt into the executable")
}

/// The repository root: the builder's own manifest sits at host/hl-build.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the builder lives at <repo>/host/hl-build")
        .to_path_buf()
}

const WORLD_PACK_SECTOR_BYTES: usize = 2048;

/// Bytes the guest's LZ4 decoder writes in the time the drive reads one sector
/// at double speed (150 sectors a second): about 3.4 MB/s of decode, measured
/// for psx_pack's decoder on the emulator's calibrated R3000 timing, over 150.
/// A chunk is read, then decoded, so a frame that saves fewer sectors than its
/// raw bytes take to decode makes the load slower, not faster.
const DECODED_BYTES_PER_SECTOR_READ: usize = 3_416 * 1024 / 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompressionOutcome {
    Compressed,
    NoSectorGain,
    UnsafeInPlace,
}

#[derive(Default)]
struct PackFamilyStats {
    chunks: usize,
    compressed: usize,
    unsafe_fallbacks: usize,
    raw_bytes: usize,
    stored_bytes: usize,
    raw_sectors: usize,
    stored_sectors: usize,
}

/// LZ4-wrap a chunk only when it removes physical WORLD.PAK sectors, and
/// enough of them to pay for the decode (`DECODED_BYTES_PER_SECTOR_READ`).
/// Saving bytes inside the same 2 KiB allocation cannot reduce a CD read and
/// would only spend PS1 CPU on decompression.
///
/// The block comes from the shortest-path encoder (`hl_lz4hc`), which writes
/// standard LZ4 blocks, so the guest decoder is unchanged. game/build.rs sizes
/// MAP_BUF from that same encoder, so with no `target_capacity` its block is
/// the only one written.
///
/// `target_capacity` is supplied for model chunks. Unlike MAP_BUF (whose exact
/// decoder margin is content-sized by game/build.rs), models share tightly
/// packed arenas. Requiring the real SDK decoder to succeed within an existing
/// raw-fit capacity makes compression incapable of consuming new RAM. When the
/// shortest-path block does not decode in place within that capacity, the
/// fast encoder's block is tried too, so no chunk packs worse than before.
fn encode_world_pack_chunk(
    raw: &[u8],
    target_capacity: Option<usize>,
) -> (Vec<u8>, CompressionOutcome) {
    let blocks: &[fn(&[u8]) -> Vec<u8>] = if target_capacity.is_some() {
        &[hl_lz4hc::compress_hc, lz4_flex::block::compress]
    } else {
        &[hl_lz4hc::compress_hc]
    };
    let mut outcome = CompressionOutcome::NoSectorGain;
    for block in blocks {
        match frame_world_pack_chunk(raw, &block(raw), target_capacity) {
            Ok(framed) => return (framed, CompressionOutcome::Compressed),
            Err(CompressionOutcome::UnsafeInPlace) => outcome = CompressionOutcome::UnsafeInPlace,
            Err(_) => {}
        }
    }
    (raw.to_vec(), outcome)
}

/// `raw`'s HLZC frame around the LZ4 `compressed` block, when it saves a sector
/// and the pinned guest decoder restores `raw` from it within the capacity.
fn frame_world_pack_chunk(
    raw: &[u8],
    compressed: &[u8],
    target_capacity: Option<usize>,
) -> std::result::Result<Vec<u8>, CompressionOutcome> {
    let stored_len = compressed.len().saturating_add(8);
    let raw_sectors = raw.len().div_ceil(WORLD_PACK_SECTOR_BYTES);
    let stored_sectors = stored_len.div_ceil(WORLD_PACK_SECTOR_BYTES);
    let saved_sectors = raw_sectors.saturating_sub(stored_sectors);
    if stored_len >= raw.len()
        || saved_sectors == 0
        || saved_sectors * DECODED_BYTES_PER_SECTOR_READ < raw.len()
    {
        return Err(CompressionOutcome::NoSectorGain);
    }
    let Ok(raw_len) = u32::try_from(raw.len()) else {
        return Err(CompressionOutcome::NoSectorGain);
    };
    let mut framed = Vec::with_capacity(stored_len);
    framed.extend_from_slice(b"HLZC");
    framed.extend_from_slice(&raw_len.to_le_bytes());
    framed.extend_from_slice(compressed);

    // With no runtime arena constraint, use disjoint source/output staging to
    // verify that the compressor and the exact pinned guest decoder agree.
    let capacity = target_capacity.unwrap_or(raw.len().saturating_add(compressed.len()));
    if capacity < raw.len() || capacity < framed.len() {
        return Err(CompressionOutcome::UnsafeInPlace);
    }
    let mut verification = vec![0u8; capacity];
    verification[..framed.len()].copy_from_slice(&framed);
    if psx_pack::decompress_hlzc_in_place(&mut verification, framed.len()) != Some(raw.len())
        || verification[..raw.len()] != *raw
    {
        return Err(CompressionOutcome::UnsafeInPlace);
    }
    Ok(framed)
}

fn pack_chunk_id(path: &Path, rooms: bool) -> Result<Option<u32>> {
    if !path.is_file() {
        return Ok(None);
    }
    if rooms
        && !matches!(
            path.extension().and_then(OsStr::to_str),
            Some("psxc" | "psxw")
        )
    {
        return Ok(None);
    }
    let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
        return Ok(None);
    };
    let prefix = if rooms { "room_" } else { "chunk_" };
    let Some(raw_id) = stem.strip_prefix(prefix) else {
        return Ok(None);
    };
    let id = raw_id
        .parse::<u32>()
        .map_err(|_| format!("invalid WORLD.PAK chunk filename: {}", path.display()))?;
    Ok(Some(id))
}

fn stage_pack_family(
    family: &str,
    source: &Path,
    destination: &Path,
    rooms: bool,
    model_chunks: bool,
    kit_images: &BTreeMap<u32, Vec<u8>>,
    load_image: Option<&[u8]>,
    report: &mut String,
) -> Result<PackFamilyStats> {
    fs::create_dir_all(destination)?;
    let mut paths = fs::read_dir(source)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect::<Vec<_>>();
    paths.sort();
    let mut stats = PackFamilyStats::default();
    let viewmodel_pool_bytes = if model_chunks {
        model_audit::viewmodel_pool_words(source)? * 4
    } else {
        0
    };
    for path in paths {
        let Some(chunk_id) = pack_chunk_id(&path, rooms)? else {
            continue;
        };
        let raw = fs::read(&path)?;
        // Selected viewmodels always stage at word zero in their private
        // pool. Other model payloads must decode in exactly their raw length;
        // that conservative rule is safe at every possible shared-pool offset.
        let target_capacity = model_chunks.then_some(if (1000..1015).contains(&chunk_id) {
            viewmodel_pool_bytes
        } else {
            raw.len()
        });
        let (mut stored, outcome) = encode_world_pack_chunk(&raw, target_capacity);
        if let Some(image) = kit_images.get(&chunk_id).filter(|_| rooms) {
            // A kit map's texture chunk carries its kit image uncompressed after the stored
            // textures (`code_kit_images`, `kits::TAIL_MAGIC`).
            let texture = stored.len();
            let pad = kits::texture_tail(texture, image.len()) - image.len() - 8;
            stored.extend(std::iter::repeat_n(0u8, pad));
            stored.extend_from_slice(image);
            stored.extend_from_slice(&(texture as u32).to_le_bytes());
            stored.extend_from_slice(&kits::TAIL_MAGIC);
        }
        if let Some(image) = load_image.filter(|_| rooms && chunk_id < 1000 && chunk_id % 2 == 1) {
            // Every room's texture chunk carries the load overlay on its very end
            // (`load_overlay_image`, `kits::LOAD_TAIL_MAGIC`).
            let inner = stored.len();
            stored.resize(inner.next_multiple_of(4), 0);
            stored.extend_from_slice(image);
            stored.resize(stored.len().next_multiple_of(4), 0);
            stored.extend_from_slice(&(image.len() as u32).to_le_bytes());
            stored.extend_from_slice(&(inner as u32).to_le_bytes());
            stored.extend_from_slice(&kits::LOAD_TAIL_MAGIC);
            debug_assert_eq!(stored.len(), inner + kits::load_tail(inner, image.len()));
        }
        let file_name = path
            .file_name()
            .ok_or_else(|| format!("{} has no file name", path.display()))?;
        fs::write(destination.join(file_name), &stored)?;

        stats.chunks += 1;
        stats.compressed += usize::from(outcome == CompressionOutcome::Compressed);
        stats.unsafe_fallbacks += usize::from(outcome == CompressionOutcome::UnsafeInPlace);
        stats.raw_bytes += raw.len();
        stats.stored_bytes += stored.len();
        stats.raw_sectors += raw.len().div_ceil(WORLD_PACK_SECTOR_BYTES);
        stats.stored_sectors += stored.len().div_ceil(WORLD_PACK_SECTOR_BYTES);
        let outcome = match outcome {
            CompressionOutcome::Compressed => "compressed",
            CompressionOutcome::NoSectorGain => "raw_no_sector_gain",
            CompressionOutcome::UnsafeInPlace => "raw_in_place_safety",
        };
        report.push_str(&format!(
            "{family},{chunk_id},{},{},{},{},{},{outcome}\n",
            file_name.to_string_lossy(),
            raw.len(),
            stored.len(),
            raw.len().div_ceil(WORLD_PACK_SECTOR_BYTES),
            stored.len().div_ceil(WORLD_PACK_SECTOR_BYTES),
        ));
    }
    Ok(stats)
}

/// Build a local, disposable WORLD.PAK source tree. This keeps compression in
/// the Rust-only hl-psx pipeline and avoids modifying source/cooked assets or
/// relying on mkisopsx's older room-only policy.
fn stage_world_pack(
    repository: &Path,
    kit_images: &BTreeMap<u32, Vec<u8>>,
    load_image: Option<&[u8]>,
) -> Result<PathBuf> {
    let staging = repository.join(".hlpsx/world-pack");
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    fs::create_dir_all(&staging)?;
    let families = [
        ("rooms", true, false),
        ("modelpack", false, true),
        ("sfx", false, false),
        ("voices", false, false),
        ("sprites", false, false),
    ];
    println!("\nWORLD.PAK sector-aware compression:");
    println!(
        "{:<10} {:>7} {:>7} {:>12} {:>12} {:>9}",
        "family", "chunks", "packed", "raw sectors", "disc sectors", "saved"
    );
    let mut report = String::from(
        "family,chunk_id,file,raw_bytes,stored_bytes,raw_sectors,stored_sectors,outcome\n",
    );
    let mut total = PackFamilyStats::default();
    for (family, rooms, model_chunks) in families {
        let stats = stage_pack_family(
            family,
            &repository.join("data").join(family),
            &staging.join(family),
            rooms,
            model_chunks,
            kit_images,
            load_image,
            &mut report,
        )?;
        let saved = stats.raw_sectors.saturating_sub(stats.stored_sectors);
        println!(
            "{family:<10} {:>7} {:>7} {:>12} {:>12} {:>9}",
            stats.chunks, stats.compressed, stats.raw_sectors, stats.stored_sectors, saved
        );
        if stats.unsafe_fallbacks > 0 {
            println!(
                "  {family}: {} compressible chunk(s) kept raw for in-place RAM safety",
                stats.unsafe_fallbacks
            );
        }
        total.chunks += stats.chunks;
        total.compressed += stats.compressed;
        total.unsafe_fallbacks += stats.unsafe_fallbacks;
        total.raw_bytes += stats.raw_bytes;
        total.stored_bytes += stats.stored_bytes;
        total.raw_sectors += stats.raw_sectors;
        total.stored_sectors += stats.stored_sectors;
    }
    let saved = total.raw_sectors.saturating_sub(total.stored_sectors);
    let percent = if total.raw_sectors == 0 {
        0.0
    } else {
        saved as f64 * 100.0 / total.raw_sectors as f64
    };
    println!(
        "{:<10} {:>7} {:>7} {:>12} {:>12} {:>9} ({percent:.1}%)",
        "TOTAL", total.chunks, total.compressed, total.raw_sectors, total.stored_sectors, saved
    );
    println!(
        "WORLD.PAK payload bytes: {} -> {}",
        total.raw_bytes, total.stored_bytes
    );
    let report_dir = repository.join(".hlpsx/reports");
    fs::create_dir_all(&report_dir)?;
    let report_path = report_dir.join("world-pack-compression.csv");
    fs::write(&report_path, report)?;
    println!("WORLD.PAK compression report -> {}", report_path.display());
    Ok(staging)
}

fn executable(path: PathBuf) -> PathBuf {
    if cfg!(windows) {
        path.with_extension("exe")
    } else {
        path
    }
}

fn maps() -> Vec<&'static str> {
    MAP_LIST
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

fn valve_dir(path: &Path) -> Option<PathBuf> {
    let direct = path.join("maps/c0a0.bsp");
    if direct.is_file() {
        return Some(path.to_path_buf());
    }
    let nested = path.join("valve");
    if nested.join("maps/c0a0.bsp").is_file() {
        return Some(nested);
    }
    None
}

fn half_life_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = home_dir() {
        paths.push(home.join("Library/Application Support/Steam/steamapps/common/Half-Life"));
        paths.push(home.join(".local/share/Steam/steamapps/common/Half-Life"));
        paths.push(home.join(".steam/steam/steamapps/common/Half-Life"));
    }
    if let Some(program_files) = env::var_os("ProgramFiles(x86)").map(PathBuf::from) {
        paths.push(program_files.join("Steam/steamapps/common/Half-Life"));
    }
    paths
}

fn resolve_half_life(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return valve_dir(path).ok_or_else(|| {
            format!(
                "Half-Life assets not found under {} (expected valve/maps/c0a0.bsp)",
                path.display()
            )
            .into()
        });
    }
    for candidate in half_life_candidates() {
        if let Some(valve) = valve_dir(&candidate) {
            return Ok(valve);
        }
    }
    Err("Half-Life was not found in a standard Steam location; pass --half-life PATH".into())
}

fn count_extension(directory: &Path, extension: &str) -> usize {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .count()
}

fn check_assets(valve: &Path) -> Result<()> {
    for relative in ["maps/c0a0.bsp", "models/v_crowbar.mdl", "sound"] {
        if !valve.join(relative).exists() {
            return Err(format!("missing required Half-Life asset: {relative}").into());
        }
    }
    println!("Half-Life assets: {}", valve.display());
    println!(
        "  BSP maps : {}",
        count_extension(&valve.join("maps"), "bsp")
    );
    println!(
        "  MDL files: {}",
        count_extension(&valve.join("models"), "mdl")
    );
    println!("  WAD files: {}", count_extension(valve, "wad"));
    println!("  PAK files: {}", count_extension(valve, "pak"));
    Ok(())
}

/// Hydrate the pinned PSoXide, or a working tree when `--psoxide` names one.
///
/// This used to be four functions here -- a cargo metadata probe, a skip list,
/// a recursive copy and a marker check -- and every other game on the demo disc
/// had grown its own answer to the same question. It lives in the SDK now, so
/// there is one of it. `--psoxide` is what the demo disc passes to put every
/// program it presses on a single tree.
fn prepare_psoxide(explicit: Option<&Path>) -> Result<PathBuf> {
    let destination = root().join(".psoxide");
    match explicit {
        Some(path) => {
            let path = path.canonicalize()?;
            let _ = PSOXIDE_SOURCE.set(path.clone());
            psoxide_link::hydrate(&path, &destination, None, false)?;
        }
        None => {
            let lock = root().join("components.lock.json");
            let bytes = fs::read(&lock)?;
            let components: serde_json::Value = serde_json::from_slice(&bytes)?;
            if components["components"]["sdk"]["revision"].as_str() != Some(psoxide_rev()) {
                return Err("SDK component and Cargo dependency pins disagree".into());
            }
            println!("\n==> bootstrap PSoXide components");
            psoxide_link::components::materialize(
                &destination,
                &std::collections::BTreeMap::new(),
                false,
                Some(&lock),
            )?;
            fs::write(
                destination.join(".psoxide-source"),
                format!("components:{:x}", Sha256::digest(&bytes)),
            )?;
        }
    }
    Ok(destination)
}

struct HostBins {
    bsp: PathBuf,
    content: PathBuf,
    vmcook: PathBuf,
}

fn build_host_tools(repository: &Path) -> Result<HostBins> {
    let bsp_manifest = repository.join("host/hl-bsp/Cargo.toml");
    run(
        Command::new(cargo())
            .current_dir(repository)
            .args(["build", "--release", "--manifest-path"])
            .arg(&bsp_manifest),
        "build Rust BSP/model cooker",
    )?;
    let content_manifest = repository.join("host/hl-content/Cargo.toml");
    run(
        Command::new(cargo())
            .current_dir(repository)
            .args(["build", "--release", "--manifest-path"])
            .arg(&content_manifest),
        "build Rust content compiler",
    )?;
    // Viewmodel post-pass (PSoXide-emulator tools/psoxide-vmcook): exact-replay
    // visibility pruning and texture sizing, shared with the other GoldSrc port.
    // It needs emulator-core and the emulator workspace, which cannot share
    // `.psoxide/Cargo.toml` with the SDK workspace, so it is built from a checkout
    // of the emulator revision the lock pins.
    let vmcook_source = vmcook_source_dir(repository)?;
    let vmcook_target = vmcook_target_dir(repository)?;
    run(
        Command::new(cargo())
            .current_dir(repository)
            .args(["build", "--release", "--locked", "--manifest-path"])
            .arg(vmcook_source.join("tools/psoxide-vmcook/Cargo.toml"))
            .arg("--target-dir")
            .arg(&vmcook_target),
        "build viewmodel post-pass",
    )?;
    Ok(HostBins {
        bsp: executable(repository.join("host/hl-bsp/target/release/hl-bsp")),
        content: executable(repository.join("host/hl-content/target/release/hl-content")),
        vmcook: executable(vmcook_target.join("release/psoxide-vmcook")),
    })
}

/// The emulator revision components.lock.json pins.
fn emulator_revision(repository: &Path) -> Result<String> {
    let bytes = fs::read(repository.join("components.lock.json"))?;
    let components: serde_json::Value = serde_json::from_slice(&bytes)?;
    Ok(components["components"]["emulator"]["revision"]
        .as_str()
        .ok_or("components.lock.json has no emulator revision")?
        .to_owned())
}

fn vmcook_target_dir(repository: &Path) -> Result<PathBuf> {
    Ok(repository
        .join("target/vmcook-build")
        .join(emulator_revision(repository)?))
}

/// A checkout of PSoXide-emulator at the pinned revision (fetched once), where
/// psoxide-vmcook and its workspace live.
pub(crate) fn vmcook_source_dir(repository: &Path) -> Result<PathBuf> {
    let revision = emulator_revision(repository)?;
    let path = repository.join("target/vmcook-src").join(&revision);
    let head = Command::new("git")
        .arg("-C")
        .arg(&path)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned());
    if head.as_deref() != Some(revision.as_str()) {
        fs::create_dir_all(&path)?;
        for args in [
            vec!["init", "--quiet"],
            vec![
                "fetch",
                "--quiet",
                "--depth",
                "1",
                "https://github.com/EBonura/PSoXide-emulator",
                revision.as_str(),
            ],
            vec!["checkout", "--quiet", "--detach", revision.as_str()],
        ] {
            run(
                Command::new("git").arg("-C").arg(&path).args(args),
                "fetch the emulator revision for psoxide-vmcook",
            )?;
        }
    }
    Ok(path)
}

fn remove_matching(directory: &Path, prefix: &str, extensions: &[&str]) -> Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let extension_matches = path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|ext| extensions.contains(&ext));
        if name.starts_with(prefix) && extension_matches {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn run_content(binary: &Path, args: &[&OsStr], label: &str) -> Result<()> {
    let mut command = Command::new(binary);
    command.args(args);
    run(&mut command, label)
}

/// Projection heights (and view sizes) the held weapon is drawn at.
const VIEWMODEL_VIEWS: &str = "160x320x240";
/// Run psoxide-vmcook on a freshly cooked viewmodel, in place: drop every
/// triangle no reachable pose shows (checked pixel-identical), refit the
/// textures to their on-screen density inside today's texel budget, and
/// optionally subdivide the worst warped triangles (never past `max_tris`).
fn viewmodel_post_pass(
    bins: &HostBins,
    geometry: &Path,
    texture: &Path,
    mdl: &Path,
    views: &str,
    max_tris: usize,
    decimate: f32,
) -> Result<()> {
    let (pruned_geometry, pruned_texture) = (
        geometry.with_extension("vm.psxm"),
        texture.with_extension("vm.psxm"),
    );
    run(
        Command::new(&bins.vmcook)
            .arg("prune")
            .arg(geometry)
            .arg(texture)
            .arg(&pruned_geometry)
            .arg(&pruned_texture)
            .args(["--check", "--views", views, "--fit-textures"])
            .arg(mdl)
            .args(if VIEWMODEL_SUBDIVIDE_EXTRA == 0 {
                Vec::new()
            } else {
                vec![
                    "--subdivide".to_string(),
                    max_tris.to_string(),
                    "--subdivide-extra".to_string(),
                    VIEWMODEL_SUBDIVIDE_EXTRA.to_string(),
                ]
            })
            .args(if decimate < 1.0 {
                vec!["--decimate".to_string(), decimate.to_string()]
            } else {
                Vec::new()
            }),
        "viewmodel post-pass",
    )?;
    fs::rename(&pruned_geometry, geometry)?;
    fs::rename(&pruned_texture, texture)?;
    Ok(())
}

/// Extra triangles psoxide-vmcook may add to a pruned weapon to split its
/// worst affine-warped faces (never past today's count). Counter-Strike
/// measured +32 at 0.3-0.9% moving fps and +64 at 1.3-1.5%; measure HL's
/// moving-frame routes before raising it from zero.
const VIEWMODEL_SUBDIVIDE_EXTRA: usize = 0;

fn hmd8_triangles(geometry: &Path) -> Result<usize> {
    let data = fs::read(geometry)?;
    if data.get(0..4) != Some(b"HMD8") {
        return Err(format!("{}: not HMD8", geometry.display()).into());
    }
    read_u32_le(&data, 8, "HMD8 triangle count")
}

fn cook_models(repository: &Path, valve: &Path, bins: &HostBins) -> Result<()> {
    let model_pack = repository.join("data/modelpack");
    fs::create_dir_all(repository.join("data/models"))?;
    fs::create_dir_all(&model_pack)?;
    remove_matching(&model_pack, "chunk_", &["psxm"])?;
    remove_matching(&model_pack, "anim_", &["csv"])?;

    for (index, model) in WEAPON_MODELS.iter().enumerate() {
        let geometry = model_pack.join(format!("chunk_{}.psxm", 1000 + index));
        let texture = model_pack.join(format!("chunk_{}.psxm", 2000 + index));
        let mdl = valve.join("models").join(format!("{}.mdl", model.name));
        run(
            Command::new(&bins.bsp)
                .arg("--mdl7-vm")
                .arg(&mdl)
                .arg(&geometry)
                .arg(model.sequences)
                .arg(&texture)
                .arg(model_pack.join(format!("anim_weapon_{index}.csv"))),
            &format!("cook viewmodel {}", model.name),
        )?;
        // Subdivision may spend up to the triangles the weapon draws today.
        let today_tris = hmd8_triangles(&geometry)?;
        viewmodel_post_pass(
            bins,
            &geometry,
            &texture,
            &mdl,
            VIEWMODEL_VIEWS,
            today_tris,
            model.decimate,
        )?;
        run_content(
            &bins.content,
            &[
                OsStr::new("merge-model"),
                geometry.as_os_str(),
                texture.as_os_str(),
            ],
            &format!("merge viewmodel {}", model.name),
        )?;
    }

    let roster_source = repository.join("host/hl-content/model-roster.txt");
    let roster = model_pack.join("roster.txt");
    fs::copy(&roster_source, &roster)?;
    // Each talker's head controller (hl-bsp writes head_npc_<type>.txt beside its audit).
    let mut head_turn = String::new();
    for raw in fs::read_to_string(&roster_source)?.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '|');
        let model_type: usize = fields.next().ok_or("roster type missing")?.parse()?;
        let model = fields.next().ok_or("roster model missing")?;
        let sequences = fields.next().ok_or("roster sequences missing")?;
        let geometry = model_pack.join(format!("chunk_{}.psxm", 1300 + model_type));
        let texture = model_pack.join(format!("chunk_{}.psxm", 1100 + model_type));
        run(
            Command::new(&bins.bsp)
                .arg("--mdl7-normals")
                .arg(valve.join("models").join(format!("{model}.mdl")))
                .arg(&geometry)
                .arg(sequences)
                .arg(&texture)
                .arg(model_pack.join(format!("anim_npc_{model_type}.csv"))),
            &format!("cook model T{model_type} {model}"),
        )?;
        let head = model_pack.join(format!("head_npc_{model_type}.txt"));
        if let Ok(line) = fs::read_to_string(&head) {
            head_turn.push_str(&format!("{model_type}|{line}"));
            fs::remove_file(&head)?;
        }
        // Human bodygroups retain every head/weapon variant in one geometry
        // stream. Keep those and the large construction loader split like
        // G-Man so the runtime can overwrite the dead triangle tail with the
        // texture chunk instead of requiring both to coexist in MODEL_BUF.
        if !matches!(model_type, 0 | 1 | 15 | 16 | 17 | 25 | 52 | 54) {
            run_content(
                &bins.content,
                &[
                    OsStr::new("merge-model"),
                    geometry.as_os_str(),
                    texture.as_os_str(),
                ],
                &format!("merge model T{model_type} {model}"),
            )?;
        }
        if carry_model_type(model_type) {
            let carry_geometry = model_pack.join(format!(
                "chunk_{}.psxm",
                CARRY_MODEL_CHUNK_BASE + model_type
            ));
            let carry_texture = model_pack.join(format!(
                "chunk_{}.psxm",
                CARRY_MODEL_TEXTURE_CHUNK_BASE + model_type
            ));
            let carry_sequences = carry_model_sequences(sequences);
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7-normals")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&carry_geometry)
                    .arg(&carry_sequences)
                    .arg(&carry_texture),
                &format!("cook carry model T{model_type} {model}"),
            )?;
            run_content(
                &bins.content,
                &[
                    OsStr::new("merge-model"),
                    carry_geometry.as_os_str(),
                    carry_texture.as_os_str(),
                ],
                &format!("merge carry model T{model_type} {model}"),
            )?;
        }
        if model_type == 16 {
            let c4a1b_geometry = model_pack.join(format!("chunk_{C4A1B_GARG_MODEL_CHUNK}.psxm"));
            let c4a1b_texture = model_pack.join(format!("chunk_{C4A1B_GARG_TEXTURE_CHUNK}.psxm"));
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&c4a1b_geometry)
                    .arg(C4A1B_GARG_SEQUENCES)
                    .arg(&c4a1b_texture),
                "cook c4a1b baseline Gargantua variant",
            )?;
            let geometry = model_pack.join(format!("chunk_{C4A3_GARG_MODEL_CHUNK}.psxm"));
            let texture = model_pack.join(format!("chunk_{C4A3_GARG_TEXTURE_CHUNK}.psxm"));
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7-lean")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&geometry)
                    .arg(C4A3_GARG_SEQUENCES)
                    .arg(&texture),
                "cook c4a3 lean Gargantua variant",
            )?;
        }
        if model_type == 19 {
            let geometry = model_pack.join(format!("chunk_{C4A3_ICKY_MODEL_CHUNK}.psxm"));
            let texture = model_pack.join(format!("chunk_{C4A3_ICKY_TEXTURE_CHUNK}.psxm"));
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&geometry)
                    .arg(C4A3_ICKY_SEQUENCES)
                    .arg(&texture),
                "cook c4a3 baseline Ichthyosaur variant",
            )?;
        }
        if model_type == 5 {
            let geometry = model_pack.join(format!("chunk_{C1A2B_ZOMBIE_MODEL_CHUNK}.psxm"));
            let texture = model_pack.join(format!("chunk_{C1A2B_ZOMBIE_TEXTURE_CHUNK}.psxm"));
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&geometry)
                    .arg(C1A2B_ZOMBIE_SEQUENCES)
                    .arg(&texture),
                "cook c1a2b baseline zombie variant",
            )?;
        }
        if model_type == 9 {
            let geometry = model_pack.join(format!("chunk_{PRESSURE_ISLAVE_MODEL_CHUNK}.psxm"));
            let texture = model_pack.join(format!("chunk_{PRESSURE_ISLAVE_TEXTURE_CHUNK}.psxm"));
            run(
                Command::new(&bins.bsp)
                    .arg("--mdl7")
                    .arg(valve.join("models").join(format!("{model}.mdl")))
                    .arg(&geometry)
                    .arg(PRESSURE_ISLAVE_SEQUENCES)
                    .arg(&texture),
                "cook crowded-map baseline Vortigaunt variant",
            )?;
        }
    }
    fs::write(model_pack.join("head_turn.txt"), head_turn)?;
    audit_viewmodels(&model_pack)?;
    let clips = model_pack.join("clips.txt");
    run_content(
        &bins.content,
        &[
            OsStr::new("clips"),
            valve.join("models").as_os_str(),
            roster.as_os_str(),
            clips.as_os_str(),
        ],
        "generate model clip manifest",
    )?;
    let events = model_pack.join("studio_events.txt");
    let models_dir = valve.join("models");
    run_content(
        &bins.content,
        &[
            OsStr::new("studio-events"),
            models_dir.as_os_str(),
            roster.as_os_str(),
            events.as_os_str(),
        ],
        "generate studio event manifest",
    )?;
    run_content(
        &bins.content,
        &[
            OsStr::new("hitgroups"),
            models_dir.as_os_str(),
            roster.as_os_str(),
            model_pack.join("hitgroups.txt").as_os_str(),
        ],
        "generate head hitbox table",
    )?;
    run_content(
        &bins.content,
        &[
            OsStr::new("anim-events"),
            models_dir.as_os_str(),
            roster.as_os_str(),
            model_pack.join("anim_events.txt").as_os_str(),
        ],
        "generate animation event table",
    )?;
    fs::remove_file(roster)?;
    Ok(())
}

fn append_speech(room: &mut Vec<u8>, window: &[u8], map: u16) -> Result<()> {
    use hl_format::voice_window::{split, FOOTER, TABLE};
    if window.len() < TABLE + FOOTER || window.len() % 16 != 0 {
        return Err(format!("invalid speech window for room {map}").into());
    }
    let original = room.len();
    let start = original.next_multiple_of(16);
    room.resize(start, 0);
    room.extend_from_slice(window);
    let end = room.len() - FOOTER;
    room[end..end + 4].copy_from_slice(&u32::try_from(start)?.to_le_bytes());
    room[end + 4..end + 8].copy_from_slice(&u32::try_from(original)?.to_le_bytes());
    match split(room, map) {
        Some((world, Some(_))) if world.len() == original => Ok(()),
        _ => Err(format!("invalid speech footer for room {map}").into()),
    }
}

fn cook_rooms(repository: &Path, valve: &Path, bins: &HostBins) -> Result<()> {
    let rooms = repository.join("data/rooms");
    let model_pack = repository.join("data/modelpack");
    let voices = repository.join("data/voices");
    let sprites = repository.join("data/sprites");
    fs::create_dir_all(&rooms)?;
    remove_matching(&rooms, "room_", &["psxc", "psxw"])?;

    let report_dir = repository.join(".hlpsx/reports");
    fs::create_dir_all(&report_dir)?;
    let subdivision_report = report_dir.join("world-subdivision.csv");
    let entity_coverage_report = report_dir.join("entity-coverage.csv");
    // Every map's deepest logic chains, checked against each link's guard (`compile_game`).
    let logic_chain_report = repository.join(LOGIC_CHAIN_REPORT);
    fs::write(&logic_chain_report, "")?;
    fs::write(
        &subdivision_report,
        "map_index,map,source_vertices,source_fan_triangles,pre_grid_vertices,pre_grid_triangles,grid_added_vertices,grid_added_triangles,cooked_vertices,cooked_triangles,candidate_faces,grid_refined_faces,grid_cells,grid_quad_cells,grid_boundary_triangles,grid_budget_fallbacks,liquid_planes,coplanar_liquid_faces,tjunction_triangles,resident_bytes,texture_bytes,native_patch_faces,native_patch_quad_records,native_patch_triangle_records,native_patch_blocked_records,native_patch_seamed_pair_records,world_cells,world_source_faces,world_patches,world_cell_vertices,world_unique_vertices,world_max_visible_cells,world_max_visible_vertices,world_max_visible_packets,world_max_neighbor_packets,world_max_exact_cells,world_max_exact_vertices,world_max_exact_packets,world_min_exact_fill_x100,world_fallback_patches,removed_unreferenced_vertices\n",
    )?;
    fs::write(&entity_coverage_report, "map,classname,count,status\n")?;

    let map_names = maps();
    let maps_dir = valve.join("maps");
    let transition_props = model_pack.join("transition_props.txt");
    let mut transition = Command::new(&bins.content);
    transition
        .arg("transition-props")
        .arg(&maps_dir)
        .arg(&transition_props)
        .args(&map_names);
    run(&mut transition, "generate transition prop hints")?;
    model_variants::cook_map_variants(repository, valve, bins, &map_names)?;
    let manifest = fs::read_to_string(voices.join("manifest.txt"))?;

    for (index, map) in map_names.iter().enumerate() {
        let world = rooms.join(format!("room_{}.psxc", index * 2));
        let textures = rooms.join(format!("room_{}.psxc", index * 2 + 1));
        let status = Command::new(&bins.bsp)
            .arg("--cook")
            .arg(maps_dir.join(format!("{map}.bsp")))
            .arg(&world)
            .arg(&textures)
            .env(
                "CLIPS_MANIFEST",
                model_variants::clips_manifest(repository, index),
            )
            .env(
                "STUDIO_EVENTS_MANIFEST",
                model_pack.join("studio_events.txt"),
            )
            .env("VOICES_MANIFEST", voices.join("manifest.txt"))
            .env("SPRITES_MANIFEST", sprites.join("manifest.txt"))
            .env("TRANSITION_PROPS_MANIFEST", &transition_props)
            .env("SUBDIVISION_REPORT", &subdivision_report)
            .env("ENTITY_COVERAGE_REPORT", &entity_coverage_report)
            .env("LOGIC_CHAIN_REPORT", &logic_chain_report)
            .env("ENTITY_COVERAGE_STRICT", "1")
            .env("DYNAMIC_LIGHT_STRICT", "1")
            .env("MAP_NAME", map)
            .env("MAP_INDEX", index.to_string())
            .stdout(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(format!("cook map {map} failed with {status}").into());
        }
        {
            let started = std::time::Instant::now();
            let mut room = fs::read(&world)?;
            let (faces, before, after) = sort_bias::settle(&mut room)?;
            fs::write(&world, room)?;
            println!(
                "  draw order: {faces} faces, wrong pixels {:.3}% to {:.3}%, {:.1} s",
                before as f64 / 1000.0,
                after as f64 / 1000.0,
                started.elapsed().as_secs_f64()
            );
        }
        if tram_cells::RIDE.contains(map) {
            let started = std::time::Instant::now();
            let mut room = fs::read(&world)?;
            let (cells, bytes) = tram_cells::append(&mut room)?;
            fs::write(&world, room)?;
            println!(
                "  tram cells: {cells} cells, {bytes} bytes, {:.1} s",
                started.elapsed().as_secs_f64()
            );
        }
        let marker = format!("{index}|255|window:1");
        if manifest.lines().any(|line| line == marker) {
            let mut room = fs::read(&world)?;
            let window = fs::read(voices.join(format!("window_{index}.hvw")))?;
            append_speech(&mut room, &window, index as u16)?;
            fs::write(&world, room)?;
        }
        // Keep the radio in the existing HLTX read. This is part of the raw texture
        // chunk, inside both compression and the per-map kit/overlay envelopes.
        let pages = hl_format::hev::speech_pages(index as u16);
        if pages != 0 {
            let radio = fs::read(voices.join(format!("radio_{index}.hpa")))?;
            let mut texture = fs::read(&textures)?;
            if radio.len() != pages * 32768
                || texture.len() % 4 != 0
                || texture.get(..4) != Some(b"HLTX")
            {
                return Err(format!("invalid PA staging for {map}").into());
            }
            texture.extend_from_slice(&radio);
            texture.extend_from_slice(b"HPA1");
            fs::write(&textures, texture)?;
        }
        println!("  room_{}/{} = {map}", index * 2, index * 2 + 1);
    }
    validate_world_subdivision_report(&subdivision_report, &map_names)?;
    validate_entity_coverage_report(&entity_coverage_report, &map_names)?;
    println!(
        "world subdivision audit -> {}",
        subdivision_report.display()
    );
    println!(
        "entity support audit -> {}",
        entity_coverage_report.display()
    );
    Ok(())
}

fn validate_entity_coverage_report(path: &Path, map_names: &[&str]) -> Result<()> {
    let report = fs::read_to_string(path)?;
    let mut rows = report.lines();
    if rows.next() != Some("map,classname,count,status") {
        return Err("entity coverage report has an unexpected header".into());
    }

    let mut covered_maps = BTreeSet::new();
    let mut unknown = Vec::new();
    for row in rows {
        let fields = row.split(',').collect::<Vec<_>>();
        if fields.len() != 4 {
            return Err(format!("malformed entity coverage row: {row}").into());
        }
        covered_maps.insert(fields[0]);
        if fields[3] == "unknown" {
            unknown.push(format!("{}:{}", fields[0], fields[1]));
        }
    }
    if !unknown.is_empty() {
        return Err(format!("unknown campaign entity classes: {}", unknown.join(", ")).into());
    }
    let expected = map_names.iter().copied().collect::<BTreeSet<_>>();
    if covered_maps != expected {
        return Err(format!(
            "entity coverage report maps differ: expected {}, got {}",
            expected.len(),
            covered_maps.len()
        )
        .into());
    }
    Ok(())
}

fn validate_world_subdivision_report(path: &Path, map_names: &[&str]) -> Result<()> {
    let report = fs::read_to_string(path)?;
    let mut rows = report.lines();
    let header = rows.next().ok_or("world subdivision report is empty")?;
    if header.split(',').count() != 41 {
        return Err(format!("world subdivision report has an unexpected header: {header}").into());
    }

    let rows = rows.collect::<Vec<_>>();
    if rows.len() != map_names.len() {
        return Err(format!(
            "world subdivision report has {} map rows, expected {}",
            rows.len(),
            map_names.len()
        )
        .into());
    }
    for (expected_index, (expected_map, row)) in map_names.iter().zip(&rows).enumerate() {
        let columns = row.split(',').collect::<Vec<_>>();
        if columns.len() != 41
            || columns[0].parse::<usize>() != Ok(expected_index)
            || columns[1] != *expected_map
        {
            return Err(format!(
                "world subdivision report row {} does not match map {}: {}",
                expected_index, expected_map, row
            )
            .into());
        }
        let number = |index: usize| -> Result<usize> {
            columns[index].parse::<usize>().map_err(|_| {
                format!(
                    "world subdivision report has a non-numeric field for map {}: {}",
                    expected_map, row
                )
                .into()
            })
        };
        let pre_grid_vertices = number(4)?;
        let pre_grid_triangles = number(5)?;
        let added_vertices = number(6)?;
        let added_triangles = number(7)?;
        let cooked_vertices = number(8)?;
        let cooked_triangles = number(9)?;
        let candidate_faces = number(10)?;
        let refined_faces = number(11)?;
        let grid_cells = number(12)?;
        let grid_quad_cells = number(13)?;
        let native_patch_faces = number(21)?;
        let native_patch_quad_records = number(22)?;
        let native_patch_triangle_records = number(23)?;
        let native_patch_blocked_records = number(24)?;
        let native_patch_seamed_pair_records = number(25)?;
        let world_cells = number(26)?;
        let world_source_faces = number(27)?;
        let world_patches = number(28)?;
        let world_cell_vertices = number(29)?;
        let world_unique_vertices = number(30)?;
        let world_max_visible_cells = number(31)?;
        let world_max_visible_vertices = number(32)?;
        let world_max_visible_packets = number(33)?;
        let world_max_neighbor_packets = number(34)?;
        let world_max_exact_cells = number(35)?;
        let world_max_exact_vertices = number(36)?;
        let world_max_exact_packets = number(37)?;
        let world_min_exact_fill_x100 = number(38)?;
        let world_fallback_patches = number(39)?;
        let removed_unreferenced_vertices = number(40)?;
        let pre_compaction_vertices = pre_grid_vertices.checked_add(added_vertices);
        let accounted_vertices = pre_compaction_vertices
            .and_then(|total| total.checked_sub(removed_unreferenced_vertices));
        if cooked_vertices > 12_288
            || added_triangles > 1_536
            || accounted_vertices != Some(cooked_vertices)
            || pre_grid_triangles + added_triangles != cooked_triangles
            || refined_faces > candidate_faces
            || grid_quad_cells > grid_cells
            || grid_cells < refined_faces
            || (refined_faces == 0) != (added_triangles == 0)
            || native_patch_faces == 0
            || native_patch_quad_records == 0
            || native_patch_blocked_records > native_patch_quad_records
            || native_patch_seamed_pair_records * 2 > native_patch_triangle_records
            || native_patch_quad_records + native_patch_triangle_records < native_patch_faces
            || world_cells == 0
            || world_source_faces == 0
            || world_patches == 0
            || world_source_faces > native_patch_faces
            || world_patches > native_patch_quad_records
            || world_unique_vertices > world_cell_vertices
            || world_max_visible_cells > world_cells
            || world_max_visible_vertices > world_cell_vertices
            || world_max_visible_packets > world_patches
            || world_max_neighbor_packets < world_max_visible_packets
            || world_max_neighbor_packets > world_patches
            || world_max_exact_cells > world_max_visible_cells
            || world_max_exact_vertices > world_max_visible_vertices
            || world_max_exact_packets > world_max_visible_packets
            || world_max_exact_packets > 1_800
            || world_min_exact_fill_x100 > 3_200
            || world_fallback_patches > native_patch_quad_records + native_patch_triangle_records
        {
            return Err(format!(
                "world subdivision invariants failed for map {}: {}",
                expected_map, row
            )
            .into());
        }
    }
    Ok(())
}

fn cook_assets(repository: &Path, valve: &Path, psoxide: &Path) -> Result<()> {
    // A failed or interrupted recook must never leave an older provenance file
    // making the partially replaced data tree look release-ready.
    invalidate_cook_manifest(repository)?;
    let bins = build_host_tools(repository)?;
    let menu = repository.join("data/menu");
    let music = repository.join("data/music");
    let sfx = repository.join("data/sfx");
    let voices = repository.join("data/voices");
    let sprites = repository.join("data/sprites");
    let map_list = maps().join(" ");

    run_content(
        &bins.content,
        &[OsStr::new("menu"), valve.as_os_str(), menu.as_os_str()],
        "extract menu and HUD assets",
    )?;
    // The CD audio is the longest stage and depends on nothing a sound-bank change touches.
    // HLPSX_REUSE_MUSIC=1 keeps an existing data/music for an iteration cook; a release
    // cook leaves it unset.
    if std::env::var_os("HLPSX_REUSE_MUSIC").is_some()
        && fs::read_dir(&music).is_ok_and(|mut entries| entries.next().is_some())
    {
        println!(
            "==> extract and decode CD audio: reusing {} (HLPSX_REUSE_MUSIC)",
            music.display()
        );
    } else {
        run_content(
            &bins.content,
            &[OsStr::new("music"), valve.as_os_str(), music.as_os_str()],
            "extract and decode CD audio",
        )?;
    }
    fs::create_dir_all(&sfx)?;
    let sound = valve.join("sound");
    let sfx_pack = sfx.join("chunk_3000.psxa");
    run_content(
        &bins.content,
        &[OsStr::new("sfx"), sound.as_os_str(), sfx_pack.as_os_str()],
        "extract and encode sound effects",
    )?;
    fs::copy(menu.join("hud.tex"), sfx.join("chunk_3001.psxa"))?;
    fs::copy(menu.join("menu.pak"), sfx.join("chunk_3003.psxa"))?;
    run_content(
        &bins.content,
        &[
            OsStr::new("voices"),
            valve.as_os_str(),
            OsStr::new(&map_list),
            voices.as_os_str(),
        ],
        "extract and encode per-map dialogue",
    )?;
    run_content(
        &bins.content,
        &[
            OsStr::new("sprites"),
            valve.as_os_str(),
            OsStr::new(&map_list),
            sprites.as_os_str(),
        ],
        "extract sprites",
    )?;
    // The three difficulty levels' monster, pickup and charger values. The
    // game build turns this copy into its skill tables (game/build.rs).
    fs::copy(valve.join("skill.cfg"), repository.join("data/skill.cfg"))
        .map_err(|error| format!("copy {}: {error}", valve.join("skill.cfg").display()))?;
    cook_models(repository, valve, &bins)?;
    cook_rooms(repository, valve, &bins)?;
    model_audit::audit_model_residency(repository, Some(valve), &maps())?;
    write_cook_manifest(repository, valve, psoxide)?;
    println!("\nAssets -> {}", repository.join("data").display());
    Ok(())
}

/// Features a shipping build may carry. Any other feature (telemetry, trace
/// streams, debug boot and gallery hooks, diagnostic tints) makes a
/// diagnostic build, which keeps core's panic messages.
const SHIPPING_FEATURES: [&str; 2] = [
    // Measurement only (psx-goldsrc reports soft-projected vertices to the
    // emulator's warp probe); with panic messages kept the image overflows
    // RAM by about 15 KB.
    "warp-probe",
    // Test only (game/src/sweep.rs acts on every button, charger, door and
    // breakable of the opening): the shipping code has to link beside it.
    "logic-sweep",
];

fn is_shipping_build(features: Option<&str>) -> bool {
    features.map_or(true, |list| {
        list.split(',')
            .map(str::trim)
            .filter(|feature| !feature.is_empty())
            .all(|feature| SHIPPING_FEATURES.contains(&feature))
    })
}

/// How the profile-guided build varies the guest compile.
#[derive(Clone, Copy, Default)]
enum GuestProfile<'a> {
    /// The ordinary build.
    #[default]
    None,
    /// Line tables and discriminators for sample profiling, linked with this
    /// stack reserve (see `PGO_COLLECT_STACK_RESERVES`). The flat image drops
    /// the tables at link time, so it runs and measures like any other.
    Collect(u32),
    /// The same code as `Collect`, linked as an ELF that keeps its DWARF, with
    /// the same stack reserve.
    CollectElf(u32),
    /// Symbol names for rebind only. Never used to symbolize a running tape.
    RebindElf(u32),
    /// Optimise with this LLVM sample profile, at this hot call-site
    /// inlining threshold (see `PGO_LADDER_FROM`).
    Use(&'a Path, u32),
    /// The same compile as `Use`, linked as an ELF (not an executable) so the
    /// stack analysis can read its code.
    UseElf(&'a Path, u32),
}

/// A profile-guided disc uses whatever RAM its link leaves: there is no free-RAM
/// floor. The one thing RAM past `.bss` is for is the stack, which grows down
/// from `STACK_INIT` through the SDK's reserved region and on into the space
/// `.bss` leaves free. A rung is safe when that room, below the initial SP, holds
/// the deepest stack the game has been measured to use plus a margin.
///
/// The deepest stack the shipping link can reach: the static bound over every
/// call chain with the recursion at the campaign's deepest BSP trees
/// (`cargo hl-build stack`, stack_static.rs), 14,984 B below `main`'s entry
/// plus the 48 B above it on 2026-12-06, the bound `game/stack-reserve` is sized
/// from. The emulator watermark over the campaign maps is about 10 KB; the bound
/// is what the reserve has to cover because a trace down the deepest tree nests
/// 85 frames.
const STACK_DEEPEST_MEASURED: u32 = 15_032;

/// Margin kept over `STACK_DEEPEST_MEASURED`: a quarter.
const STACK_MARGIN: u32 = STACK_DEEPEST_MEASURED / 4;

/// Where the SDK's linker script puts the stack: `STACK_RESERVE`, and
/// `STACK_INIT` as an offset from `RAM_BASE`. The RAM top is `RAM_SIZE`, 2 MiB.
const RAM_TOP_OFFSET: u32 = 0x20_0000;

/// `(STACK_RESERVE, gap from the RAM top down to STACK_INIT)` from psoxide.ld.
fn sdk_stack_geometry(script: &str) -> Result<(u32, u32)> {
    let value = |name: &str, prefix: &str| -> Result<u32> {
        script
            .lines()
            .find_map(|line| {
                let rest = line.trim().strip_prefix(name)?.trim_start();
                let rest = rest.strip_prefix('=')?.trim();
                // `DEFINED(STACK_RESERVE_OVERRIDE) ? STACK_RESERVE_OVERRIDE : 0x8000`: the default.
                let rest = if rest.starts_with("DEFINED") {
                    rest.rsplit(':').next()?.trim()
                } else {
                    rest
                };
                let rest = rest.strip_prefix(prefix)?;
                let digits = rest.split(|c: char| !c.is_ascii_hexdigit()).next()?;
                u32::from_str_radix(digits, 16).ok()
            })
            .ok_or_else(|| format!("psoxide.ld has no `{name} = {prefix}<hex>`").into())
    };
    let reserve = value("STACK_RESERVE", "0x")?;
    // `RAM_BASE + RAM_SIZE - 0x100` (SDK 913a9e7 on: RAM_SIZE can be overridden) names the
    // gap itself; the older scripts gave `RAM_BASE + 0x001FFF00`.
    let gap = match value("STACK_INIT", "RAM_BASE + RAM_SIZE - 0x") {
        Ok(gap) => gap,
        Err(_) => RAM_TOP_OFFSET - value("STACK_INIT", "RAM_BASE + 0x")?,
    };
    Ok((reserve, gap))
}

/// Stack room below the initial SP of a link that leaves `free` B of RAM
/// (`psoxide-pgo ram`, measured from the end of the SDK's reserve).
fn stack_room(free: u32, reserve: u32, gap: u32) -> u32 {
    (free + reserve).saturating_sub(gap)
}

/// Whether `room` bytes below the initial SP hold the measured stack and margin.
///
/// This keeps the hand constant: every `compile_game` link now runs the analysed bound against
/// its own `STACK_RESERVE` (`write_logic_stack_floor`), and the logic guard fills that bound to
/// exactly the reserve's limit, so the analysed figure here would demand the whole reserve plus
/// the `gap` that `stack_room` subtracts.
fn stack_is_safe(room: u32) -> bool {
    room >= STACK_DEEPEST_MEASURED + STACK_MARGIN
}

/// What `psoxide-pgo ladder` is told about hl-psx's hot call-site thresholds: the
/// grid it searches (top, bottom, step), how many of the highest fitting thresholds
/// it benches, and the script that benches one. Inlining moves `.text` by kilobytes
/// on tiny profile changes, and speed is not monotone in the threshold, so the
/// tool picks by bench among the highest that keep the RAM floor
/// (`HLPSX_LADDER_CANDIDATES=1` takes the highest fit with no bench, for local runs).
const PGO_LADDER_FROM: &str = "1000";
const PGO_LADDER_TO: &str = "250";
const PGO_LADDER_STEP: &str = "50";
const PGO_LADDER_CANDIDATES: &str = "4";
const PGO_LADDER_BENCH: &str = "scripts/pgo-rung-bench.sh";
/// The ladder's per-rung table, committed beside the profile it was run on.
const SHIPPED_LADDER: &str = "game/pgo/ladder.txt";
/// The bench scores of the build the last `pgo` run shipped: the next run's baseline, so a
/// rung more than 1% under it on any window is not picked.
const SHIPPED_SCORES: &str = "game/pgo/bench-scores.txt";

/// The sample-profile loader's hot call-site threshold for `-Zprofile-sample-use`
/// builds (LLVM's default is 3000).
const PGO_SAMPLE_HOT_INLINE_THRESHOLD: u32 = 50;

/// How much of the replays' frame samples (those not in the cold list) the
/// shipped profile keeps, in permille, and
/// the functions it never keeps. A profile that names everything the replays
/// touched inlines hot callees into dozens of callers: +47 KB of `.text` and
/// `play()` 56 KB -> 128 KB over the committed one on 2026-10-15, for +19..+34%
/// frame rate. The samples are concentrated (33 of 561 functions hold 80%), so
/// the profile keeps the hottest ones and leaves the rest unnamed, which
/// `-profile-sample-accurate` turns into size-optimised cold code: at 80% it
/// costs 5 KB for +12% (c0a0 tram +16, c1a0 +14, c1a2b +13, c4a3 +7). The CD,
/// stream and decompression functions are dropped first: they top the histogram
/// while the CPU waits for the drive and do not run in a frame.
const PGO_HOT_COVERAGE_PERMILLE: u64 = 750;
const PGO_COLD_FUNCTIONS: [&str; 5] = [
    "6psx_io2cd",
    "chunk_stream",
    "cdstream",
    "SectorReader",
    "psx_pack",
];

/// The sample profile the last `pgo` run shipped with, and the hot call-site
/// threshold it linked at. Every other build links with them: without a
/// profile the game no longer fits in RAM. They feed only the guest compile,
/// so refreshing them leaves the cooked assets valid.
const SHIPPED_PROFILE: &str = "game/pgo/hl-psx.prof";
const SHIPPED_THRESHOLD: &str = "game/pgo/hot-callsite-threshold";

/// The I-cache layout profile the last `pgo` run collected: how often every
/// word of every function ran over the gameplay polls, and who called whom.
/// The R3000's 4 KB instruction cache is direct-mapped, so which functions
/// share a cache set decides how often the hot ones evict each other.
/// `psoxide-pgo place` turns it into a function order for the one link at
/// hand, and the link is repeated in that order. The code is identical, only
/// its addresses move: the chapter-two replay spends 17.9% of its cycles
/// refilling the I-cache without it and 15.5% with it.
const SHIPPED_LAYOUT: &str = "game/pgo/hl-psx.layout";

/// Set to link without the shipped layout (the layout is collected on such a
/// link, since its code hashes are what the layout binds to).
const NO_LAYOUT: &str = "HLPSX_NO_LAYOUT";

/// Stack reserve the PGO collect link starts from, and the least it may shrink
/// to (see `compile_collect`). The collect build has no profile and carries
/// line tables, so it links several KB larger than the build its profile
/// optimises and can overflow `.bss` by a few hundred bytes at the SDK's 32 KB
/// reserve. It only ever runs on the profiling tapes, never ships, so the
/// reserve shrinks by exactly the overflow the linker reports.
///
/// The least it may shrink to is derived, not chosen: the deepest stack write
/// seen on the profiling tapes (17,760 B below the initial SP, final-8) plus a
/// margin of 2 KB, rounded up to the 256 B the reserve steps by. Re-measure the
/// depth (and raise `PGO_COLLECT_STACK_DEEPEST`) when a tape or the game's call
/// depth changes; the README states the margin.
const PGO_COLLECT_STACK_RESERVE: u32 = 0x6000;
const PGO_COLLECT_STACK_DEEPEST: u32 = 17_760;
const PGO_COLLECT_STACK_MARGIN: u32 = 2 * 1024;
const PGO_COLLECT_STACK_MIN: u32 =
    (PGO_COLLECT_STACK_DEEPEST + PGO_COLLECT_STACK_MARGIN).next_multiple_of(256);

/// The stack reserve the shipping links carry. The SDK reserves 32 KiB at the
/// top of RAM for the stack, but the game has been measured to use 17,760 B of
/// it, and a rung is judged safe by the room it leaves below the initial SP
/// (`stack_is_safe`), not by the reserve. Reserving only the measured depth
/// plus the margin hands the rest to `.bss` and `.text`. The link itself then
/// guarantees the room: the image cannot end above `RAM_TOP - reserve`, which
/// leaves `reserve - gap` below the initial SP before any free RAM.
#[allow(dead_code)]
const SHIP_STACK_RESERVE: u32 = PGO_COLLECT_STACK_MIN;

/// The stack reserve a link carries: the shipping one, or for a developer's
/// diagnostic build (a non-shipping feature set) the value of
/// `HLPSX_DEV_STACK_RESERVE`, which lets the trace machinery of a probe disc
/// fit. Such a disc is never shipped.
fn link_stack_reserve(repository: &Path, features: Option<&str>) -> Result<u32> {
    if !is_shipping_build(features) {
        if let Some(value) = env::var("HLPSX_DEV_STACK_RESERVE")
            .ok()
            .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        {
            return Ok(value);
        }
    }
    stack_gate::committed_reserve(repository)
}

/// Maps the profiling tapes visit; the collect build sizes the map staging
/// window (and the arena built from it) for these only (`HLPSX_COLLECT_MAPS`,
/// see game/build.rs), so it fits RAM when the fleet's largest map (727 KB)
/// would not. Every other budget keeps its full size. The shipping build keeps the full sizes. Found by replaying each tape on
/// a disc with `--cd-command-log` and matching its SetLoc sectors to WORLD.PAK
/// chunk starts (room chunk 2N is map N's resident data, 2N+1 its textures):
/// chapter-two.pxtape loads maps 6, 7 and 10, hl-ch3-2026-10-08.pxtape map 9.
/// A tape that enters another map larger than the pools fails that map's load
/// in the replay; add its map here (or set `HLPSX_COLLECT_MAPS` yourself).
const PGO_COLLECT_MAPS: &str = "6,7,9,10";

// The symbol-only ELF never runs. Size its staging window from a small
// room (c4a2b). Using the three elevator rooms overflows this link by
// 16,488 bytes. Collection and address translation still need the full
// tape route, and the shipping link removes this override altogether.
const REBIND_MAPS: &str = "93";

fn profiling_maps(profile: GuestProfile<'_>) -> &'static str {
    match profile {
        GuestProfile::RebindElf(_) => REBIND_MAPS,
        _ => PGO_COLLECT_MAPS,
    }
}

/// The maps' identities (`hl_format::snapshot`) as the cards in players' hands hold them.
/// A cook that changes one makes the game drop that map's saved progress: only for a list
/// that really moved, and then with this table, in the same commit.
fn check_saved_map_ids(rooms: &Path) -> Result<()> {
    let mut moved = Vec::new();
    for (i, line) in include_str!("map-identities.txt").lines().enumerate() {
        let (map, want) = line.split_once(' ').ok_or("malformed map identity")?;
        // Even files are the maps, in play order; odd files hold their textures.
        let path = rooms.join(format!("room_{}.psxc", i * 2));
        let cooked = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let id =
            hl_format::snapshot::identity(&cooked).ok_or_else(|| format!("invalid map {map}"))?;
        if id.to_string() != want {
            moved.push(format!("{map} {want} -> {id}"));
        }
    }
    if !moved.is_empty() {
        return Err(format!("saved progress would be dropped on: {}", moved.join(", ")).into());
    }
    Ok(())
}

#[test]
fn cooked_maps_keep_the_identity_saved_cards_hold() {
    let names: Vec<_> = include_str!("map-identities.txt")
        .lines()
        .map(|line| {
            let (name, id) = line.split_once(' ').unwrap();
            assert_ne!(id.parse::<u16>().unwrap(), hl_format::snapshot::ID_NONE);
            name
        })
        .collect();
    assert_eq!(names, maps());
    // Public source checkouts carry no rooms. Every full cook checks the
    // actual map bytes before writing its receipt. A partial cook must fail.
    let rooms = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rooms");
    if rooms.try_exists().unwrap() {
        check_saved_map_ids(&rooms).unwrap();
    }
}

#[test]
fn symbol_rebinding_does_not_shrink_the_tape_arena() {
    let reserve = PGO_COLLECT_STACK_RESERVE;
    assert_eq!(profiling_maps(GuestProfile::RebindElf(reserve)), "93");
    for profile in [
        GuestProfile::Collect(reserve),
        GuestProfile::CollectElf(reserve),
    ] {
        assert_eq!(profiling_maps(profile), "6,7,9,10");
    }
}

/// The profiling build: `compile_game` with the largest stack reserve, from
/// `PGO_COLLECT_STACK_RESERVE` down to `PGO_COLLECT_STACK_MIN`, that keeps
/// `.bss` inside RAM. The first link that overflows reports by how much; the
/// reserve shrinks by that, rounded up to 256 B, and the next link keeps the
/// rest. Returns the image and the reserve it linked with (the ELF build for
/// the symbolizer must use the same one).
fn compile_collect(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
) -> Result<(PathBuf, u32)> {
    let mut reserve = PGO_COLLECT_STACK_RESERVE;
    loop {
        match compile_game(
            repository,
            psoxide,
            features,
            GuestProfile::Collect(reserve),
        ) {
            Ok(exe) => {
                println!("PGO collect build: stack reserve {reserve:#x}");
                return Ok((exe, reserve));
            }
            Err(error) => {
                let message = error.to_string();
                let Some(over) = overflowed_by(&message) else {
                    return Err(error);
                };
                let wanted = reserve.saturating_sub(over.div_ceil(256) * 256);
                if wanted < PGO_COLLECT_STACK_MIN {
                    return Err(format!(
                        "the collect build overflows RAM by {over} B at a {reserve:#x} stack reserve and \
                         would need under {PGO_COLLECT_STACK_MIN:#x}, the deepest profiling-tape stack \
                         ({PGO_COLLECT_STACK_DEEPEST} B) plus a {PGO_COLLECT_STACK_MARGIN} B margin: {message}"
                    )
                    .into());
                }
                println!(
                    "PGO collect build overflowed RAM by {over} B at stack reserve {reserve:#x}; \
                     retrying at {wanted:#x}"
                );
                reserve = wanted;
            }
        }
    }
}

/// The delay-slot filler flags every guest builds with. The SDK owns the set
/// (`PSX_DELAY_SLOT_FLAGS` in tools/sdk-examples.mk), so it is read from the
/// hydrated SDK rather than copied into each game's cargo config.
fn sdk_delay_slot_flags(psoxide: &Path) -> Result<Vec<String>> {
    let path = psoxide.join("tools/sdk-examples.mk");
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let flags = text
        .lines()
        .find_map(|line| line.strip_prefix("PSX_DELAY_SLOT_FLAGS"))
        .map(|value| {
            value
                .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                .filter(|word| word.starts_with("-C"))
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if flags.is_empty() {
        return Err(format!("no PSX_DELAY_SLOT_FLAGS in {}", path.display()).into());
    }
    Ok(flags)
}

fn compile_game(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    profile: GuestProfile<'_>,
) -> Result<PathBuf> {
    DIAG_BUILD.store(!is_shipping_build(features), Ordering::Relaxed);
    let game = repository.join("game");
    let mut command = Command::new(cargo());
    // Both the linker-map checks and the ELF reader below consume game/target.
    // A host job may export CARGO_TARGET_DIR. Without an explicit guest path
    // Cargo would link elsewhere and we could cache a previous ELF as current.
    command
        .current_dir(&game)
        .args(["build", "--release", "--target-dir"])
        .arg(game.join("target"));
    if let Some(features) = features.filter(|value| !value.trim().is_empty()) {
        command.args(["--features", features]);
    }
    // `--config` appends to the rustflags in game/.cargo/config.toml; an
    // exported RUSTFLAGS would replace them.
    let mut flags = sdk_delay_slot_flags(psoxide)?;
    if is_shipping_build(features) {
        // Every panic, bounds check and overflow check becomes a bare
        // `break`, so core's formatting machinery, the panic messages and
        // their source locations never reach the image. The PS1 has nowhere
        // to show a message in a shipping build and halts either way; an
        // emulator run still reports the break exception and its PC, which
        // the link map resolves to the failing function. Worth 26.6 KB of RAM
        // (.text -16.3 KB, .data -10.3 KB) on the 2026-09-23 stack.
        // Diagnostic builds keep the messages, and a plain `cargo build` in
        // game/ does too.
        flags.push("-Zunstable-options".to_string());
        flags.push("-Cpanic=immediate-abort".to_string());
    }
    if !matches!(profile, GuestProfile::None) {
        // The profiled build keeps the debug info because LLVM matches
        // samples to code through it.
        flags.extend([
            "-Cdebuginfo=1".to_string(),
            "-Zdebug-info-for-profiling".to_string(),
            "-Cstrip=none".to_string(),
        ]);
        const SINK_SPILLS: &str = "-Cllvm-args=-sink-insts-to-avoid-spills";
        // Give the symbol-only twin the same spill reduction as retail (see below).
        // This recovered 5,744 B on a link that overflowed by 1,784 B on map 93.
        if matches!(profile, GuestProfile::RebindElf(_)) {
            // Reduce inlining in the unprofiled symbol twin only. It carries every
            // kit in resident RAM, unlike the profiled game that streams by room.
            flags.push("-Cllvm-args=-inline-threshold=55".to_string());
            flags.push(SINK_SPILLS.to_string());
        }
        if let GuestProfile::Use(samples, hot_callsite_threshold)
        | GuestProfile::UseElf(samples, hot_callsite_threshold) = profile
        {
            let bound = bound_profile(repository, psoxide, features, samples)?;
            flags.push(format!("-Zprofile-sample-use={}", bound.display()));
            // LLVM's default hot call-site threshold (3000) inlined enough to
            // grow .text by 17 KB on hl-psx and 25 KB on cs-psx, leaving
            // hl-psx 6.7 KB of free RAM, and it was the slowest of the
            // thresholds measured. 1000 was faster on every trained and
            // unseen route of both games while using no more RAM than the
            // unprofiled build. With SDK 6da88d92d's converter (function-entry
            // samples now counted) the same threshold overflowed RAM by 4.3 KB;
            // -profile-sample-accurate keeps the gain (+1.0% to poll 1500,
            // +2.8% to the tape end) at the unprofiled build's RAM.
            flags.push("-Cllvm-args=-profile-sample-accurate".to_string());
            // MachineLICM hoists every cheap address computation (`lui`/`addiu` of a
            // static) out of a loop, and in a loop body as large as `play`'s gameplay
            // loop the register allocator then spills each one to the stack and reloads
            // it on every use: about 290 instructions in the loop's preheader and their
            // slots in play's frame. Sinking them back where they would spill keeps the
            // two-instruction address next to its use. 2026-12-11, retail link at
            // threshold 600: free RAM 168 -> 4,184 B, static stack bound 14,984 ->
            // 14,384 B.
            flags.push(SINK_SPILLS.to_string());
            flags.push(format!(
                "-Cllvm-args=-hot-callsite-threshold={hot_callsite_threshold}"
            ));
            // Tuning aid: extra LLVM options for a profile-guided link, space
            // separated (`HLPSX_LLVM_ARGS="-sample-profile-inline-growth-limit=4"`).
            let extra = env::var("HLPSX_LLVM_ARGS").unwrap_or_default();
            // The profile-driven inliner's own hot threshold (default 3000):
            // 50 keeps most of the frame rate for a fraction of the code growth
            // (see PGO_HOT_COVERAGE_PERMILLE).
            if !extra.contains("sample-profile-hot-inline-threshold") {
                flags.push(format!(
                    "-Cllvm-args=-sample-profile-hot-inline-threshold={PGO_SAMPLE_HOT_INLINE_THRESHOLD}"
                ));
            }
            for arg in extra.split_whitespace() {
                flags.push(format!("-Cllvm-args={arg}"));
            }
        }
    }
    if !flags.is_empty() {
        command
            .arg("--config")
            .arg(format!("target.mipsel-sony-psx.rustflags={flags:?}"));
    }
    // Line tables and discriminators change inlining, and the collect build
    // has no profile to optimise with: it links several KB larger than the
    // build its profile optimises (final-8 overflowed RAM by 660 B, main at
    // 2b7288b by 192 B). It is only run on the profiling tapes and never
    // ships, so it links with a smaller stack reserve than the SDK's; the
    // code is the same (`compile_collect` picks the reserve).
    if let GuestProfile::Use(..) = profile {
        command.env(
            "HLPSX_STACK_RESERVE",
            format!("{:#x}", link_stack_reserve(repository, features)?),
        );
    }
    if let GuestProfile::Collect(reserve)
    | GuestProfile::CollectElf(reserve)
    | GuestProfile::RebindElf(reserve) = profile
    {
        command.env("HLPSX_STACK_RESERVE", format!("{reserve:#x}"));
        // Its unprofiled code outgrows the kits' slots, and its tapes visit kit maps: the kits
        // link into its resident image (game/build.rs).
        command.env("HLPSX_KITS_RESIDENT", "1");
        // The collect build only replays the profiling tapes; an explicit
        // HLPSX_COLLECT_MAPS in the environment wins.
        if env::var_os("HLPSX_COLLECT_MAPS").is_none() {
            command.env("HLPSX_COLLECT_MAPS", profiling_maps(profile));
        }
    } else {
        // Reduced pools and resident kits are for the collect build only: no other build, the
        // shipping one included, may inherit them.
        command.env_remove("HLPSX_COLLECT_MAPS");
        command.env_remove("HLPSX_KITS_RESIDENT");
        // Measurement only: `HLPSX_BENCH_MAPS=6,7` sizes the map pools for those
        // maps so a telemetry build that overflows RAM on the fleet-worst pools
        // still links for an A/B frame-cost run (same code, smaller arena). The
        // result is never a shipping image and the RAM budget does not apply.
        // A shipping-feature build honours it too, so an A/B of profiles that
        // do not fit RAM yet can still be timed on the shipped code.
        if let Some(maps) = env::var_os("HLPSX_BENCH_MAPS") {
            println!(
                "warning: HLPSX_BENCH_MAPS sizes the map pools for {maps:?} only; this image is for timing, never for shipping"
            );
            command.env("HLPSX_COLLECT_MAPS", maps);
        }
    }
    // A link-only argument: the map does not change the emitted bytes. Each
    // build configuration links its own map: a build cargo finds fresh does
    // not link again, so one shared path could hold another configuration's
    // map, which the patcher and scanner refuse. The map of the build just
    // made is copied to .hlpsx/hl-psx.map for everything that reads it.
    let configuration = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .chain([match profile {
            GuestProfile::Collect(reserve) => format!("collect {reserve:#x}"),
            GuestProfile::CollectElf(reserve) => format!("elf {reserve:#x}"),
            GuestProfile::RebindElf(reserve) => format!("rebind {reserve:#x}"),
            GuestProfile::UseElf(..) => "use-elf".to_string(),
            _ => String::new(),
        }])
        .collect::<Vec<_>>()
        .join("\n");
    let maps = repository.join(".hlpsx/maps");
    fs::create_dir_all(&maps)?;
    let digest = format!("{:x}", Sha256::digest(configuration.as_bytes()));
    let build_map = maps.join(format!("{}.map", &digest[..16]));
    let link_map = repository.join(".hlpsx/hl-psx.map");
    command.env("HLPSX_LINK_MAP", &build_map);
    command.env("PSOXIDE", psoxide);
    // The first link is in the linker's own order; with a shipped layout the
    // second repeats it in the order that layout gives this link's code.
    let mut ordered = false;
    for stale in [
        repository.join(LINK_ORDER),
        placed_sidecar(&repository.join(LINK_ORDER)),
    ] {
        if let Err(error) = fs::remove_file(&stale) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(format!("remove {}: {error}", stale.display()).into());
            }
        }
    }
    loop {
        run_compile(&mut command, "compile hl-psx for PlayStation")?;
        let exe = game.join("target/mipsel-sony-psx/release/hl-psx.exe");
        if !exe.is_file() {
            return Err(format!("game build did not produce {}", exe.display()).into());
        }
        fs::copy(&build_map, &link_map).map_err(|error| {
            format!(
                "no link map at {} ({error}); remove game/target to relink",
                build_map.display()
            )
        })?;
        if matches!(
            profile,
            GuestProfile::CollectElf(_) | GuestProfile::RebindElf(_) | GuestProfile::UseElf(..)
        ) {
            // An ELF for the symbolizer or the stack analysis, not an
            // executable: nothing to patch.
            return Ok(exe);
        }
        // The link is an ELF (game/build.rs, the scene core's image is stored apart from where
        // it runs): write the EXE from its load addresses, keeping the ELF beside it, and the
        // title menu overlay from it.
        let elf = exe.with_extension("elf");
        fs::rename(&exe, &elf)?;
        // Price map logic on this link's frames and write its stack floor into the image before
        // the EXE is written from it (shared/logic_nest.rs).
        write_logic_stack_floor(repository, &elf, &link_map)?;
        run(
            hazard_tool(psoxide, "psx-exe").arg(&elf).arg(&exe),
            "write hl-psx.exe from the link's ELF (psx-exe)",
        )?;
        write_overlays(psoxide, &elf, matches!(profile, GuestProfile::Collect(_)))?;
        write_pgo_overlays(
            repository,
            &link_map,
            matches!(profile, GuestProfile::Collect(_)),
        )?;
        // Reroute the R3000 load-delay hazards LLVM's delay-slot filler leaves
        // behind (loads in delay slots consumed one instruction later, including
        // the ones a `jr ra` or `jalr` slot hands to code the image cannot see)
        // through the guest's HAZARD_TRAMPOLINES array, then prove the image
        // clean. Zero RAM beyond that array; the alternative flag costs 31 KB of
        // nops. The patcher is the pinned SDK's, so its fixes arrive with a pin.
        // With the link's map every jump table is proven from it instead of
        // guessed from the dispatch's block, and each tool refuses a map that
        // does not match the image. The stack guard proves every psx-rt
        // scratchpad stack call tree fits its region.
        run(
            hazard_tool(psoxide, "hazard-patch")
                .arg(&exe)
                .arg("--map")
                .arg(&link_map),
            "patch load-delay hazards in hl-psx.exe",
        )?;
        run(
            hazard_tool(psoxide, "hazard-scan")
                .arg(&exe)
                .arg("--map")
                .arg(&link_map),
            "prove hl-psx.exe free of load-delay hazards",
        )?;
        run(
            hazard_tool(psoxide, "stack-guard").arg(&exe).arg(&link_map),
            "prove psx-rt scratchpad stacks fit (the split walk and the model projection)",
        )?;
        if !ordered && matches!(profile, GuestProfile::Use(..)) {
            if let Some(order) = layout_order(repository, psoxide, features, &exe, &link_map)? {
                command.env("PSOXIDE_LINK_ORDER", &order);
                ordered = true;
                continue;
            }
        }
        // Binding proves the profile describes this code. Check the final
        // map too: a symbol in a fixed overlay cannot fill a resident gap.
        if ordered {
            run(
                Command::new(cargo())
                    .current_dir(psoxide)
                    .args([
                        "run",
                        "-q",
                        "--release",
                        "-p",
                        "psoxide-pgo",
                        "--",
                        "followed",
                    ])
                    .arg(repository.join(LINK_ORDER))
                    .arg(&link_map),
                "verify the relink followed the PGO order",
            )?;
        }
        stamp_receipt(psoxide, repository, &exe, features)?;
        println!("EXE -> {}", exe.display());
        return Ok(exe);
    }
}

/// The function order the shipped layout gives the link just made, written
/// to `.hlpsx/order/` under a name that holds its hash (so a new order makes
/// cargo rerun the build script). `None` when there is no layout to apply:
/// a diagnostic build, a link without it, or no shipped layout. A layout that
/// no longer binds to the code fails the build (the SDK's `place` applies its
/// coverage gate and names the unbound functions): collect a fresh one with
/// `scripts/collect-layout.sh`.
fn layout_order(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    exe: &Path,
    link_map: &Path,
) -> Result<Option<PathBuf>> {
    let layout = repository.join(SHIPPED_LAYOUT);
    if !layout.is_file()
        || !LAYOUT_ENABLED.load(Ordering::Relaxed)
        || env::var_os(NO_LAYOUT).is_some()
        || !is_shipping_build(features)
    {
        return Ok(None);
    }
    let directory = repository.join(".hlpsx/order");
    fs::create_dir_all(&directory)?;
    let staging = directory.join("order.txt");
    // Only the original measured profile has a reviewed variant. Future
    // searches always use their own recorded identities and word counts.
    let recorded = fs::read_to_string(&layout)?;
    let mut layout = layout;
    if format!("{:x}", Sha256::digest(recorded.as_bytes()))
        == "ac08c0a5cd1757d2e1f7b116260d94fbcaea7eccb12dcd8e542281f550326b4f"
    {
        if let Some(variant) = layout_variant::folded(&recorded, &fs::read_to_string(link_map)?) {
            layout = directory.join("folded.layout");
            fs::write(&layout, variant)?;
            println!("Checking recorded PGO placement for the folded Linux symbols");
        }
    }
    let placed = Command::new(cargo())
        .current_dir(psoxide)
        .args(["run", "-q", "--release", "-p", "psoxide-pgo", "--", "place"])
        .arg(&layout)
        .arg(link_map)
        .arg(exe)
        .arg(psoxide.join("sdk/psoxide.ld"))
        .arg(&staging)
        .status()?;
    if !placed.success() {
        return Err(format!(
            "{SHIPPED_LAYOUT} does not bind to this code (the unbound functions are listed \
             above, hottest first); a link in the default function order is slower and \
             unrepresentative, so the build stops. Collect a fresh layout with \
             scripts/collect-layout.sh"
        )
        .into());
    }
    let order = directory.join(format!(
        "order-{:.16}.txt",
        format!("{:x}", Sha256::digest(fs::read(&staging)?))
    ));
    fs::rename(&staging, &order)?;
    // `place` writes the `.placed` sidecar (where the model put each placed
    // function) beside the ordering file; it moves with it, and both are
    // copied to the fixed LINK_ORDER path for `psoxide-pgo followed`.
    fs::rename(placed_sidecar(&staging), placed_sidecar(&order))?;
    let fixed = repository.join(LINK_ORDER);
    fs::copy(&order, &fixed)?;
    fs::copy(placed_sidecar(&order), placed_sidecar(&fixed))?;
    Ok(Some(order))
}

/// The ordering file the last ordered shipping link followed, with its
/// `.placed` sidecar beside it. Removed at the start of every link, so it is
/// present only when the link just made followed the shipped layout.
const LINK_ORDER: &str = ".hlpsx/hl-psx.order";

/// The sidecar `psoxide-pgo place` writes next to an ordering file.
fn placed_sidecar(order: &Path) -> PathBuf {
    let mut name = order.as_os_str().to_owned();
    name.push(".placed");
    PathBuf::from(name)
}

/// The ordinary build: the committed profile at exactly the threshold it shipped at.
/// A change that no longer links there, or leaves no safe stack, is an error: the
/// profile is stale, and `cargo hl-build pgo` picks the rung again.
fn compile_shipped(repository: &Path, psoxide: &Path, features: Option<&str>) -> Result<PathBuf> {
    let profile = repository.join(SHIPPED_PROFILE);
    if !profile.is_file() {
        return Err(format!("the shipped sample profile {SHIPPED_PROFILE} is missing").into());
    }
    let threshold = fs::read_to_string(repository.join(SHIPPED_THRESHOLD))
        .map_err(|error| format!("read {SHIPPED_THRESHOLD}: {error}"))?
        .trim()
        .parse::<u32>()
        .map_err(|error| format!("{SHIPPED_THRESHOLD}: {error}"))?;
    let linked = link_shipped(repository, psoxide, features, &profile, threshold)?;
    SHIPPED_THRESHOLD_USED.store(linked.threshold, Ordering::Relaxed);
    enforce_ram_budget(repository, features, linked.free)?;
    Ok(linked.exe)
}

/// The hot call-site threshold the last shipping link settled on.
static SHIPPED_THRESHOLD_USED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The link map `compile_game` leaves behind.
const LINK_MAP: &str = ".hlpsx/hl-psx.map";

/// The free-RAM floor the repository commits (`game/ram-budget`, first number).
const RAM_BUDGET: &str = "game/ram-budget";

/// Fail a shipping link that leaves less free RAM than the committed floor.
/// The floor is what is left for the lanes still to land; a change that eats
/// into it has to free the bytes elsewhere or lower the floor on purpose, in
/// the same commit, with the reason. Diagnostic feature builds are measured
/// but not held to it (they carry code the shipping disc never has).
/// `HLPSX_RAM_FLOOR=N` overrides the file for one run.
fn ram_floor(repository: &Path) -> Result<u32> {
    match env::var("HLPSX_RAM_FLOOR") {
        Ok(value) => value
            .trim()
            .parse::<u32>()
            .map_err(|error| format!("HLPSX_RAM_FLOOR: {error}").into()),
        Err(_) => {
            let text = fs::read_to_string(repository.join(RAM_BUDGET))
                .map_err(|error| format!("read {RAM_BUDGET}: {error}"))?;
            ram_report::parse_floor(&text)
                .ok_or_else(|| format!("{RAM_BUDGET} holds no floor in bytes").into())
        }
    }
}

fn enforce_ram_budget(repository: &Path, features: Option<&str>, free: u32) -> Result<()> {
    let floor = ram_floor(repository)?;
    let shipping = features.is_none_or(|list| list.trim().is_empty());
    if free >= floor {
        println!(
            "RAM budget: {free} B free, floor {floor} B ({} B of allowance)",
            free - floor
        );
        return Ok(());
    }
    let message = format!(
        "RAM budget: {free} B free is {} B under the {floor} B floor in {RAM_BUDGET}. \
         Free the bytes (`cargo hl-build ram` shows where they went) or lower the floor in the same \
         commit with the reason.",
        floor - free
    );
    if shipping {
        Err(message.into())
    } else {
        println!("{message} (diagnostic build, not enforced)");
        Ok(())
    }
}

/// Whether `pack_disc` puts the intro stage on the disc it packs: the
/// shipping actions with a cooked movie, unless `--no-intro`. Gates and
/// diagnostic builds replay input by poll count from boot and must not
/// meet a movie first.
static INTRO_ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether the executable `compile_game` linked last is a diagnostic build (a feature that is not on the
/// shipping list): its gate receipt says so, and the disc builder takes it only with `--diag`, which
/// marks the image a development disc (the journeys' probe discs and the profile collection builds).
static DIAG_BUILD: AtomicBool = AtomicBool::new(false);

/// The overlays of the link (game/build.rs, psoxide-overlay.ld), which run at the world arena's
/// start and are not in the EXE: the title menu (menu.rs's pre-play code, `.overlay.1`) and the
/// code kits (`shared/kits.rs`, `.overlay.kit.<name>`, game/build.rs). `psx-exe --overlay` writes
/// each beside the ELF (`menu.ovl`, `kit-<name>.ovl`), and its manifest option (`load=0x...`) as
/// `<file>.load`.
/// Their code never passes the EXE's hazard patcher, so each must scan clean as linked
/// (`hazard-scan --raw`, `check-mfc0 --raw`).
/// Beside the EXE of a link whose code kits are resident (the collect build): the disc then
/// stages no kit image.
const KITS_RESIDENT_MARK: &str = "kits-resident";

fn write_overlays(psoxide: &Path, elf: &Path, kits_resident: bool) -> Result<()> {
    write_overlay(psoxide, elf, ".overlay.1", MENU_OVERLAY_FILE)?;
    let load = elf.with_file_name(LOAD_OVERLAY_FILE);
    if kits_resident {
        if load.exists() {
            fs::remove_file(&load)?;
        }
    } else {
        write_overlay(psoxide, elf, ".overlay.load", LOAD_OVERLAY_FILE)?;
    }
    let mark = elf.with_file_name(KITS_RESIDENT_MARK);
    for kit in &kits::KITS {
        let file = elf.with_file_name(format!("kit-{}.ovl", kit.name));
        if kits_resident {
            if file.exists() {
                fs::remove_file(&file)?;
            }
            continue;
        }
        let section = format!(".overlay.kit.{}", kit.name);
        write_overlay(psoxide, elf, &section, &format!("kit-{}.ovl", kit.name))?;
    }
    if kits_resident {
        fs::write(&mark, "the code kits are in this link's resident image\n")?;
    } else if mark.exists() {
        fs::remove_file(&mark)?;
    }
    Ok(())
}

/// The overlay manifest the SDK's psoxide-pgo reads beside the link map
/// (`.hlpsx/hl-psx.overlays`; SDK tools/psoxide-pgo/README.md, "Code overlays"): every overlay of
/// this link by its output section, and the overlays executed in each traced window.
fn write_pgo_overlays(repository: &Path, link_map: &Path, kits_resident: bool) -> Result<()> {
    let table = fs::read_to_string(repository.join("game/kits.txt"))?;
    let manifest = pgo_overlays(&table, kits_resident)?;
    fs::write(link_map.with_extension("overlays"), manifest)?;
    Ok(())
}

fn pgo_overlays(table: &str, kits_resident: bool) -> Result<String> {
    let mut out = String::from(
        "# psoxide-pgo overlays 1\n\
         # hl-build write_pgo_overlays: the title menu, the load overlay and the code kits\n\
         overlay menu .overlay.1\n",
    );
    if !kits_resident {
        out.push_str("overlay load .overlay.load\n");
        for kit in &kits::KITS {
            out.push_str(&format!("overlay kit.{0} .overlay.kit.{0}\n", kit.name));
        }
    }
    let mut window = |name: &str, set: kits::Set, load: bool| {
        out.push_str(&format!("window {name}"));
        if load {
            out.push_str(" load");
        }
        for (index, kit) in kits::KITS.iter().enumerate() {
            if set & (1 << index) != 0 {
                out.push_str(&format!(" kit.{}", kit.name));
            }
        }
        out.push('\n');
    };
    // SIM_NOW resets twice on the tram (psoxide-test.toml). Keep the single-map
    // windows intact. A combined trace can only identify kits in disjoint slots.
    let mut tram = kits::NONE;
    for map in maps() {
        let set = if kits_resident {
            kits::NONE
        } else {
            kits::kits_of_map(table, map)?
        };
        window(map, set, false);
        if matches!(map, "c0a0" | "c0a0a" | "c0a0b") {
            tram |= set;
        }
    }
    if let Some((a, b)) = kits::overlap(tram) {
        return Err(format!("tram trace kits {a} and {b} overlap, split the PGO window").into());
    }
    window("tram", tram, !kits_resident);
    Ok(out)
}

fn write_overlay(psoxide: &Path, elf: &Path, section: &str, file: &str) -> Result<()> {
    let overlay = elf.with_file_name(file);
    println!("\n==> write overlay {section} from the link's ELF (psx-exe --overlay)");
    let output = hazard_tool(psoxide, "psx-exe")
        .args(["--overlay", section])
        .arg(elf)
        .arg(&overlay)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "psx-exe --overlay failed with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    let load = printed
        .split_whitespace()
        .find(|word| word.starts_with("load=0x"))
        .ok_or_else(|| format!("psx-exe --overlay printed no load= option: {printed}"))?;
    let address = &load["load=".len()..];
    println!(
        "{} {} bytes, {load}",
        overlay.display(),
        fs::metadata(&overlay)?.len()
    );
    for scan in ["hazard-scan", "check-mfc0"] {
        run(
            hazard_tool(psoxide, scan)
                .arg("--raw")
                .arg(address)
                .arg(&overlay),
            &format!("prove overlay {file} free of load-delay hazards ({scan} --raw)"),
        )?;
    }
    fs::write(overlay.with_extension("ovl.load"), load)?;
    Ok(())
}

/// Each kit map's kit image (`shared/kits.rs`, game/kits.txt), by its room's texture chunk id:
/// the map's kits from the link (`write_overlays`) back to back in table order, each padded to a
/// word (`kits::piece_bytes`); the game copies each to its place. `stage_world_pack` appends it
/// uncompressed to the room's stored texture chunk
/// (`kits::texture_tail`), so the map load reads it with the textures in one command
/// (game/src/kit.rs). None for a link whose
/// kits are resident (the collect build).
fn code_kit_images(
    repository: &Path,
    exe: &Path,
    load_image_bytes: usize,
) -> Result<BTreeMap<u32, Vec<u8>>> {
    let mut images = BTreeMap::new();
    if exe.with_file_name(KITS_RESIDENT_MARK).exists() {
        println!("code kits: resident in this link, no kit images");
        return Ok(images);
    }
    let table = fs::read_to_string(repository.join("game/kits.txt"))?;
    let mut code = Vec::new();
    for kit in &kits::KITS {
        let from = exe.with_file_name(format!("kit-{}.ovl", kit.name));
        let bytes = fs::read(&from)
            .map_err(|error| format!("code kit {} ({error}): compile it first", from.display()))?;
        if bytes.len() > kit.slot {
            return Err(format!("code kit {} outgrew its slot", from.display()).into());
        }
        code.push(bytes);
    }
    let rooms = repository.join("data/rooms");
    let staging_bytes = model_audit::room_staging_words(&rooms)? * 4;
    let mut total = 0usize;
    for (room, map) in maps().iter().enumerate() {
        let set = kits::kits_of_map(&table, map)?;
        if set == kits::NONE {
            continue;
        }
        // The set's kits back to back, each to a word (`kits::piece_bytes`); the load copies
        // each to its place.
        let mut image = Vec::new();
        for (index, kit) in kits::KITS.iter().enumerate() {
            if set & (1 << index) != 0 {
                let bytes = &code[index];
                image.extend_from_slice(bytes);
                image.resize(
                    image.len() + kits::piece_bytes(kit.offset, kit.offset + bytes.len())
                        - bytes.len(),
                    0,
                );
            }
        }
        // The texture chunk lands after the map's kit reserve: with its kit tail it must still fit.
        let texture = 2 * room as u32 + 1;
        let texture_bytes =
            fs::metadata(rooms.join(format!("room_{texture}.psxc")))?.len() as usize;
        // The load overlay rides after the kit image (`stage_pack_family`).
        let tail = kits::texture_tail(texture_bytes, image.len());
        let tail = tail + kits::load_tail(texture_bytes + tail, load_image_bytes);
        if kits::reserve_bytes(set) + texture_bytes + tail > staging_bytes {
            return Err(format!(
                "{map}: texture chunk {texture_bytes} B, its kit image {} B and the load overlay \
                 outgrow the staging window after the kit reserve",
                image.len()
            )
            .into());
        }
        total += image.len();
        images.insert(texture, image);
    }
    println!(
        "code kits: {} map images, {total} bytes, in their texture chunks",
        images.len()
    );
    Ok(images)
}

/// The load overlay's file beside the link's ELF and EXE (game/src/loadovl.rs).
const LOAD_OVERLAY_FILE: &str = "load.ovl";

/// The load overlay's image as every room's texture chunk carries it (`stage_pack_family`): the
/// overlay's file (`write_overlays`) stored as the pack stores a chunk, LZ4-framed when that
/// saves a sector. The game decodes it in place inside the packet scratch, which the link keeps
/// at least the padded file plus 1 KB (game/build.rs), so the decode is verified here at that
/// margin. None for a link whose kits are resident (the collect build): its code is in .text.
fn load_overlay_image(exe: &Path) -> Result<Option<Vec<u8>>> {
    if exe.with_file_name(KITS_RESIDENT_MARK).exists() {
        println!("load overlay: resident in this link, no image");
        return Ok(None);
    }
    let from = exe.with_file_name(LOAD_OVERLAY_FILE);
    let raw = fs::read(&from).map_err(|error| {
        format!(
            "load overlay {} ({error}): compile it first",
            from.display()
        )
    })?;
    let (stored, outcome) = encode_world_pack_chunk(&raw, Some(raw.len() + 0x400));
    if outcome == CompressionOutcome::UnsafeInPlace {
        return Err(format!(
            "load overlay {}: its LZ4 frame does not decode in place",
            from.display()
        )
        .into());
    }
    println!(
        "load overlay: {} bytes, {} stored, on every room's texture chunk",
        raw.len(),
        stored.len()
    );
    Ok(Some(stored))
}

/// The title menu overlay's file beside the link's ELF and EXE.
const MENU_OVERLAY_FILE: &str = "menu.ovl";

/// WORLD.PAK's first sectors MENU.OVL's read carries on into (its `tail=`): the pack header the
/// menu's art lookup reads next comes from RAM (cdstream.rs, `core::TAIL`). They load right after
/// the menu's code in the world arena, which is dead while a menu runs; the art lookup takes them
/// before the art's own read writes there. Nine is the whole header today (714 chunks: 9 header
/// sectors, all of which the table cache reads). With more chunks the lookup reads the rest from
/// the disc after the tail (correct, one restart of the drive); with fewer the spare sectors are
/// read for nothing (0.4 VBlank each). One sector alone saves nothing: the read of the other eight
/// costs the same restart (measured 11-24).
const MENU_TAIL_SECTORS: u32 = 9;

/// The scene manifest of the disc (mkisopsx `--scenes`). `game_file` is the game's file on a
/// disc with the intro stage (HLGAME.EXE; the intro is PSX.EXE, `--exe`); `None` makes a test
/// disc without it, whose PSX.EXE is the game. `menu` is the title menu overlay and its `load=`
/// option (`write_menu_overlay`); it is volatile because the world arena it runs in is
/// overwritten by every map. MENU.OVL is image 2 on both discs (cdstream.rs,
/// `core::MENU_IMAGE`): without the intro, image 1 is a placeholder row the game never loads
/// (MENU.OVL's own file again, so the disc needs no extra file).
fn scene_manifest(
    repository: &Path,
    game_file: Option<&Path>,
    menu: (&Path, &str),
) -> Result<PathBuf> {
    let directory = repository.join(".hlpsx/scenes");
    fs::create_dir_all(&directory)?;
    let manifest = directory.join("hl-psx.scenes");
    // A test manifest in place of the one below (overlay tests): `@GAME@` stands for the game's
    // file. Never set for a disc anyone plays.
    if let Some(test) = env::var_os("HLPSX_SCENES_TEST") {
        let game = game_file.map_or("-".to_string(), |file| file.display().to_string());
        let text = fs::read_to_string(&test)?;
        fs::write(&manifest, text.replace("@GAME@", &game))?;
        return Ok(manifest);
    }
    // The game's reserve is the RAM its overlays may load into: the menu's whole sectors at the
    // world arena's start (the core reads whole sectors, so the padding lands there too), then
    // its tail.
    let load = menu
        .1
        .strip_prefix("load=0x")
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .ok_or_else(|| format!("bad title menu overlay option {:?}", menu.1))?;
    let sectors = fs::metadata(menu.0)?.len().div_ceil(2048) as u32 + MENU_TAIL_SECTORS;
    let reserve = format!("reserve={load:#010x}-{:#010x}", load + sectors * 2048);
    let (head, game) = match game_file {
        Some(file) => (
            format!(
                "# Image 0 is the intro (PSX.EXE, the BIOS boots it): it runs on the core and\n\
                 # enters the game with a core switch to GAME.\n\
                 program PSX.EXE    -\n\
                 program HLGAME.EXE {} {reserve}\n",
                file.display()
            ),
            "HLGAME.EXE",
        ),
        None => (
            format!(
                "# A test disc without the intro: the BIOS boots the game (PSX.EXE) itself.\n\
                 # Image 1 only keeps MENU.OVL at image 2, as on the disc with the intro.\n\
                 program PSX.EXE    - {reserve}\n\
                 overlay IMAGE1.OVL {} owner=PSX.EXE {} class=volatile\n",
                menu.0.display(),
                menu.1
            ),
            "PSX.EXE",
        ),
    };
    let boot_scene = if game_file.is_some() {
        "scene   BOOT       PSX.EXE    start\n"
    } else {
        ""
    };
    fs::write(
        &manifest,
        format!(
            "# Written by hl-build. MENU.OVL is image 2 (cdstream::core::MENU_IMAGE).\n\
             {head}\
             overlay MENU.OVL   {} owner={game} {} class=volatile place=before-world tail={MENU_TAIL_SECTORS}\n\
             {boot_scene}\
             scene   GAME       {game} start\n",
            menu.0.display(),
            menu.1
        ),
    )?;
    Ok(manifest)
}

fn pack_disc(repository: &Path, psoxide: &Path, exe: &Path) -> Result<PathBuf> {
    pack_disc_into(
        repository,
        psoxide,
        exe,
        &repository.join("dist"),
        INTRO_ENABLED.load(Ordering::Relaxed),
    )
}

/// `intro`: boot the startup-movie program (when this checkout cooked one),
/// which loads `exe` as a root file after the movie; otherwise `exe` is the
/// boot executable, as it was before the intro existed.
fn pack_disc_into(
    repository: &Path,
    psoxide: &Path,
    exe: &Path,
    dist: &Path,
    intro: bool,
) -> Result<PathBuf> {
    // Compile can update generated output, so repeat the gate immediately
    // before layout. Packing is the last point at which stale ignored assets
    // can be prevented from entering a distributable image.
    verify_cook_manifest(repository, psoxide)?;
    fs::create_dir_all(dist)?;
    let image = dist.join("hl-psx.bin");
    let load_image = load_overlay_image(exe)?;
    let kit_images = code_kit_images(repository, exe, load_image.as_ref().map_or(0, Vec::len))?;
    let staged_pack = stage_world_pack(repository, &kit_images, load_image.as_deref())?;
    pack_order::stage_room_clusters(repository, &staged_pack)?;
    let movie = intro.then(|| intro::cooked(repository)).flatten();
    if intro && movie.is_none() {
        return Err(
            "no cooked startup movie under .hlpsx/intro: cook it (build or assets; ffmpeg \
             must be on the PATH) or say --without-intro; a disc is never made without the intro \
             by accident"
                .into(),
        );
    }
    let mut boot = exe.to_path_buf();
    let mut game_file = None;
    if let Some(movie) = &movie {
        let game = intro::game_image(&fs::read(exe)?)?;
        intro::check_fit(&game)?;
        boot = intro::compile(repository, psoxide)?;
        game_file = Some(intro::stage_game(repository, &game)?);
        println!(
            "intro stage: game payload {:#x}..{:#x} (FNV {:08x}), intro at {:#x}, movie {}",
            game.address,
            game.address + game.size,
            game.fnv,
            intro::LOAD_ADDR,
            movie.join("INTRO.STR").display()
        );
    } else if intro {
        println!("warning: no cooked intro movie; packing the game as the boot executable");
    }
    let mut command = Command::new(cargo());
    command
        .current_dir(psoxide)
        .args(["run", "--release", "-p", "mkisopsx", "--"])
        .arg("--exe")
        .arg(&boot)
        .arg("--out")
        .arg(&image)
        .args(["--volume", "HLPSX", "--world-pack-rooms-dir"])
        .arg(staged_pack.join("rooms"));
    // The game and its intro carry no gate receipt yet: the exceptions file names them (sdk/docs/GATE.md, G3).
    command
        .arg("--gate-file")
        .arg(repository.join("psx-gate.toml"));
    if DIAG_BUILD.load(Ordering::Relaxed) {
        command.arg("--diag");
    }
    for directory in ["modelpack", "sfx", "voices", "sprites", "clusters"] {
        command
            .arg("--world-pack-extra-dir")
            .arg(staged_pack.join(directory));
    }
    // Lay the chunks out in the order a map load reads them (pack_order.rs), with each room's
    // pack table slice on the end of its own chunks (pack_slices.rs).
    let order_file = pack_order::write_order_file(repository, &staged_pack)?;
    pack_slices::append(repository, &staged_pack, &order_file)?;
    command.arg("--world-pack-order-file").arg(&order_file);
    // Every disc runs on the scene core: SCENES.TBL from the manifest, the game's program row
    // (with the intro, it puts HLGAME.EXE in the root, as `--file` did) and MENU.OVL.
    let menu = exe.with_file_name(MENU_OVERLAY_FILE);
    let load = fs::read_to_string(menu.with_extension("ovl.load")).map_err(|error| {
        format!(
            "no title menu overlay beside {} ({error}): compile it first",
            exe.display()
        )
    })?;
    command
        .arg("--scenes")
        .arg(scene_manifest(
            repository,
            game_file.as_deref(),
            (&menu, load.trim()),
        )?)
        .arg("--core-image")
        .arg(psoxide.join("sdk/crates/psx-core/prebuilt/psx-core.bin"));
    if let Some(movie) = &movie {
        command.arg("--xa-file").arg(movie.join("INTRO.STR"));
    }
    // The music is XA-ADPCM files inside the data track, not CD-DA tracks.
    for name in hl_format::music::FILE_NAMES {
        let song_file = repository.join("data/music").join(name);
        if song_file.is_file() {
            command.arg("--xa-file").arg(song_file);
        }
    }
    run(&mut command, "pack PlayStation BIN/CUE disc")?;
    check_root_is_one_sector(&image.with_extension("bin"))?;
    pack_slices::verify(&image.with_extension("bin"))?;
    let cue = image.with_extension("cue");
    println!("DISC -> {}", cue.display());
    Ok(cue)
}

/// Size in bytes of the root directory the volume descriptor of a raw (2352-byte sector) image
/// names, or `None` when sector 16 is not a descriptor.
fn root_directory_bytes(image: &[u8]) -> Option<u32> {
    const RAW: usize = 2352;
    const HEADER: usize = 24;
    let descriptor = image.get(16 * RAW + HEADER..16 * RAW + HEADER + 2048)?;
    if &descriptor[1..6] != b"CD001" {
        return None;
    }
    // The root directory record starts at 156; its data length is the little-endian word at +10.
    Some(u32::from_le_bytes(descriptor[166..170].try_into().ok()?))
}

/// `music::locate_files` reads one root sector (`iso::read_root_sector`), so a disc whose root
/// directory passes one sector would lose the music files and the intro's game file after it,
/// silently. Stop the pack instead.
fn check_root_is_one_sector(bin: &Path) -> Result<()> {
    let mut head = vec![0u8; 17 * 2352 + 24 + 2048];
    fs::File::open(bin)?.read_exact(&mut head)?;
    let bytes = root_directory_bytes(&head)
        .ok_or("the packed image has no volume descriptor at sector 16")?;
    if bytes > 2048 {
        return Err(format!(
            "the disc's root directory is {bytes} bytes, past one sector: music::locate_files reads \
             only the first root sector (iso::read_root_sector), so the files after it would not be \
             found; use iso::find_in_root there or shorten the root"
        )
        .into());
    }
    Ok(())
}

/// Pack a disc optimised with the emulator's own instruction counts.
///
/// PSoXide counts every guest instruction exactly, so no instrumented build
/// is needed: a build with profiling debug info replays each tape, psoxide-pgo
/// turns the PC histogram into an LLVM sample profile through the matching
/// ELF's DWARF, and the final build is compiled with it. Over gameplay frames
/// only (loads excluded) this measured 9.02 to 9.32 fps on the chapter-two
/// recording, and 13.59 to 13.98 on the tram ride, which the profile never
/// saw. Profile names carry crate hashes that change with the code, the
/// features and the toolchain, so the profile is rebuilt here rather than
/// shipped.
fn profile_guided_pack(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    tapes: &[PathBuf],
    polls: &[Option<(u64, u64)>],
    scripts: &[(usize, u32)],
) -> Result<PathBuf> {
    let work = repository.join(".hlpsx/pgo");
    if work.exists() {
        fs::remove_dir_all(&work)?;
    }
    fs::create_dir_all(&work)?;

    let (collect_exe, collect_reserve) = compile_collect(repository, psoxide, features)?;
    let collect_cue = pack_disc_into(
        repository,
        psoxide,
        &collect_exe,
        &work.join("collect"),
        false,
    )?;
    let elf = work.join("hl-psx.elf");
    fs::copy(
        compile_game(
            repository,
            psoxide,
            features,
            GuestProfile::CollectElf(collect_reserve),
        )?,
        &elf,
    )?;

    let frontend = regression::frontend(psoxide)?;
    let mut samples: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for (index, tape) in tapes.iter().enumerate() {
        let log = work.join(format!("pc-{index}.csv"));
        run(
            Command::new(&frontend)
                .arg("launch")
                .arg("--path")
                .arg(&collect_cue)
                .args([
                    "--embedded-playtest",
                    "--steps",
                    "40000000000",
                    "--input-tape",
                ])
                .arg(tape)
                .arg("--pc-sample-log")
                .arg(&log)
                // Prime, so the sampler cannot fall into step with a loop.
                .args(["--pc-sample-instructions", "61"]),
            "replay a profiling tape in PSoXide",
        )?;
        for line in fs::read_to_string(&log)?.lines().skip(1) {
            let mut fields = line.split(',');
            if let (Some(pc), Some(Ok(count))) =
                (fields.next(), fields.next().map(str::parse::<u64>))
            {
                *samples.entry(pc.to_string()).or_default() += count;
            }
        }
    }
    let catalog = stack_gate::Catalog::parse(include_str!("../../game/src/map_catalog.rs"))
        .ok_or("cannot read the map catalog")?;
    // The scripted maps start from the title menu, which comes up when the intro and the
    // scene core have run: read where on this disc (stack_gate.rs).
    let menu = if scripts.is_empty() {
        None
    } else {
        let map = fs::read_to_string(repository.join(LINK_MAP))?;
        let menu_state = stack_gate::menu_state_address(&map)
            .ok_or("MENU_STATE is not in the collect build's link map")?;
        Some(stack_gate::menu_ready(
            &frontend,
            &collect_cue,
            menu_state,
            &work,
        )?)
    };
    for (index, (play_order, stop)) in scripts.iter().enumerate() {
        let log = work.join(format!("pc-script-{index}.csv"));
        let menu_tick = menu.map_or(0, |menu| menu.tick) + stack_gate::MENU_SETTLE_TICKS;
        run(
            Command::new(&frontend)
                .arg("launch")
                .arg("--path")
                .arg(&collect_cue)
                .args([
                    "--embedded-playtest",
                    "--steps",
                    "40000000000",
                    "--no-memcard",
                ])
                .arg("--pad-pulses")
                .arg(catalog.pulses(*play_order, menu_tick))
                .args(["--stop-at-poll", &stop.to_string()])
                .arg("--pc-sample-log")
                .arg(&log)
                .args(["--pc-sample-instructions", "61"]),
            "replay a scripted map in PSoXide",
        )?;
        for line in fs::read_to_string(&log)?.lines().skip(1) {
            let mut fields = line.split(',');
            if let (Some(pc), Some(Ok(count))) =
                (fields.next(), fields.next().map(str::parse::<u64>))
            {
                *samples.entry(pc.to_string()).or_default() += count;
            }
        }
    }
    if samples.is_empty() {
        return Err("the profiling replays recorded no samples".into());
    }
    let merged = work.join("pc.csv");
    let mut text = String::from("pc,samples\n");
    for (pc, count) in &samples {
        text.push_str(&format!("{pc},{count}\n"));
    }
    fs::write(&merged, text)?;

    let profile = work.join("hl-psx.prof");
    run(
        Command::new(cargo())
            .current_dir(psoxide)
            .args(["run", "--release", "-p", "psoxide-pgo", "--"])
            .arg(&elf)
            .arg(&merged)
            .arg(&profile),
        "convert the PC histogram into a sample profile",
    )?;
    // Record the tree this profile was collected on, so a later edit of the sources is carried
    // across by `rebind` (it refuses a profile with no record).
    run(
        Command::new(cargo())
            .current_dir(psoxide)
            .args(["run", "--release", "-q", "-p", "psoxide-pgo", "--", "stamp"])
            .arg(&profile)
            .arg("--elf")
            .arg(&elf)
            .arg("--crate")
            .arg(repository),
        "record the profile's source (psoxide-pgo stamp)",
    )?;
    let coverage = env::var("HLPSX_PGO_COVERAGE")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(PGO_HOT_COVERAGE_PERMILLE);
    let full_profile = work.join("hl-psx.full.prof");
    fs::copy(&profile, &full_profile)?;
    // The SDK's `hottest` keeps the functions that hold `coverage` permille of the samples of the
    // functions that are not cold, and keeps the leading `#` record lines (the profile's source).
    let mut hottest = Command::new(cargo());
    hottest
        .current_dir(psoxide)
        .args([
            "run",
            "--release",
            "-q",
            "-p",
            "psoxide-pgo",
            "--",
            "hottest",
        ])
        .arg(&full_profile)
        .arg(&profile)
        .arg("--coverage")
        .arg(coverage.to_string());
    for cold in PGO_COLD_FUNCTIONS {
        hottest.arg("--cold").arg(cold);
    }
    run(
        &mut hottest,
        "keep the hottest profile functions (psoxide-pgo hottest)",
    )?;

    // The layout binds to the code of a link in the linker's own order, so
    // collect it on that link, then link again with the layout applied.
    let windows: Vec<(&Path, (u64, u64))> = tapes
        .iter()
        .zip(polls)
        .filter_map(|(tape, window)| Some((tape.as_path(), (*window)?)))
        .collect();
    // A profile moves the code, so the shipped layout (bound to the code of an
    // earlier profile) cannot apply to these links, and a layout that does not
    // bind now fails the build. The bench of each ladder candidate collects a layout for
    // its own link (scripts/pgo-rung-bench.sh); with tape windows `pgo` collects one below.
    LAYOUT_ENABLED.store(false, Ordering::Relaxed);
    // The ladder reads the profile (and the hooks the threshold) from where every
    // ordinary build does.
    fs::create_dir_all(repository.join("game/pgo"))?;
    fs::copy(&profile, repository.join(SHIPPED_PROFILE))?;
    // HLPSX_PGO_THRESHOLD=N refreshes the profile at a fixed rung N (no ladder): a profile
    // carried across many edits is collected again without changing how much is inlined.
    let threshold = match env::var("HLPSX_PGO_THRESHOLD") {
        Ok(rung) => rung
            .trim()
            .parse()
            .map_err(|_| format!("HLPSX_PGO_THRESHOLD={rung} is not a threshold"))?,
        Err(_) => pick_threshold(repository, psoxide)?,
    };
    let _ = fs::remove_file(repository.join(SHIPPED_LAYOUT));
    let trial = link_rung(repository, psoxide, features, &profile, threshold)?;
    let mut shipped = trial.free;
    let mut exe = trial.exe;
    let picked_layout = repository
        .join(format!(".hlpsx/ladder/rung-{threshold}"))
        .join("hl-psx.layout");
    if !windows.is_empty() {
        let layout_cue = pack_disc_into(repository, psoxide, &exe, &work.join("layout"), false)?;
        collect_layout(repository, psoxide, &layout_cue, &windows, &work, &exe)?;
    } else if picked_layout.is_file() {
        fs::copy(&picked_layout, repository.join(SHIPPED_LAYOUT))?;
    }
    if repository.join(SHIPPED_LAYOUT).is_file() {
        LAYOUT_ENABLED.store(true, Ordering::Relaxed);
        // The link that ships: the picked rung with the layout applied. Not a
        // second ladder: another rung would leave the layout (bound to this rung's
        // code) unapplied, and the ladder measured this rung's free RAM, so the two
        // must agree.
        let ordered = link_rung(repository, psoxide, features, &profile, threshold)?;
        check_free_matches(
            "shipping link with the I-cache layout applied",
            threshold,
            trial.free,
            ordered.free,
        )?;
        shipped = ordered.free;
        exe = ordered.exe;
    }
    println!(
        "PGO shipped: hot-callsite-threshold={threshold}, {shipped} B of RAM free \
         (the ladder reported {})",
        trial.free
    );
    fs::write(
        work.join("shipped-variant.txt"),
        format!("hot-callsite-threshold {threshold}\nfree {shipped}\n"),
    )?;
    let cue = pack_disc(repository, psoxide, &exe)?;
    // Nothing has been linked since the shipping link, so the map on disk is
    // still its map (the hazard tools refuse a map that does not match the
    // image): the disc just packed leaves the free RAM the ladder promised.
    check_free_matches(
        "map of the image just packed",
        threshold,
        shipped,
        ram_free(psoxide, &repository.join(".hlpsx/hl-psx.map"))?,
    )?;
    fs::create_dir_all(repository.join("game/pgo"))?;
    fs::copy(&profile, repository.join(SHIPPED_PROFILE))?;
    fs::write(repository.join(SHIPPED_THRESHOLD), format!("{threshold}\n"))?;
    println!(
        "Shipped profile -> {SHIPPED_PROFILE} (commit game/pgo/ to make it the default build)"
    );
    Ok(cue)
}

/// Whether `compile_game` applies the shipped layout to a profiled link.
static LAYOUT_ENABLED: AtomicBool = AtomicBool::new(true);

/// Collect the I-cache layout of `exe`: replay each tape on its disc,
/// counting every instruction word over its gameplay polls only (the per-line
/// logs can only start at a route tick, so a short replay first finds the tick
/// in which poll `FROM` lands), and let `psoxide-pgo layout` bind the summed
/// counts to the link map's functions.
fn collect_layout(
    repository: &Path,
    psoxide: &Path,
    cue: &Path,
    windows: &[(&Path, (u64, u64))],
    work: &Path,
    exe: &Path,
) -> Result<()> {
    let frontend = regression::frontend(psoxide)?;
    let mut counted = Vec::new();
    for (index, (tape, polls)) in windows.iter().enumerate() {
        let launch = |stop: u64| {
            let mut command = Command::new(&frontend);
            command
                .arg("launch")
                .arg("--path")
                .arg(cue)
                .args([
                    "--embedded-playtest",
                    "--steps",
                    "40000000000",
                    "--input-tape",
                ])
                .arg(tape)
                .args(["--stop-at-poll", &stop.to_string()]);
            command
        };
        let locate_log = work.join(format!("layout-locate-{index}.csv"));
        run(
            launch(polls.0 + 30).arg("--route-log").arg(&locate_log),
            "find the gameplay window in the layout replay",
        )?;
        let log = fs::read_to_string(&locate_log)?;
        let mut lines = log.lines();
        let header = lines
            .next()
            .unwrap_or_default()
            .split(',')
            .collect::<Vec<_>>();
        let column = |name: &str| header.iter().position(|field| *field == name);
        let (tick_column, polls_column) = column("route_tick")
            .zip(column("port1_polls"))
            .ok_or("the route log has no route_tick/port1_polls columns")?;
        let start = lines
            .filter_map(|line| {
                let fields = line.split(',').collect::<Vec<_>>();
                Some((
                    fields.get(tick_column)?.parse::<u64>().ok()?,
                    fields.get(polls_column)?.parse::<u64>().ok()?,
                ))
            })
            .find(|(_, reached)| *reached >= polls.0)
            .map(|(tick, _)| tick)
            .ok_or_else(|| format!("the layout replay never reached poll {}", polls.0))?;
        let words = work.join(format!("layout-words-{index}.csv"));
        run(
            launch(polls.1)
                .arg("--pc-log-words")
                .arg("--pc-line-log")
                .arg(&words)
                .args(["--pc-line-start-route-tick", &start.to_string()]),
            "count every instruction word over the gameplay polls",
        )?;
        let _ = fs::remove_file(&locate_log);
        counted.push(words);
    }
    let layout = repository.join(SHIPPED_LAYOUT);
    run(
        Command::new(cargo())
            .current_dir(psoxide)
            .args(["run", "--release", "-p", "psoxide-pgo", "--", "layout"])
            .arg(repository.join(".hlpsx/hl-psx.map"))
            .arg(exe)
            .args(&counted)
            .arg(&layout),
        "bind the counts to the link map as an I-cache layout profile",
    )?;
    for file in &counted {
        let _ = fs::remove_file(file);
    }
    println!("Shipped layout -> {SHIPPED_LAYOUT} (commit game/pgo/ to make it the default build)");
    Ok(())
}

/// Free RAM a profile-guided link keeps, by the SDK's check
/// (`psoxide-pgo ram`, which prints `free N B`).
fn ram_free(psoxide: &Path, link_map: &Path) -> Result<u32> {
    let output = Command::new(cargo())
        .current_dir(psoxide)
        .args(["run", "-q", "--release", "-p", "psoxide-pgo", "--", "ram"])
        .arg(link_map)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "psoxide-pgo ram failed for {} ({}): {}",
            link_map.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find_map(|line| line.strip_prefix("free ")?.strip_suffix(" B")?.parse().ok())
        .ok_or_else(|| {
            format!(
                "psoxide-pgo ram printed no free byte count for {}",
                link_map.display()
            )
            .into()
        })
}

/// The profile as LLVM must see it: the committed sample profile bound onto the symbols of this
/// checkout's own build.
///
/// A sample profile names every function by its mangled symbol, and every Rust symbol carries
/// its crate's disambiguator, which cargo derives from the dependency set, the features and the
/// checkout path. LLVM matches by exact spelling and says nothing about the names it did not
/// match, so a profile handed over as collected silently stops applying to the game's own crate
/// the moment an SDK move re-hashes it. The SDK's flow is the cure: build the ELF twin of this
/// code, `psoxide-pgo rebind` the profile onto the twin's symbols, and give LLVM the result.
/// Its output reports how many names bound.
fn bound_profile(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    samples: &Path,
) -> Result<PathBuf> {
    let work = repository.join(".hlpsx/twin");
    fs::create_dir_all(&work)?;
    let twin = work.join("twin.elf");
    let key_file = work.join("twin.key");
    let key = twin_key(repository, features)?;
    if !twin.is_file() || fs::read_to_string(&key_file).ok().as_deref() != Some(key.as_str()) {
        let built = compile_twin(repository, psoxide, features)?;
        fs::copy(&built, &twin)?;
        fs::write(&key_file, &key)?;
    }
    let name = samples
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or("the profile has no file name")?;
    let bound = work.join(format!("{name}.bound.prof"));
    // `renames.txt` beside the profile: `OLD=NEW` lines (portable names) for functions that moved
    // since the profile was collected; delete a line when the profile is next recollected.
    let renames = fs::read_to_string(samples.with_file_name("renames.txt")).unwrap_or_default();
    let renames = renames
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    run(
        Command::new(cargo())
            .current_dir(psoxide)
            .args([
                "run",
                "--release",
                "-q",
                "-p",
                "psoxide-pgo",
                "--",
                "rebind",
            ])
            .arg(samples)
            .arg(&twin)
            .arg(&bound)
            .args(renames.flat_map(|pair| ["--rename", pair])),
        "bind the sample profile onto this build's symbols (psoxide-pgo rebind)",
    )?;
    Ok(bound)
}

/// What the twin's code depends on: the features and every source file of the game and its
/// shared crates, the manifests, the component pin and the hydrated SDK's crates. A twin is
/// reused while this holds. The SDK's sources are in it because a `--psoxide` tree moves without
/// the pin: a twin of the code on another SDK carries other crate hashes, and the profile bound
/// onto it silently stopped applying (11-24: `play` 40 KB less inlined, c4a3 +11%).
fn twin_key(repository: &Path, features: Option<&str>) -> Result<String> {
    fn visit(dir: &Path, hasher: &mut Sha256) -> Result<()> {
        let mut entries: Vec<_> = fs::read_dir(dir)?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for path in entries {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            if path.is_dir() {
                visit(&path, hasher)?;
            } else {
                hasher.update(path.as_os_str().as_encoded_bytes());
                hasher.update(fs::read(&path)?);
            }
        }
        Ok(())
    }
    let mut hasher = Sha256::new();
    // Discard twins possibly captured from a redirected guest build.
    hasher.update(b"rebind-elf-v6");
    hasher.update(PGO_COLLECT_STACK_MIN.to_le_bytes());
    hasher.update(features.unwrap_or("").as_bytes());
    hasher.update(
        env::var("HLPSX_COLLECT_MAPS")
            .unwrap_or_else(|_| REBIND_MAPS.to_owned())
            .as_bytes(),
    );
    for part in [
        "game/src",
        "game/.cargo",
        "shared",
        ".psoxide/sdk/crates",
        ".psoxide/engine/crates",
        ".psoxide/crates",
    ] {
        let dir = repository.join(part);
        if dir.is_dir() {
            visit(&dir, &mut hasher)?;
        }
    }
    for file in [
        "game/Cargo.toml",
        "game/build.rs",
        "Cargo.toml",
        "Cargo.lock",
        "components.lock.json",
        ".psoxide/.psoxide-source",
    ] {
        if let Ok(bytes) = fs::read(repository.join(file)) {
            hasher.update(bytes);
        }
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// The symbol-only ELF never runs. Link once at the smallest permitted
/// collection reserve, since retrying from the top recompiles the game
/// just to recover the same symbols. Playable and tape links select their
/// own stack budgets independently.
fn compile_twin(repository: &Path, psoxide: &Path, features: Option<&str>) -> Result<PathBuf> {
    compile_game(
        repository,
        psoxide,
        features,
        GuestProfile::RebindElf(PGO_COLLECT_STACK_MIN),
    )
}

/// A profile-guided link: the image, the hot call-site threshold it was
/// linked at, and the RAM that link keeps free by the SDK's check, read from
/// the link map the image was linked with.
struct Linked {
    exe: PathBuf,
    threshold: u32,
    free: u32,
}

/// Link `profile` at one hot call-site `threshold` and measure it. The map
/// `compile_game` leaves at `.hlpsx/hl-psx.map` is the one of this link.
fn link_rung(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    profile: &Path,
    threshold: u32,
) -> Result<Linked> {
    let exe = compile_game(
        repository,
        psoxide,
        features,
        GuestProfile::Use(profile, threshold),
    )?;
    let free = ram_free(psoxide, &repository.join(".hlpsx/hl-psx.map"))?;
    Ok(Linked {
        exe,
        threshold,
        free,
    })
}

/// The free RAM of the link that ships must be exactly the figure the ladder
/// printed for its rung. Both come from the same check on the same code, so a
/// difference means the ladder's trial was not the shipping link (another
/// layout, a stale map, a nondeterministic build): fail with both numbers
/// rather than ship a disc whose headroom nobody measured.
fn check_free_matches(what: &str, threshold: u32, ladder: u32, shipped: u32) -> Result<()> {
    if ladder == shipped {
        return Ok(());
    }
    Err(format!(
        "{what}: the ladder reported {ladder} B of RAM free for hot-callsite-threshold={threshold} \
         but the link that ships leaves {shipped} B free ({} B apart)",
        ladder.abs_diff(shipped)
    )
    .into())
}

/// Link `profile` at exactly `threshold`, as the ordinary build does, and fail unless the
/// stack has room (see `stack_is_safe`). The RAM floor is `enforce_ram_budget`'s.
fn link_shipped(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
    profile: &Path,
    threshold: u32,
) -> Result<Linked> {
    let (_, gap) = sdk_stack_geometry(&fs::read_to_string(psoxide.join("sdk/psoxide.ld"))?)?;
    let reserve = stack_gate::committed_reserve(repository)?;
    let linked = link_rung(repository, psoxide, features, profile, threshold).map_err(|error| {
        format!(
            "the profile no longer links at hot-callsite-threshold={threshold} ({error}); it is \
             stale for this code, run `cargo hl-build pgo`"
        )
    })?;
    let room = stack_room(linked.free, reserve, gap);
    if !stack_is_safe(room) {
        return Err(format!(
            "hot-callsite-threshold={threshold} leaves {room} B of stack room below the initial SP \
             (needs {}); the profile is stale for this code, run `cargo hl-build pgo`",
            STACK_DEEPEST_MEASURED + STACK_MARGIN
        )
        .into());
    }
    Ok(linked)
}

/// `rung-link`: the link hook of `psoxide-pgo ladder`. Links the shipped profile at
/// `$PSOXIDE_PGO_THRESHOLD` with no layout, prints `free N`, and fails when the link or its
/// stack does not hold. The floor is the ladder's.
fn rung_link(repository: &Path, psoxide: &Path, features: Option<&str>) -> Result<()> {
    let threshold: u32 = env::var("PSOXIDE_PGO_THRESHOLD")
        .map_err(|_| "rung-link is run by `psoxide-pgo ladder` (PSOXIDE_PGO_THRESHOLD)")?
        .parse()?;
    LAYOUT_ENABLED.store(false, Ordering::Relaxed);
    let linked = link_shipped(
        repository,
        psoxide,
        features,
        &repository.join(SHIPPED_PROFILE),
        threshold,
    )?;
    println!("free {}", linked.free);
    // Neighbouring thresholds often link the same image; the ladder benches each image once.
    println!("code {:x}", Sha256::digest(fs::read(&linked.exe)?));
    Ok(())
}

/// The `--psoxide` source this run hydrated from, when one was given.
static PSOXIDE_SOURCE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The ladder's link hook: this executable's `rung-link`, hydrating from the same `--psoxide`
/// source as this run (otherwise it would materialise the pinned SDK over the local one).
fn rung_link_command() -> Result<String> {
    let mut command = format!("'{}' rung-link", env::current_exe()?.display());
    if let Some(source) = PSOXIDE_SOURCE.get() {
        command.push_str(&format!(" --psoxide '{}'", source.display()));
    }
    Ok(command)
}

/// Run `psoxide-pgo ladder` on the profile in `SHIPPED_PROFILE` and return the threshold it
/// picked. The per-rung table goes to `SHIPPED_LADDER` and the pick's scores to
/// `SHIPPED_SCORES`; the pick's layout (collected by the
/// bench) is left in `.hlpsx/ladder/rung-N/`.
fn pick_threshold(repository: &Path, psoxide: &Path) -> Result<u32> {
    let floor = ram_floor(repository)?;
    let candidates =
        env::var("HLPSX_LADDER_CANDIDATES").unwrap_or_else(|_| PGO_LADDER_CANDIDATES.into());
    let work = repository.join(".hlpsx/ladder");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work)?;
    let mut command = Command::new(cargo());
    command
        .current_dir(psoxide)
        .args([
            "run",
            "--release",
            "-q",
            "-p",
            "psoxide-pgo",
            "--",
            "ladder",
        ])
        // The architecture gate reads the program from this workspace (the SDK tool runs in .psoxide).
        .arg("--crate")
        .arg(repository)
        .args(["--ram-floor", &floor.to_string()])
        .args(["--from", PGO_LADDER_FROM, "--to", PGO_LADDER_TO])
        .args(["--step", PGO_LADDER_STEP, "--candidates", &candidates])
        .arg("--work")
        .arg(&work)
        .arg("--out")
        .arg(repository.join(SHIPPED_LADDER))
        .arg("--link")
        .arg(rung_link_command()?);
    let baseline = repository.join(SHIPPED_SCORES);
    if baseline.is_file() {
        command.arg("--baseline").arg(&baseline);
    }
    if candidates != "1" {
        command
            .arg("--bench")
            .arg(repository.join(PGO_LADDER_BENCH));
    }
    run(
        &mut command,
        "pick the hot call-site threshold (psoxide-pgo ladder)",
    )?;
    let scores = work.join("scores.txt");
    if scores.is_file() {
        fs::copy(&scores, repository.join(SHIPPED_SCORES))?;
    }
    let record = fs::read_to_string(work.join("shipped-variant.txt"))?;
    record
        .lines()
        .find_map(|line| line.strip_prefix("threshold ")?.trim().parse().ok())
        .ok_or_else(|| "the ladder wrote no threshold".into())
}

fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// The suffix of the link map installed beside the disc (`<name>.map`): the provenance record
/// names the disc it belongs to, and the next install replaces it.
const MAP_SIDECAR: &str = ".map";

/// Install the disc `cue` names into `games_dir` with `map` (the link map of its executable)
/// beside it. The intro cook's record is read from `cooked` (the checkout that cooked the movie).
fn install_disc(cue: &Path, map: &Path, cooked: &Path, games_dir: &Path) -> Result<()> {
    let source = psx_library::Source::from_git(&root(), GAME_REPOSITORY)?;
    // The intro cook's record (the ffmpeg that decoded the movie and the hashes of what it
    // decoded) rides in the provenance, so a different ffmpeg that decodes differently shows.
    let base =
        intro::cook_record(cooked)?.map(|record| serde_json::json!({ "intro_cook": record }));
    let map_bytes = fs::read(map).map_err(|error| format!("read {}: {error}", map.display()))?;
    let sidecars = [psx_library::Sidecar::new(MAP_SIDECAR, &map_bytes)];
    let mut request = psx_library::Request::new(cue, games_dir, CANONICAL_GAME_NAME, source)
        .with_legacy_stem(LEGACY_GAME_STEM)
        .with_sidecars(&sidecars);
    if let Some(base) = base.as_ref() {
        request = request.with_provenance_base(base);
    }
    let installed = psx_library::install(&request)?;
    for path in &installed.removed {
        println!("REMOVED stale {}", path.display());
    }
    println!("INSTALLED -> {}", installed.cue.display());
    Ok(())
}

/// Static worst-case stack of the shipping link: relink it as an ELF (same
/// flags, same profile, same threshold) and read its call graph.
fn static_stack_bound(
    repository: &Path,
    psoxide: &Path,
    features: Option<&str>,
) -> Result<stack_static::Analysis> {
    let profile = repository.join(SHIPPED_PROFILE);
    let used = SHIPPED_THRESHOLD_USED.load(Ordering::Relaxed);
    let threshold = if used != 0 {
        used
    } else {
        fs::read_to_string(repository.join(SHIPPED_THRESHOLD))?
            .trim()
            .parse::<u32>()?
    };
    let elf = compile_game(
        repository,
        psoxide,
        features,
        GuestProfile::UseElf(&profile, threshold),
    )?;
    let reserve = stack_gate::committed_reserve(repository)?;
    Ok(stack_static::analyse(
        &disassemble(&elf)?,
        "main",
        stack_static::CAMPAIGN_DEPTHS,
        &[],
        stack_static::limit_for(reserve),
    )?)
}

/// `stack --dis`: the static bound and the map-logic guard of a disassembly listing.
fn print_static_stack(
    repository: &Path,
    dis: &Path,
    reserve: Option<u32>,
    chains: Option<&Path>,
) -> Result<()> {
    let reserve = match reserve {
        Some(reserve) => reserve,
        None => stack_gate::committed_reserve(repository)?,
    };
    let text =
        fs::read_to_string(dis).map_err(|error| format!("read {}: {error}", dis.display()))?;
    let limit = stack_static::limit_for(reserve);
    let analysis = stack_static::analyse(&text, "main", stack_static::CAMPAIGN_DEPTHS, &[], limit)?;
    println!("stack reserve {reserve} B ({reserve:#x}): limit {limit} B below main's entry");
    println!(
        "static stack bound {} B limited by {}",
        analysis.worst, analysis.limiter
    );
    for (total, what) in analysis.recursion.iter().take(8) {
        println!("  recursion bound {total:>6} B  {what}");
    }
    for (total, what) in analysis.chains.iter().take(6) {
        println!("  call chain bound {total:>6} B  ends in {what}");
    }
    match &analysis.logic {
        Some(logic) => println!("logic: {}", logic.summary()),
        None => println!("logic: no map-logic gate reachable from main"),
    }
    if let Some(chains) = chains {
        let logic = analysis
            .logic
            .as_ref()
            .ok_or("no map-logic gate is reachable from main, so no chain can be priced")?;
        let text = fs::read_to_string(chains)
            .map_err(|error| format!("read {}: {error}", chains.display()))?;
        // Every line, worst first, so a failing report still shows how far past G each map is.
        let mut priced = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let chain = stack_static::ChainShape::parse(line)?;
            priced.push((logic.margin(&chain)?, line.to_string()));
        }
        priced.sort();
        priced.dedup();
        for (margin, line) in priced.iter().take(12) {
            println!("  chain margin {margin:>6} B  {line}");
        }
        match logic.check_chains(&text) {
            Ok(Some((map, margin))) => {
                println!("logic chains: deepest on {map}, {margin} B inside G")
            }
            Ok(None) => println!("logic chains: the report lists none"),
            Err(error) => println!("logic chains: FAIL {error}"),
        }
    }
    Ok(())
}

/// `llvm-objdump -d` of `elf`, from the toolchain's llvm-tools.
fn disassemble(elf: &Path) -> Result<String> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
    let objdump = fs::read_dir(sysroot.join("lib/rustlib"))?
        .flatten()
        .map(|entry| entry.path().join("bin/llvm-objdump"))
        .find(|path| path.is_file())
        .ok_or("llvm-objdump is missing (rustup component add llvm-tools)")?;
    let output = Command::new(objdump)
        .args(["-d", "--no-show-raw-insn"])
        .arg(elf)
        .output()?;
    if !output.status.success() {
        return Err(format!("llvm-objdump failed on {}", elf.display()).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The cook's deepest map-logic chains (hl-bsp logic_nest.rs), one line per Pareto-maximal
/// chain shape: `<map> uu=<n> ub=<n> ue=<n> bu=<n> be=<n> eu=<n> eb=<n> first=<use|break|blast>`.
const LOGIC_CHAIN_REPORT: &str = ".hlpsx/reports/logic-chains.txt";

/// Price map logic on the frames of the link at `elf` (stack_static.rs) against the link's own
/// stack reserve, write the floor its gates test (`main`'s entry SP minus the guard `G`) into
/// the image's `HLPSX_LOGIC_STACK_FLOOR` word, and fail when a chain the cook listed would
/// reach the guard.
///
/// `main`'s entry SP is `STACK_INIT` (where the reserve, `__heap_end = STACK_INIT -
/// STACK_RESERVE`, is measured from) minus the 48 B of `_start`'s frame and the hand-off.
fn write_logic_stack_floor(repository: &Path, elf: &Path, map_path: &Path) -> Result<()> {
    let map = fs::read_to_string(map_path)
        .map_err(|error| format!("read {}: {error}", map_path.display()))?;
    let reserve = ram_report::symbol_value(&map, "STACK_RESERVE")
        .ok_or("the link map assigns no STACK_RESERVE")?;
    let stack_init =
        ram_report::symbol_value(&map, "STACK_INIT").ok_or("the link map assigns no STACK_INIT")?;
    let limit = stack_static::limit_for(reserve);
    let analysis = stack_static::analyse(
        &disassemble(elf)?,
        "main",
        stack_static::CAMPAIGN_DEPTHS,
        &[],
        limit,
    )
    .map_err(|error| {
        format!(
            "static stack analysis of {} (stack reserve {reserve:#x}): {error}",
            elf.display()
        )
    })?;
    let logic = analysis
        .logic
        .as_ref()
        .ok_or("no map-logic gate (shared/logic_nest.rs) is reachable from main in the link")?;
    let main_entry = stack_init - stack_gate::MAIN_ENTRY_OFFSET;
    let floor = main_entry
        .checked_sub(logic.guard)
        .ok_or("the logic guard is deeper than main's entry SP")?;
    let symbol = stack_static::logic_nest::LOGIC_STACK_FLOOR_SYMBOL;
    let address = map_symbol_address(&map, symbol)
        .ok_or_else(|| format!("{symbol} is not in the link map"))?;
    let mut image = fs::read(elf)?;
    let offset = elf32_file_offset(&image, address)
        .map_err(|error| format!("{}: {symbol} at {address:#010x}: {error}", elf.display()))?;
    image[offset..offset + 4].copy_from_slice(&floor.to_le_bytes());
    fs::write(elf, &image)?;
    println!(
        "logic stack floor: G={} step={} below={} limit={limit} floor={floor:#010x}",
        logic.guard, logic.step, logic.below
    );
    // The cook writes the report afresh every run; without it no chain was checked, and a map
    // that would reach the guard could ship and drop its fires.
    let report = repository.join(LOGIC_CHAIN_REPORT);
    let text = fs::read_to_string(&report).map_err(|error| {
        format!(
            "read {}: {error}; the cook predates the chain report, recook the maps",
            report.display()
        )
    })?;
    match logic
        .check_chains(&text)
        .map_err(|error| format!("{error} ({}; {})", report.display(), logic.summary()))?
    {
        Some((map, margin)) => println!(
            "logic chains: deepest on {map}, {margin} B inside G (first step and edge costs: {})",
            logic.summary()
        ),
        None => println!("logic chains: the cook listed none"),
    }
    Ok(())
}

/// The address the link map gives symbol `name` (the VMA column of its line).
fn map_symbol_address(map: &str, name: &str) -> Option<u32> {
    let suffix = format!(" {name}");
    map.lines()
        .find(|line| line.ends_with(&suffix))
        .and_then(|line| line.split_whitespace().next())
        .and_then(|vma| u32::from_str_radix(vma, 16).ok())
}

/// The file offset of `address` in a 32-bit little-endian ELF: inside the one allocated
/// PROGBITS section whose addresses hold it (no object crate in this tool).
fn elf32_file_offset(image: &[u8], address: u32) -> std::result::Result<usize, String> {
    const SHT_PROGBITS: u32 = 1;
    const SHF_ALLOC: u32 = 2;
    if image.len() < 0x34 || &image[..4] != b"\x7fELF" || image[4] != 1 || image[5] != 1 {
        return Err("not a 32-bit little-endian ELF".into());
    }
    let u16_at = |at: usize| -> std::result::Result<u32, String> {
        image
            .get(at..at + 2)
            .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
            .ok_or_else(|| format!("ELF truncated at {at:#x}"))
    };
    let u32_at = |at: usize| -> std::result::Result<u32, String> {
        image
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| format!("ELF truncated at {at:#x}"))
    };
    let shoff = u32_at(0x20)? as usize;
    let shentsize = u16_at(0x2e)? as usize;
    let shnum = u16_at(0x30)? as usize;
    let mut found = None;
    for i in 0..shnum {
        let header = shoff + i * shentsize;
        let (kind, flags) = (u32_at(header + 4)?, u32_at(header + 8)?);
        let (addr, offset, size) = (
            u32_at(header + 0xc)?,
            u32_at(header + 0x10)?,
            u32_at(header + 0x14)?,
        );
        if kind != SHT_PROGBITS || flags & SHF_ALLOC == 0 {
            continue;
        }
        if address >= addr && u64::from(address) + 4 <= u64::from(addr) + u64::from(size) {
            if found.is_some() {
                return Err("more than one section holds it".into());
            }
            found = Some(offset as usize + (address - addr) as usize);
        }
    }
    let at = found.ok_or("no allocated PROGBITS section holds it")?;
    if at + 4 > image.len() {
        return Err("its section runs past the end of the file".into());
    }
    Ok(at)
}

/// Replay the shipped disc on a set of maps and hold the stack watermark to
/// `game/stack-reserve` with a 25% margin (see stack_gate.rs).
fn run_stack_gate(repository: &Path, psoxide: &Path, cue: &Path, maps: Option<&str>) -> Result<()> {
    let frontend = regression::frontend(psoxide)?;
    let catalog = stack_gate::Catalog::parse(include_str!("../../game/src/map_catalog.rs"))
        .ok_or("cannot read the map catalog")?;
    let map = fs::read_to_string(repository.join(LINK_MAP))?;
    let play_pc = stack_gate::play_pc(&map).ok_or("hl_psx::play is not in the link map")?;
    let ram_top = ram_report::ram_top(&map).ok_or("the link map assigns no RAM_BASE/RAM_SIZE")?;
    let wanted: Vec<usize> = match maps {
        None => stack_gate::DEFAULT_MAPS.to_vec(),
        Some("all") => (0..catalog.maps).collect(),
        Some(list) => list
            .split(',')
            .map(|item| item.trim().parse::<usize>())
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| format!("--maps: {error}"))?,
    };
    let out = repository.join(".hlpsx/stack");
    let menu_state =
        stack_gate::menu_state_address(&map).ok_or("MENU_STATE is not in the link map")?;
    let reserve = stack_gate::committed_reserve(repository)?;
    // `STACK_INIT` is 0x100 under the top of RAM the link assigns (psoxide.ld).
    let stack = stack_gate::MainStack {
        init: ram_top - 0x100,
        reserve,
    };
    println!("==> the title menu on this disc");
    let menu = stack_gate::menu_ready(&frontend, cue, menu_state, &out)?;
    println!(
        "title menu up at route tick {}, poll {}",
        menu.tick, menu.poll
    );
    let mut readings = Vec::new();
    for play_order in wanted {
        println!("==> stack watermark, play-order {play_order}");
        readings.push(stack_gate::measure(
            &frontend, cue, &catalog, play_pc, ram_top, stack, menu, play_order, &out,
        )?);
    }
    let bound = static_stack_bound(repository, psoxide, None)?;
    for (total, what) in bound.chains.iter().take(6) {
        println!("  call chain bound {total:>6} B  ends in {what}");
    }
    for (total, what) in bound.recursion.iter().take(6) {
        println!("  recursion bound {total:>6} B  {what}");
    }
    println!(
        "static stack bound {} B (+{} B below the top of RAM) limited by {}",
        bound.worst,
        stack_gate::MAIN_ENTRY_OFFSET,
        bound.limiter
    );
    stack_gate::check(
        &readings,
        Some(bound.worst + stack_gate::MAIN_ENTRY_OFFSET),
        reserve,
    )?;
    Ok(())
}

fn main() -> Result<()> {
    let options = parse_args();
    if options.action == Action::Pgo && options.tapes.is_empty() && options.scripts.is_empty() {
        return Err("pgo needs at least one --tape PATH or --script MAP:POLLS to profile".into());
    }
    let repository = root();
    if options.action == Action::Install {
        // The disc the last build, pack or disc action made, as it is: installing never cooks
        // or links again, so what is installed is what was gated.
        let games_dir = options
            .games_dir
            .as_deref()
            .ok_or("install requires --games-dir PATH or GAMES_DIR")?;
        let cue = repository.join("dist/hl-psx.cue");
        let map = repository.join(LINK_MAP);
        for path in [&cue, &map] {
            if !path.is_file() {
                return Err(format!(
                    "install copies the built disc and its link map, and {} is missing; run \
                     `cargo hl-build build` (or pack) first",
                    path.display()
                )
                .into());
            }
        }
        return install_disc(&cue, &map, &repository, games_dir);
    }
    if options.action == Action::Stack {
        if let Some(dis) = options.dis.as_deref() {
            return print_static_stack(
                &repository,
                dis,
                options.reserve,
                options.chains.as_deref(),
            );
        }
    }
    if options.action == Action::Ram {
        if let Some(map) = options.map.as_deref() {
            let text = fs::read_to_string(map)
                .map_err(|error| format!("read {}: {error}", map.display()))?;
            let parsed = ram_report::parse(&text);
            print!(
                "{}",
                if options.items {
                    ram_report::items(&parsed)
                } else {
                    ram_report::report(&parsed)
                }
            );
            return Ok(());
        }
    }
    // Fail before hydration, cooking, compilation or profile output retirement.
    // Both actions reuse the one retained emulator configured by its build receipt.
    if matches!(
        options.action,
        Action::Pgo | Action::Regress | Action::Stack
    ) {
        regression::frontend(&repository)?;
    }
    let needs_half_life = matches!(
        options.action,
        Action::Build | Action::Assets | Action::Models | Action::Audit | Action::Check
    );
    // Host cookers consume the same draw-surface wire types as the guest.
    // Hydrate before any action that builds those tools; the previous order
    // hydrated only immediately before the guest compile.
    let psoxide = if matches!(options.action, Action::Check | Action::Audit) {
        None
    } else {
        Some(prepare_psoxide(options.psoxide_source.as_deref())?)
    };
    if options.action == Action::Sdk {
        println!(
            "PSoXide SDK {} -> {}",
            psoxide_rev(),
            psoxide
                .as_deref()
                .expect("sdk action hydrates PSoXide")
                .display()
        );
        return Ok(());
    }
    if needs_half_life {
        let valve = resolve_half_life(options.half_life.as_deref())?;
        check_assets(&valve)?;
        if options.action == Action::Check {
            return Ok(());
        }
        if options.action == Action::Audit {
            model_audit::audit_model_residency(&repository, Some(&valve), &maps())?;
            return Ok(());
        }
        if options.action == Action::Models {
            invalidate_cook_manifest(&repository)?;
            let bins = build_host_tools(&repository)?;
            // HLPSX_ROOMS_ONLY=1 (iteration cooks after a sound-bank change): the models did
            // not change, only the rooms' slot bindings did.
            if std::env::var_os("HLPSX_ROOMS_ONLY").is_none() {
                cook_models(&repository, &valve, &bins)?;
            }
            // Script clip slots are map-local now, so a model recook must also
            // refresh the dependent room logic tokens and sparse variant index.
            cook_rooms(&repository, &valve, &bins)?;
            model_audit::audit_model_residency(&repository, Some(&valve), &maps())?;
            // HLPSX_SEAL=1 (iteration cooks, never a release): record the current tree as the
            // cook after a partial recook, so pack and pgo accept it.
            if std::env::var_os("HLPSX_SEAL").is_some() {
                write_cook_manifest(&repository, &valve, psoxide.as_deref().expect("hydrated"))?;
                return Ok(());
            }
            println!(
                "model-only cook invalidated {}; run a full `assets` cook before packing",
                cook_manifest_path(&repository).display()
            );
            return Ok(());
        }
        cook_assets(
            &repository,
            &valve,
            psoxide
                .as_deref()
                .expect("asset builds hydrate PSoXide before cooking"),
        )?;
        // The startup movie sits beside the cooked assets, outside data/ and
        // so outside the cook provenance: it shapes no cooked byte.
        if !options.no_intro {
            intro::cook(&repository, &valve)?;
        }
    }
    if options.action == Action::Assets {
        return Ok(());
    }

    if matches!(
        options.action,
        Action::Compile
            | Action::Ram
            | Action::Stack
            | Action::Pack
            | Action::Disc
            | Action::Regress
            | Action::Pgo
    ) {
        verify_cook_manifest(
            &repository,
            psoxide
                .as_deref()
                .expect("compile and pack actions hydrate PSoXide"),
        )?;
        model_audit::audit_model_residency(&repository, None, &maps())?;
    }

    let psoxide = psoxide.expect("all build actions hydrate PSoXide");
    // Only the shipping actions carry the startup movie; a gate or a
    // diagnostic build replays input from boot and meets the game first.
    INTRO_ENABLED.store(
        !options.no_intro
            && matches!(
                options.action,
                Action::Build | Action::Pack | Action::Disc | Action::Pgo
            )
            && is_shipping_build(options.features.as_deref()),
        Ordering::Relaxed,
    );
    let regression_features;
    let features = if options.action == Action::Regress {
        let mut required =
            "performance-telemetry,debug-map-boot,debug-regression-viewpoints".to_string();
        if regression::needs_weapon_gallery(options.regression_scenario.as_deref()) {
            required.push_str(",debug-weapon-gallery");
        }
        regression_features = match options.features.as_deref() {
            Some(extra) if !extra.trim().is_empty() => {
                format!("{required},{extra}")
            }
            _ => required,
        };
        Some(regression_features.as_str())
    } else {
        options.features.as_deref()
    };
    if options.action == Action::RungLink {
        return rung_link(&repository, &psoxide, features);
    }
    if options.action == Action::Pgo {
        let cue = profile_guided_pack(
            &repository,
            &psoxide,
            features,
            &options.tapes,
            &options.polls,
            &options.scripts,
        )?;
        if let Some(games_dir) = options.games_dir.as_deref() {
            install_disc(&cue, &repository.join(LINK_MAP), &repository, games_dir)?;
        }
        return Ok(());
    }
    // Regression builds carry telemetry and debug hooks, and keep core's panic
    // messages, so they are much larger than the shipping image. They link with
    // the shipped sample profile like every other build: without it the
    // instrumented image overflowed `.bss` past the IMAGE region by 25.8 KB,
    // and with it the telemetry build links with room to spare. The I-cache
    // layout is not applied to a diagnostic build.
    let exe = compile_shipped(&repository, &psoxide, features)?;
    if options.action == Action::Ram {
        let map = fs::read_to_string(repository.join(LINK_MAP))?;
        let parsed = ram_report::parse(&map);
        print!(
            "{}",
            if options.items {
                ram_report::items(&parsed)
            } else {
                ram_report::report(&parsed)
            }
        );
        return Ok(());
    }
    if options.action == Action::Compile {
        return Ok(());
    }
    let cue = pack_disc(&repository, &psoxide, &exe)?;
    if options.action == Action::Stack {
        run_stack_gate(&repository, &psoxide, &cue, options.maps.as_deref())?;
        return Ok(());
    }
    if options.action == Action::Regress {
        // The game links against the hydrated SDK copy above, while the
        // frontend runs directly from an explicit development checkout so its
        // Cargo cache survives and the matrix always exercises the user's
        // latest emulator code.
        let regression_psoxide = options
            .psoxide_source
            .as_deref()
            .unwrap_or(psoxide.as_path());
        let regression_result = regression::run_matrix(
            &repository,
            regression_psoxide,
            &cue,
            options.regression_scenario.as_deref(),
        );
        // Leave dist/ as the shipping artifact, not the instrumented test disc.
        let shipping_exe = compile_shipped(&repository, &psoxide, None)?;
        let shipping_cue = pack_disc(&repository, &psoxide, &shipping_exe)?;
        regression_result?;
        // The shipped image, not the telemetry one, is what the stack reserve covers.
        run_stack_gate(&repository, &psoxide, &shipping_cue, None)?;
        if let Some(games_dir) = options.games_dir.as_deref() {
            install_disc(&cue, &repository.join(LINK_MAP), &repository, games_dir)?;
        }
        return Ok(());
    }
    if options.action == Action::Disc {
        let games_dir = options
            .games_dir
            .ok_or("disc requires --games-dir PATH or GAMES_DIR")?;
        install_disc(&cue, &repository.join(LINK_MAP), &repository, &games_dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn tram_trace_covers_both_loads_and_keeps_single_map_windows() {
        let table = include_str!("../../game/kits.txt");
        let manifest = pgo_overlays(table, false).unwrap();
        for line in [
            "window c0a0 kit.seated kit.ride",
            "window c0a0a kit.push kit.ride",
            "window c0a0b kit.ride",
            "window tram load kit.seated kit.push kit.ride",
        ] {
            assert!(manifest.lines().any(|entry| entry == line), "{line}");
        }
        let resident = pgo_overlays(table, true).unwrap();
        assert!(resident.lines().any(|entry| entry == "window tram"));
        assert!(!resident.contains("overlay load"));
        assert!(!resident.contains("kit."));
    }

    #[test]
    fn tram_trace_rejects_aliases_across_maps() {
        let table = "c0a0a push\nc0a0b nihilanth";
        let error = pgo_overlays(table, false).unwrap_err();
        assert!(error.to_string().contains("split the PGO window"));
    }

    #[test]
    fn the_sdk_stack_geometry_is_read_from_its_linker_script() {
        let script =
            "STACK_INIT  = RAM_BASE + 0x001FFF00;\nSTACK_RESERVE = 0x8000;     /* 32 KiB */\n";
        assert_eq!(sdk_stack_geometry(script).unwrap(), (0x8000, 0x100));
        assert!(sdk_stack_geometry("STACK_RESERVE = 0x8000;").is_err());
        let hooked = "STACK_INIT  = RAM_BASE + 0x001FFF00;\nSTACK_RESERVE = DEFINED(STACK_RESERVE_OVERRIDE) ? STACK_RESERVE_OVERRIDE : 0x8000; /* default */\n";
        assert_eq!(sdk_stack_geometry(hooked).unwrap(), (0x8000, 0x100));
        let sized = "STACK_INIT  = RAM_BASE + RAM_SIZE - 0x100;\nSTACK_RESERVE = DEFINED(STACK_RESERVE_OVERRIDE) ? STACK_RESERVE_OVERRIDE : 0x8000;\n";
        assert_eq!(sdk_stack_geometry(sized).unwrap(), (0x8000, 0x100));
        // The repository's own pin has both lines.
        let ld = root().join(".psoxide/sdk/psoxide.ld");
        if let Ok(text) = fs::read_to_string(ld) {
            assert_eq!(sdk_stack_geometry(&text).unwrap(), (0x8000, 0x100));
        }
    }

    #[test]
    fn the_logic_floor_word_is_found_in_the_map_and_the_elf() {
        let map = "\
       0        0        0     1 STACK_RESERVE_OVERRIDE = 0x4c00
       0        0        0     1 RAM_SIZE_OVERRIDE = 0x1fe000
80188d54        0        0     1 RAM_BASE = 0x80000000
80188d54        0        0     1 RAM_SIZE = DEFINED(RAM_SIZE_OVERRIDE) ? RAM_SIZE_OVERRIDE : 2M
80188d54        0        0     1 STACK_INIT = RAM_BASE + RAM_SIZE - 0x100
80188d54        0        0     1 STACK_RESERVE = DEFINED(STACK_RESERVE_OVERRIDE) ? STACK_RESERVE_OVERRIDE : 0x8000
800c2008 800c2008        4     4         x.o:(.data.HLPSX_LOGIC_STACK_FLOOR)
800c2008 800c2008        4     1                 HLPSX_LOGIC_STACK_FLOOR
";
        assert_eq!(ram_report::symbol_value(map, "STACK_RESERVE"), Some(0x4c00));
        assert_eq!(
            ram_report::symbol_value(map, "STACK_INIT"),
            Some(0x801f_df00)
        );
        assert_eq!(
            map_symbol_address(map, "HLPSX_LOGIC_STACK_FLOOR"),
            Some(0x800c_2008)
        );
        // A minimal ELF32: header, 16 B of .data at file offset 0x34 for 0x800c2000, then the
        // section headers (null, .data PROGBITS|ALLOC, a .bss NOBITS over the same addresses).
        let mut image = vec![0u8; 0x34 + 16];
        image[..4].copy_from_slice(b"\x7fELF");
        image[4] = 1;
        image[5] = 1;
        let shoff = image.len() as u32;
        image[0x20..0x24].copy_from_slice(&shoff.to_le_bytes());
        image[0x2e..0x30].copy_from_slice(&40u16.to_le_bytes());
        image[0x30..0x32].copy_from_slice(&3u16.to_le_bytes());
        let section = |kind: u32, flags: u32, addr: u32, offset: u32, size: u32| {
            let mut header = vec![0u8; 40];
            for (at, value) in [
                (4, kind),
                (8, flags),
                (0xc, addr),
                (0x10, offset),
                (0x14, size),
            ] {
                header[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            header
        };
        image.extend(section(0, 0, 0, 0, 0));
        image.extend(section(1, 3, 0x800c_2000, 0x34, 16));
        image.extend(section(8, 3, 0x800c_2000, 0x44, 16));
        assert_eq!(elf32_file_offset(&image, 0x800c_2008), Ok(0x34 + 8));
        assert!(elf32_file_offset(&image, 0x800c_200e).is_err());
        assert!(elf32_file_offset(&image, 0x800d_0000).is_err());
        assert!(elf32_file_offset(&image[..0x20], 0x800c_2008).is_err());
    }

    #[test]
    fn stack_safety_needs_the_measured_depth_and_margin_and_no_free_ram() {
        let (reserve, gap) = (0x8000, 0x100);
        let need = STACK_DEEPEST_MEASURED + STACK_MARGIN;
        // The SDK's reserve alone covers it, so a link with no free RAM passes.
        assert_eq!(stack_room(0, reserve, gap), 0x7F00);
        assert!(stack_is_safe(stack_room(0, reserve, gap)));
        // The edge: room of exactly `need` is safe, one byte less is not.
        assert!(stack_is_safe(need));
        assert!(!stack_is_safe(need - 1));
        // A smaller reserve (a collect-style link) is judged on what it leaves.
        assert!(!stack_is_safe(stack_room(100, 0x4000, gap)));
        assert!(stack_is_safe(stack_room(9_000, 0x4000, gap)));
    }

    #[test]
    fn ram_budget_fails_a_shipping_link_under_the_floor_only() {
        let dir = env::temp_dir().join(format!("hl-ram-budget-{}", std::process::id()));
        fs::create_dir_all(dir.join("game")).unwrap();
        fs::write(dir.join(RAM_BUDGET), "# floor\n4096  # bytes\n").unwrap();
        // The file is read unless the override is set; tests do not set it.
        assert!(env::var_os("HLPSX_RAM_FLOOR").is_none());
        assert!(enforce_ram_budget(&dir, None, 4096).is_ok());
        let error = enforce_ram_budget(&dir, None, 4095)
            .unwrap_err()
            .to_string();
        assert!(error.contains("1 B under the 4096 B floor"), "{error}");
        assert!(enforce_ram_budget(&dir, Some(""), 0).is_err());
        // A diagnostic build is reported, not failed.
        assert!(enforce_ram_budget(&dir, Some("reference-trace"), 0).is_ok());
        fs::write(dir.join(RAM_BUDGET), "0\n").unwrap();
        assert!(enforce_ram_budget(&dir, None, 0).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shipped_free_ram_must_equal_the_ladders_figure() {
        assert!(check_free_matches("link", 125, 18_256, 18_256).is_ok());
        let error = check_free_matches("link", 125, 18_256, 16_208)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("18256") && error.contains("16208"),
            "{error}"
        );
        assert!(
            error.contains("125") && error.contains("2048 B apart"),
            "{error}"
        );
    }

    #[test]
    fn collect_stack_floor_is_the_measured_depth_plus_its_margin() {
        assert!(PGO_COLLECT_STACK_MIN >= PGO_COLLECT_STACK_DEEPEST + PGO_COLLECT_STACK_MARGIN);
        assert!(PGO_COLLECT_STACK_MIN < PGO_COLLECT_STACK_DEEPEST + PGO_COLLECT_STACK_MARGIN + 256);
        assert_eq!(PGO_COLLECT_STACK_MIN % 256, 0);
        assert_eq!(PGO_COLLECT_STACK_MIN, 0x4E00);
        assert!(PGO_COLLECT_STACK_MIN < PGO_COLLECT_STACK_RESERVE);
    }

    #[test]
    fn overflowed_by_reads_the_linker_message() {
        let error = "compile hl-psx for PlayStation failed with exit status: 101: = note: rust-lld: error: section '.bss' will not fit in region 'IMAGE': overflowed by 192 bytes";
        assert_eq!(overflowed_by(error), Some(192));
        assert_eq!(overflowed_by("some other failure"), None);
    }

    #[test]
    fn psoxide_pin_has_one_manifest_source_of_truth() {
        let rev = psoxide_rev();
        assert_eq!(rev.len(), 40);
        assert!(rev.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn only_shipping_builds_abort_without_panic_messages() {
        assert!(is_shipping_build(None));
        assert!(is_shipping_build(Some("")));
        assert!(is_shipping_build(Some("warp-probe")));
        assert!(!is_shipping_build(Some("reference-trace")));
        assert!(!is_shipping_build(Some(
            "performance-telemetry, debug-map-boot"
        )));
        assert!(!is_shipping_build(Some("warp-probe,seam-census")));
    }

    #[test]
    fn local_profiler_edits_must_reconstruct_the_original_cook() {
        let root = std::env::temp_dir().join(format!(
            "hl-profiler-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let source = format!("local:{}", root.display());
        let tool = root.join("tools/psoxide-pgo/src/main.rs");
        fs::create_dir_all(tool.parent().unwrap()).unwrap();
        fs::write(&tool, b"before").unwrap();
        let input = root.join("Cargo.lock");
        fs::write(&input, b"original").unwrap();
        git_output(&root, &["init", "-q"]).unwrap();
        let record = || {
            git_output(&root, &["add", "."]).unwrap();
            String::from_utf8(git_output(&root, &["write-tree"]).unwrap())
                .unwrap()
                .trim()
                .to_owned()
        };
        let before = record();
        let expected = psoxide_tree_digest(&root).unwrap();
        fs::write(&tool, b"after").unwrap();
        let after = record();
        let matches =
            |rev: &str| profiler_only_change(&root, &source, &before, rev, &expected).unwrap();
        assert!(matches(&after));
        assert!(!matches(&before));
        assert!(!matches("tree:unknown"));
        assert!(!profiler_only_change(&root, "git:pin", &before, &after, &expected).unwrap());
        fs::write(&tool, b"dirty").unwrap();
        assert!(!matches(&after));
        fs::write(&tool, b"after").unwrap();
        fs::write(&input, b"dependency changed").unwrap();
        assert!(!matches(&after));
        assert!(!matches(&record()));
        fs::write(input, b"original").unwrap();
        fs::write(root.join("tools/psoxide-pgo/src/new.rs"), b"new").unwrap();
        assert!(!matches(&after));
        assert!(profiler_only_change(&root, &source, &before, &record(), &expected).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tree_digest_is_ordered_and_detects_content_changes() {
        let root = std::env::temp_dir().join(format!(
            "hl-psx-provenance-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::write(root.join("z.bin"), b"last").unwrap();
        fs::write(root.join("nested/a.bin"), b"first").unwrap();
        let before = tree_digest(&root, None).unwrap();
        assert_eq!(before, tree_digest(&root, None).unwrap());
        fs::write(root.join("nested/a.bin"), b"changed").unwrap();
        assert_ne!(before, tree_digest(&root, None).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cook_inputs_digest_follows_the_cooker_and_ignores_game_code() {
        let root = std::env::temp_dir().join(format!(
            "hl-psx-cook-inputs-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = fs::remove_dir_all(&root);
        for dir in COOK_INPUT_ROOTS {
            fs::create_dir_all(root.join(dir).join("src")).unwrap();
            fs::write(root.join(dir).join("src/lib.rs"), b"cooker").unwrap();
        }
        for dir in ["host/hl-build", "game/src", ".cargo"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for file in COOK_INPUT_FILES {
            fs::write(root.join(file), b"input").unwrap();
        }
        fs::write(root.join("game/src/main.rs"), b"game").unwrap();
        fs::write(root.join("host/hl-build/main.rs"), b"driver").unwrap();
        let before = cook_inputs_digest(&root).unwrap();
        // Game code and the driver never change cooked bytes.
        fs::write(root.join("game/src/main.rs"), b"game, edited").unwrap();
        fs::write(root.join("host/hl-build/main.rs"), b"driver, edited").unwrap();
        assert_eq!(before, cook_inputs_digest(&root).unwrap());
        // A cooker edit, or a game file the cooker includes, does.
        fs::write(root.join("host/hl-content/src/lib.rs"), b"cooker, edited").unwrap();
        let edited = cook_inputs_digest(&root).unwrap();
        assert_ne!(before, edited);
        fs::write(root.join("game/src/weaponbox.rs"), b"input, edited").unwrap();
        assert_ne!(edited, cook_inputs_digest(&root).unwrap());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cooked_tree_digest_excludes_only_its_provenance_file() {
        let root = std::env::temp_dir().join(format!(
            "hl-psx-cooked-provenance-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("room.psxc"), b"room").unwrap();
        fs::write(root.join(".hlpsx-cook.json"), b"one").unwrap();
        let first = tree_digest(&root, Some(Path::new(".hlpsx-cook.json"))).unwrap();
        fs::write(root.join(".hlpsx-cook.json"), b"two").unwrap();
        assert_eq!(
            first,
            tree_digest(&root, Some(Path::new(".hlpsx-cook.json"))).unwrap()
        );
        fs::write(root.join("room.psxc"), b"changed").unwrap();
        assert_ne!(
            first,
            tree_digest(&root, Some(Path::new(".hlpsx-cook.json"))).unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn campaign_registry_is_complete_and_unique() {
        let maps = maps();
        assert_eq!(maps.len(), 103);
        assert_eq!(maps.iter().copied().collect::<HashSet<_>>().len(), 103);
        assert_eq!(maps.first(), Some(&"c0a0"));
        assert_eq!(maps.get(95), Some(&"c5a1"));
        assert_eq!(maps.get(96), Some(&"t0a0"));
        assert_eq!(maps.last(), Some(&"t0a0d"));
    }

    #[test]
    fn subdivision_report_requires_every_map_in_campaign_order() {
        let temp = std::env::temp_dir().join(format!(
            "hl-psx-subdivision-report-{}-{}.csv",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let header = (0..41)
            .map(|index| format!("h{index}"))
            .collect::<Vec<_>>()
            .join(",");
        let row = |index: usize, map: &str| {
            let mut columns = vec![index.to_string(), map.to_string()];
            columns.extend((2..41).map(|_| "0".to_string()));
            columns[4] = "10".to_string();
            columns[6] = "5".to_string();
            columns[8] = "12".to_string();
            columns[40] = "3".to_string();
            columns[21] = "1".to_string();
            columns[22] = "1".to_string();
            for column in &mut columns[26..40] {
                *column = "1".to_string();
            }
            columns.join(",")
        };
        fs::write(
            &temp,
            format!("{header}\n{}\n{}\n", row(0, "a"), row(1, "b")),
        )
        .unwrap();
        assert!(validate_world_subdivision_report(&temp, &["a", "b"]).is_ok());
        let first = row(0, "a");
        let mut bad = first.split(',').collect::<Vec<_>>();
        bad[40] = "2";
        fs::write(
            &temp,
            format!("{header}\n{}\n{}\n", bad.join(","), row(1, "b")),
        )
        .unwrap();
        assert!(validate_world_subdivision_report(&temp, &["a", "b"]).is_err());
        fs::write(
            &temp,
            format!("{header}\n{}\n{}\n", row(0, "a"), row(1, "b")),
        )
        .unwrap();
        assert!(validate_world_subdivision_report(&temp, &["b", "a"]).is_err());
        assert!(validate_world_subdivision_report(&temp, &["a"]).is_err());
        fs::remove_file(temp).unwrap();
    }

    #[test]
    fn entity_coverage_report_rejects_unknown_or_missing_maps() {
        let temp = std::env::temp_dir().join(format!(
            "hl-psx-entity-coverage-{}-{}.csv",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        fs::write(
            &temp,
            "map,classname,count,status\na,worldspawn,1,runtime\nb,func_door,2,runtime\n",
        )
        .unwrap();
        assert!(validate_entity_coverage_report(&temp, &["a", "b"]).is_ok());
        assert!(validate_entity_coverage_report(&temp, &["a"]).is_err());
        fs::write(
            &temp,
            "map,classname,count,status\na,new_entity,1,unknown\n",
        )
        .unwrap();
        assert!(validate_entity_coverage_report(&temp, &["a"]).is_err());
        fs::remove_file(temp).unwrap();
    }

    #[test]
    fn pack_compression_requires_a_sector_saving() {
        let raw = vec![0x5a; 1024];
        let (stored, outcome) = encode_world_pack_chunk(&raw, None);
        assert_eq!(outcome, CompressionOutcome::NoSectorGain);
        assert_eq!(stored, raw);
    }

    #[test]
    fn packed_chunk_round_trips_through_the_guest_decoder() {
        let raw = (0..8192).map(|i| (i % 23) as u8).collect::<Vec<_>>();
        let (stored, outcome) = encode_world_pack_chunk(&raw, None);
        assert_eq!(outcome, CompressionOutcome::Compressed);
        assert!(stored.len().div_ceil(WORLD_PACK_SECTOR_BYTES) < 4);
        let mut decoded = vec![0u8; raw.len() + stored.len()];
        decoded[..stored.len()].copy_from_slice(&stored);
        assert_eq!(
            psx_pack::decompress_hlzc_in_place(&mut decoded, stored.len()),
            Some(raw.len())
        );
        assert_eq!(&decoded[..raw.len()], raw.as_slice());
    }

    #[test]
    fn pack_compression_requires_sectors_that_pay_for_the_decode() {
        // 64 KiB of noise then 4 KiB of zeros: the frame saves a sector, but
        // decoding 68 KiB takes longer than reading one sector.
        let mut seed = 1u32;
        let mut raw = (0..65536)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect::<Vec<_>>();
        raw.extend(std::iter::repeat_n(0u8, 4096));
        let block = hl_lz4hc::compress_hc(&raw);
        assert!(
            (block.len() + 8).div_ceil(WORLD_PACK_SECTOR_BYTES)
                < raw.len().div_ceil(WORLD_PACK_SECTOR_BYTES)
        );
        let (stored, outcome) = encode_world_pack_chunk(&raw, None);
        assert_eq!(outcome, CompressionOutcome::NoSectorGain);
        assert_eq!(stored, raw);
    }

    #[test]
    fn model_chunk_falls_back_when_exact_raw_capacity_cannot_decode() {
        let raw = (0..8192).map(|i| (i % 23) as u8).collect::<Vec<_>>();
        let (stored, outcome) = encode_world_pack_chunk(&raw, Some(raw.len()));
        assert_eq!(outcome, CompressionOutcome::UnsafeInPlace);
        assert_eq!(stored, raw);
    }

    #[test]
    fn install_disc_writes_the_library_name_a_record_and_clears_the_flat_pair() {
        let scratch = env::temp_dir().join(format!("hl-install-{}", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        let (dist, library) = (scratch.join("dist"), scratch.join("library"));
        fs::create_dir_all(&dist).unwrap();
        fs::create_dir_all(&library).unwrap();
        fs::write(dist.join("hl-psx.bin"), b"disc").unwrap();
        fs::write(dist.join("hl-psx.cue"), "FILE \"hl-psx.bin\" BINARY\n").unwrap();
        fs::write(library.join("hl-psx.bin"), b"disc").unwrap();
        fs::write(library.join("hl-psx.cue"), "FILE \"hl-psx.bin\" BINARY\n").unwrap();
        // A checkout that cooked the intro: its record reaches the provenance.
        let cooked = scratch.join("checkout");
        fs::create_dir_all(intro::dir(&cooked)).unwrap();
        fs::write(
            intro::dir(&cooked).join("cook-record.json"),
            br#"{"ffmpeg": "ffmpeg version 8.0.1"}"#,
        )
        .unwrap();
        let map = scratch.join("hl-psx.map");
        fs::write(&map, b"VMA LMA Size Align Out In Symbol\n").unwrap();
        install_disc(&dist.join("hl-psx.cue"), &map, &cooked, &library).unwrap();
        let mut names: Vec<_> = fs::read_dir(&library)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "Half-Life (hl-psx).bin",
                "Half-Life (hl-psx).cue",
                "Half-Life (hl-psx).map",
                "Half-Life (hl-psx).provenance.json",
            ]
        );
        let record: serde_json::Value = serde_json::from_slice(
            &fs::read(library.join("Half-Life (hl-psx).provenance.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(record["source"]["repository"], GAME_REPOSITORY);
        assert_eq!(record["artifacts"]["bin"]["bytes"], 4);
        assert_eq!(record["intro_cook"]["ffmpeg"], "ffmpeg version 8.0.1");
        assert_eq!(
            fs::read(library.join("Half-Life (hl-psx).map")).unwrap(),
            fs::read(&map).unwrap()
        );
        fs::remove_dir_all(&scratch).unwrap();
    }

    #[test]
    fn the_root_directory_size_is_read_from_the_volume_descriptor() {
        let mut image = vec![0u8; 17 * 2352 + 24 + 2048];
        let at = 16 * 2352 + 24;
        assert_eq!(root_directory_bytes(&image), None);
        image[at + 1..at + 6].copy_from_slice(b"CD001");
        image[at + 166..at + 170].copy_from_slice(&2048u32.to_le_bytes());
        assert_eq!(root_directory_bytes(&image), Some(2048));
        image[at + 166..at + 170].copy_from_slice(&4096u32.to_le_bytes());
        assert_eq!(root_directory_bytes(&image), Some(4096));
    }
}
