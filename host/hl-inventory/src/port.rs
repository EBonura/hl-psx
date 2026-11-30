//! Deliverable B input: what the port has at a git ref, from its own tables and
//! code (committed files, read through `git archive`) and, when given, a cook
//! tree built from that branch (its `.hlpsx/reports`, `data/rooms` and cook stamp).

use crate::row;
use crate::tsv::Table;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Materialise the tracked sources of `rev` under `dir` (once per commit).
fn archive(repo: &Path, rev: &str, dir: &Path) -> Result<(), String> {
    let stamp = dir.join(".rev");
    if fs::read_to_string(&stamp).ok().as_deref() == Some(rev) {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let sh = format!(
        "git -C '{}' archive {rev} host game shared | tar -x -C '{}'",
        repo.display(),
        dir.display()
    );
    let st = Command::new("/bin/sh")
        .arg("-c")
        .arg(&sh)
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(format!("archive of {rev} failed"));
    }
    fs::write(&stamp, rev).map_err(|e| e.to_string())
}

fn read_tree(root: &Path, ext: &str, out: &mut Vec<(String, String)>) {
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    v.sort();
    for p in v {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if p.is_dir() {
            if name != "target" && !name.starts_with('.') {
                read_tree(&p, ext, out);
            }
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            if let Ok(t) = fs::read_to_string(&p) {
                out.push((p.to_string_lossy().into_owned(), t));
            }
        }
    }
}

/// Every double-quoted literal in Rust text (raw strings and escapes kept simple).
fn literals(text: &str, out: &mut BTreeSet<String>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        // skip line comments, but keep doc comments' backticked names out too
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i] == b'\'' {
            // char literal or lifetime: skip a short char literal
            if b.get(i + 2) == Some(&b'\'') {
                i += 3;
                continue;
            }
            if b.get(i + 1) == Some(&b'\\') && b.get(i + 3) == Some(&b'\'') {
                i += 4;
                continue;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            let s = i + 1;
            let mut j = s;
            while j < b.len() && b[j] != b'"' {
                if b[j] == b'\\' {
                    j += 1;
                }
                j += 1;
            }
            let lit = &text[s..j.min(b.len())];
            if !lit.is_empty() && lit.len() < 120 && !lit.contains('\n') {
                out.insert(lit.to_ascii_lowercase());
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
}

/// Identifiers, plus bare integers 1000..=9999 (studio event ids such as 1004, 5001).
fn idents(text: &str, out: &mut BTreeSet<String>) {
    for w in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()) && !w.starts_with('0') {
            out.insert(w.to_string());
        }
        if w.len() > 2
            && w.chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        {
            out.insert(w.to_string());
        }
    }
}

fn csv_to_table(src: &Path, name: &str, rev: &str) -> Result<Option<Table>, String> {
    let Ok(text) = fs::read_to_string(src) else {
        return Ok(None);
    };
    let mut lines = text.lines();
    let Some(h) = lines.next() else {
        return Ok(None);
    };
    let mut header: Vec<&str> = vec!["ref"];
    header.extend(h.split(','));
    let mut t = Table::new(name, &header);
    for l in lines {
        let mut f: Vec<&str> = vec![rev];
        f.extend(l.split(','));
        f.resize(header.len(), "");
        f.truncate(header.len());
        t.row(&f);
    }
    Ok(Some(t))
}

fn u16_at(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0)
}
fn i32_at(d: &[u8], o: usize) -> i32 {
    d.get(o..o + 4)
        .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
        .unwrap_or(0)
}

/// `pub const NAME: u8 = N;` inside `pub mod logic` of shared/hl-format at the ref.
fn logic_kind_names(fmt_lib: &str) -> std::collections::BTreeMap<u8, String> {
    let mut m = std::collections::BTreeMap::new();
    let Some(start) = fmt_lib.find("pub mod logic") else {
        return m;
    };
    for l in fmt_lib[start..].lines().skip(1) {
        let t = l.trim();
        if t.starts_with("pub mod ") {
            break;
        }
        if let Some(rest) = t.strip_prefix("pub const ") {
            if let Some((name, val)) = rest.split_once(": u8 = ") {
                if name.starts_with("LOGIC_")
                    || name.starts_with("SCRIPTED_")
                    || name.starts_with("USE_")
                {
                    continue;
                }
                if let Ok(v) = val.trim_end_matches(';').trim().parse::<u8>() {
                    m.entry(v).or_insert_with(|| name.to_string());
                }
            }
        }
    }
    m
}

pub fn run(
    repo: &Path,
    rev: &str,
    cook_tree: &str,
    out: &Path,
    declared: Option<&Path>,
) -> Result<(), String> {
    let sha = git(repo, &["rev-parse", rev])?.trim().to_string();
    let src = out.join("src");
    archive(repo, &sha, &src)?;
    let mut meta = Table::new("port_meta", &["ref", "key", "value"]);
    row![meta; rev, "sha", sha];

    // ---- committed tables
    let rd = |p: &str| fs::read_to_string(src.join(p)).unwrap_or_default();
    let mut tc = Table::new(
        "port_contract",
        &[
            "ref", "class", "item", "status", "evidence", "tested", "note",
        ],
    );
    for l in rd("host/hl-content/entity-contract.txt").lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = l.splitn(6, '|').collect();
        if f.len() < 3 {
            continue;
        }
        for item in f[1].split(',') {
            row![tc; rev, f[0].to_ascii_lowercase(), item.trim().to_ascii_lowercase(), f[2],
                f.get(3).unwrap_or(&""), f.get(4).unwrap_or(&""), f.get(5).unwrap_or(&"")];
        }
    }
    let mut ts = Table::new("port_support", &["ref", "class", "status", "note"]);
    for l in rd("host/hl-content/entity-support.txt").lines() {
        if l.starts_with('#') || l.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = l.splitn(3, '|').collect();
        row![ts; rev, f[0].to_ascii_lowercase(), f.get(1).unwrap_or(&""), f.get(2).unwrap_or(&"")];
    }
    // model roster: `type|model|spec`; spec entries `SEQ:POSES` (SEQ an index or a label),
    // `NAME=SEQ` (alias to another clip) or `NAME=@SLOT` (alias to a slot)
    let mut tr = Table::new(
        "port_roster",
        &["ref", "type", "model", "entry", "seq", "poses", "alias_of"],
    );
    for l in rd("host/hl-content/model-roster.txt").lines() {
        if l.starts_with('#') || l.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = l.splitn(3, '|').collect();
        if f.len() < 3 {
            continue;
        }
        for (k, e) in f[2].split(',').enumerate() {
            let e = e.trim();
            if let Some((n, a)) = e.split_once('=') {
                row![tr; rev, f[0], f[1].to_ascii_lowercase(), k, n.to_ascii_lowercase(), "", a.to_ascii_lowercase()];
            } else if let Some((s, p)) = e.split_once(':') {
                row![tr; rev, f[0], f[1].to_ascii_lowercase(), k, s.to_ascii_lowercase(), p, ""];
            } else {
                row![tr; rev, f[0], f[1].to_ascii_lowercase(), k, e.to_ascii_lowercase(), "", ""];
            }
        }
    }
    let mut tsc = Table::new(
        "port_sound_contract",
        &["ref", "class", "state", "port", "evidence", "note"],
    );
    for l in rd("host/hl-content/sound-contract.txt").lines() {
        if l.starts_with('#') || l.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = l.splitn(5, '|').collect();
        if f.len() < 3 {
            continue;
        }
        row![tsc; rev, f[0].to_ascii_lowercase(), f[1], f[2], f.get(3).unwrap_or(&""), f.get(4).unwrap_or(&"")];
    }
    let mut tml = Table::new("port_maps", &["ref", "map", "list_index"]);
    for (i, l) in rd("host/hl-content/map-list.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .enumerate()
    {
        row![tml; rev, l.split_whitespace().next().unwrap_or(""), i];
    }

    // ---- source facts: literals and identifiers of the cook and of the game
    let mut cook = Vec::new();
    for d in [
        "host/hl-bsp/src",
        "host/hl-build",
        "host/hl-content/src",
        "shared/hl-format/src",
    ] {
        read_tree(&src.join(d), "rs", &mut cook);
    }
    let mut game = Vec::new();
    read_tree(&src.join("game/src"), "rs", &mut game);
    // the game's build script turns cooked tables into code (studio event ticks among them)
    if let Ok(t) = fs::read_to_string(src.join("game/build.rs")) {
        game.push(("game/build.rs".into(), t));
    }
    let mut tl = Table::new("port_literals", &["ref", "tree", "literal"]);
    let mut tid = Table::new("port_idents", &["ref", "tree", "ident"]);
    for (tree, files) in [("cook", &cook), ("game", &game)] {
        let mut lits = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for (_, t) in files.iter() {
            literals(t, &mut lits);
            idents(t, &mut ids);
        }
        for l in lits {
            row![tl; rev, tree, l];
        }
        for i in ids {
            row![tid; rev, tree, i];
        }
    }
    // monster classname -> actor type: `"monster_x" => N` in the cook (hl-bsp)
    let mut tat = Table::new("port_actor_types", &["ref", "class", "type", "fn"]);
    for (_, t) in cook.iter().filter(|(p, _)| p.contains("hl-bsp")) {
        let mut cur_fn = String::new();
        for l in t.lines() {
            let s = l.trim();
            if let Some(r) = s.strip_prefix("fn ").or_else(|| s.strip_prefix("pub fn ")) {
                cur_fn = r.split('(').next().unwrap_or("").to_string();
            }
            if let Some(r) = s.strip_prefix('"') {
                if let Some((name, rest)) = r.split_once("\" => ") {
                    let num: String = rest
                        .trim_start_matches("Some(")
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if !num.is_empty() && (name.starts_with("monster_") || name.ends_with(".mdl")) {
                        row![tat; rev, name.to_ascii_lowercase(), num, cur_fn];
                    }
                }
            }
        }
    }
    // classname -> cooked logic kind: `"a" | "b" => LOGIC_X` arms in the cook
    let mut tck = Table::new("port_class_kinds", &["ref", "class", "kind_name"]);
    for (_, t) in cook.iter().filter(|(p, _)| p.contains("hl-bsp")) {
        let mut pending: Vec<String> = Vec::new();
        for l in t.lines() {
            let s = l.trim();
            if s.starts_with("//") {
                continue;
            }
            let mut lits = BTreeSet::new();
            let pre = s.split("=>").next().unwrap_or("");
            if pre.trim_start().starts_with('"') || pre.trim_start().starts_with("| \"") {
                literals(pre, &mut lits);
            }
            pending.extend(lits);
            if let Some(p) = s.find("=> LOGIC_") {
                let k: String = s[p + 3..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                for c in pending.drain(..) {
                    row![tck; rev, c, k.trim_start_matches("LOGIC_")];
                }
            } else if s.contains("=>") || !(s.starts_with('"') || s.starts_with('|')) {
                pending.clear();
            }
        }
    }
    // studio events the game reads: anim_event RULES (actor type, roster slot)
    let mut tae = Table::new("port_event_rules", &["ref", "type", "slot"]);
    let ae = rd("shared/hl-format/src/anim_event.rs");
    if let Some(p) = ae.find("pub const RULES") {
        let body = &ae[p..ae[p..].find("];").map(|e| p + e).unwrap_or(ae.len())];
        for part in body.split('(').skip(1) {
            let inner = part.split(')').next().unwrap_or("");
            let mut f = inner.split(',').map(str::trim);
            if let (Some(a), Some(b)) = (f.next(), f.next()) {
                row![tae; rev, a, b];
            }
        }
    }

    // ---- declared port task table, evidence checked at this ref
    let mut tt = Table::new(
        "port_tasks",
        &[
            "ref",
            "task",
            "status",
            "where_found",
            "evidence",
            "evidence_found",
            "note",
        ],
    );
    if let Some(d) = declared {
        let game_ids: BTreeSet<String> = {
            let mut s = BTreeSet::new();
            for (_, t) in &game {
                idents(t, &mut s);
            }
            s
        };
        for l in fs::read_to_string(d)
            .map_err(|e| format!("{}: {e}", d.display()))?
            .lines()
            .skip(1)
        {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() < 5 {
                continue;
            }
            let found = if f[3] == "-" {
                "-".to_string()
            } else {
                (game_ids.contains(f[3]) as u8).to_string()
            };
            row![tt; rev, f[0], f[1], f[2], f[3], found, f[4]];
        }
    }

    // ---- cook tree
    if cook_tree != "-" {
        let ct = PathBuf::from(cook_tree);
        let stamp = fs::read_to_string(ct.join("data/.hlpsx-cook.json")).unwrap_or_default();
        let cook_rev = stamp
            .lines()
            .find(|l| l.contains("\"hl_psx_revision\""))
            .and_then(|l| l.split('"').nth(3))
            .unwrap_or("")
            .to_string();
        row![meta; rev, "cook_tree", ct.display()];
        row![meta; rev, "cook_revision", cook_rev];
        if !cook_rev.is_empty() {
            let roots = [
                "host/hl-bsp",
                "host/hl-content",
                "host/hl-build",
                "shared/hl-format",
            ];
            let mut a = vec!["diff", "--name-only", cook_rev.as_str(), sha.as_str(), "--"];
            a.extend(roots);
            let changed = git(repo, &a)
                .map(|s| s.lines().count().to_string())
                .unwrap_or_else(|e| format!("unknown ({e})"));
            row![meta; rev, "cook_source_files_changed_since_cook", changed];
            let anc = Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(["merge-base", "--is-ancestor", &cook_rev, &sha])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            row![meta; rev, "cook_revision_is_ancestor", anc as u8];
        }
        let rep = ct.join(".hlpsx/reports");
        for (f, n) in [
            ("entity-coverage.csv", "port_cook_entity_coverage"),
            ("animation-parity.csv", "port_cook_anim_parity"),
            ("model-animation-coverage.csv", "port_cook_model_anim"),
            ("model-residency.csv", "port_cook_model_residency"),
            ("model-clip-residency.csv", "port_cook_clip_residency"),
        ] {
            if let Some(t) = csv_to_table(&rep.join(f), n, rev)? {
                t.write(out)?;
            }
        }
        // cooked logic records per map: room_{2i}.psxc is map i of the map list
        let names = logic_kind_names(&rd("shared/hl-format/src/lib.rs"));
        let maps: Vec<String> = rd("host/hl-content/map-list.txt")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.split_whitespace().next().unwrap_or("").to_string())
            .collect();
        let mut tlog = Table::new(
            "port_logic",
            &[
                "ref",
                "map",
                "rec",
                "kind",
                "kind_name",
                "targetname",
                "target",
                "killtarget",
                "spawnflags",
                "outputs",
                "arg0_name",
                "arg1_name",
            ],
        );
        for (i, m) in maps.iter().enumerate() {
            let Ok(d) = fs::read(ct.join(format!("data/rooms/room_{}.psxc", i * 2))) else {
                continue;
            };
            if d.get(0..3) != Some(b"HLM") {
                continue;
            }
            let off = i32_at(&d, 48) as usize;
            let n = u16_at(&d, off) as usize;
            let n_aux = u16_at(&d, off + 2) as usize;
            let n_names = u16_at(&d, off + 4) as usize;
            let recs = off + 8;
            let aux = recs + n * 64;
            let offs = aux + n_aux * 4;
            let base = offs + n_names * 2;
            let name = |id: u16| -> String {
                if id == 0 || id as usize > n_names {
                    return String::new();
                }
                let o = base + u16_at(&d, offs + (id as usize - 1) * 2) as usize;
                let e = d[o.min(d.len())..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|p| o + p)
                    .unwrap_or(o);
                String::from_utf8_lossy(&d[o.min(d.len())..e.min(d.len())]).into_owned()
            };
            for r in 0..n {
                let o = recs + r * 64;
                let kind = d[o];
                let first = u16_at(&d, o + 12) as usize;
                let cnt = d[o + 14] as usize;
                let outs: Vec<String> =
                    if names.get(&kind).map(String::as_str) == Some("MULTI_MANAGER") {
                        (0..cnt)
                            .map(|k| name(u16_at(&d, aux + (first + k) * 4)))
                            .collect()
                    } else {
                        Vec::new()
                    };
                row![tlog; rev, m, r, kind, names.get(&kind).cloned().unwrap_or_default(), name(u16_at(&d, o + 4)),
                    name(u16_at(&d, o + 6)), name(u16_at(&d, o + 8)), u16_at(&d, o + 2), outs.join(";"),
                    name(u16_at(&d, o + 22)), name(u16_at(&d, o + 24))];
            }
        }
        tlog.write(out)?;
    }
    for t in [
        &meta, &tc, &ts, &tr, &tsc, &tml, &tl, &tid, &tat, &tae, &tt, &tck,
    ] {
        t.write(out)?;
    }
    eprintln!(
        "port {rev} ({}): {} contract rows, {} roster entries",
        &sha[..12],
        tc.rows,
        tr.rows
    );
    Ok(())
}
