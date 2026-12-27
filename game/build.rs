//! Inject PSoXide's PSX linker script into the final link. The root Rust build
//! driver hydrates the pinned SDK source under `.psoxide`; `PSOXIDE`
//! remains an explicit override for development and diagnostics.

use std::{collections::HashSet, env, fs, path::PathBuf};
mod logic_budget;
#[allow(dead_code)]
#[path = "src/projectile_state.rs"]
mod projectile_state;
use logic_budget::LogicBudget;

// The difficulty contract and the skill.cfg reader are shared with the host
// parity test; this script includes them by path (it cannot depend on the
// `no_std` crate for the host).
#[allow(dead_code)]
#[path = "../shared/hl-format/src/anim_event.rs"]
mod anim_event;
#[allow(dead_code)]
#[path = "../shared/hl-format/src/hitgroup.rs"]
mod hitgroup;
#[allow(dead_code)]
#[path = "../shared/kits.rs"]
mod kits;
#[allow(dead_code)]
#[path = "../shared/hl-format/src/room_budget.rs"]
mod room_budget;
#[allow(dead_code)]
#[path = "../shared/hl-format/src/skill.rs"]
mod skill;
#[path = "../shared/hl-format/src/skill_cfg.rs"]
mod skill_cfg;
#[allow(dead_code)]
#[path = "../shared/hl-format/src/voice_window.rs"]
mod voice_window;

const FALLBACK_MAP_WORDS: usize = 255_000;
const FALLBACK_MAX_VERTS: usize = 12_288;
const FALLBACK_MAX_FACES: usize = 6144;
const FALLBACK_MAX_FACE_GROUPS: usize = 2848;
const FALLBACK_MAX_PVS_FACES: usize = 6144 - 64;
const FALLBACK_MAX_PVS_GROUPS: usize = 2848 - 32;
const FALLBACK_MAX_LEAVES: usize = 8192;
const FALLBACK_MAX_ENTS: usize = 192;
const FALLBACK_MAX_TEX_SLOTS: usize = 256;
const FALLBACK_MODEL_WORDS: usize = 24_576;
/// Bytes at the world arena's start kept for the title menu overlay
/// (whole sectors; the link asserts the overlay fits).
/// The options reader and restore code now run here too. One more
/// sector moves the art within the idle world arena without growing it.
/// The menu's own text (hints, credits, screen titles) lives here too now
/// instead of in resident .rodata, and its typography code with it: two
/// sectors more, read once per menu entry.
const MENU_OVERLAY_BYTES: usize = 0x5800;
/// Bytes at the top of RAM, under the 256 B handoff block at 0x801FFF00, that the resident scene
/// core's window takes: psx-scene-abi's CORE_WINDOW (0x801FDF00..0x801FFF00).
const CORE_WINDOW: u32 = 0x2000;
const FALLBACK_PACK_CACHE_ENTRIES: usize = 512;
const MODEL_INDEX_VERTEX_LIMIT: usize = 1024;
// MODEL_BUF must hold a whole per-map model set (the fixed viewmodel reserve,
// every resident NPC/enemy frame section, and one whole incoming HMRG chunk),
// not just the largest individual asset. The per-map streamer drops whole
// types if this arena, the face pools, or the texture slots overflow.
// Audited against the worst per-map and carry-first transition streaming peak
// by the Rust root builder (`host/hl-build/model_audit.rs`):
// HMD8 actors store one bone-local mesh plus packed baked bone palettes. The
// complete 103-map + 237-transition simulation currently peaks at 55,636 words
// on the c4a1c -> c4a1b carry path. Reserve 61,376 words, leaving a 22,960 B
// guard while returning obsolete HMD6-era headroom to PS1 RAM. The
// audit runs after asset/model cooks and fails before a growing model can hide
// an actor on hardware.
// The map/model audit mirrors this cap and rejects any future campaign recook
// that outgrows it.
// Full-campaign recook peaks at 56,206 words (c1a2b). Keeping 56,960 leaves
// 3,016 bytes of measured model-stream slack while returning another 2,048
// bytes to the executable/linker budget for the debug menus. `cargo run --
// audit` re-measures the peak and fails before a growing model can hide an
// actor on hardware, so this floor is only ever as safe as that run.
//
// The pool is the live viewmodel's reserve at its head plus this NPC share.
// The NPC share is the historical 55,936-word floor minus the 20,224-word
// viewmodel reserve it used to include; the viewmodel reserve itself is now
// sized from the cooked viewmodels (see `viewmodel_pool_words`), so the NPC
// budget of every map is unchanged by it.
//
// HMA1 animation tracks shrank the resident actors: on c857f9b the audit's
// model peak is 33,969 of 54,022 pool words (80,212 B slack) and the binding
// limit is the weapon cache, whose arena tail keeps 28,428 B spare at c2a4e.
// 4,096 words (16 KiB) go back to the executable, leaving about 12 KB of
// weapon-cache margin; both audits re-check this on every cook.
//
// 2,030 words (8,120 B) went back to the executable when the weapon cache's
// own guard of the same size was removed (main.rs VM_TAIL_GUARD_WORDS): the
// cache-ready test and the actor packet stream both measure from the arena
// end, so shrinking the two together leaves every map's tail unchanged.
//
// 2,560 words (10,240 B) went back to the executable when the actor animation
// tracks stopped using tolerances finer than 0.5 (host/hl-bsp
// HMA1_NPC_MIN_TOLERANCE): that took 10,552 B out of c2a4e's resident models,
// the map whose weapon-cache tail sets this pool, and leaves its audited margin
// at 1,412 B (it was 1,364 B before the floor).
//
// 400 words (1,600 B) went back when the cooker stopped writing unreferenced
// vertices (host/hl-bsp): that shrank the largest room and c2a4e's room by
// 7,056 B and 7,680 B, which lifted c2a4e's audited margin to 2,036 B and left
// 436 B of it after this step.
//
// 2,500 words (10,000 B) went back to the executable for the monster work of
// 2026-10-16. The authored HECU grenade clips added 16 poses to every hgrunt
// variant; the cooker now gives a map whose marines are all corpses (c5a1)
// one pose in every slot but the dead one (host/hl-build model_variants), which
// returned the room the clips took. The weapon-cache audit still keeps its
// margin on the smaller pool; it re-checks this on every cook.
// 160 more words (640 B) went to the executable for the Unforeseen Consequences
// monster work of 2026-11-27, 512 more (2,048 B) for the level-change
// residency and the rest of that work, and 48 more (192 B) to keep the RAM
// floor with the arm beams, spit and gibs; the tightest map (c4a1b) keeps
// about 400 B.
const NPC_MODEL_POOL_WORDS: usize = 20_334;
// Viewmodel reserve when no cooked viewmodels exist yet (a fresh checkout).
const FALLBACK_VM_POOL_WORDS: usize = 20_224;
const FALLBACK_VM_GEOM_WORDS: usize = 15_800;
// game/src/main.rs MAX_WEAPON_TRIS: one sort record and one index word per
// authored viewmodel triangle live at the top of the viewmodel reserve.
const VIEWMODEL_SORT_TRIS: usize = 1152;
// Most of a merged chunk that may lie under that scratch. The weapon tail
// cache copies this suffix out before steady rendering overwrites it
// (main.rs VM_TAIL_BACKUP_WORDS), so every word of it is paid again in the
// arena tail of every map. 6 KB keeps the campaign's tightest weapon-cache
// map (c2a4e) inside its audited margin.
const VIEWMODEL_BACKUP_BUDGET_WORDS: usize = 1536;

/// Words of MODEL_BUF's head reserved for the one live viewmodel (main.rs
/// VM_POOL_WORDS). A selected weapon's merged chunk stages at word zero, and
/// its geometry (after the two-word HMRG header) must end below the
/// projected-vertex and sort scratch that occupies the top of the reserve;
/// only the chunk's texture tail may run under the scratch, by at most the
/// backup budget. Every bound comes from the cooked chunks, so the reserve
/// follows the viewmodel cook instead of the fixed 81 KB the static-pose path
/// needed. host/hl-build/model_audit.rs `viewmodel_pool_words` mirrors this.
fn viewmodel_pool_words(
    max_chunk_words: usize,
    max_geom_words: usize,
    model_verts: usize,
) -> usize {
    let scratch = model_verts + model_verts.div_ceil(2) + 2 * VIEWMODEL_SORT_TRIS;
    let geometry_bound = 2 + max_geom_words + scratch;
    let chunk_bound = (max_chunk_words + scratch).saturating_sub(VIEWMODEL_BACKUP_BUDGET_WORDS);
    round_up(geometry_bound.max(chunk_bound).max(max_chunk_words), 64)
}

/// Parse one optional three-component diagnostic vector from the build
/// environment.  These values are intentionally build-time only: semantic
/// replay discs can start from the same declared GoldSrc checkpoint without
/// adding a parser, strings, or state to the shipping executable.
fn diagnostic_vec3(name: &str) -> Option<[f64; 3]> {
    println!("cargo:rerun-if-env-changed={name}");
    let raw = std::env::var(name).ok()?;
    let values = raw
        .split_whitespace()
        .map(|value| {
            value
                .parse::<f64>()
                .unwrap_or_else(|_| panic!("{name} contains non-numeric value {value:?}"))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        values.len(),
        3,
        "{name} must contain exactly three whitespace-separated numbers"
    );
    assert!(
        values
            .iter()
            .all(|value| value.is_finite() && value.abs() <= 1_000_000.0),
        "{name} values must be finite and within +/-1,000,000"
    );
    Some([values[0], values[1], values[2]])
}

fn diagnostic_i32(value: f64, name: &str) -> i32 {
    let rounded = value.round();
    assert!(
        rounded >= i32::MIN as f64 && rounded <= i32::MAX as f64,
        "{name} is outside i32 range"
    );
    rounded as i32
}

/// Emit the optional semantic-replay checkpoint in PSX world/view units.
/// Input is deliberately the same canonical convention as the GoldSrc runner:
/// origin is HL `(x,y,z)` and angles are degrees `(pitch,yaw,roll)`.
fn write_reference_checkpoint(out_dir: &std::path::Path) {
    let origin_hl = diagnostic_vec3("HLPSX_INITIAL_ORIGIN");
    let angles_hl = diagnostic_vec3("HLPSX_INITIAL_ANGLES");
    println!("cargo:rerun-if-env-changed=HLPSX_INITIAL_HEALTH");
    let initial_health = std::env::var("HLPSX_INITIAL_HEALTH").ok().map(|raw| {
        raw.parse::<u16>()
            .expect("HLPSX_INITIAL_HEALTH must be an unsigned 16-bit integer")
    });

    let origin_psx = origin_hl.map(|value| {
        // Cook/runtime world convention is [HL x, HL z, HL y].
        [
            diagnostic_i32(value[0], "HLPSX_INITIAL_ORIGIN x"),
            diagnostic_i32(value[2], "HLPSX_INITIAL_ORIGIN z"),
            diagnostic_i32(value[1], "HLPSX_INITIAL_ORIGIN y"),
        ]
    });
    let (yaw_psx, pitch_psx) = if let Some(value) = angles_hl {
        assert!(
            value[2].abs() < 1.0e-9,
            "HLPSX_INITIAL_ANGLES roll is unsupported; expected zero"
        );
        // HL yaw 0 points +X and yaw 90 points +Y. After [x,z,y], runtime
        // yaw 0 points +world Z, hence 90-yaw. Semantic pitch has the opposite
        // sign on the two sides (positive input subtracts Gold pitch but adds
        // runtime pitch).
        let yaw = diagnostic_i32((90.0 - value[1]) * 4096.0 / 360.0, "initial yaw").rem_euclid(4096)
            as u16;
        let pitch = diagnostic_i32(-value[0] * 4096.0 / 360.0, "initial pitch");
        assert!(
            pitch >= i16::MIN as i32 && pitch <= i16::MAX as i32,
            "initial pitch is outside i16 range"
        );
        (Some(yaw), Some(pitch as i16))
    } else {
        (None, None)
    };

    if origin_psx.is_some() || angles_hl.is_some() || initial_health.is_some() {
        assert!(
            std::env::var_os("CARGO_FEATURE_SEMANTIC_INPUT").is_some(),
            "HLPSX_INITIAL_ORIGIN/ANGLES/HEALTH are diagnostic-only and require --features semantic-input"
        );
    }
    // HLPSX_DBG_CAM pins the camera to "x y z yaw pitch" in RAW runtime
    // units: exactly the numbers the on-screen debug-stats pose lines show,
    // so a photo of real hardware reproduces the same view here with no
    // convention conversion. Unset emits None and compiles out entirely.
    println!("cargo:rerun-if-env-changed=HLPSX_DBG_CAM");
    let dbg_cam = std::env::var("HLPSX_DBG_CAM").ok().map(|raw| {
        let values = raw
            .split_whitespace()
            .map(|value| {
                value
                    .parse::<i32>()
                    .unwrap_or_else(|_| panic!("HLPSX_DBG_CAM contains non-integer {value:?}"))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            values.len(),
            5,
            "HLPSX_DBG_CAM must be five integers: x y z yaw pitch"
        );
        let yaw = values[3].rem_euclid(4096) as u16;
        let pitch = i16::try_from(values[4]).expect("HLPSX_DBG_CAM pitch is outside i16 range");
        ([values[0], values[1], values[2]], yaw, pitch)
    });
    let generated = format!(
        "pub const INITIAL_ORIGIN: Option<[i32; 3]> = {origin_psx:?};\n\
         pub const INITIAL_HEALTH: Option<u16> = {initial_health:?};\n\
         pub const INITIAL_YAW: Option<u16> = {yaw_psx:?};\n\
         pub const INITIAL_PITCH: Option<i16> = {pitch_psx:?};\n\
         pub const DBG_CAM_OVERRIDE: Option<([i32; 3], u16, i16)> = {dbg_cam:?};\n"
    );
    fs::write(out_dir.join("reference_checkpoint.rs"), generated)
        .expect("write generated reference checkpoint");
}

// Room face section, as `hl_format::map` defines it: 12-byte face records
// from the next 4-byte boundary after the face groups, then the 8-byte wide
// bounds records; the header's face count word holds the face count in its low
// half and the wide count in its high half.
const FACE_RECORD_SIZE: usize = 12;
const WIDE_FACE_BOUNDS_RECORD_SIZE: usize = 8;

fn align4_offset(offset: usize) -> usize {
    (offset + 3) & !3
}

fn face_count(word: u32) -> usize {
    (word & 0xffff) as usize
}

fn faces_section_size(word: u32) -> usize {
    face_count(word) * FACE_RECORD_SIZE + (word >> 16) as usize * WIDE_FACE_BOUNDS_RECORD_SIZE
}

// Room plane section, as `hl_format::map` defines it: the axial planes' i32
// distances, then the 10-byte generic records; the count word holds the
// generic count low and the axial count high. A plane reference is
// `tag[15:14] | index[13:0]`, tag 0 generic, 1..3 the axial +X/+Y/+Z.
fn planes_section_size(word: u32) -> usize {
    (word & 0xffff) as usize * 10 + (word >> 16) as usize * 4
}

// Room entity and logic records, as `hl_format::map` defines them: 36-byte
// entity records whose vectors are i16 triples (a move that does not fit sits
// in a table of i32 triples after the records, flagged in the kind word, its
// index in move[0]); the entity count word holds the wide count high. Logic
// records are 46 bytes after a 12-byte section header.
const ENTITY_RECORD_SIZE: usize = 36;
const ENTITY_KIND_WIDE_MOVE: u16 = 0x0080;
const ENTITY_ORIGIN_OFFSET: usize = 12;
const ENTITY_MOVE_OFFSET: usize = 18;
const ENTITY_CENTER_OFFSET: usize = 24;
const LOGIC_SECTION_HEADER_SIZE: usize = 12;
const LOGIC_RECORD_SIZE: usize = 46;
const LOGIC_WIDE_RECORD_SIZE: usize = 36;

fn vec3_i16(d: &[u8], o: usize) -> Option<[i32; 3]> {
    Some([
        rd_u16(d, o)? as i16 as i32,
        rd_u16(d, o + 2)? as i16 as i32,
        rd_u16(d, o + 4)? as i16 as i32,
    ])
}

fn entity_move(d: &[u8], ents_off: usize, n_ents: usize, ei: usize) -> Option<[i32; 3]> {
    let o = ents_off + ei * ENTITY_RECORD_SIZE;
    if rd_u16(d, o + 2)? & ENTITY_KIND_WIDE_MOVE == 0 {
        return vec3_i16(d, o + ENTITY_MOVE_OFFSET);
    }
    let wide = rd_u16(d, o + ENTITY_MOVE_OFFSET)? as usize;
    vec3_i32(d, ents_off + n_ents * ENTITY_RECORD_SIZE + wide * 12)
}

fn rd_u32(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *d.get(o)?,
        *d.get(o + 1)?,
        *d.get(o + 2)?,
        *d.get(o + 3)?,
    ]))
}

fn rd_u16(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]))
}

fn rd_i32(d: &[u8], o: usize) -> Option<i32> {
    Some(rd_u32(d, o)? as i32)
}

fn vec3_i32(d: &[u8], o: usize) -> Option<[i32; 3]> {
    Some([rd_i32(d, o)?, rd_i32(d, o + 4)?, rd_i32(d, o + 8)?])
}

fn cooked_line_clear(data: &[u8], p1: [i32; 3], p2: [i32; 3]) -> bool {
    fn recurse(
        data: &[u8],
        planes: (usize, usize),
        nodes: usize,
        n_nodes: usize,
        node: i32,
        p1: [i32; 3],
        p2: [i32; 3],
        depth: u8,
    ) -> bool {
        if depth > 120 {
            return false;
        }
        if node < 0 {
            return (-node - 1) != 0; // leaf zero is the shared solid leaf
        }
        let node = node as usize;
        if node >= n_nodes {
            return false;
        }
        let no = nodes + node * 6;
        let Some(plane) = rd_u16(data, no).map(usize::from) else {
            return false;
        };
        let (tag, index) = (plane >> 14, plane & 0x3fff);
        let plane = if tag != 0 {
            let mut n = [0; 3];
            n[tag - 1] = 1 << 14;
            rd_i32(data, planes.0 + index * 4).map(|dist| (n, dist))
        } else {
            let po = planes.1 + index * 10;
            (|| {
                Some((
                    [
                        rd_u16(data, po)? as i16 as i32,
                        rd_u16(data, po + 2)? as i16 as i32,
                        rd_u16(data, po + 4)? as i16 as i32,
                    ],
                    rd_i32(data, po + 6)?,
                ))
            })()
        };
        let Some((n, dist)) = plane else {
            return false;
        };
        let side = |p: [i32; 3]| {
            (((n[0] as i64 * p[0] as i64)
                + (n[1] as i64 * p[1] as i64)
                + (n[2] as i64 * p[2] as i64))
                >> 7) as i32
                - dist
        };
        let t1 = side(p1);
        let t2 = side(p2);
        let c0 = rd_u16(data, no + 2).unwrap_or(0) as i16 as i32;
        let c1 = rd_u16(data, no + 4).unwrap_or(0) as i16 as i32;
        if t1 >= 0 && t2 >= 0 {
            return recurse(data, planes, nodes, n_nodes, c0, p1, p2, depth + 1);
        }
        if t1 < 0 && t2 < 0 {
            return recurse(data, planes, nodes, n_nodes, c1, p1, p2, depth + 1);
        }
        let denom = t1 as i64 - t2 as i64;
        let frac = if denom == 0 {
            0
        } else {
            ((t1 as i64 * 4096) / denom).clamp(0, 4096) as i32
        };
        let mid = [
            p1[0] + (((p2[0] - p1[0]) * frac) >> 12),
            p1[1] + (((p2[1] - p1[1]) * frac) >> 12),
            p1[2] + (((p2[2] - p1[2]) * frac) >> 12),
        ];
        let (near, far) = if t1 < 0 { (c1, c0) } else { (c0, c1) };
        recurse(data, planes, nodes, n_nodes, near, p1, mid, depth + 1)
            && recurse(data, planes, nodes, n_nodes, far, mid, p2, depth + 1)
    }

    let Some(bsp) = rd_u32(data, 20).map(|v| v as usize) else {
        return false;
    };
    let plane_counts = rd_u32(data, bsp).unwrap_or(0);
    let n_groups = rd_u32(data, bsp + 4).unwrap_or(0) as usize;
    let n_nodes = rd_u32(data, bsp + 8).unwrap_or(0) as usize;
    let face_counts = rd_u32(data, 16).unwrap_or(0);
    let axial = bsp + 24;
    let planes = (axial, axial + (plane_counts >> 16) as usize * 4);
    let nodes = align4_offset(axial + planes_section_size(plane_counts) + n_groups * 2)
        + faces_section_size(face_counts);
    n_nodes > 0 && recurse(data, planes, nodes, n_nodes, 0, p1, p2, 0)
}

/// Derive the headless subject cameras from cooked runtime data on the host.
/// The PS1 only receives the tiny poses; none of this search/parser code
/// or the original Steam coordinates enters the executable.
fn regression_viewpoint(repo_root: &std::path::Path, map_index: usize) -> ([i32; 3], u16, i16) {
    if map_index == 97 {
        // Hazard Course ordering repro from the audited GoldSrc camera:
        // setpos -150 250 204; setang 12 90 0. Runtime coordinates are
        // [Gold X, Gold Z, Gold Y], yaw is (90-HL yaw), and pitch is Q0.12.
        return ([-150, 204, 250], 0, 137);
    }
    let path = repo_root
        .join("data/rooms")
        .join(format!("room_{}.psxc", map_index * 2));
    let data = fs::read(&path).unwrap_or_default();
    let clip_off = rd_u32(&data, 24).unwrap_or(0) as usize;
    let ent_off = rd_u32(&data, 28).unwrap_or(0) as usize;
    let prop_off = rd_u32(&data, 36).unwrap_or(0) as usize;
    let nav_off = rd_u32(&data, 44).unwrap_or(0) as usize;
    let logic_off = rd_u32(&data, 48).unwrap_or(0) as usize;
    let spawn = vec3_i32(&data, clip_off + 16).unwrap_or([0; 3]);
    if matches!(map_index, 6 | 9 | 11) {
        let spawn_yaw = rd_i32(&data, clip_off + 28).unwrap_or(0).rem_euclid(4096) as u16;
        return (spawn, spawn_yaw, 0);
    }
    let mut target = None;
    let mut direct_pos = None;
    let mut fan_axis = None;
    let mut beam_segment = None;

    let n_models = rd_u32(&data, ent_off).unwrap_or(0) as usize;
    let n_ents_off = ent_off + 4 + n_models * 8;
    let n_ents = rd_u16(&data, n_ents_off).unwrap_or(0) as usize;
    let ents_off = n_ents_off + 4;
    let kind_of = |o: usize| rd_u16(&data, o + 2).unwrap_or(0) & 0xff & !ENTITY_KIND_WIDE_MOVE;
    if map_index == 18 {
        for ei in 0..n_ents {
            let o = ents_off + ei * ENTITY_RECORD_SIZE;
            if kind_of(o) == 5 {
                let origin = vec3_i16(&data, o + ENTITY_ORIGIN_OFFSET).unwrap_or([0; 3]);
                let center = vec3_i16(&data, o + ENTITY_CENTER_OFFSET).unwrap_or([0; 3]);
                fan_axis = entity_move(&data, ents_off, n_ents, ei).map(|mv| mv[1]);
                // Rotating submodel bounds are entity-local; the subject is
                // the authored pivot plus that local centre.
                target = Some([
                    origin[0] + center[0],
                    origin[1] + center[1],
                    origin[2] + center[2],
                ]);
                break;
            }
        }
    } else if map_index == 64 {
        let mut best_area = -1i64;
        for ei in 0..n_ents {
            let o = ents_off + ei * ENTITY_RECORD_SIZE;
            if kind_of(o) != 6 {
                continue;
            }
            let movement = entity_move(&data, ents_off, n_ents, ei).unwrap_or([0; 3]);
            let center = vec3_i16(&data, o + ENTITY_CENTER_OFFSET).unwrap_or([0; 3]);
            let area = movement[0].abs() as i64 * movement[2].abs() as i64;
            if area > best_area {
                best_area = area;
                let surface = center[1] + movement[1].abs();
                direct_pos = Some([center[0], surface + 24, center[2]]);
                target = Some([center[0] + movement[0] / 2, surface, center[2]]);
            }
        }
    }

    if map_index == 23 {
        let n_logic = rd_u16(&data, logic_off).unwrap_or(0) as usize;
        let n_aux = rd_u16(&data, logic_off + 2).unwrap_or(0) as usize;
        let n_wide = rd_u16(&data, logic_off + 8).unwrap_or(0) as usize;
        let records = logic_off + LOGIC_SECTION_HEADER_SIZE;
        let aux = records + n_logic * LOGIC_RECORD_SIZE + n_wide * LOGIC_WIDE_RECORD_SIZE;
        let mut best_length2 = -1i64;
        for li in 0..n_logic {
            let o = records + li * LOGIC_RECORD_SIZE;
            let first = rd_u16(&data, o + 12).unwrap_or(0) as usize;
            if data.get(o).map(|k| k & 0x7f) != Some(39)
                || rd_u16(&data, o + 2).unwrap_or(0) & 1 == 0
                || data.get(o + 14).copied().unwrap_or(0) < 4
                || first + 3 >= n_aux
            {
                continue;
            }
            let a = |index: usize| {
                let ao = aux + index * 4;
                [
                    rd_u16(&data, ao).unwrap_or(0) as i16 as i32,
                    rd_u16(&data, ao + 2).unwrap_or(0) as i16 as i32,
                ]
            };
            let (a0, a1, a2, a3) = (a(first), a(first + 1), a(first + 2), a(first + 3));
            let start = [a0[0], a0[1], a1[0]];
            let end = [a2[0], a2[1], a3[0]];
            let dx = (end[0] - start[0]) as i64;
            let dy = (end[1] - start[1]) as i64;
            let dz = (end[2] - start[2]) as i64;
            let length2 = dx * dx + dy * dy + dz * dz;
            if length2 > best_length2 {
                best_length2 = length2;
                beam_segment = Some((start, end));
                target = Some([
                    (start[0] + end[0]) / 2,
                    (start[1] + end[1]) / 2,
                    (start[2] + end[2]) / 2,
                ]);
            }
        }
    } else if map_index == 94 {
        let count = (rd_u32(&data, prop_off).unwrap_or(0) & 0xffff) as usize;
        for pi in 0..count {
            let o = prop_off + 4 + pi * 24;
            if rd_u16(&data, o).unwrap_or(0) & 0x0fff == 17 {
                // Nihilanth's cooked first-frame bounds reach roughly 1,500
                // world units above its origin. Aim at the torso, not its feet.
                target = vec3_i32(&data, o + 4).map(|p| [p[0], p[1] + 600, p[2]]);
                break;
            }
        }
    }

    let target = target.unwrap_or([spawn[0], spawn[1] + 28, spawn[2] + 128]);
    let mut position = direct_pos.unwrap_or(spawn);
    if direct_pos.is_none() {
        let n_nav = rd_u16(&data, nav_off).unwrap_or(0) as usize;
        let nodes = nav_off + 4;
        let desired = if map_index == 94 { 760i64 } else { 220i64 };
        let desired2 = desired * desired;
        let mut best_score = i64::MAX;
        for ni in 0..n_nav {
            let Some(p) = vec3_i32(&data, nodes + ni * 18) else {
                continue;
            };
            let eye = [p[0], p[1] + 28, p[2]];
            let dx = (target[0] - eye[0]) as i64;
            let dy = (target[1] - eye[1]) as i64;
            let dz = (target[2] - eye[2]) as i64;
            let planar2 = dx * dx + dz * dz;
            let max_distance = if map_index == 94 { 1600 } else { 640 };
            if !(48 * 48..max_distance * max_distance).contains(&planar2) {
                continue;
            }
            if !cooked_line_clear(&data, eye, target) {
                continue;
            }
            let mut score = (planar2 - desired2).abs() + dy * dy * 2;
            if fan_axis == Some(1) {
                // The c1a2 wall fan spins around X; viewing primarily along X
                // shows the blade face instead of reducing it to a thin edge.
                score = score.saturating_add(dz * dz * 8);
            }
            if let Some((start, end)) = beam_segment {
                // Prefer a view where a wall hides exactly one endpoint. This
                // makes the depth-order regression visible in the artifact:
                // the beam remains present, but cannot paint over that wall.
                let occlusion_proof =
                    cooked_line_clear(&data, eye, start) ^ cooked_line_clear(&data, eye, end);
                if !occlusion_proof {
                    score = score.saturating_add(400_000);
                }
            }
            if score < best_score {
                position = p;
                best_score = score;
            }
        }
    }
    let eye = [position[0], position[1] + 28, position[2]];
    let dx = target[0] - eye[0];
    let dy = target[1] - eye[1];
    let dz = target[2] - eye[2];
    let yaw = (((dx as f64).atan2(dz as f64) * 4096.0 / std::f64::consts::TAU).round() as i32)
        .rem_euclid(4096) as u16;
    let horizontal = ((dx as f64).hypot(dz as f64)).round().max(1.0) as i32;
    let pitch = (dy * 900 / (horizontal + dy.abs()).max(1)).clamp(-700, 700) as i16;
    (position, yaw, pitch)
}

fn round_up(value: usize, step: usize) -> usize {
    if value == 0 {
        0
    } else {
        value.div_ceil(step) * step
    }
}

/// Minimum byte capacity in which the SDK's tail-staged decoder accepts the
/// exact LZ4 stream the builder writes (host/hl-build `encode_world_pack_chunk`,
/// the shortest-path encoder), plus a small non-format guard. Success
/// is monotonic as the staged source moves farther above the output, so a
/// binary search avoids baking a conservative worst-case overlap allowance
/// into two megabytes of console RAM.
fn packed_map_capacity(raw: &[u8]) -> usize {
    const GUARD_BYTES: usize = 64;
    let comp = hl_lz4hc::compress_hc(raw);
    if comp.len() + 8 >= raw.len() {
        return raw.len() + GUARD_BYTES;
    }
    let mut framed = Vec::with_capacity(comp.len() + 8);
    framed.extend_from_slice(b"HLZC");
    framed.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    framed.extend_from_slice(&comp);

    let accepts = |cap: usize| {
        let mut buf = vec![0u8; cap];
        buf[..framed.len()].copy_from_slice(&framed);
        psx_pack::decompress_hlzc_in_place(&mut buf, framed.len()) == Some(raw.len())
    };
    let mut low = raw.len().max(framed.len());
    let mut high = raw.len() + comp.len(); // disjoint output/source always fits
    assert!(accepts(high), "HLZC decoder rejected disjoint staging");
    while low < high {
        let mid = low + (high - low) / 2;
        if accepts(mid) {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    low + GUARD_BYTES
}

/// The maps a PGO collect build sizes its static map pools for
/// (`HLPSX_COLLECT_MAPS`, comma-separated map indices), or `None` for every map.
/// The collect build only replays the profiling tapes, so its pools need only
/// hold the maps those tapes visit; the shipping build never sets this and keeps
/// the fleet-worst sizes. Only the map staging window (`MAP_WORDS`, and the
/// arena sized from it) shrinks, so the code is the same: every other budget
/// still scans all maps, because several set the 1 KiB scratchpad layout
/// (group visibility bits, the split stack) rather than RAM. A tape that enters
/// an unlisted map larger than the window fails that map's load in the replay
/// (the loader refuses a chunk past the staging window).
fn collect_maps() -> Option<Vec<usize>> {
    println!("cargo:rerun-if-env-changed=HLPSX_COLLECT_MAPS");
    let raw = env::var("HLPSX_COLLECT_MAPS").ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    Some(
        raw.split(',')
            .map(|map| {
                map.trim()
                    .parse::<usize>()
                    .unwrap_or_else(|_| panic!("HLPSX_COLLECT_MAPS holds a non-integer: {map:?}"))
            })
            .collect(),
    )
}

fn scan_room_budget(
    kit_sets: &[kits::Set],
    repo_root: &std::path::Path,
) -> (usize, usize, usize, usize, usize, usize, usize, LogicBudget) {
    let rooms = repo_root.join("data/rooms");
    println!("cargo:rerun-if-changed={}", rooms.display());

    let Ok(entries) = fs::read_dir(&rooms) else {
        return (
            FALLBACK_MAP_WORDS,
            FALLBACK_MAX_VERTS,
            FALLBACK_MAX_FACES,
            FALLBACK_MAX_FACE_GROUPS,
            FALLBACK_MAX_LEAVES,
            FALLBACK_MAX_ENTS,
            FALLBACK_MAX_TEX_SLOTS,
            LogicBudget::FALLBACK,
        );
    };

    let mut max_bytes = 0usize;
    let mut max_verts = 0usize;
    let mut max_face_records = 0usize;
    let mut max_face_groups = 0usize;
    let mut max_leaves = 0usize;
    let mut max_ents = 0usize;
    let mut max_texs = 0usize;
    let mut logic = LogicBudget::default();
    let only_maps = collect_maps();
    let mut speech_required = 0;
    let mut found_maps = std::collections::BTreeSet::new();

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("room_") || !(name.ends_with(".psxc") || name.ends_with(".psxw")) {
            continue;
        }
        // Room chunks 2N (resident) and 2N+1 (textures) belong to map N.
        let mut staged = true;
        if let Some(maps) = &only_maps {
            let map = name["room_".len()..]
                .split('.')
                .next()
                .and_then(|id| id.parse::<usize>().ok())
                .map(|id| id / 2);
            staged = map.is_some_and(|map| maps.contains(&map));
            if let (true, Some(map)) = (staged, map) {
                found_maps.insert(map);
            }
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        if data.len() >= 8 && &data[0..4] == b"HLTX" {
            if staged {
                max_bytes = max_bytes.max(packed_map_capacity(&data));
            }
            max_texs = max_texs.max(rd_u32(&data, 4).unwrap_or(0) as usize);
            continue;
        }
        if data.len() < 52
            || (&data[0..4] != b"HLMA"
                && &data[0..4] != b"HLMB"
                && &data[0..4] != b"HLMC"
                && &data[0..4] != b"HLMD"
                && &data[0..4] != b"HLME"
                && &data[0..4] != b"HLMF"
                && &data[0..4] != b"HLMG"
                && &data[0..4] != b"HLMH"
                && &data[0..4] != b"HLMJ"
                && &data[0..4] != b"HLMK")
        {
            continue;
        }

        if staged {
            let packed = packed_map_capacity(&data);
            if data.ends_with(voice_window::MAGIC) {
                let id = name[5..]
                    .split('.')
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .expect("room id");
                let required = packed + kits::reserve_bytes(kit_sets[id / 2]);
                speech_required = speech_required.max(required);
                // A collection build sizes the arena to just its selected rooms.
                if only_maps.is_some() {
                    max_bytes = max_bytes.max(required);
                }
            }
            max_bytes = max_bytes.max(packed);
        }
        // The shared bound counts map state. A player save additionally
        // retains every live projectile and nine bytes of drowning state.
        let bound = hl_format::snapshot::capture_bound(&data).expect("invalid snapshot input")
            + projectile_state::MAX_BYTES
            + 9;
        assert!(
            bound <= hl_format::snapshot::CAPACITY,
            "{} requires {bound} bytes for a complete card capture",
            path.display()
        );
        max_verts = max_verts.max(rd_u32(&data, 4).unwrap_or(0) as usize);
        logic.include_room(&data);
        let n_texs = rd_u32(&data, 12).unwrap_or(0) as usize;
        let n_faces = face_count(rd_u32(&data, 16).unwrap_or(0));
        let bsp_off = rd_u32(&data, 20).unwrap_or(0) as usize;
        let ent_off = rd_u32(&data, 28).unwrap_or(0) as usize;
        max_texs = max_texs.max(n_texs);

        if bsp_off + 24 <= data.len() {
            let n_face_groups = rd_u32(&data, bsp_off + 4).unwrap_or(0) as usize;
            let leaf_counts = rd_u32(&data, bsp_off + 12).unwrap_or(0);
            // VIS_BITS only holds world PVS clusters. HLMC/D separate those
            // from submodel-only leaf records; legacy formats assumed every
            // non-solid leaf was a PVS bit.
            let n_visleaves = if &data[0..4] == b"HLMC"
                || &data[0..4] == b"HLMD"
                || &data[0..4] == b"HLME"
                || &data[0..4] == b"HLMF"
                || &data[0..4] == b"HLMG"
                || &data[0..4] == b"HLMH"
                || &data[0..4] == b"HLMJ"
                || &data[0..4] == b"HLMK"
            {
                (leaf_counts >> 16) as usize
            } else {
                (leaf_counts as usize).saturating_sub(1)
            };
            max_leaves = max_leaves.max(n_visleaves);
            let plane_counts = rd_u32(&data, bsp_off).unwrap_or(0);
            let faces_off =
                align4_offset(bsp_off + 24 + planes_section_size(plane_counts) + n_face_groups * 2);
            let mut max_group = 0usize;
            for face in 0..n_faces {
                let o = faces_off + face * FACE_RECORD_SIZE + 4;
                // FaceRec's high four plane-group bits now carry the compact
                // dynamic-lightstyle slot. Runtime group lookup masks the same
                // 12-bit id; budget scanning must not treat style 15 as sixty
                // thousand authored plane groups.
                let group = rd_u16(&data, o).unwrap_or(0) & 0x0fff;
                max_group = max_group.max(group as usize);
            }
            max_face_records = max_face_records.max(n_faces);
            max_face_groups = max_face_groups.max(n_face_groups.max(max_group.saturating_add(1)));
        }

        if ent_off + 4 <= data.len() {
            let n_models = rd_u32(&data, ent_off).unwrap_or(0) as usize;
            let n_ents_off = ent_off + 4 + n_models * 8;
            if n_ents_off + 4 <= data.len() {
                max_ents = max_ents.max(rd_u16(&data, n_ents_off).unwrap_or(0) as usize);
            }
        }
    }

    if let Some(maps) = &only_maps {
        // The pools are sized from exactly these maps: every one must exist.
        let missing: Vec<_> = maps
            .iter()
            .filter(|map| !found_maps.contains(map))
            .collect();
        assert!(
            missing.is_empty(),
            "HLPSX_COLLECT_MAPS lists maps {missing:?} that data/rooms does not hold"
        );
        println!(
            "cargo:warning=collect build: map staging window sized for maps {maps:?} only (never ship it)"
        );
    }

    // These chunk families are also HLZC-compressed by the builder and staged in
    // MAP_BUF before the resident world chunk replaces them. Model chunks use
    // MODEL_BUF and have ids below the packer's compression threshold.
    for relative in ["data/sfx", "data/voices", "data/sprites"] {
        let dir = repo_root.join(relative);
        println!("cargo:rerun-if-changed={}", dir.display());
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Some(raw_id) = stem.strip_prefix("chunk_") else {
                continue;
            };
            if raw_id.parse::<u32>().ok().is_some_and(|id| id >= 3000) {
                println!("cargo:rerun-if-changed={}", path.display());
                if let Ok(data) = fs::read(path) {
                    max_bytes = max_bytes.max(packed_map_capacity(&data));
                }
            }
        }
    }

    if only_maps.is_none() {
        let capacity = room_budget::map_staging_words(max_bytes) * 4;
        assert!(
            speech_required <= capacity,
            "speech room with kits requires {speech_required} staging bytes, available {capacity}"
        );
    }

    if max_bytes == 0 {
        return (
            FALLBACK_MAP_WORDS,
            FALLBACK_MAX_VERTS,
            FALLBACK_MAX_FACES,
            FALLBACK_MAX_FACE_GROUPS,
            FALLBACK_MAX_LEAVES,
            FALLBACK_MAX_ENTS,
            FALLBACK_MAX_TEX_SLOTS,
            LogicBudget::FALLBACK,
        );
    }

    (
        // A collect/bench build sizes the window for its listed maps alone; the
        // installed floor exists for the fleet-worst weapon-cache margin, which
        // those builds never reach.
        if only_maps.is_some() {
            max_bytes.div_ceil(4)
        } else {
            room_budget::map_staging_words(max_bytes)
        },
        // Projection scratch is indexed by map vertex (below the room header's
        // count), and this script reruns on every room change, so the image is
        // always sized for the rooms it ships with. The old +128-vertex recook
        // guard covered an executable built against an older cook; it cost
        // 896 B of RAM (7 B a vertex: SCRATCH_XY, SCRATCH_Z, VERT_FRAME). The
        // weapon sound banks borrow SCRATCH_XY as staging (`load_weapon_bank`):
        // the largest is 15 KB against its 43 KB. Exact: every table is indexed by
        // a vertex of a cooked room, one entry at a time (RTPT batches cache each
        // of their three results by index), so a round-up only held dead RAM.
        max_verts,
        round_up(max_face_records + 32, 256),
        // PVS_GROUP_VIS stores one bit per group, so keep this divisible by 32
        // (no drift guard: this script reruns on every room change).
        round_up(max_face_groups, 32),
        round_up(max_leaves + 64, 256),
        // Every entity-backed table is build-time sized from this value and
        // rooms are immutable at runtime; a recook reruns this script and
        // grows the cap, so no spare records for cooker drift (they cost
        // about 92 B each across the per-entity tables).
        round_up(max_ents, 2),
        // Exact: the HLTX upload stops at the cap and the skybox faces are
        // counted in the room's textures (32 B a slot).
        max_texs,
        logic,
    )
}

/// The most faces and face groups one PVS row (or the merge of two rows, which
/// an underwater camera makes) can list, over every cooked room. The renderer's
/// visible-face lists are sized from this instead of from the largest room's
/// total, which they can never reach: a room's biggest row lists a third of its
/// faces at most. A merge lists at most the faces of its two largest rows, so
/// the bound is that sum capped at the room's total.
/// Prop type of the flying controller (`PROP_TYPE_CONTROLLER` in main.rs,
/// asserted equal there); the ichthyosaur swims with the same flight state
/// (`MOVE_SWIM` in combat_defs.rs).
const FLYER_PROP_TYPE: u16 = 11;
const SWIMMER_PROP_TYPE: u16 = 19;
const FALLBACK_MAX_FLYERS: usize = 24;
/// Rows the flight pool keeps beyond the most flyers any one room places: actors
/// carried over a changelevel join the destination room's own. A pool that is
/// still too small only costs the extra controllers their velocity smoothing.
const FLYER_POOL_SPARE: usize = 8;

/// Count the cooked props, including dormant maker stock. Add all possible
/// incoming squid separately in the guest, where CARRY_CAPACITY lives.
fn scan_actor_pools(repo_root: &std::path::Path) -> (usize, usize) {
    let rooms = repo_root.join("data/rooms");
    let Ok(entries) = fs::read_dir(&rooms) else {
        return (FALLBACK_MAX_FLYERS, 113);
    };
    let mut most = 0usize;
    let mut max_squids = 0;
    let mut scanned = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("room_") || !name.ends_with(".psxc") {
            continue;
        }
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        if data.len() < 52 || &data[0..3] != b"HLM" {
            continue;
        }
        scanned = true;
        let prop_off = rd_u32(&data, 36).unwrap_or(0) as usize;
        let counts = rd_u32(&data, prop_off).unwrap_or(0);
        let n_props = if counts & 0x8000_0000 != 0 {
            (counts & 0xFFFF) as usize
        } else {
            counts as usize
        };
        let flyers = (0..n_props)
            .filter(|i| {
                matches!(
                    rd_u16(&data, prop_off + 4 + i * 24).map(|t| t & 0x0FFF),
                    Some(FLYER_PROP_TYPE | SWIMMER_PROP_TYPE)
                )
            })
            .count();
        most = most.max(flyers);
        let squids = (0..n_props)
            .filter(|i| rd_u16(&data, prop_off + 4 + i * 24).map(|t| t & 0x0fff) == Some(7))
            .count();
        max_squids = max_squids.max(squids);
    }
    if scanned {
        (most + FLYER_POOL_SPARE, max_squids)
    } else {
        (FALLBACK_MAX_FLYERS, 113)
    }
}

fn scan_pvs_capacity(repo_root: &std::path::Path) -> (usize, usize) {
    let rooms = repo_root.join("data/rooms");
    let Ok(entries) = fs::read_dir(&rooms) else {
        return (FALLBACK_MAX_PVS_FACES, FALLBACK_MAX_PVS_GROUPS);
    };
    let only_maps = collect_maps();
    let (mut max_faces, mut max_groups) = (0usize, 0usize);
    let mut scanned = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("room_") || !(name.ends_with(".psxc") || name.ends_with(".psxw")) {
            continue;
        }
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        if data.len() < 56 || !matches!(&data[0..4], b"HLMJ" | b"HLMK") {
            continue;
        }
        if let Some(maps) = &only_maps {
            let map = name["room_".len()..]
                .split('.')
                .next()
                .and_then(|id| id.parse::<usize>().ok())
                .map(|id| id / 2);
            if !map.is_some_and(|map| maps.contains(&map)) {
                continue;
            }
        }
        let (faces, groups) = room_pvs_capacity(&data);
        max_faces = max_faces.max(faces);
        max_groups = max_groups.max(groups);
        scanned = true;
    }
    if !scanned {
        return (FALLBACK_MAX_PVS_FACES, FALLBACK_MAX_PVS_GROUPS);
    }
    (max_faces, max_groups)
}

/// `(faces, groups)` bound for one HLMJ/HLMK room; see `scan_pvs_capacity`.
fn room_pvs_capacity(data: &[u8]) -> (usize, usize) {
    let u32_at =
        |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize;
    let u16_at = |o: usize| u16::from_le_bytes([data[o], data[o + 1]]) as usize;
    let align4 = |x: usize| (x + 3) & !3;
    let face_counts = u32_at(16) as u32;
    let n_faces = face_count(face_counts);
    let bsp = u32_at(20);
    let plane_counts = u32_at(bsp) as u32;
    let n_groups = u32_at(bsp + 4);
    let nodes = u32_at(bsp + 8);
    let counts = u32_at(bsp + 12);
    let n_marks = u32_at(bsp + 16);
    let vis_len = u32_at(bsp + 20);
    let total_leaves = counts & 0xffff;
    let world = counts >> 16;
    let faces_off = align4_offset(bsp + 24 + planes_section_size(plane_counts) + n_groups * 2);
    let leaves_off = faces_off + faces_section_size(face_counts) + nodes * 6;
    let marks_off = align4(leaves_off + total_leaves * 8);
    let vis = &data[align4(marks_off + n_marks * 2)..][..vis_len];
    let width = world.div_ceil(8);
    // Same row grammar as hl_format::pvs_pair: zero byte + run length.
    let decode = |start: usize, out: &mut [u8], xor: bool| {
        let (mut pos, mut at) = (start, 0usize);
        while at < width {
            let value = vis[pos];
            pos += 1;
            if value != 0 {
                if xor {
                    out[at] ^= value;
                } else {
                    out[at] = value;
                }
                at += 1;
            } else {
                at += vis[pos] as usize;
                pos += 1;
            }
        }
    };
    let mut rows: Vec<Vec<u8>> = Vec::with_capacity(world);
    for leaf in 1..=world {
        let tagged = u32_at(leaves_off + leaf * 8) as u32;
        let mut row = vec![0u8; width];
        // hl_format::pvs_pair's tag: offset in bits 0..19, distance in 19..31, delta flag 31.
        decode((tagged & 0x7_ffff) as usize, &mut row, false);
        if tagged & 0x8000_0000 != 0 {
            let distance = ((tagged >> 19) & 0xfff) as usize;
            let reference = rows[leaf - 1 - distance].clone();
            for (a, b) in row.iter_mut().zip(&reference) {
                *a ^= b;
            }
        }
        rows.push(row);
    }
    let group_of = |face: usize| u16_at(faces_off + face * FACE_RECORD_SIZE + 4) & 0x0fff;
    let mut face_seen = vec![0u32; n_faces.div_ceil(32)];
    let mut group_seen = vec![0u32; n_groups.max(4096).div_ceil(32)];
    let (mut faces_a, mut faces_b) = (0usize, 0usize);
    let (mut groups_a, mut groups_b) = (0usize, 0usize);
    for row in &rows {
        face_seen.fill(0);
        group_seen.fill(0);
        let (mut faces, mut groups) = (0usize, 0usize);
        for leaf0 in 0..world {
            if row[leaf0 >> 3] & (1 << (leaf0 & 7)) == 0 {
                continue;
            }
            let leaf = leaf0 + 1;
            let first = u16_at(leaves_off + leaf * 8 + 4);
            let count = u16_at(leaves_off + leaf * 8 + 6) & 0x0fff;
            for mark in first..(first + count).min(n_marks) {
                let face = u16_at(marks_off + mark * 2);
                if face >= n_faces || face_seen[face >> 5] & (1 << (face & 31)) != 0 {
                    continue;
                }
                face_seen[face >> 5] |= 1 << (face & 31);
                faces += 1;
                let group = group_of(face);
                if group_seen[group >> 5] & (1 << (group & 31)) == 0 {
                    group_seen[group >> 5] |= 1 << (group & 31);
                    groups += 1;
                }
            }
        }
        if faces > faces_a {
            faces_b = faces_a;
            faces_a = faces;
        } else if faces > faces_b {
            faces_b = faces;
        }
        if groups > groups_a {
            groups_b = groups_a;
            groups_a = groups;
        } else if groups > groups_b {
            groups_b = groups;
        }
    }
    (
        (faces_a + faces_b).min(n_faces),
        (groups_a + groups_b).min(n_groups.max(1)),
    )
}

/// Model type count, mirrored by game/src/main.rs N_MODEL_TYPES.
const MODEL_TYPES: usize = 110;

struct ModelBudget {
    model_words: usize,
    model_verts: usize,
    max_viewmodel_words: usize,
    max_viewmodel_geom_words: usize,
    /// Each viewmodel chunk's words (chunk 1000 + weapon).
    viewmodel_words: [usize; 15],
    vm_pool_words: usize,
    stream_order: [u8; MODEL_TYPES],
}

fn scan_model_budget(repo_root: &std::path::Path) -> ModelBudget {
    let modelpack = repo_root.join("data/modelpack");
    println!("cargo:rerun-if-changed={}", modelpack.display());

    let Ok(entries) = fs::read_dir(&modelpack) else {
        return ModelBudget {
            model_words: FALLBACK_MODEL_WORDS.max(NPC_MODEL_POOL_WORDS + FALLBACK_VM_POOL_WORDS),
            model_verts: MODEL_INDEX_VERTEX_LIMIT,
            max_viewmodel_words: FALLBACK_VM_POOL_WORDS,
            max_viewmodel_geom_words: FALLBACK_VM_GEOM_WORDS,
            viewmodel_words: [FALLBACK_VM_POOL_WORDS; 15],
            vm_pool_words: FALLBACK_VM_POOL_WORDS,
            stream_order: core::array::from_fn(|index| index as u8),
        };
    };

    let mut max_bytes = 0usize;
    let mut max_verts = 0usize;
    let mut max_viewmodel_words = 0usize;
    let mut max_viewmodel_geom_words = 0usize;
    let mut viewmodel_words = [0usize; 15];
    let mut stream_sizes = [0usize; MODEL_TYPES];
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("chunk_") || !name.ends_with(".psxm") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        if let Ok(data) = fs::read(&path) {
            max_bytes = max_bytes.max(data.len());
            if let Some(id) = name
                .strip_prefix("chunk_")
                .and_then(|suffix| suffix.strip_suffix(".psxm"))
                .and_then(|suffix| suffix.parse::<usize>().ok())
                .filter(|id| (1000..1015).contains(id))
            {
                viewmodel_words[id - 1000] = data.len().div_ceil(4);
                max_viewmodel_words = max_viewmodel_words.max(data.len().div_ceil(4));
                if data.get(0..4) == Some(b"HMRG") {
                    let geom_bytes = rd_u32(&data, 4).unwrap_or(0) as usize;
                    max_viewmodel_geom_words = max_viewmodel_geom_words.max(geom_bytes.div_ceil(4));
                }
            }
            if let Some(type_id) = name
                .strip_prefix("chunk_13")
                .and_then(|suffix| suffix.strip_suffix(".psxm"))
                .and_then(|suffix| suffix.parse::<usize>().ok())
                .filter(|&type_id| type_id < stream_sizes.len())
            {
                stream_sizes[type_id] = data.len();
            }
            // HMRG wrapper (8 bytes), followed by HMDx's u32 vertex count at
            // geometry offset +4. Face indices are ten-bit at runtime.
            if data.get(0..4) == Some(b"HMRG") && data.len() >= 16 {
                max_verts = max_verts.max(rd_u32(&data, 12).unwrap_or(0) as usize);
            }
        }
    }

    // Map-specialized HMD8 chunks live outside the legacy 1300+type id range.
    // Fold their exact payloads back into each type's priority so the runtime
    // still streams the largest transient first within an AI tier.
    let variants = modelpack.join("map-model-variants.txt");
    println!("cargo:rerun-if-changed={}", variants.display());
    if let Ok(index) = fs::read_to_string(&variants) {
        for line in index.lines().filter(|line| !line.starts_with('#')) {
            let fields = line.split('|').collect::<Vec<_>>();
            if fields.len() < 4 {
                continue;
            }
            let (Ok(type_id), Ok(chunk_id)) =
                (fields[2].parse::<usize>(), fields[3].parse::<u32>())
            else {
                continue;
            };
            if type_id >= stream_sizes.len() {
                continue;
            }
            let path = modelpack.join(format!("chunk_{chunk_id}.psxm"));
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(data) = fs::read(path) {
                stream_sizes[type_id] = stream_sizes[type_id].max(data.len());
            }
        }
    }

    let model_verts = if max_verts == 0 {
        MODEL_INDEX_VERTEX_LIMIT
    } else {
        assert!(
            max_verts <= MODEL_INDEX_VERTEX_LIMIT,
            "cooked model has {max_verts} vertices; packed face indices support at most {MODEL_INDEX_VERTEX_LIMIT}"
        );
        // Projection is in-place into MODEL_SCRATCH. Keep a small asset-drift
        // guard and let the shipping linker/memory gate expose future growth.
        round_up(max_verts + 16, 16).min(MODEL_INDEX_VERTEX_LIMIT)
    };
    // Load the largest staging payloads first within each runtime importance
    // tier. Resident frame prefixes only grow as streaming proceeds, so this
    // order minimizes transient peak RAM without changing draw/AI semantics.
    let mut stream_order = core::array::from_fn(|index| index as u8);
    stream_order
        .sort_by_key(|&type_id| (core::cmp::Reverse(stream_sizes[type_id as usize]), type_id));
    if max_viewmodel_words == 0 {
        viewmodel_words = [FALLBACK_VM_POOL_WORDS; 15];
    }
    let (max_viewmodel_words, max_viewmodel_geom_words) = if max_viewmodel_words == 0 {
        (FALLBACK_VM_POOL_WORDS, FALLBACK_VM_GEOM_WORDS)
    } else {
        (max_viewmodel_words, max_viewmodel_geom_words)
    };
    let vm_pool_words =
        viewmodel_pool_words(max_viewmodel_words, max_viewmodel_geom_words, model_verts);
    // A development-board build (feature devkit-ram) may grow the NPC pool by
    // HLPSX_DEVKIT_POOL_WORDS: its arena lies above the retail 2 MiB. The cook's audit reads the
    // same variable, so both must see it.
    println!("cargo:rerun-if-env-changed=HLPSX_DEVKIT_POOL_WORDS");
    let devkit_pool_words: usize = env::var("HLPSX_DEVKIT_POOL_WORDS")
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| {
            value
                .parse()
                .expect("HLPSX_DEVKIT_POOL_WORDS: a word count")
        })
        .unwrap_or(0);
    assert!(
        devkit_pool_words == 0 || env::var_os("CARGO_FEATURE_DEVKIT_RAM").is_some(),
        "HLPSX_DEVKIT_POOL_WORDS is for devkit-ram builds only"
    );
    let model_pool_words = NPC_MODEL_POOL_WORDS + devkit_pool_words + vm_pool_words;
    let model_words = if max_bytes == 0 {
        FALLBACK_MODEL_WORDS.max(model_pool_words)
    } else {
        round_up(max_bytes.div_ceil(4) + 256, 256).max(model_pool_words)
    };
    ModelBudget {
        model_words,
        model_verts,
        max_viewmodel_words,
        max_viewmodel_geom_words,
        viewmodel_words,
        vm_pool_words,
        stream_order,
    }
}

/// Exact cooked mesh signatures for the 15 first-person models. The debug
/// weapon gallery uses these to prove that an on-demand stream/cache hit did
/// not merely publish the requested id over stale geometry.
fn scan_viewmodel_signatures(repo_root: &std::path::Path) -> ([u16; 15], [u16; 15]) {
    let modelpack = repo_root.join("data/modelpack");
    let mut verts = [0u16; 15];
    let mut tris = [0u16; 15];
    for index in 0..15 {
        let path = modelpack.join(format!("chunk_{}.psxm", 1000 + index));
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        if data.get(0..4) != Some(b"HMRG") || data.get(8..12) != Some(b"HMD8") {
            continue;
        }
        let n_verts = rd_u32(&data, 12).unwrap_or(0);
        let n_tris = rd_u32(&data, 16).unwrap_or(0);
        verts[index] = u16::try_from(n_verts).expect("viewmodel vertex count exceeds u16");
        tris[index] = u16::try_from(n_tris).expect("viewmodel triangle count exceeds u16");
    }
    (verts, tris)
}

fn scan_model_variant_index(repo_root: &std::path::Path) -> (Vec<u16>, Vec<u8>) {
    let path = repo_root.join("data/modelpack/map-model-variants.txt");
    println!("cargo:rerun-if-changed={}", path.display());
    let Ok(text) = fs::read_to_string(&path) else {
        return (vec![0], Vec::new());
    };
    let mut records = Vec::new();
    let mut max_map = 0usize;
    let mut seen = HashSet::new();
    for (line_no, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields = line.split('|').collect::<Vec<_>>();
        assert!(
            fields.len() >= 4,
            "{}:{}: malformed model variant record",
            path.display(),
            line_no + 1
        );
        let map = fields[0].parse::<usize>().expect("variant map index");
        let ty = fields[2].parse::<u8>().expect("variant model type");
        let chunk = fields[3].parse::<u16>().expect("variant chunk id");
        assert!(
            (ty as usize) < MODEL_TYPES,
            "variant model type {ty} is out of range"
        );
        assert!(
            seen.insert((map, ty)),
            "duplicate map/type variant {map}/{ty}"
        );
        max_map = max_map.max(map);
        records.push((map, ty, chunk));
    }
    records.sort_unstable();
    let mut offsets = vec![0u16; max_map + 2];
    let mut bytes = Vec::with_capacity(records.len() * 3);
    let mut cursor = 0usize;
    for map in 0..=max_map {
        offsets[map] = u16::try_from(cursor).expect("too many model variants");
        while cursor < records.len() && records[cursor].0 == map {
            let (_, ty, chunk) = records[cursor];
            bytes.push(ty);
            bytes.extend_from_slice(&chunk.to_le_bytes());
            cursor += 1;
        }
    }
    offsets[max_map + 1] = u16::try_from(cursor).expect("too many model variants");
    (offsets, bytes)
}

fn scan_pack_cache_budget(repo_root: &std::path::Path) -> usize {
    let inputs = [
        ("data/rooms", "room_"),
        ("data/modelpack", "chunk_"),
        ("data/sfx", "chunk_"),
        ("data/voices", "chunk_"),
        ("data/sprites", "chunk_"),
    ];
    let mut ids = HashSet::new();
    for (relative, prefix) in inputs {
        let dir = repo_root.join(relative);
        println!("cargo:rerun-if-changed={}", dir.display());
        let Ok(entries) = fs::read_dir(&dir) else {
            return FALLBACK_PACK_CACHE_ENTRIES;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if prefix == "room_"
                && !matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("psxc" | "psxw")
                )
            {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Some(raw_id) = stem.strip_prefix(prefix) else {
                continue;
            };
            let id = raw_id
                .parse::<u32>()
                .unwrap_or_else(|_| panic!("invalid WORLD.PAK chunk filename: {}", path.display()));
            assert!(ids.insert(id), "duplicate WORLD.PAK chunk id {id}");
        }
    }
    if ids.is_empty() {
        FALLBACK_PACK_CACHE_ENTRIES
    } else {
        // Keep 16 spare chunks, rounded to a stable cache-allocation step.
        round_up(ids.len() + 16, 32)
    }
}

fn talk_voice_layout(repo: &std::path::Path) -> Vec<[u8; 7]> {
    let path = repo.join("data/voices/manifest.txt");
    println!("cargo:rerun-if-changed={}", path.display());
    let manifest = fs::read_to_string(path).expect("recook voices before compiling NPC replies");
    println!("cargo:rustc-check-cfg=cfg(hl_voice_windows)");
    let windows: std::collections::BTreeSet<usize> = manifest
        .lines()
        .filter_map(|line| line.strip_suffix("|255|window:1"))
        .map(|map| map.parse().expect("speech map id"))
        .collect();
    if !windows.is_empty() {
        println!("cargo:rustc-cfg=hl_voice_windows");
    }
    let map_list = repo.join("host/hl-content/map-list.txt");
    println!("cargo:rerun-if-changed={}", map_list.display());
    let map_count = fs::read_to_string(map_list)
        .expect("read campaign map list")
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.trim().starts_with('#'))
        .count();
    let mut rows = vec![[255, 255, 255, 255, 255, 255, 0]; map_count];
    let mut greetings = std::collections::HashSet::new();
    // Maps whose pack gave up the seated scientists' own lines: they stay quiet (0x40).
    let mut seated_off = std::collections::HashSet::new();
    for line in manifest.lines() {
        let fields: Vec<_> = line.split('|').collect();
        if fields.len() != 3 {
            continue;
        }
        let (Ok(map), Ok(id)) = (fields[0].parse::<usize>(), fields[1].parse::<u8>()) else {
            continue;
        };
        assert!(map < map_count, "voice manifest references an unknown map");
        if fields[2].starts_with("SC_HELLO") || fields[2].starts_with("SC_PHELLO") {
            greetings.insert(map);
        }
        if fields[2] == "seated:off" {
            seated_off.insert(map);
            continue;
        }
        let slot = match fields[2] {
            "use:barney:start" => Some(0),
            "use:barney:stop" => Some(1),
            "use:barney:decline" => Some(2),
            "use:scientist:start" => Some(3),
            "use:scientist:stop" => Some(4),
            "use:scientist:decline" => Some(5),
            _ => None,
        };
        if let Some(slot) = slot {
            assert!(
                id < 64,
                "NPC use voice exceeds runtime mouth-controller id mask"
            );
            rows[map][slot] = id;
            rows[map][6] = rows[map][6].max(id + 1);
        }
    }
    for (map, row) in rows.iter_mut().enumerate() {
        assert!(
            row[6] < 0x40,
            "NPC use voices leave no room for the voice flags"
        );
        if windows.contains(&map) {
            let path = repo.join(format!("data/rooms/room_{}.psxc", map * 2));
            let room = fs::read(path).expect("recook rooms after cooking voices");
            let (_, Some(window)) =
                voice_window::split(&room, map as u16).expect("invalid speech footer")
            else {
                panic!("missing speech appendix for map {map}");
            };
            for (group, first) in voice_window::EXTRA.into_iter().enumerate() {
                let alias = row[group * 3 + 2];
                if alias != u8::MAX {
                    assert!(
                        window.clip(alias).is_some(),
                        "missing base reply on map {map}"
                    );
                    for id in first..first + 3 + group as u8 {
                        assert!(window.clip(id).is_some(), "missing reply {id} on map {map}");
                    }
                }
            }
        }
        if !greetings.contains(&map) {
            row[6] |= 0x80;
        }
        if seated_off.contains(&map) {
            row[6] |= 0x40;
        }
    }
    assert!(
        rows.iter()
            .any(|row| row[..6].iter().any(|id| *id != u8::MAX)),
        "recook voices to add NPC use replies"
    );
    rows
}

/// Skill tables for the three difficulty levels, from the cooked copy of
/// the user's skill.cfg (hl-build `assets` copies it into data/). The cvar each
/// entry reads is `shared/hl-format/src/skill.rs`, the one list the game, this
/// script and the host parity test share: `SKILL_HEALTH` is the spawn health of
/// every actor model type, `SKILL_VALUE` every other tunable by `Sk` column.
fn write_skill_tables(repo_root: &std::path::Path, out_dir: &std::path::Path) {
    let path = repo_root.join("data/skill.cfg");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing; run `cargo hl-build assets`", path.display()));
    let cfg = skill_cfg::parse_cfg(&text);
    let cook = |key: &str, milli: u32, level: usize| -> u16 {
        skill_cfg::cooked(&cfg, key, milli, level)
            .unwrap_or_else(|| panic!("skill.cfg lacks level {} of {key}", level + 1))
    };
    // Actor health is a u8 at runtime: the bosses clamp to 255 (their own
    // modules scale damage onto it) and nothing spawns at 0.
    let mut health = [[0u8; MODEL_TYPES]; 3];
    for &(ty, key, milli) in skill::HEALTH_KEYS {
        for (level, row) in health.iter_mut().enumerate() {
            row[ty as usize] = cook(key, milli, level).clamp(1, 255) as u8;
        }
    }
    let mut value = [[0u16; skill::SK_RUNTIME]; 3];
    for &(sk, key, milli) in &skill::SK_KEYS[..skill::SK_RUNTIME] {
        for (level, row) in value.iter_mut().enumerate() {
            row[sk as usize] = cook(key, milli, level);
        }
    }
    // Hit-group masks (the cooker's `hitgroups.txt`): the hitboxes of each
    // (actor type, group) pair that `hitgroup::RULES` acts on.
    let masks_path = repo_root.join("data/modelpack/hitgroups.txt");
    println!("cargo:rerun-if-changed={}", masks_path.display());
    let masks_text = fs::read_to_string(&masks_path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run `cargo hl-build models`",
            masks_path.display()
        )
    });
    let mut masks: Vec<(u8, u8, u32)> = Vec::new();
    // The shared integer damage rules do not cover CBaseTurret's fractional
    // plate hits. Collect those additional masks from the same cooked rows.
    let plates = [(21, hitgroup::ARMOR), (22, hitgroup::ARMOR)];
    for &(ty, group) in hitgroup::RULES.iter().chain(&plates) {
        let mask = masks_text
            .lines()
            .filter_map(|line| {
                let mut f = line.split('|');
                let (t, g, m) = (f.next()?, f.next()?, f.next()?);
                (t.parse::<u8>().ok()? == ty && g.parse::<u8>().ok()? == group)
                    .then(|| u64::from_str_radix(m, 16).ok())
                    .flatten()
            })
            .next()
            .unwrap_or_else(|| panic!("hitgroups.txt has no group {group} for actor type {ty}"));
        let mask = u32::try_from(mask)
            .unwrap_or_else(|_| panic!("actor type {ty} group {group} reaches past hitbox 31"));
        masks.push((ty, group, mask));
    }
    // Animation events (the cooker's `anim_events.txt`) of the clips
    // `anim_event::RULES` names: (actor type, clip slot, tick, event).
    let events_path = repo_root.join("data/modelpack/anim_events.txt");
    println!("cargo:rerun-if-changed={}", events_path.display());
    let events_text = fs::read_to_string(&events_path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run `cargo hl-build models`",
            events_path.display()
        )
    });
    let mut events: Vec<(u8, u8, u8, u8)> = Vec::new();
    // MONSTER_EVENT_BODYDROP_LIGHT and _HEAVY (2001, 2002) of every cooked clip: the tick a
    // falling body hits the floor (CBaseMonster::HandleAnimEvent).
    const BODYDROP_EVENTS: [u16; 2] = [2001, 2002];
    let mut bodydrops: Vec<(u8, u8, u8)> = Vec::new();
    for line in events_text.lines() {
        let f: Vec<&str> = line.split('|').collect();
        let [t, slot, tick, event] = f[..] else {
            continue;
        };
        let (t, slot, tick, event): (u8, u8, u8, u16) = (
            t.parse().expect("anim event type"),
            slot.parse().expect("anim event slot"),
            tick.parse().expect("anim event tick"),
            event.parse().expect("anim event id"),
        );
        if BODYDROP_EVENTS.contains(&event) && !bodydrops.iter().any(|b| (b.0, b.1) == (t, slot)) {
            bodydrops.push((t, slot, tick));
        }
        if anim_event::RULES.contains(&(t, slot)) {
            events.push((
                t,
                slot,
                tick,
                u8::try_from(event).expect("anim event id past 255"),
            ));
        }
    }
    for &(t, slot) in anim_event::RULES {
        assert!(
            events.iter().any(|e| e.0 == t && e.1 == slot),
            "anim_events.txt has no event for actor type {t} clip {slot}"
        );
    }
    // Head controllers (the cooker's `head_turn.txt`): (actor type, head track bone, mask of
    // the track bones it carries, cooked axis, angle sign, range low and high in degrees).
    let head_path = repo_root.join("data/modelpack/head_turn.txt");
    println!("cargo:rerun-if-changed={}", head_path.display());
    let head_text = fs::read_to_string(&head_path).unwrap_or_else(|_| {
        panic!(
            "{} is missing; run `cargo hl-build models`",
            head_path.display()
        )
    });
    let mut heads: Vec<(u8, u8, Vec<u8>, u8, i8, i8, i8)> = head_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.split('|').collect();
            let [t, bone, mask, axis, sign, lo, hi] = f[..] else {
                panic!("head_turn.txt line {line:?}");
            };
            let mask = u128::from_str_radix(mask, 16).expect("head mask");
            let carried = (0u8..128).filter(|&i| mask & (1u128 << i) != 0).collect();
            (
                t.parse().expect("head type"),
                bone.parse().expect("head bone"),
                carried,
                axis.parse().expect("head axis"),
                sign.parse().expect("head sign"),
                lo.parse().expect("head range"),
                hi.parse().expect("head range"),
            )
        })
        .collect();
    // Expand the mask once on the host. The guest visits only the carried
    // bones, in track order. Padding sorts after every possible bone.
    let width = heads.iter().map(|h| h.2.len()).max().unwrap_or(0);
    for head in &mut heads {
        head.2.resize(width, u8::MAX);
    }
    let generated = format!(
        "/// Spawn health per model type and difficulty; 0 keeps the model default.\n\
         pub const SKILL_HEALTH: [[u8; {MODEL_TYPES}]; 3] = {health:?};\n\
         /// Every other tunable, indexed by `hl_format::skill::Sk`.\n\
         pub const SKILL_VALUE: [[u16; {}]; 3] = {value:?};\n\
         /// (actor type, hit group, hitbox mask) for ordinary hits and fractional turret armour.\n\
         pub const HIT_MASKS: [(u8, u8, u32); {}] = {masks:?};\n\
         /// (actor type, clip slot, tick, event) for each `anim_event::RULES` clip.\n\
         pub const ANIM_EVENTS: [(u8, u8, u8, u8); {}] = {events:?};\n\
         /// (actor type, clip slot, tick) of each clip's first body drop event.\n\
         pub const BODYDROPS: [(u8, u8, u8); {}] = {bodydrops:?};\n\
         pub const HEAD_BONES: usize = {width};\n\
         /// (actor type, head bone, bones it carries, axis, sign, range in degrees).\n\
         pub const HEAD_TURN: [(u8, u8, [u8; {width}], u8, i8, i8, i8); {}] = {heads:?};\n",
        skill::SK_RUNTIME,
        masks.len(),
        events.len(),
        bodydrops.len(),
        heads.len()
    );
    fs::write(out_dir.join("skill_table.rs"), generated).expect("write generated skill tables");
}

/// Scratch-only interaction probe script (feature `interaction-probe`).
/// HLPSX_PROBE names a text file: first `map NAME`, then `TICK OP ARGS...`.
/// Coordinates are HL units (x y z), angles HL degrees (yaw pitch).
fn write_probe_script(out_dir: &std::path::Path) {
    println!("cargo:rerun-if-env-changed=HLPSX_PROBE");
    let mut map = String::new();
    let mut secs: Vec<String> = Vec::new();
    let mut chapter = false;
    let mut chain = false;
    let mut cmds = String::new();
    let mut names: Vec<String> = vec![String::new()];
    let mut last_tp = [0.0f64; 3];
    if let Ok(path) = std::env::var("HLPSX_PROBE") {
        println!("cargo:rerun-if-changed={path}");
        let text = fs::read_to_string(&path).expect("read HLPSX_PROBE");
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap().trim();
            if line.is_empty() {
                continue;
            }
            let w: Vec<&str> = line.split_whitespace().collect();
            if w[0] == "map" {
                if map.is_empty() {
                    map = w[1].to_string();
                }
                secs.push(w[1].to_string());
                continue;
            }
            if w[0] == "chapter" {
                chapter = true;
                continue;
            }
            // chain: a changelevel moves on to the next map's section instead
            // of ending the script.
            if w[0] == "chain" {
                chain = true;
                continue;
            }
            let sec = secs.len().saturating_sub(1);
            let tick: u32 = w[0].parse().expect("probe tick");
            let num = |i: usize| -> f64 {
                w.get(i)
                    .map(|v| v.parse::<f64>().expect("probe number"))
                    .unwrap_or(0.0)
            };
            let yawc =
                |y: f64| (((90.0 - y) * 4096.0 / 360.0).round() as i64).rem_euclid(4096) as i32;
            let pitc = |p: f64| (-p * 4096.0 / 360.0).round() as i32;
            let (op, a, name): (u8, [i32; 6], String) = match w[1] {
                "tp" => {
                    last_tp = [num(2), num(3), num(4)];
                    (
                        1,
                        [
                            num(2) as i32,
                            num(4) as i32,
                            num(3) as i32,
                            yawc(num(5)),
                            pitc(num(6)),
                            num(7) as i32,
                        ],
                        String::new(),
                    )
                }
                "fire" => (
                    2,
                    [
                        match w.get(3).copied().unwrap_or("toggle") {
                            "on" => 1,
                            "off" => 0,
                            _ => 3,
                        },
                        0,
                        0,
                        0,
                        0,
                        0,
                    ],
                    w[2].to_string(),
                ),
                "in" => (
                    3,
                    [
                        num(2) as i32,
                        num(3) as i32,
                        num(4) as i32,
                        num(5) as i32,
                        num(6) as i32,
                        num(7) as i32,
                    ],
                    String::new(),
                ),
                "pin" => (4, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                "god" => (5, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                "trace" => (6, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                "look" => {
                    let d = [
                        num(2) - last_tp[0],
                        num(3) - last_tp[1],
                        num(4) - last_tp[2] - 28.0,
                    ];
                    let yaw = d[1].atan2(d[0]).to_degrees();
                    let pitch = -(d[2].atan2((d[0] * d[0] + d[1] * d[1]).sqrt())).to_degrees();
                    (7, [yawc(yaw), pitc(pitch), 0, 0, 0, 0], String::new())
                }
                "mark" => (8, [0; 6], w[2].to_string()),
                // view yaw pitch : set the view angles (HL degrees) without moving
                "view" => (7, [yawc(num(2)), pitc(num(3)), 0, 0, 0, 0], String::new()),
                "weapons" => (9, [0; 6], String::new()),
                // fallv SPEED : downward vertical speed in u/s, airborne (lands next tick on a floor)
                // holdroll Q12 TICKS : keep the landing roll punch at that value for TICKS ticks
                "holdroll" => (
                    61,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                "fallv" => (60, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                "suit" => (62, [0; 6], String::new()),
                // hit KIND DMG : a hit on the player (1 fall 2 crush 3 bullet 4 slash
                // 5 sonic 6 poison 7 acid 8 nerve gas 9 radiation 10 drowning 11 shock 12 burn)
                "hit" => (
                    37,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // ammo : one round left in the current weapon, nothing in reserve
                "lastround" => (38, [0; 6], String::new()),
                "use" => (10, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // kill NAME : damage every live monster with that targetname to death
                "kill" => (11, [255, 0, 0, 0, 0, 0], w[2].to_string()),
                // hurt NAME DMG : one hit of DMG (player-inflicted) on those monsters
                "hurt" => (11, [num(3) as i32, 0, 0, 0, 0, 0], w[2].to_string()),
                // killkind KIND : kill every live monster of a PROP_KIND
                "killkind" => (12, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // hurtkind KIND DMG : one hit on every live monster of a PROP_KIND
                "hurtkind" => (
                    12,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // killat X Y Z : kill the live monster nearest to that HL point
                "killat" => (
                    17,
                    [num(2) as i32, num(4) as i32, num(3) as i32, 0, 0, 0],
                    String::new(),
                ),
                // hp N : set the player's health
                "hp" => (18, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // follow KIND : the first live monster of that PROP_KIND follows the player
                "follow" => (19, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // explode X Y Z DMG : a blast of DMG damage at that HL point
                "explode" => (
                    20,
                    [
                        num(2) as i32,
                        num(4) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        0,
                        0,
                    ],
                    String::new(),
                ),
                // blastwall DMG : a blast of DMG at a spot around the player that a wall hides from him
                "blastwall" => (21, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // weapon N : select weapon slot N (0 crowbar, 1 glock ...)
                "weapon" => (22, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // watch KIND [TICKS] : log health and position of every live monster of that kind every TICKS (default 10)
                "watch" => (
                    23,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // club KIND DMG : one crowbar-class hit of DMG on the nearest live monster of that kind
                "club" => (
                    25,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // projlog 1|0 : log every live projectile (kind, position, velocity) each tick
                "projlog" => (24, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // ammo POOL N : set one ammo pool to N (pools: 0 none, 1 9mm ... 8 grenade, 9 snark, 10 satchel, 11 tripmine)
                "ammo" => (
                    27,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // propdump : log every live actor once
                "propdump" => (26, [0; 6], String::new()),
                // snap : keep the map's progress as a manual save would
                "snap" => (32, [0; 6], String::new()),
                // revert : the death restart (reload the latest save point of this map)
                "revert" => (63, [0; 6], String::new()),
                // logic NAME : log state, next and counter of the logic records with that targetname
                "logic" => (33, [0; 6], w[2].to_string()),
                // savecard : write the save (with the map's progress) to port 1's card
                "savecard" => (28, [0; 6], String::new()),
                // loadcard : read the latest save from the cards and go to its map
                "loadcard" => (29, [0; 6], String::new()),
                // nudge N X Y Z : push the Nth pushable of the map by that offset
                "nudge" => (
                    30,
                    [
                        num(2) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        num(4) as i32,
                        0,
                        0,
                    ],
                    String::new(),
                ),
                // cartreset N X Y Z SUPPORT : put the Nth pushable back at that origin (HL axes), at rest
                "cartreset" => (
                    50,
                    [
                        num(2) as i32,
                        num(3) as i32,
                        num(4) as i32,
                        num(5) as i32,
                        num(6) as i32,
                        0,
                    ],
                    String::new(),
                ),
                // pushpos N : log the Nth pushable's offset
                "pushpos" => (31, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // scan X Y Z : log water and floor along the vertical line through that HL point
                "scan" => (
                    40,
                    [num(2) as i32, num(4) as i32, num(3) as i32, 0, 0, 0],
                    String::new(),
                ),
                // projwatch 1|0 : log every live projectile every other tick
                "projwatch" => (41, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // arsenal : log owned mask, current weapon, its magazine and reserve
                "arsenal" => (42, [0; 6], String::new()),
                // montp KIND X Y Z : put the first live monster of that kind at an HL point
                "montp" => (
                    48,
                    [
                        num(2) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        num(4) as i32,
                        0,
                        0,
                    ],
                    String::new(),
                ),
                // talkas KIND : the first live monster of that kind is mid-sentence (the dialogue channel is his for 400 ticks)
                "talkas" => (49, [num(2) as i32, 0, 0, 0, 0, 0], String::new()),
                // talkwho : log who owns the dialogue channel (255 = nobody) and the ticks left
                "talkwho" => (49, [-1, 0, 0, 0, 0, 0], String::new()),
                // nihhead : the Nihilanth's next hit counts as a shot on his open head
                "nihhead" => (47, [0; 6], String::new()),
                // tpnear KIND DX DY DZ : stand at an offset (HL axes) from the first live monster of that kind, facing it
                "tpnear" => (
                    43,
                    [
                        num(2) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        num(4) as i32,
                        0,
                        0,
                    ],
                    String::new(),
                ),
                // aimat KIND DZ : look at the first live monster of that kind (DZ above its centre)
                "aimat" => (
                    44,
                    [num(2) as i32, num(3) as i32, 0, 0, 0, 0],
                    String::new(),
                ),
                // tpfreeany MINX MINY MINZ MAXX MAXY MAXZ : as tpfree for a trigger_transition box (no changelevel touch needed)
                "tpfreeany" => (
                    47,
                    [
                        num(2) as i32,
                        num(4) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        num(7) as i32,
                        num(6) as i32,
                    ],
                    String::new(),
                ),
                // tppref X Y Z : the next tpfree searches outward from the point of its box nearest this one (HL axes)
                "tppref" => (
                    46,
                    [num(2) as i32, num(4) as i32, num(3) as i32, 0, 0, 0],
                    String::new(),
                ),
                // tpfree MINX MINY MINZ MAXX MAXY MAXZ : stand on the free spot nearest the centre of that box (HL axes), touch fires
                "tpfree" => (
                    45,
                    [
                        num(2) as i32,
                        num(4) as i32,
                        num(3) as i32,
                        num(5) as i32,
                        num(7) as i32,
                        num(6) as i32,
                    ],
                    String::new(),
                ),
                // pos : log the player position
                "pos" => (13, [0; 6], String::new()),
                // die : drop the player's health to zero (god off)
                "die" => (15, [0; 6], String::new()),
                // face NAME : keep the view on that monster every tick ("face -" stops)
                "face" => (16, [0; 6], w[2].to_string()),
                // goto MAP [chapter] : leave for MAP (a fresh start, or its chapter arrival)
                "goto" => (
                    14,
                    [
                        if w.get(3).copied() == Some("chapter") {
                            1
                        } else {
                            0
                        },
                        0,
                        0,
                        0,
                        0,
                        0,
                    ],
                    w[2].to_string(),
                ),
                // skill N : play the map on level N (0 Easy, 1 Medium, 2 Hard); a change reloads
                // the map so its actors spawn on it. "skill" alone only logs the current level.
                "skill" => (
                    51,
                    [w.get(2).map_or(-1, |_| num(2) as i32), 0, 0, 0, 0, 0],
                    String::new(),
                ),
                other => panic!("unknown probe op {other}"),
            };
            let ni = match names.iter().position(|n| *n == name) {
                Some(i) => i,
                None => {
                    names.push(name.clone());
                    names.len() - 1
                }
            };
            cmds.push_str(&format!(
                "    Cmd {{ sec: {sec}, tick: {tick}, op: {op}, a: {a:?}, name: {ni} }},\n"
            ));
        }
    }
    let generated = format!(
        "#[allow(dead_code)]\npub const PROBE_MAP: &str = {map:?};\npub const PROBE_CHAPTER: bool = {chapter};\npub const PROBE_CHAIN: bool = {chain};\npub static PROBE_SECS: &[&str] = &{secs:?};\npub static PROBE_NAMES: &[&str] = &{names:?};\npub static PROBE_CMDS: &[Cmd] = &[\n{cmds}];\n"
    );
    fs::write(out_dir.join("probe_script.rs"), generated).expect("write probe script");
}

fn main() {
    // This crate lives at <repo>/game, so the repo root is one level up.
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest.parent().expect("crate must live at <repo>/game");
    let psoxide = std::env::var("PSOXIDE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo_root.join(".psoxide"));
    let ld = psoxide.join("sdk/psoxide.ld");
    let ld = ld.canonicalize().unwrap_or(ld);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    write_skill_tables(repo_root, &out_dir);

    // The stack reserve is `game/stack-reserve`, held to the stack the shipped
    // image can reach by `cargo hl-build stack` (emulator watermark over the
    // campaign maps plus a static call-graph bound). The title menu, intro and
    // ending keep their mutually exclusive scratch frames out of main so they do
    // not inflate main's permanent frame. The SDK script is used as it is.
    // `HLPSX_STACK_RESERVE` overrides the reservation for a build that is
    // only profiled, never shipped (hl-build's PGO collect link). A link-only
    // input: the code and its addresses do not change.
    println!("cargo:rerun-if-env-changed=HLPSX_STACK_RESERVE");
    // The shipped reserve is `game/stack-reserve`, held to the measured stack
    // by `cargo hl-build stack`.
    let stack_file = manifest.join("stack-reserve");
    println!("cargo:rerun-if-changed={}", stack_file.display());
    let committed: Option<u32> = fs::read_to_string(&stack_file).ok().and_then(|text| {
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    });
    // The SDK linker script takes the reserve from `STACK_RESERVE_OVERRIDE` when a link defines
    // it; a script placed before psoxide.ld does that, so the script text is not patched.
    let stack_override = match env::var("HLPSX_STACK_RESERVE") {
        Ok(reserve) if !reserve.is_empty() => Some(reserve),
        _ => committed.map(|bytes| bytes.to_string()),
    };
    // Rare renderer extensions live in `.psx_cold.*`, which the SDK script places after all
    // other code, so enabling one does not shift the cache-sensitive world loop.

    // `-T` selects the linker scripts; the link writes an ELF (see the scene core below).
    // The resident scene core's window sits at the top of RAM, under the 256 B handoff block:
    // CORE_WINDOW bytes (psx-scene-abi's window), and the program links for
    // `RAM_SIZE_OVERRIDE = 2M - CORE_WINDOW`, which puts `STACK_INIT` (RAM_SIZE - 0x100) at the
    // window's base, so the stack and everything under it stay below the window.
    let mut link_script = String::new();
    if let Some(reserve) = &stack_override {
        link_script.push_str(&format!("STACK_RESERVE_OVERRIDE = {reserve};\n"));
    }
    link_script.push_str(&format!(
        "RAM_SIZE_OVERRIDE = {:#x};\n",
        0x20_0000 - CORE_WINDOW
    ));
    let stack_ld = out_dir.join("stack-reserve.ld");
    fs::write(&stack_ld, link_script).expect("write stack reserve script");
    println!("cargo:rustc-link-arg=-T{}", stack_ld.display());
    // The program runs on the SDK's scene core: psoxide-core.ld (after the RAM size script,
    // before psoxide.ld) stores psx-core's image after `.data` and makes `__core_boot` the
    // entry; the slot symbols come from psx-core itself. This program carries no `.boot` (the
    // splash lives in hl-intro, the disc's first program). Stored and run addresses of the core
    // differ, so the link writes an ELF and hl-build writes the EXE from its load addresses
    // (psx-exe); ld.lld's --oformat=binary would place it at its run address.
    {
        let core_ld = ld.with_file_name("psoxide-core.ld");
        println!("cargo:rerun-if-changed={}", core_ld.display());
        println!("cargo:rustc-link-arg=-T{}", core_ld.display());
        // The pre-play title menu (menu.rs, `.text.overlay.1.*`) is a fixed-address overlay
        // (psoxide-overlay.ld) at the world arena's first MENU_OVERLAY_BYTES, which no map
        // holds while a menu runs; the menu art streams in after it. hl-build writes it as
        // MENU.OVL, a volatile overlay the core reads again before every menu entry. The arena
        // is the overlay's host (`.bss.overlay_host`, main.rs), so it runs at `__overlay_vma`.
        let menu_ld = out_dir.join("menu-overlay.ld");
        fs::write(
            &menu_ld,
            format!(
                "ASSERT(((__overlay_1_bytes + 0x7FF) & ~0x7FF) <= {MENU_OVERLAY_BYTES:#x}, \
                 \"the title menu overlay, padded to sectors, outgrew MENU_OVERLAY_BYTES (game/build.rs)\")\n"
            ),
        )
        .expect("write the menu overlay script");
        println!("cargo:rustc-link-arg=-T{}", menu_ld.display());
        let overlay_ld = ld.with_file_name("psoxide-overlay.ld");
        println!("cargo:rerun-if-changed={}", overlay_ld.display());
        println!("cargo:rustc-link-arg=-T{}", overlay_ld.display());
        // The code kits (shared/kits.rs) after it: they run at its `__overlay_vma`. A resident-kit
        // link leaves them in .text (psoxide.ld takes every `.text.*`).
        if !kits_resident() {
            let kit_ld = out_dir.join("kit-overlay.ld");
            fs::write(&kit_ld, kit_link_script()).expect("write the code kit script");
            println!("cargo:rustc-link-arg=-T{}", kit_ld.display());
        }
        // The load overlay (loadovl.rs) over the packet scratch, or in .text on a resident link.
        let load_ld = out_dir.join("load-overlay.ld");
        fs::write(&load_ld, load_link_script(kits_resident()))
            .expect("write the load overlay script");
        println!("cargo:rustc-link-arg=-T{}", load_ld.display());
    }
    fs::write(
        out_dir.join("menu_overlay.rs"),
        format!("pub const MENU_OVERLAY_BYTES: usize = {MENU_OVERLAY_BYTES:#x};\n"),
    )
    .expect("write the menu overlay size");
    let kit_sets = write_kit_table(repo_root, &out_dir);
    // Development-board builds (feature devkit-ram, 8 MiB): the world arena is the absolute
    // symbol `WORLD_ARENA` above the retail 2 MiB (main.rs), so the retail RAM keeps only the
    // program. Never a shipping build: a retail console mirrors that address onto its own RAM.
    if env::var_os("CARGO_FEATURE_DEVKIT_RAM").is_some() {
        let devkit_ld = out_dir.join("devkit-ram.ld");
        fs::write(
            &devkit_ld,
            // Moving the arena out of retail RAM leaves hundreds of KiB of unused heap.
            // Probe the whole reserved stack plus another reserve for overrun evidence.
            // Clamp to BSS so even an unusually large debug image stays clear of statics.
            "WORLD_ARENA = 0x80200000;\n\
             __devkit_probe_start = MAX(__bss_end, __heap_end - STACK_RESERVE);\n\
             ASSERT(WORLD_ARENA >= __heap_end, \"the devkit arena overlaps the program\")\n",
        )
        .expect("write the devkit RAM script");
        println!("cargo:rustc-link-arg=-T{}", devkit_ld.display());
    }
    println!("cargo:rustc-link-arg=-T{}", ld.display());
    println!("cargo:rerun-if-changed={}", ld.display());
    // Optional linker map for PC-sample attribution. A link-only argument
    // leaves the emitted bytes untouched, unlike RUSTFLAGS, which enters
    // every crate's fingerprint and reshuffles the whole code layout (a
    // measured 133 KB of byte differences). Verified byte-identical with the
    // hook on and off before first use.
    // Optional function order for the I-cache (psoxide-pgo order/place). Like
    // the map it is a link-only argument: the code is the same, only its
    // addresses move. The file's name holds a hash of its contents, so a new
    // order reruns this script.
    println!("cargo:rerun-if-env-changed=PSOXIDE_LINK_ORDER");
    if let Some(order) = env::var_os("PSOXIDE_LINK_ORDER") {
        if !order.is_empty() {
            println!(
                "cargo:rustc-link-arg=--symbol-ordering-file={}",
                order.to_string_lossy()
            );
        }
    }
    println!("cargo:rerun-if-env-changed=HLPSX_LINK_MAP");
    if let Ok(map_path) = env::var("HLPSX_LINK_MAP") {
        if !map_path.is_empty() {
            println!("cargo:rustc-link-arg=-Map={map_path}");
        }
    }

    let (
        map_words,
        max_verts,
        max_faces,
        max_face_groups,
        max_leaves,
        max_ents,
        max_tex_slots,
        logic,
    ) = scan_room_budget(&kit_sets, repo_root);
    let max_logic = logic.max_records.max(1);
    let max_monsterclips = logic.max_clips.max(1);
    let clip_coord = if logic.wide_clip { "i32" } else { "i16" };
    let (pvs_faces, pvs_groups) = scan_pvs_capacity(repo_root);
    let (max_flyers, max_squids) = scan_actor_pools(repo_root);
    // Exact bound (the visible-face walk also stops at the cap); the old +64
    // drift guard cost 4 B a face in the live PVS links alone.
    let max_pvs_faces = round_up(pvs_faces, 32);
    let max_pvs_groups = round_up(pvs_groups, 32);
    let ModelBudget {
        model_words,
        model_verts: max_model_verts,
        max_viewmodel_words,
        max_viewmodel_geom_words,
        viewmodel_words,
        vm_pool_words,
        stream_order: model_stream_order,
    } = scan_model_budget(repo_root);
    let (viewmodel_verts, viewmodel_tris) = scan_viewmodel_signatures(repo_root);
    let (model_variant_offsets, model_variant_bytes) = scan_model_variant_index(repo_root);
    let mut pack_cache_entries = scan_pack_cache_budget(repo_root);
    {
        // Room-cluster copies: at most 48 per room (pack_order.rs ROOM_ALIAS_MAX), alias ids
        // outside the scanned data/ dirs.
        let rooms = fs::read_dir(repo_root.join("data/rooms"))
            .map(|dir| {
                dir.flatten()
                    .filter(|e| e.path().extension().is_some_and(|x| x == "psxc"))
                    .count()
                    / 2 // a world and a texture chunk per room
            })
            .unwrap_or(0);
        pack_cache_entries += round_up(rooms * 48, 32);
    }
    let regression_viewpoints = [64usize, 23, 18, 94, 6, 9, 11, 97]
        .map(|map_index| regression_viewpoint(repo_root, map_index));
    assert_eq!(max_face_groups % 32, 0);
    assert!(MODEL_INDEX_VERTEX_LIMIT <= 1 << 10);
    write_reference_checkpoint(&out_dir);
    write_probe_script(&out_dir);
    let talk_voices = talk_voice_layout(repo_root);
    // TALK_VOICES and the model variant tables are read only by the load overlay
    // (init_prop_state, stream_map_models), so they ride in its image instead of .data.
    let budget = format!(
        "pub const TALK_VOICE_MAPS: usize = {};\n\
         #[cfg_attr(target_arch = \"mips\", link_section = \".rodata.overlay.load.talk_voices\")]\n\
         pub static TALK_VOICES: [[u8; 7]; TALK_VOICE_MAPS] = {talk_voices:?};\n\
         pub const MAP_WORDS: usize = {map_words};\n\
         pub const MODEL_WORDS: usize = {model_words};\n\
         pub const MAX_VERTS: usize = {max_verts};\n\
         pub const MAX_MODEL_VERTS: usize = {max_model_verts};\n\
         pub const MAX_VIEWMODEL_WORDS: usize = {max_viewmodel_words};\n\
         pub const MAX_VIEWMODEL_GEOM_WORDS: usize = {max_viewmodel_geom_words};\n\
         pub const VM_POOL_WORDS: usize = {vm_pool_words};\n\
         pub const VIEWMODEL_CHUNK_WORDS: [usize; 15] = {viewmodel_words:?};\n\
         #[cfg(feature = \"debug-weapon-gallery\")]\n\
         pub const VIEWMODEL_VERTS: [u16; 15] = {viewmodel_verts:?};\n\
         #[cfg(feature = \"debug-weapon-gallery\")]\n\
         pub const VIEWMODEL_TRIS: [u16; 15] = {viewmodel_tris:?};\n\
         pub const MODEL_STREAM_ORDER: [u8; {MODEL_TYPES}] = {model_stream_order:?};\n\
         #[cfg_attr(target_arch = \"mips\", link_section = \".rodata.overlay.load.model_variant_offsets\")]\n\
         pub static MODEL_VARIANT_OFFSETS: [u16; {}] = {model_variant_offsets:?};\n\
         #[cfg_attr(target_arch = \"mips\", link_section = \".rodata.overlay.load.model_variant_bytes\")]\n\
         pub static MODEL_VARIANT_BYTES: [u8; {}] = {model_variant_bytes:?};\n\
         #[cfg(feature = \"debug-regression-viewpoints\")]\n\
         pub const REGRESSION_VIEWPOINTS: [([i32; 3], u16, i16); 8] = {regression_viewpoints:?};\n\
         pub const MAX_FACES: usize = {max_faces};\n\
         pub const MAX_FACE_GROUPS: usize = {max_face_groups};\n\
         pub const MAX_PVS_FACES: usize = {max_pvs_faces};\n\
         pub const MAX_PVS_GROUPS: usize = {max_pvs_groups};\n\
         pub const MAX_LEAVES: usize = {max_leaves};\n\
         pub const MAX_ENTS: usize = {max_ents};\n\
         pub const MAX_LOGIC: usize = {max_logic};\n\
         pub const MAX_MONSTERCLIP: usize = {max_monsterclips};\n\
         pub type ClipCoord = {clip_coord};\n\
         pub const MAX_FLYERS: usize = {max_flyers};\n\
         pub const MAX_SQUIDS: usize = {max_squids};\n\
         pub const FLYER_PROP_TYPE: u8 = {FLYER_PROP_TYPE};\n\
         pub const MAX_TEX_SLOTS: usize = {max_tex_slots};\n\
         pub const PACK_CACHE_ENTRIES: usize = {pack_cache_entries};\n",
        talk_voices.len(),
        model_variant_offsets.len(),
        model_variant_bytes.len(),
    );
    fs::write(out_dir.join("room_budget.rs"), budget).expect("write generated room budget");
}

/// The code kits' link script (shared/kits.rs): each kit is an overlay member running `offset`
/// bytes into the host (`__overlay_vma`, psoxide-overlay.ld), one OVERLAY per place, so ld.lld
/// allows the kits over the host and over each other. `__kit_<i>_end` is where kit `i` ends from
/// the host's start (read by kit.rs to check a map's image). `psx-exe --overlay` writes each
/// member as it runs; hl-build composes a map's image from its kits' members. The load addresses
/// only keep the members' file bytes apart in the ELF (nothing loads from them). NOCROSSREFS: no
/// kit refers to another, as a map may load one without the other. The link fails if a kit
/// outgrows its slot, except in a PGO collect build (`collect`): its code is not yet laid out by
/// the profile, so a kit can be larger there, and it only replays maps without kits
/// (`write_kit_table` checks), so no map of it loads two kits that could meet.
/// `HLPSX_KITS_RESIDENT` (hl-build sets it for the profile-collecting build only): the kits link
/// into the resident image and every map runs its kits from there, with no kit image read and no
/// reserve. The collect build's unprofiled code is larger than the slots the shipping build's
/// kits are sized for, and its tapes visit maps with kits.
fn kits_resident() -> bool {
    println!("cargo:rerun-if-env-changed=HLPSX_KITS_RESIDENT");
    env::var_os("HLPSX_KITS_RESIDENT").is_some_and(|value| !value.is_empty())
}

fn kit_link_script() -> String {
    let mut offsets: Vec<usize> = kits::KITS.iter().map(|kit| kit.offset).collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut overlays = String::new();
    for (place, &offset) in offsets.iter().enumerate() {
        overlays.push_str(&format!(
            "    OVERLAY __overlay_vma + {offset:#x} : AT({lma:#x}) {{\n",
            lma = 0x0060_0000 + place * 0x1_0000
        ));
        for kit in kits::KITS.iter().filter(|kit| kit.offset == offset) {
            let name = kit.name;
            overlays.push_str(&format!(
                "        .overlay.kit.{name} {{ *(.text.kit.{name}.* .rodata.kit.{name}.* .data.kit.{name}.*) }}\n"
            ));
        }
        overlays.push_str("    }\n");
    }
    let mut symbols = String::new();
    let mut asserts = String::new();
    let mut sections = String::new();
    for (index, kit) in kits::KITS.iter().enumerate() {
        let name = kit.name;
        symbols.push_str(&format!(
            "    __kit_{index}_end = {offset:#x} + SIZEOF(.overlay.kit.{name});\n",
            offset = kit.offset
        ));
        asserts.push_str(&format!(
            "ASSERT(__kit_{index}_end <= {end:#x}, \"the {name} code kit outgrew its slot (shared/kits.rs)\")\n",
            end = kit.offset + kit.slot
        ));
        sections.push_str(&format!(" .overlay.kit.{name}"));
    }
    format!("SECTIONS {{\n{overlays}{symbols}}}\nINSERT BEFORE .bss;\nNOCROSSREFS({sections} )\n{asserts}")
}

/// The load overlay's link script (game/src/loadovl.rs): the code a map load alone runs
/// (`.text.overlay.load.*`) runs over the packet scratch (`.bss.load_host`), both members of one
/// OVERLAY so that ld.lld allows the overlap. It goes right after the world arena's overlays
/// (psoxide-overlay.ld's `__overlay_end`) and ends at `__overlay_tail_end`, where psoxide.ld
/// then starts `.bss`; `_start` zeroes it with the rest.
/// The load address only keeps the section's file bytes apart in the ELF (a physical alias
/// past every kit's). `psx-exe --overlay .overlay.load` writes the image hl-build puts on every
/// room's texture chunk. The image, padded to a sector as psx-exe writes it, must decode in
/// place inside the host with a margin of 1 KB (hl-build verifies the decode at that margin).
/// Library functions only the load calls join it by their v0-mangled names (in .text.* or, as
/// PGO cold code, .text.unlikely.*): the voice pack and PVS checks, the gameplay text atlas upload,
/// the pack table's persistent rows and the room's speech window split, each called from the load's
/// own code alone. A function
/// that only some links call from the load alone stays out: the display flip, for one, is called
/// from `main` in the retail-arena link. (The face-run count of a streamed model stays resident
/// too: its code has a load-delay hazard, which the image's patcher fixes and an overlay must
/// not carry.) A resident caller outside the load would run over drawn packets.
/// A resident link (the collect build) leaves the code in .text and only defines the size.
fn load_link_script(resident: bool) -> String {
    if resident {
        return "__load_overlay_bytes = 0;\n".to_string();
    }
    "SECTIONS {\n\
     \x20   OVERLAY __overlay_end : NOCROSSREFS AT(0x00780000) {\n\
     \x20       .overlay.loadhost { *(.bss.load_host .bss.load_host.*) }\n\
     \x20       .overlay.load {\n\
     \x20           *(.text.overlay.load.* .rodata.overlay.load.*)\n\
     \x20           *(.text*._R*11psx_goldsrc4hsfx*18load_dialogue_pack*)\n\
     \x20           *(.text*._R*11psx_goldsrc4hsfx*26load_compact_dialogue_pack*)\n\
     \x20           *(.text*._R*11psx_goldsrc4hsfx*10upload_map*)\n\
     \x20           *(.text*._R*9hl_format8pvs_pair8validate .text*._R*9hl_format8pvs_pair13validate_room*)\n\
     \x20           *(.text*._R*6hltext21upload_gameplay_atlas)\n\
     \x20           *(.text*._R*12chunk_stream*24prime_persistent_entries*)\n\
     \x20           *(.text*._R*9hl_format12voice_window5split)\n\
     \x20       }\n\
     \x20   }\n\
     \x20   __overlay_tail_end = .;\n\
     \x20   __load_overlay_bytes = SIZEOF(.overlay.load);\n\
     }\n\
     INSERT BEFORE .bss;\n\
     ASSERT(((SIZEOF(.overlay.load) + 0x7FF) & ~0x7FF) + 0x400 <= SIZEOF(.overlay.loadhost), \
     \"the load overlay, padded to a sector, outgrew the packet scratch it runs in (game/build.rs)\")\n"
        .to_string()
}

/// `kits.rs`: the code kits of every campaign map (`game/kits.txt`, by map-list order), which
/// `kit::begin_map` reads before the map's first staging write, and the kits' linked ends.
fn write_kit_table(repo: &std::path::Path, out_dir: &std::path::Path) -> Vec<kits::Set> {
    let table_path = repo.join("game/kits.txt");
    let map_list = repo.join("host/hl-content/map-list.txt");
    println!("cargo:rerun-if-changed={}", table_path.display());
    println!("cargo:rerun-if-changed={}", map_list.display());
    let table = fs::read_to_string(&table_path).expect("read game/kits.txt");
    let maps = fs::read_to_string(map_list).expect("read campaign map list");
    let sets: Vec<u32> = maps
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|map| {
            let set = kits::kits_of_map(&table, map).unwrap_or_else(|error| panic!("{error}"));
            if let Some((a, b)) = kits::overlap(set) {
                panic!("game/kits.txt: {map} loads {a} and {b}, whose slots share bytes (shared/kits.rs)");
            }
            set
        })
        .collect();
    // The distinct sets, the empty one first: each map keeps a byte (its set's index).
    let mut distinct = vec![kits::NONE];
    for &set in &sets {
        if !distinct.contains(&set) {
            distinct.push(set);
        }
    }
    let set_of_map: Vec<u8> = sets
        .iter()
        .map(|set| distinct.iter().position(|d| d == set).expect("listed") as u8)
        .collect();
    let sectors: Vec<u8> = distinct
        .iter()
        .map(|&set| {
            u8::try_from(kits::reserve_bytes(set) / 2048).expect("a kit reserve under 255 sectors")
        })
        .collect();
    let resident = kits_resident();
    let offsets: Vec<u16> = kits::KITS
        .iter()
        .map(|kit| u16::try_from(kit.offset).expect("a kit place under 64 KiB"))
        .collect();
    let mut externs = String::new();
    let mut ends = String::new();
    for index in 0..kits::KITS.len() {
        if resident {
            ends.push_str("        0,\n");
        } else {
            externs.push_str(&format!("    static __kit_{index}_end: u32;\n"));
            ends.push_str(&format!(
                "        core::ptr::addr_of!(__kit_{index}_end) as usize,\n"
            ));
        }
    }
    fs::write(
        out_dir.join("kits.rs"),
        format!(
            "/// The kits are linked into the resident image (`HLPSX_KITS_RESIDENT`, the collect build).\n\
             pub const KITS_RESIDENT: bool = {resident};\n\
             /// Each map's set of code kits (game/kits.txt), by map index: an index into `KIT_SETS`.\n\
             pub const KIT_SET_OF_MAP: [u8; {}] = {set_of_map:?};\n\
             /// The distinct sets of kits maps load (`kits::Set`), the empty one first.\n\
             pub const KIT_SETS: [u32; {}] = {distinct:?};\n\
             /// Sectors of the world arena's head each set reserves (`kits::reserve_bytes`).\n\
             pub const KIT_RESERVE_SECTORS: [u8; {}] = {sectors:?};\n\
             /// Each kit's place, in bytes from the host's start (`kits::KITS`, kept out of the image).\n\
             pub const KIT_OFFSETS: [u16; {}] = {offsets:?};\n\
             extern \"C\" {{\n\
             // Where each kit ends, from the host's start (kit-overlay.ld): only the addresses are taken.\n\
             {externs}}}\n\
             /// Where each kit ends, in bytes from the host's start.\n\
             pub fn kit_ends() -> [usize; {}] {{\n\
             #[allow(unused_unsafe)]\n\
             // SAFETY: link-time symbols; only their addresses are read.\n\
             unsafe {{ [\n{ends}    ] }}\n}}\n",
            sets.len(),
            distinct.len(),
            distinct.len(),
            kits::KITS.len(),
            kits::KITS.len(),
        ),
    )
    .expect("write the kit table");
    sets
}
