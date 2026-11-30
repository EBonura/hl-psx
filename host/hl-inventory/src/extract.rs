//! Deliverable A: raw tables from the original game's data (the player's own
//! install, read in place) and the public SDK sources. Readers are the repo's
//! own: hl-census (BSP entity lump and lump directory, map list, fire-edge
//! rules), hl-catalogue (studio model reader, SDK sound/model/event scan).

use crate::mdl;
use crate::row;
use crate::sdk::Sdk;
use crate::sdkai::Ai;
use crate::tsv::Table;
use hl_census::bsp::{self, Ent};
use hl_census::census::map_list;
use hl_census::graph;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
pub const LUMP_NAMES: [&str; 15] = [
    "entities",
    "planes",
    "textures",
    "vertexes",
    "visibility",
    "nodes",
    "texinfo",
    "faces",
    "lighting",
    "clipnodes",
    "leaves",
    "marksurfaces",
    "edges",
    "surfedges",
    "models",
];
const LUMP_ENTRY: [usize; 15] = [1, 20, 1, 12, 1, 24, 40, 20, 1, 8, 28, 2, 4, 4, 64];

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            out.push(p);
        }
    }
}

fn rel(base: &Path, p: &Path) -> String {
    p.strip_prefix(base)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase()
}

/// titles.txt: KEY { text } blocks.
fn titles(valve: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(b) = fs::read(valve.join("titles.txt")) else {
        return out;
    };
    let text = String::from_utf8_lossy(&b);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i + 1] == "{" && !lines[i].starts_with("//") && !lines[i].is_empty() {
            let key = lines[i].split_whitespace().next().unwrap_or("").to_string();
            let mut j = i + 2;
            let mut body = Vec::new();
            while j < lines.len() && lines[j] != "}" {
                body.push(lines[j]);
                j += 1;
            }
            out.insert(key.to_ascii_uppercase(), body.join(" "));
            i = j;
        }
        i += 1;
    }
    out
}

/// Entity classes whose `target` is a path or a look-at point, not a fire.
fn path_target(class: &str) -> bool {
    matches!(
        class,
        "path_corner"
            | "path_track"
            | "func_train"
            | "func_tracktrain"
            | "func_trackchange"
            | "func_trackautochange"
    )
}

pub fn run(valve: &Path, sdk_dir: &Path, repo: &Path, out: &Path) -> Result<(), String> {
    let maps = map_list(&repo.join("host/hl-content/map-list.txt"))?;
    let mut errors = Table::new("errors", &["where", "error"]);
    let titles = titles(valve);

    // ------------------------------------------------------------- maps
    let mut ents: BTreeMap<String, Vec<Ent>> = BTreeMap::new();
    let mut tmaps = Table::new(
        "maps",
        &[
            "map",
            "list_index",
            "file_bytes",
            "entities",
            "brush_models",
            "planes",
            "texinfo",
            "faces",
            "leaves",
            "nodes",
            "clipnodes",
            "vertexes",
            "edges",
            "marksurfaces",
            "miptex",
            "miptex_embedded",
            "lighting_bytes",
            "visibility_bytes",
            "entity_bytes",
            "wad",
            "skyname",
            "chaptertitle_key",
            "light_styles_used",
        ],
    );
    let mut ttex = Table::new("map_textures", &["map", "texture", "faces", "embedded"]);
    let mut tsty = Table::new("map_styles", &["map", "style", "faces"]);
    for (mi, m) in maps.iter().enumerate() {
        let path = valve.join("maps").join(format!("{m}.bsp"));
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                row![errors; m, e];
                continue;
            }
        };
        let e = match bsp::load_map(&path) {
            Ok(e) => e,
            Err(err) => {
                row![errors; m, err];
                continue;
            }
        };
        let l = bsp::lumps(&bytes);
        let n = |i: usize| l[i].1 / LUMP_ENTRY[i];
        let mt = bsp::miptex(&bytes);
        let faces = bsp::face_textures_styles(&bytes);
        let mut tex_faces: BTreeMap<i32, usize> = BTreeMap::new();
        let mut styles: BTreeMap<u8, usize> = BTreeMap::new();
        for (t, s) in &faces {
            *tex_faces.entry(*t).or_default() += 1;
            for &st in s {
                if st != 255 {
                    *styles.entry(st).or_default() += 1;
                }
            }
        }
        for (t, nf) in &tex_faces {
            let (name, emb) = mt
                .get(*t as usize)
                .cloned()
                .unwrap_or_else(|| (format!("#{t}"), false));
            row![ttex; m, name.to_ascii_lowercase(), nf, emb as u8];
        }
        for (s, nf) in &styles {
            row![tsty; m, s, nf];
        }
        let ws = e.iter().find(|x| x.class() == "worldspawn");
        let wsv = |k: &str| ws.and_then(|w| w.get(k)).unwrap_or("").to_string();
        let wads: Vec<String> = wsv("wad")
            .split(';')
            .filter(|w| !w.is_empty())
            .map(|w| {
                w.rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(w)
                    .to_ascii_lowercase()
            })
            .collect();
        row![tmaps; m, mi, bytes.len(), e.len(), n(14), n(1), n(6), n(7), n(10), n(5), n(9), n(3), n(12), n(11),
            mt.len(), mt.iter().filter(|x| x.1).count(), l[8].1, l[4].1, l[0].1, wads.join(";"), wsv("skyname"),
            wsv("chaptertitle"), styles.keys().map(|s| s.to_string()).collect::<Vec<_>>().join(";")];
        ents.insert(m.clone(), e);
    }
    tmaps.write(out)?;
    ttex.write(out)?;
    tsty.write(out)?;

    // ------------------------------------------------------------- level graph + chapters
    let mut tlinks = Table::new(
        "level_links",
        &[
            "from_map",
            "ent",
            "targetname",
            "to_map",
            "landmark",
            "use_only",
            "to_shipped",
            "landmark_in_from",
            "landmark_in_to",
            "back_link",
        ],
    );
    let mut tland = Table::new("landmarks", &["map", "ent", "name", "origin"]);
    let changes = graph::level_changes(&ents);
    let has_lm = |map: &str, name: &str| {
        ents.get(map).is_some_and(|es| {
            es.iter()
                .any(|e| e.class() == "info_landmark" && e.targetname() == name)
        })
    };
    for (m, es) in &ents {
        for (i, e) in es.iter().enumerate() {
            if e.class() == "trigger_changelevel" {
                let to = e.get("map").unwrap_or("").to_ascii_lowercase();
                let lm = e.get("landmark").unwrap_or("");
                let back = changes.iter().any(|c| c.from == to && c.to == *m);
                row![tlinks; m, i, e.targetname(), to, lm, (e.spawnflags() & 2 != 0) as u8, ents.contains_key(&to) as u8,
                    has_lm(m, lm) as u8, has_lm(&to, lm) as u8, back as u8];
            }
            if e.class() == "info_landmark" {
                row![tland; m, i, e.targetname(), e.get("origin").unwrap_or("")];
            }
        }
    }
    tlinks.write(out)?;
    tland.write(out)?;

    // Chapter: a map's own worldspawn chaptertitle, else the chapter of the map that first
    // reaches it in a breadth-first walk of the changelevel graph from the first map of the
    // map list and from each titled map that walk does not reach (the Hazard Course).
    let mut chapter: BTreeMap<String, (String, String, usize)> = BTreeMap::new(); // map -> (key, parent, bfs order)
                                                                                  // A chaptertitle whose titles.txt text is empty (c4a1b to c4a1f) starts no chapter.
    let title_of = |m: &str| -> Option<String> {
        ents.get(m)
            .and_then(|es| es.iter().find(|e| e.class() == "worldspawn"))
            .and_then(|w| w.get("chaptertitle"))
            .map(str::to_ascii_uppercase)
            .filter(|t| titles.get(t).is_some_and(|x| !x.trim().is_empty()))
    };
    let mut roots: Vec<String> = maps.first().cloned().into_iter().collect();
    let mut order = 0usize;
    let mut done: BTreeSet<String> = BTreeSet::new();
    loop {
        let Some(root) = roots.pop() else { break };
        if done.contains(&root) {
            continue;
        }
        let mut q = VecDeque::new();
        // a walk root with no chaptertitle takes titles.txt's <MAP>TITLE when there is one
        let own = format!("{}TITLE", root.to_ascii_uppercase());
        let rk = title_of(&root)
            .or_else(|| titles.contains_key(&own).then_some(own))
            .unwrap_or_else(|| format!("({root})"));
        chapter.insert(root.clone(), (rk, String::new(), order));
        done.insert(root.clone());
        q.push_back(root);
        while let Some(m) = q.pop_front() {
            let cur = chapter[&m].0.clone();
            // forward order: the changelevels as authored in the entity lump
            for c in changes.iter().filter(|c| c.from == m) {
                if !ents.contains_key(&c.to) || done.contains(&c.to) {
                    continue;
                }
                order += 1;
                let key = title_of(&c.to).unwrap_or_else(|| cur.clone());
                chapter.insert(c.to.clone(), (key, m.clone(), order));
                done.insert(c.to.clone());
                q.push_back(c.to.clone());
            }
        }
        if roots.is_empty() {
            if let Some(next) = maps.iter().find(|m| !done.contains(*m)) {
                // prefer an unreached titled map as the next root
                let titled = maps
                    .iter()
                    .find(|m| !done.contains(*m) && title_of(m).is_some());
                roots.push(titled.unwrap_or(next).clone());
            }
        }
    }
    let mut tch = Table::new(
        "chapters",
        &[
            "map",
            "chapter_key",
            "chapter",
            "reached_from",
            "walk_order",
        ],
    );
    for m in &maps {
        if let Some((k, p, o)) = chapter.get(m) {
            let name = titles.get(k).cloned().unwrap_or_else(|| k.clone());
            row![tch; m, k, name, p, o];
        }
    }
    tch.write(out)?;

    // ------------------------------------------------------------- entities
    let mut tent = Table::new(
        "entities",
        &[
            "map",
            "ent",
            "class",
            "targetname",
            "target",
            "killtarget",
            "spawnflags",
            "origin",
            "model",
            "brush",
            "keys",
        ],
    );
    let mut tkeys = Table::new("entity_keys", &["map", "ent", "class", "key", "value"]);
    for (m, es) in &ents {
        for (i, e) in es.iter().enumerate() {
            let model = e.get("model").unwrap_or("");
            row![tent; m, i, e.class().to_ascii_lowercase(), e.targetname(), e.get("target").unwrap_or(""),
                e.get("killtarget").unwrap_or(""), e.spawnflags(), e.get("origin").unwrap_or(""), model,
                model.starts_with('*') as u8, e.kv.len()];
            for (k, v) in &e.kv {
                if k.eq_ignore_ascii_case("classname") {
                    continue;
                }
                row![tkeys; m, i, e.class().to_ascii_lowercase(), k.to_ascii_lowercase(), v];
            }
        }
    }
    tent.write(out)?;
    tkeys.write(out)?;

    // ------------------------------------------------------------- trigger graph
    // kind: target, killtarget, mm_output (multi_manager output, value = delay),
    // triggertarget (monster/maker death or condition), maker_target, path_next (path
    // chains, func_train/tracktrain start), patrol (monster target = path_corner),
    // path_fire (path_corner/path_track `message`), netname (door/button fire on
    // close/use), master (multisource), changetarget (trigger_changetarget new target),
    // script_actor (scripted_sequence m_iszEntity, also classname match), beam_end
    // (env_beam/env_laser LightningStart/End/LaserTarget), sentence_speaker/listener.
    let mut tedge = Table::new(
        "edges",
        &[
            "map",
            "src",
            "src_class",
            "src_name",
            "kind",
            "dst_name",
            "delay",
            "dst_count",
            "dst_classes",
            "resolved_by",
        ],
    );
    for (m, es) in &ents {
        let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let mut by_class: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, e) in es.iter().enumerate() {
            if !e.targetname().is_empty() {
                by_name.entry(e.targetname()).or_default().push(i);
            }
            by_class
                .entry(e.class().to_ascii_lowercase())
                .or_default()
                .push(i);
        }
        // names given at run time: a monstermaker's children take its netname; `player`
        // is the player entity the engine spawns
        let mut maker_child: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, e) in es.iter().enumerate() {
            if e.class() == "monstermaker" {
                if let Some(n) = e.get("netname").filter(|n| !n.is_empty()) {
                    maker_child.entry(n).or_default().push(i);
                }
            }
        }
        let mut emit = |src: usize, kind: &str, dst: &str, delay: &str, class_ok: bool| {
            let e = &es[src];
            let (hits, by) = match by_name.get(dst) {
                Some(v) => (v.clone(), "targetname"),
                None if maker_child.contains_key(dst) => {
                    (maker_child[dst].clone(), "monstermaker child (netname)")
                }
                None if dst.eq_ignore_ascii_case("player")
                    || dst.eq_ignore_ascii_case("!player") =>
                {
                    (Vec::new(), "player (spawned by the engine)")
                }
                None if class_ok => match by_class.get(&dst.to_ascii_lowercase()) {
                    Some(v) => (v.clone(), "classname"),
                    None => (Vec::new(), "none"),
                },
                None => (Vec::new(), "none"),
            };
            let classes: BTreeSet<String> = hits
                .iter()
                .map(|&j| es[j].class().to_ascii_lowercase())
                .collect();
            row![tedge; m, src, e.class().to_ascii_lowercase(), e.targetname(), kind, dst, delay, hits.len(),
                classes.into_iter().collect::<Vec<_>>().join(";"), by];
        };
        for ed in graph::edges(es) {
            let e = &es[ed.src];
            let class = e.class();
            let (kind, delay) = if ed.kill {
                ("killtarget", e.get("delay").unwrap_or("").to_string())
            } else if class == "multi_manager" {
                // the output's own key carries the delay; `name#2` repeats a target
                let d =
                    e.kv.iter()
                        .find(|(k, _)| {
                            k.split('#')
                                .next()
                                .unwrap_or(k)
                                .eq_ignore_ascii_case(&ed.dst_name)
                        })
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                ("mm_output", d)
            } else if class.starts_with("monster_")
                && e.get("triggertarget") == Some(ed.dst_name.as_str())
            {
                ("triggertarget", String::new())
            } else if class == "monstermaker"
                && e.get("triggertarget") == Some(ed.dst_name.as_str())
            {
                ("triggertarget", String::new())
            } else if class == "monstermaker" {
                ("maker_target", String::new())
            } else {
                ("target", e.get("delay").unwrap_or("").to_string())
            };
            emit(ed.src, kind, &ed.dst_name, &delay, false);
        }
        for (i, e) in es.iter().enumerate() {
            let class = e.class();
            let g = |k: &str| e.get(k).filter(|v| !v.is_empty());
            if path_target(class) {
                if let Some(t) = g("target") {
                    emit(i, "path_next", t, "", false);
                }
                if class == "path_corner" || class == "path_track" {
                    if let Some(t) = g("message") {
                        emit(i, "path_fire", t, "", false);
                    }
                    if let Some(t) = g("altpath") {
                        emit(i, "path_next", t, "", false);
                    }
                }
            }
            if class.starts_with("monster_") {
                if let Some(t) = g("target") {
                    emit(i, "patrol", t, "", false);
                }
            }
            if let Some(t) = g("netname") {
                if class.starts_with("func_door")
                    || class.starts_with("func_button")
                    || class == "func_rot_button"
                    || class == "momentary_rot_button"
                    || class == "func_breakable"
                    || class == "func_pushable"
                {
                    emit(i, "netname", t, "", false);
                }
            }
            if let Some(t) = g("master") {
                emit(i, "master", t, "", false);
            }
            if class == "trigger_changetarget" {
                if let Some(t) = g("m_iszNewTarget") {
                    emit(i, "changetarget", t, "", false);
                }
            }
            if class == "scripted_sequence" || class == "aiscripted_sequence" {
                if let Some(t) = g("m_iszEntity") {
                    emit(i, "script_actor", t, "", true);
                }
            }
            if class == "scripted_sentence" {
                if let Some(t) = g("entity") {
                    emit(i, "sentence_speaker", t, "", true);
                }
                if let Some(t) = g("listener") {
                    emit(i, "sentence_listener", t, "", true);
                }
            }
            if class == "env_beam" || class == "env_laser" {
                for k in ["LightningStart", "LightningEnd", "LaserTarget"] {
                    if let Some(t) = g(k) {
                        emit(i, "beam_end", t, "", false);
                    }
                }
            }
        }
    }
    tedge.write(out)?;

    // ------------------------------------------------------------- SDK scan (hl-catalogue) + AI tables
    let dlls = sdk_dir.join("dlls");
    let sdk = Sdk::scan(&dlls)?;
    let ai = Ai::scan(&dlls)?;

    // ------------------------------------------------------------- models
    let mut tmod = Table::new(
        "models",
        &[
            "model",
            "file_bytes",
            "kind",
            "bones",
            "bone_controllers",
            "hitboxes",
            "sequences",
            "seqgroups",
            "textures",
            "skinrefs",
            "skin_families",
            "bodyparts",
            "body_combinations",
            "attachments",
            "events",
        ],
    );
    let mut tseq = Table::new(
        "model_seqs",
        &[
            "model",
            "seq",
            "label",
            "fps",
            "frames",
            "seconds",
            "looping",
            "activity",
            "activity_name",
            "actweight",
            "motiontype",
            "blends",
            "seqgroup",
            "events",
        ],
    );
    let mut tev = Table::new(
        "model_events",
        &["model", "seq", "label", "frame", "event", "options"],
    );
    let mut tbp = Table::new(
        "model_bodyparts",
        &["model", "bodypart", "name", "submodels", "submodel_names"],
    );
    let mut tbc = Table::new(
        "model_controllers",
        &["model", "idx", "bone", "type", "start", "end", "index"],
    );
    let mut tat = Table::new("model_attachments", &["model", "idx", "name", "bone"]);
    let mut models: BTreeMap<String, mdl::Model> = BTreeMap::new();
    let mut files = Vec::new();
    walk(&valve.join("models"), "mdl", &mut files);
    for p in &files {
        let name = rel(valve, p);
        let bytes = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let kind = match bytes.get(0..4) {
            Some(b"IDST") => "studio",
            Some(b"IDSQ") => "sequence_group",
            _ => "other",
        };
        if kind != "studio" {
            row![tmod; name, bytes.len(), kind, "", "", "", "", "", "", "", "", "", "", "", ""];
            continue;
        }
        let Some(md) = mdl::parse(&bytes) else {
            row![errors; name, "studio header unreadable"];
            continue;
        };
        let kind = if md.seqs.is_empty() && md.bones == 0 {
            "textures_only"
        } else {
            "studio"
        };
        let combos: usize = md.bodyparts.iter().map(|b| b.models.len().max(1)).product();
        let nev: usize = md.seqs.iter().map(|s| s.events.len()).sum();
        row![tmod; name, bytes.len(), kind, md.bones, md.controllers.len(), md.hitboxes, md.seqs.len(), md.seqgroups,
            md.textures, md.skinrefs, md.skinfamilies, md.bodyparts.len(), combos, md.attachments.len(), nev];
        for s in &md.seqs {
            let secs = if s.fps > 0.0 {
                (s.frames.max(1) - 1) as f32 / s.fps
            } else {
                0.0
            };
            let act = ai
                .activities
                .get(&(s.activity as i64))
                .cloned()
                .unwrap_or_default();
            row![tseq; name, s.index, s.label, format!("{:.3}", s.fps), s.frames, format!("{secs:.3}"), s.flags & 1,
                s.activity, act, s.actweight, s.motiontype, s.blends, s.seqgroup, s.events.len()];
            for ev in &s.events {
                row![tev; name, s.index, s.label, ev.frame, ev.id, ev.options];
            }
        }
        for (b, bp) in md.bodyparts.iter().enumerate() {
            row![tbp; name, b, bp.name, bp.models.len(), bp.models.join(";")];
        }
        for (i, c) in md.controllers.iter().enumerate() {
            row![tbc; name, i, c.bone, c.kind, c.start, c.end, c.index];
        }
        for (i, (n, b)) in md.attachments.iter().enumerate() {
            row![tat; name, i, n, b];
        }
        models.insert(name, md);
    }
    for t in [&tmod, &tseq, &tev, &tbp, &tbc, &tat] {
        t.write(out)?;
    }

    // ------------------------------------------------------------- references
    // refs: every value an entity names that is a resource (model, sprite, sound,
    // sentence, decal) or a numeric sound selector; plus class-implied resources from
    // the SDK scan (sdk_class_* tables).
    let mut tref = Table::new("refs", &["map", "ent", "class", "key", "kind", "value"]);
    const SOUND_INDEX_KEYS: &[&str] = &[
        "movesnd",
        "stopsnd",
        "sounds",
        "locked_sound",
        "unlocked_sound",
        "locked_sentence",
        "unlocked_sentence",
        "rotatesound",
    ];
    for (m, es) in &ents {
        for (i, e) in es.iter().enumerate() {
            let class = e.class().to_ascii_lowercase();
            for (k, v) in &e.kv {
                let kl = k.to_ascii_lowercase();
                let vl = v.trim().replace('\\', "/").to_ascii_lowercase();
                if vl.is_empty() || kl == "classname" {
                    continue;
                }
                let kind = if vl.ends_with(".mdl") {
                    "model"
                } else if vl.ends_with(".spr") {
                    "sprite"
                } else if vl.ends_with(".wav") {
                    "sound"
                } else if vl.starts_with('!') {
                    "sentence"
                } else if class == "infodecal" && kl == "texture" {
                    "decal"
                } else if class == "scripted_sentence" && kl == "sentence" {
                    "sentence_group"
                } else if SOUND_INDEX_KEYS.contains(&kl.as_str())
                    && vl.parse::<i64>().is_ok_and(|n| n != 0)
                {
                    "sound_index"
                } else if (class == "scripted_sequence" || class == "aiscripted_sequence")
                    && (kl == "m_iszplay" || kl == "m_iszidle")
                {
                    "sequence"
                } else {
                    continue;
                };
                // `*` (streamed) and a leading `/` are path prefixes the engine strips
                let value = if kind == "sound" {
                    vl.trim_start_matches(['*', '/'])
                        .trim_start_matches("sound/")
                        .to_string()
                } else {
                    vl.clone()
                };
                let value = if kind == "sound_index" {
                    format!("{kl}={vl}")
                } else {
                    value
                };
                row![tref; m, i, class, kl, kind, value];
            }
        }
    }
    tref.write(out)?;

    // scripted sequences: resolve the actor and look the clip names up in its model
    let mut tscr = Table::new(
        "scripts",
        &[
            "map",
            "ent",
            "class",
            "targetname",
            "spawnflags",
            "m_iszentity",
            "actor_count",
            "actor_ent",
            "actor_class",
            "actor_model",
            "field",
            "sequence",
            "seq_index",
            "frames",
            "fps",
            "seconds",
            "events",
        ],
    );
    for (m, es) in &ents {
        for (i, e) in es.iter().enumerate() {
            let class = e.class();
            if class != "scripted_sequence" && class != "aiscripted_sequence" {
                continue;
            }
            let who = e.get("m_iszEntity").unwrap_or("");
            let mut actors: Vec<usize> = es
                .iter()
                .enumerate()
                .filter(|(_, a)| !who.is_empty() && a.targetname() == who)
                .map(|(j, _)| j)
                .collect();
            if actors.is_empty() && !who.is_empty() {
                actors = es
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.class().eq_ignore_ascii_case(who))
                    .map(|(j, _)| j)
                    .collect();
            }
            let actor = actors.first().map(|&j| &es[j]);
            let aclass = actor
                .map(|a| a.class().to_ascii_lowercase())
                .unwrap_or_default();
            let amodel = actor
                .and_then(|a| {
                    a.get("model")
                        .filter(|v| v.to_ascii_lowercase().ends_with(".mdl"))
                        .map(|v| v.replace('\\', "/").to_ascii_lowercase())
                })
                .or_else(|| {
                    let cls = sdk.link.get(&aclass)?;
                    sdk.model.get(cls).map(|v| v.to_ascii_lowercase())
                })
                .unwrap_or_default();
            for (field, key) in [("play", "m_iszPlay"), ("idle", "m_iszIdle")] {
                let Some(seq) = e.get(key).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let md = models.get(&amodel);
                let s =
                    md.and_then(|md| md.seqs.iter().find(|s| s.label.eq_ignore_ascii_case(seq)));
                let (idx, fr, fps, secs, evs) = match s {
                    Some(s) => (
                        s.index.to_string(),
                        s.frames.to_string(),
                        format!("{:.3}", s.fps),
                        format!(
                            "{:.3}",
                            if s.fps > 0.0 {
                                (s.frames.max(1) - 1) as f32 / s.fps
                            } else {
                                0.0
                            }
                        ),
                        s.events
                            .iter()
                            .map(|ev| format!("{}@{}", ev.id, ev.frame))
                            .collect::<Vec<_>>()
                            .join(";"),
                    ),
                    None if md.is_none() => (
                        "no model".into(),
                        String::new(),
                        String::new(),
                        String::new(),
                        String::new(),
                    ),
                    None => (
                        "missing".into(),
                        String::new(),
                        String::new(),
                        String::new(),
                        String::new(),
                    ),
                };
                row![tscr; m, i, class, e.targetname(), e.spawnflags(), who, actors.len(),
                    actors.first().map(|j| j.to_string()).unwrap_or_default(), aclass, amodel, field, seq, idx, fr, fps, secs, evs];
            }
        }
    }
    tscr.write(out)?;

    // ------------------------------------------------------------- sounds and sentences
    let mut tsf = Table::new("sound_files", &["path", "bytes"]);
    let mut wavs = Vec::new();
    walk(&valve.join("sound"), "wav", &mut wavs);
    let sound_root = valve.join("sound");
    let present: BTreeSet<String> = wavs.iter().map(|p| rel(&sound_root, p)).collect();
    for p in &wavs {
        row![tsf; rel(&sound_root, p), fs::metadata(p).map(|m| m.len()).unwrap_or(0)];
    }
    tsf.write(out)?;
    let mut tsen = Table::new(
        "sentences",
        &["sentence", "grp", "words", "files", "files_missing", "text"],
    );
    let mut tsw = Table::new("sentence_words", &["sentence", "pos", "file", "present"]);
    if let Ok(b) = fs::read(valve.join("sound/sentences.txt")) {
        for line in String::from_utf8_lossy(&b).lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with("//") {
                continue;
            }
            let mut it = l.split_whitespace();
            let Some(name) = it.next() else { continue };
            let rest: Vec<&str> = it.collect();
            let grp = name
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .to_string();
            let mut folder = "vox".to_string();
            let mut filesv = Vec::new();
            for w in &rest {
                // strip (p100 v80) style modifiers, trailing punctuation
                let w = w
                    .split('(')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches([',', '.']);
                if w.is_empty() {
                    continue;
                }
                let (f, word) = match w.rsplit_once('/') {
                    Some((f, word)) => {
                        folder = f.to_ascii_lowercase();
                        (folder.clone(), word)
                    }
                    None => (folder.clone(), w),
                };
                if word.is_empty() {
                    continue;
                }
                filesv.push(format!("{f}/{}.wav", word.to_ascii_lowercase()));
            }
            let missing = filesv.iter().filter(|f| !present.contains(*f)).count();
            for (k, f) in filesv.iter().enumerate() {
                row![tsw; name, k, f, present.contains(f) as u8];
            }
            row![tsen; name, grp, rest.len(), filesv.len(), missing, rest.join(" ")];
        }
    }
    tsen.write(out)?;
    tsw.write(out)?;

    // ------------------------------------------------------------- SDK tables
    let mut tcls = Table::new(
        "sdk_classes",
        &[
            "classname",
            "cpp_class",
            "chain",
            "is_monster",
            "spawn_init",
            "model",
            "custom_schedules",
            "overrides",
        ],
    );
    let wanted = [
        "GetSchedule",
        "GetScheduleOfType",
        "StartTask",
        "RunTask",
        "HandleAnimEvent",
        "CheckRangeAttack1",
        "CheckMeleeAttack1",
        "Classify",
    ];
    for (ent, cls) in &ai.link {
        let chain = ai.chain(cls);
        let overrides: Vec<&str> = wanted
            .iter()
            .copied()
            .filter(|f| ai.funcs.contains_key(&(cls.clone(), f.to_string())))
            .collect();
        // spawn_init: what the Spawn the class runs calls: MonsterInit (schedule AI thinks),
        // MonsterInitDead (a corpse), else `other` (its own think or none)
        let init = {
            let ids: BTreeSet<&str> = ai
                .impls(cls, "Spawn")
                .iter()
                .flat_map(|f| {
                    f.body.iter().filter_map(|t| match t {
                        crate::sdkai::Tok::Id(s) => Some(s.as_str()),
                        _ => None,
                    })
                })
                .collect();
            if ids.contains("MonsterInit") {
                "MonsterInit"
            } else if ids.contains("MonsterInitDead") {
                "MonsterInitDead"
            } else {
                "other"
            }
        };
        row![tcls; ent, cls, chain.join(">"), ai.is_monster(cls) as u8, init, sdk.model.get(cls).cloned().unwrap_or_default(),
            ai.custom.get(cls).map(|v| v.len()).unwrap_or(0), overrides.join(";")];
    }
    tcls.write(out)?;
    let mut tcs = Table::new("sdk_class_sounds", &["cpp_class", "state", "sound", "via"]);
    for r in &sdk.refs {
        row![tcs; r.class, r.state, r.path, r.via];
    }
    tcs.write(out)?;
    let mut tae = Table::new("sdk_ae_cases", &["cpp_class", "macro", "event"]);
    for (cls, cases) in &sdk.ae_cases {
        for (mac, _fun, _line) in cases {
            let id = sdk.ae.get(mac).map(|v| v.to_string()).unwrap_or_default();
            row![tae; cls, mac, id];
        }
    }
    tae.write(out)?;
    let mut tevd = Table::new("sdk_events", &["name", "event"]);
    let mut seen = BTreeSet::new();
    for (n, v, _) in &ai.event_defs {
        if seen.insert(n.clone()) {
            row![tevd; n, v];
        }
    }
    tevd.write(out)?;
    let mut tact = Table::new("sdk_activities", &["activity", "name"]);
    for (k, v) in &ai.activities {
        row![tact; k, v];
    }
    tact.write(out)?;
    let mut tcond = Table::new("sdk_conditions", &["cond", "bit", "members"]);
    for (n, b) in &ai.cond_bits {
        row![tcond; n, b, ""];
    }
    for n in ai.cond_alias.keys() {
        row![tcond; n, "", ai.expand_cond(n).join(";")];
    }
    tcond.write(out)?;
    let mut ttask = Table::new("sdk_tasks", &["task", "declared"]);
    let mut all_tasks: BTreeSet<String> = ai.task_decl.keys().cloned().collect();
    for l in ai.task_lists.values() {
        for (t, _) in l {
            all_tasks.insert(t.clone());
        }
    }
    for t in &all_tasks {
        row![ttask; t, ai.task_decl.get(t).cloned().unwrap_or_else(|| "undeclared".into())];
    }
    ttask.write(out)?;
    let mut tsched = Table::new(
        "sdk_schedules",
        &[
            "schedule",
            "array",
            "elem",
            "label",
            "task_list",
            "tasks",
            "owner",
        ],
    );
    let mut tst = Table::new("sdk_schedule_tasks", &["schedule", "pos", "task", "arg"]);
    let mut tsc = Table::new("sdk_schedule_conds", &["schedule", "cond", "written_as"]);
    let mut tss = Table::new("sdk_schedule_sounds", &["schedule", "sound"]);
    let mut owner: BTreeMap<&str, &str> = BTreeMap::new();
    for (c, list) in &ai.custom {
        for a in list {
            owner.entry(a.as_str()).or_insert(c.as_str());
        }
    }
    for s in &ai.schedules {
        let tl = ai.task_lists.get(&s.task_list).cloned().unwrap_or_default();
        row![tsched; s.id, s.array, s.elem, s.label, s.task_list, tl.len(), owner.get(s.array.as_str()).copied().unwrap_or("")];
        for (k, (t, a)) in tl.iter().enumerate() {
            row![tst; s.id, k, t, a];
        }
        for c in &s.interrupts {
            for b in ai.expand_cond(c) {
                row![tsc; s.id, b, c];
            }
        }
        for so in &s.sounds {
            row![tss; s.id, so];
        }
    }
    tsched.write(out)?;
    tst.write(out)?;
    tsc.write(out)?;
    tss.write(out)?;
    // per entity class (monsters only): reachable schedules, tasks special-cased, conditions tested
    let mut tcsch = Table::new(
        "sdk_class_schedules",
        &["classname", "cpp_class", "schedule", "via"],
    );
    let mut thand = Table::new(
        "sdk_task_handlers",
        &["classname", "impl_class", "func", "task"],
    );
    let mut tct = Table::new("sdk_class_conds_tested", &["classname", "cond"]);
    for (ent, cls) in &ai.link {
        if !ai.is_monster(cls) {
            continue;
        }
        let r = ai.reachable(cls);
        for (id, via) in &r.arrays {
            row![tcsch; ent, cls, id, via.iter().cloned().collect::<Vec<_>>().join(";")];
        }
        let mut seen = BTreeSet::new();
        for (ic, f, t) in &r.handled {
            if seen.insert((ic.clone(), f.clone(), t.clone())) {
                row![thand; ent, ic, f, t];
            }
        }
        let mut cs = BTreeSet::new();
        for c in &r.conds_tested {
            for b in ai.expand_cond(c) {
                cs.insert(b);
            }
        }
        for c in cs {
            row![tct; ent, c];
        }
    }
    tcsch.write(out)?;
    thand.write(out)?;
    tct.write(out)?;
    errors.write(out)?;
    eprintln!(
        "extract: {} maps, {} entities, {} models, {} schedules, {} task types",
        ents.len(),
        tent.rows,
        models.len(),
        ai.schedules.len(),
        all_tasks.len()
    );
    Ok(())
}
