use crate::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;

fn i32le(data: &[u8], offset: usize) -> Result<i32> {
    let bytes: [u8; 4] = data
        .get(offset..offset + 4)
        .ok_or_else(|| format!("i32 at {offset} exceeds {} bytes", data.len()))?
        .try_into()?;
    Ok(i32::from_le_bytes(bytes))
}

fn f32le(data: &[u8], offset: usize) -> Result<f32> {
    Ok(f32::from_bits(i32le(data, offset)? as u32))
}

fn cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].iter().map(|&b| b as char).collect()
}

pub fn merge_model(geometry: &Path, texture: &Path) -> Result<()> {
    let geom = fs::read(geometry)?;
    let tex = if texture.exists() {
        fs::read(texture)?
    } else {
        Vec::new()
    };
    let mut merged = Vec::with_capacity(8 + geom.len() + tex.len());
    merged.extend_from_slice(b"HMRG");
    merged.extend_from_slice(&(geom.len() as u32).to_le_bytes());
    merged.extend_from_slice(&geom);
    merged.extend_from_slice(&tex);
    fs::write(geometry, merged)?;
    if texture.exists() {
        fs::remove_file(texture)?;
    }
    Ok(())
}

fn sequence_hold_quanta(data: &[u8], sequence: usize) -> Result<u16> {
    let (_, count, table) = sequences(data)?;
    if sequence >= count {
        return Ok(0);
    }
    let desc = table + sequence * SEQDESC_BYTES;
    let fps = f32le(data, desc + 32)?;
    let frame_count = i32le(data, desc + 56)?;
    if !fps.is_finite() || fps <= 0.0 || frame_count <= 1 {
        return Ok(1);
    }
    Ok((((frame_count - 1) as f32 * 10.0 / fps).ceil() as i32).clamp(1, 1023) as u16)
}

/// One studio RLE animation value (`mstudioanimvalue_t` run at `base`).
fn anim_value(data: &[u8], base: usize, frame: usize) -> i16 {
    let (mut p, mut k) = (base, frame);
    while p + 1 < data.len() {
        let (valid, total) = (data[p] as usize, data[p + 1] as usize);
        if total > k {
            let o = p + 2 * if valid > k { k + 1 } else { valid };
            return data
                .get(o..o + 2)
                .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
        }
        k -= total;
        p += (valid + 1) * 2;
    }
    0
}

/// Where CBaseMonster::CineCleanup puts a monster after a scripted play
/// sequence: GetBonePosition(0) on its last think (pev->frame 255), as a model
/// space offset (x forward, y left). Zero when GoldSrc leaves it in place
/// (under 8 units of travel).
fn sequence_root_end(
    models: &Path,
    model: &str,
    data: &[u8],
    sequence: usize,
) -> Result<(i32, i32)> {
    let (_, count, table) = sequences(data)?;
    if sequence >= count {
        return Ok((0, 0));
    }
    let desc = table + sequence * SEQDESC_BYTES;
    let frames = i32le(data, desc + 56)?.max(1) as usize;
    let motion_type = i32le(data, desc + 68)?;
    let motion_bone = i32le(data, desc + 72)?;
    let anim_index = i32le(data, desc + 124)? as usize;
    let group = i32le(data, desc + 156)?;
    let group_data;
    let anim: &[u8] = if group == 0 {
        data
    } else {
        group_data = fs::read(models.join(format!("{model}{group:02}.mdl")))?;
        &group_data
    };
    let bone = i32le(data, 144)? as usize;
    // Xash StudioEstimateFrame: frame * (numframes - 1) / 256, lerped.
    let f = 255.0 * (frames - 1) as f32 / 256.0;
    let (i, s) = (f as usize, f.fract());
    let mut pos = [0.0f32; 3];
    for (d, p) in pos.iter_mut().enumerate() {
        *p = f32le(data, bone + 64 + d * 4)?;
        let off = anim
            .get(anim_index + d * 2..anim_index + d * 2 + 2)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
        if off != 0 {
            let base = anim_index + off;
            let a = anim_value(anim, base, i) as f32;
            let b = anim_value(anim, base, (i + 1).min(frames - 1)) as f32;
            *p += (a + (b - a) * s) * f32le(data, bone + 88 + d * 4)?;
        }
        // Mod_StudioCalcRotations drops the motion bone's STUDIO_X/Y/Z axes.
        if motion_bone == 0 && motion_type & (1 << d) != 0 {
            *p = 0.0;
        }
    }
    if pos[0].hypot(pos[1]) < 8.0 {
        return Ok((0, 0));
    }
    Ok((pos[0].round() as i32, pos[1].round() as i32))
}

/// Manifest suffix for a scripted clip that relocates its actor.
fn root_suffix(end: (i32, i32)) -> String {
    if end == (0, 0) {
        String::new()
    } else {
        format!("|{}|{}", end.0, end.1)
    }
}

pub fn clips(models: &Path, roster: &Path, output: &Path) -> Result<()> {
    let mut lines = Vec::new();
    for raw in fs::read_to_string(roster)?.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '|');
        let ty = fields.next().ok_or("roster type missing")?;
        let model = fields.next().ok_or("roster model missing")?;
        let specs = fields.next().ok_or("roster specs missing")?;
        let data = fs::read(models.join(format!("{model}.mdl")))?;
        let (sequence_labels, sequence_count, _) = sequences(&data)?;
        let mut slot = 0usize;
        let mut slot_hold_quanta = Vec::<u16>::new();
        let mut slot_sequence = Vec::<usize>::new();
        let mut named = HashMap::<String, usize>::new();
        let mut named_order = Vec::<String>::new();
        let mut aliases = Vec::<(String, String)>::new();
        for raw_token in specs.split(',') {
            let token = raw_token.trim();
            if token.is_empty() {
                continue;
            }
            if let Some((alias, target)) = token.split_once('=') {
                if alias.trim().eq_ignore_ascii_case("body") {
                    continue; // cook-side bodygroup selector, not a clip alias
                }
                aliases.push((
                    alias.trim().to_ascii_lowercase(),
                    target.trim().to_ascii_lowercase(),
                ));
                continue;
            }
            let label = token.split_once(':').map_or(token, |v| v.0).trim();
            let sequence = if let Ok(sequence) = label.parse::<i32>() {
                if sequence < 0 || sequence as usize >= sequence_count {
                    return Err(format!(
                        "type {ty} {model}: sequence {sequence} is outside 0..{}",
                        sequence_count.saturating_sub(1)
                    )
                    .into());
                }
                sequence as usize
            } else {
                let label = label.to_ascii_lowercase();
                if !named.contains_key(&label) {
                    named_order.push(label.clone());
                }
                named.insert(label.clone(), slot);
                sequence_labels
                    .get(&label)
                    .copied()
                    .ok_or_else(|| format!("type {ty} {model}: sequence {label:?} is missing"))?
            };
            slot_hold_quanta.push(sequence_hold_quanta(&data, sequence)?);
            slot_sequence.push(sequence);
            slot += 1;
        }
        for name in named_order {
            let slot = named[&name];
            let root = sequence_root_end(models, model, &data, slot_sequence[slot])?;
            lines.push(format!(
                "{ty}|{name}|{slot}|{}{}",
                slot_hold_quanta[slot],
                root_suffix(root)
            ));
        }
        for (alias, target) in aliases {
            let resolved = target
                .strip_prefix('@')
                .and_then(|s| s.parse::<usize>().ok())
                .or_else(|| named.get(&target).copied());
            if let Some(slot) = resolved {
                let fallback = slot_hold_quanta.get(slot).copied().ok_or_else(|| {
                    format!("type {ty} {model}: alias {alias} target slot {slot} is missing")
                })?;
                let (hold, root) = if let Some(&sequence) = sequence_labels.get(&alias) {
                    (
                        sequence_hold_quanta(&data, sequence)?,
                        sequence_root_end(models, model, &data, sequence)?,
                    )
                } else {
                    // Some retail maps ask a model for a label it does not
                    // actually own (Barney sit2/sit3). Their visual alias is
                    // intentional; inherit the target clip's real duration
                    // instead of emitting a zero-duration manifest entry.
                    (fallback, (0, 0))
                };
                lines.push(format!("{ty}|{alias}|{slot}|{hold}{}", root_suffix(root)));
            } else {
                return Err(
                    format!("type {ty} {model}: alias {alias}={target} target is unknown").into(),
                );
            }
        }
    }
    fs::write(
        output,
        lines.join("\n") + if lines.is_empty() { "" } else { "\n" },
    )?;
    Ok(())
}

const SEQDESC_BYTES: usize = 176;
const EVENT_BYTES: usize = 76;
const SCRIPT_EVENT_DEAD: i32 = 1000;
/// SCRIPT_EVENT_NOT_DEAD. (1001 is SCRIPT_EVENT_NOINTERRUPT, which says nothing about death.)
const SCRIPT_EVENT_NOT_DEAD: i32 = 1010;
const SCRIPT_EVENT_FIRE_TARGET: i32 = 1003;
/// scriptevent.h: EMIT_SOUND on the body channel (1004) and the voice channel (1008).
const SCRIPT_EVENT_SOUND: i32 = 1004;
const SCRIPT_EVENT_SOUND_VOICE: i32 = 1008;
/// Manifest target prefix for a script sound event: `*snd:` and the sample path below
/// `valve/sound/` (lower case, no stream marker). The map cook binds it to the map's bank id.
const SOUND_EVENT_PREFIX: &str = "*snd:";
/// Manifest target for a sequence that leaves its actor dead (SCRIPT_EVENT_DEAD, with no later
/// SCRIPT_EVENT_NOT_DEAD). The map cook folds it into a LogicAux event the runtime reads as
/// "kill the actor"; it is never a real targetname (a targetname cannot contain `*`).
const DEAD_EVENT_TARGET: &str = "*dead*";

fn sequences(data: &[u8]) -> Result<(HashMap<String, usize>, usize, usize)> {
    if data.len() < 212 || &data[..4] != b"IDST" {
        return Err("not a GoldSrc studio MDL".into());
    }
    let count = i32le(data, 164)?;
    let offset = i32le(data, 168)?;
    if count < 0 || offset < 0 || offset as usize + count as usize * SEQDESC_BYTES > data.len() {
        return Err("studio sequence table exceeds MDL".into());
    }
    let mut labels = HashMap::new();
    for index in 0..count as usize {
        let at = offset as usize + index * SEQDESC_BYTES;
        labels
            .entry(cstr(&data[at..at + 32]).to_ascii_lowercase())
            .or_insert(index);
    }
    Ok((labels, count as usize, offset as usize))
}

fn extract_events(data: &[u8], sequence: usize) -> Result<Vec<(u16, u16, String)>> {
    let (_, count, table) = sequences(data)?;
    if sequence >= count {
        return Ok(Vec::new());
    }
    let desc = table + sequence * SEQDESC_BYTES;
    let fps = f32le(data, desc + 32)?;
    let event_count = i32le(data, desc + 48)?;
    let event_offset = i32le(data, desc + 52)?;
    let frame_count = i32le(data, desc + 56)?;
    if !fps.is_finite() || fps <= 0.0 || event_count <= 0 {
        return Ok(Vec::new());
    }
    if event_offset < 0 || event_offset as usize + event_count as usize * EVENT_BYTES > data.len() {
        return Err("studio event table exceeds MDL".into());
    }
    let period = (((frame_count - 1).max(0) as f32 * 20.0 / fps).ceil() as i32)
        .clamp(1, u16::MAX as i32) as u16;
    let mut result = Vec::new();
    // CBaseMonster::HandleAnimEvent: the last dead / not-dead event in frame order decides whether
    // the sequence ends with the actor killed (c1a1f's crawling Barney and sliding zombie).
    let mut death: Option<(i32, bool)> = None;
    for index in 0..event_count as usize {
        let at = event_offset as usize + index * EVENT_BYTES;
        let frame = i32le(data, at)?;
        let event = i32le(data, at + 4)?;
        let target = cstr(&data[at + 12..at + EVENT_BYTES]).trim().to_string();
        if matches!(event, SCRIPT_EVENT_DEAD | SCRIPT_EVENT_NOT_DEAD)
            && death.is_none_or(|(last, _)| frame >= last)
        {
            death = Some((frame, event == SCRIPT_EVENT_DEAD));
        }
        let target = match event {
            SCRIPT_EVENT_FIRE_TARGET => target,
            SCRIPT_EVENT_SOUND | SCRIPT_EVENT_SOUND_VOICE => {
                let path = target
                    .trim_start_matches(['*', '!', '/', '\\'])
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                // A sentence (`!NAME`) is not a sample; scripted clips carry none (1005/1009).
                if path.is_empty() || target.starts_with('!') {
                    continue;
                }
                format!("{SOUND_EVENT_PREFIX}{path}")
            }
            _ => continue,
        };
        if target.is_empty() || target.contains('|') {
            continue;
        }
        let tick =
            ((frame.max(0) as f32 * 20.0 / fps).ceil() as i32).clamp(1, u16::MAX as i32) as u16;
        result.push((tick, period, target));
    }
    if let Some((frame, true)) = death {
        let tick =
            ((frame.max(0) as f32 * 20.0 / fps).ceil() as i32).clamp(1, u16::MAX as i32) as u16;
        result.push((tick, period, DEAD_EVENT_TARGET.to_string()));
    }
    Ok(result)
}

/// Every target any sequence of any studio model in `models` can fire on its events (1003),
/// and every sample it can play (1004/1008, as `*snd:<path>`), lower case. The map bank audit
/// counts these as fired and played wherever a map could run the sequence, so it reads them
/// from every model rather than from the scripted roster.
pub fn all_event_targets(models: &Path) -> Result<HashSet<String>> {
    let mut out = HashSet::new();
    let Ok(entries) = fs::read_dir(models) else {
        return Ok(out);
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("mdl") {
            continue;
        }
        let data = fs::read(&path)?;
        // Texture and sequence-group files have no sequence table of their own.
        let Ok((_, count, _)) = sequences(&data) else {
            continue;
        };
        for sequence in 0..count {
            for (_, _, target) in extract_events(&data, sequence).unwrap_or_default() {
                out.insert(target.to_ascii_lowercase());
            }
        }
    }
    Ok(out)
}

pub fn studio_events(models: &Path, roster: &Path, output: &Path) -> Result<()> {
    let mut records = Vec::new();
    let mut seen = HashSet::new();
    for raw in fs::read_to_string(roster)?.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '|');
        let actor_type: u8 = fields.next().ok_or("roster type missing")?.parse()?;
        let model = fields.next().ok_or("roster model missing")?;
        let specs = fields.next().ok_or("roster specs missing")?;
        let data = fs::read(models.join(format!("{model}.mdl")))?;
        let (labels, sequence_count, _) = sequences(&data)?;
        for raw_token in specs.split(',') {
            let token = raw_token.trim();
            if token.is_empty() {
                continue;
            }
            let label = if let Some((label, _)) = token.split_once('=') {
                label.trim()
            } else {
                token.split_once(':').map_or(token, |v| v.0).trim()
            };
            let (sequence, script_name) = match label.parse::<i32>() {
                Ok(index) if index >= 0 => (index as usize, String::new()),
                _ => (
                    labels
                        .get(&label.to_ascii_lowercase())
                        .copied()
                        .unwrap_or(usize::MAX),
                    label.to_ascii_lowercase(),
                ),
            };
            if sequence >= sequence_count || script_name.is_empty() {
                continue;
            }
            for (tick, period, target) in extract_events(&data, sequence)? {
                let record = format!("{actor_type}|{script_name}|{tick}|{period}|{target}");
                if seen.insert(record.clone()) {
                    records.push(record);
                }
            }
        }
    }
    fs::write(
        output,
        records.join("\n") + if records.is_empty() { "" } else { "\n" },
    )?;
    println!(
        "studio target events: {} -> {}",
        records.len(),
        output.display()
    );
    Ok(())
}

/// Hit groups the game applies a damage rule to (`shared/hl-format` hitgroup):
/// the head, Barney's vest (chest and stomach), the tentacle's claw, the alien
/// grunt's armour plates (Barney's helmet) and the HECU helmet.
const HITGROUPS: [i32; 5] = [1, 2, 3, 10, 11];

/// The hitboxes of one hit group in a studio model, as a bit per box in
/// authored order (the alien grunt's plates are scattered, so a run will not
/// do). Models with more than 64 boxes cannot be described and are rejected.
fn hitgroup_mask(data: &[u8], group: i32) -> Result<u64> {
    // studiohdr: numhitboxes at 156, hitboxindex at 160; a hitbox is 32 bytes
    // (bone, group, bbmin[3], bbmax[3]).
    let count = i32le(data, 156)?.max(0) as usize;
    let at = i32le(data, 160)?.max(0) as usize;
    let mut mask = 0u64;
    for index in 0..count {
        let offset = at + index * 32;
        if offset + 32 > data.len() {
            return Err("studio hitbox table exceeds MDL".into());
        }
        if i32le(data, offset + 4)? == group {
            if index >= 64 {
                return Err(format!("hit group {group} reaches box {index}, past 64").into());
            }
            mask |= 1 << index;
        }
    }
    Ok(mask)
}

/// Write `type|group|mask` (mask in hex, one bit per hitbox) for every roster
/// model's hit groups.
/// The studio events of one sequence as `(tick, event)`: the 20 Hz tick from
/// the sequence's start of the monster think that handles each event. A
/// monster thinks every 0.1 s, so an event at frame f of a sequence at fps
/// plays on the first think at or after f / fps, two ticks per think.
pub(crate) fn event_ticks(data: &[u8], sequence: usize) -> Result<Vec<(u8, u16)>> {
    let (_, count, table) = sequences(data)?;
    if sequence >= count {
        return Ok(Vec::new());
    }
    let desc = table + sequence * SEQDESC_BYTES;
    let fps = f32le(data, desc + 32)? as f64;
    let event_count = i32le(data, desc + 48)?;
    let event_offset = i32le(data, desc + 52)?;
    if !fps.is_finite() || fps <= 0.0 || event_count <= 0 {
        return Ok(Vec::new());
    }
    if event_offset < 0 || event_offset as usize + event_count as usize * EVENT_BYTES > data.len() {
        return Err("studio event table exceeds MDL".into());
    }
    let mut out = Vec::new();
    for index in 0..event_count as usize {
        let at = event_offset as usize + index * EVENT_BYTES;
        let frame = i32le(data, at)?.max(0) as f64;
        let event = i32le(data, at + 4)?;
        let think = (frame * 10.0 / fps - 1e-6).ceil().max(0.0) as i64;
        out.push((
            (think * 2).clamp(0, 255) as u8,
            event.clamp(0, u16::MAX as i32) as u16,
        ));
    }
    Ok(out)
}

/// `anim-events`: every studio event of every cooked clip, one
/// `type|slot|tick|event` row each (the slot is the roster clip index, the
/// tick from [`event_ticks`]). The game build keeps the rows
/// `hl_format::anim_event::RULES` names.
pub fn anim_events(models: &Path, roster: &Path, output: &Path) -> Result<()> {
    let mut records = Vec::new();
    for raw in fs::read_to_string(roster)?.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '|');
        let actor_type: u8 = fields.next().ok_or("roster type missing")?.parse()?;
        let model = fields.next().ok_or("roster model missing")?;
        let specs = fields.next().ok_or("roster specs missing")?;
        let data = fs::read(models.join(format!("{model}.mdl")))?;
        let (labels, _, _) = sequences(&data)?;
        let clips = specs
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.contains('='));
        for (slot, token) in clips.enumerate() {
            let label = token.split_once(':').map_or(token, |v| v.0).trim();
            let sequence = match label.parse::<usize>() {
                Ok(index) => index,
                Err(_) => match labels.get(&label.to_ascii_lowercase()) {
                    Some(&index) => index,
                    None => continue,
                },
            };
            for (tick, event) in event_ticks(&data, sequence)? {
                records.push(format!("{actor_type}|{slot}|{tick}|{event}"));
            }
        }
    }
    fs::write(output, records.join("\n") + "\n")?;
    println!("anim events: {} -> {}", records.len(), output.display());
    Ok(())
}

pub fn hitgroups(models: &Path, roster: &Path, output: &Path) -> Result<()> {
    let mut records = Vec::new();
    for raw in fs::read_to_string(roster)?.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(3, '|');
        let actor_type: u8 = fields.next().ok_or("roster type missing")?.parse()?;
        let model = fields.next().ok_or("roster model missing")?;
        let data = fs::read(models.join(format!("{model}.mdl")))?;
        for group in HITGROUPS {
            let mask = hitgroup_mask(&data, group)?;
            if mask != 0 {
                records.push(format!("{actor_type}|{group}|{mask:x}"));
            }
        }
    }
    fs::write(output, records.join("\n") + "\n")?;
    println!(
        "hit groups: {} masks -> {}",
        records.len(),
        output.display()
    );
    Ok(())
}

pub(crate) type Entity = HashMap<String, String>;

fn quoted(input: &[u8], cursor: &mut usize) -> Option<String> {
    while *cursor < input.len() && input[*cursor].is_ascii_whitespace() {
        *cursor += 1;
    }
    if input.get(*cursor) != Some(&b'"') {
        return None;
    }
    *cursor += 1;
    let start = *cursor;
    while *cursor < input.len() && input[*cursor] != b'"' {
        *cursor += 1;
    }
    let text = input[start..*cursor].iter().map(|&b| b as char).collect();
    *cursor += usize::from(*cursor < input.len());
    Some(text)
}

pub(crate) fn parse_entities_bytes(input: &[u8]) -> Vec<Entity> {
    let mut cursor = 0usize;
    let mut entities = Vec::new();
    while cursor < input.len() {
        while cursor < input.len() && input[cursor] != b'{' {
            cursor += 1;
        }
        if cursor == input.len() {
            break;
        }
        cursor += 1;
        let mut entity = Entity::new();
        loop {
            while cursor < input.len() && input[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor == input.len() || input[cursor] == b'}' {
                cursor += usize::from(cursor < input.len());
                break;
            }
            let Some(key) = quoted(input, &mut cursor) else {
                break;
            };
            let Some(value) = quoted(input, &mut cursor) else {
                break;
            };
            entity.insert(key, value);
        }
        entities.push(entity);
    }
    entities
}

pub(crate) fn bsp_entities(path: &Path) -> Result<Vec<Entity>> {
    let data = fs::read(path)?;
    if data.len() < 124 || i32le(&data, 0)? != 30 {
        return Err(format!("{}: not a GoldSrc BSP30 map", path.display()).into());
    }
    let offset = i32le(&data, 4)?;
    let length = i32le(&data, 8)?;
    if offset < 0 || length < 0 || offset as usize + length as usize > data.len() {
        return Err(format!("{}: invalid entity lump", path.display()).into());
    }
    Ok(parse_entities_bytes(
        &data[offset as usize..offset as usize + length as usize],
    ))
}

fn base_actor_type(entity: &Entity) -> Option<u8> {
    let class = entity.get("classname").map(String::as_str).unwrap_or("");
    let direct = match class {
        "monster_scientist" => 0,
        "monster_barney" => 1,
        "monster_headcrab" => 2,
        "monster_zombie" => 5,
        "monster_houndeye" => 6,
        "monster_bullchicken" => 7,
        "monster_human_grunt" => 8,
        "monster_alien_slave" => 9,
        "monster_alien_grunt" => 10,
        "monster_alien_controller" => 11,
        "monster_barnacle" => 12,
        "monster_leech" => 13,
        "monster_cockroach" => 14,
        "monster_gman" => 15,
        "monster_gargantua" => 16,
        "monster_nihilanth" => 17,
        "monster_bigmomma" => 18,
        "monster_ichthyosaur" => 19,
        "monster_sentry" => 20,
        "monster_turret" => 21,
        "monster_miniturret" => 22,
        "monster_apache" => 23,
        "monster_flyer_flock" => 24,
        "monster_sitting_scientist" => 25,
        "monster_tentacle" => 50,
        "monster_human_assassin" => 51,
        _ => u8::MAX,
    };
    if direct != u8::MAX {
        return Some(direct);
    }
    if class != "monster_generic" {
        return None;
    }
    let model = entity
        .get("model")?
        .replace('\\', "/")
        .rsplit('/')
        .next()?
        .to_ascii_lowercase();
    match model.as_str() {
        "scientist.mdl" => Some(0),
        "barney.mdl" => Some(1),
        "loader.mdl" => Some(52),
        "forklift.mdl" => Some(53),
        "holo.mdl" => Some(56),
        _ => None,
    }
}

fn cooked_actor_type(entity: &Entity, map_entities: &[Entity]) -> Option<u8> {
    let resolved = base_actor_type(entity)?;
    if resolved == 5
        && map_entities.iter().any(|script| {
            script.get("classname").map(String::as_str) == Some("scripted_sequence")
                && matches!(
                    script.get("m_iszIdle").or_else(|| script.get("m_iszPlay")).map(|s| s.to_ascii_lowercase()),
                    Some(ref name) if name == "ventclimbidle" || name == "ventclimb"
                )
        })
    {
        return Some(55);
    }
    if resolved == 0 {
        let targetname = entity.get("targetname").map(String::as_str).unwrap_or("");
        if !targetname.is_empty()
            && map_entities.iter().any(|script| {
                script.get("classname").map(String::as_str) == Some("scripted_sequence")
                    && script.get("m_iszEntity").map(String::as_str) == Some(targetname)
                    && script
                        .get("m_iszIdle")
                        .map(|v| v.eq_ignore_ascii_case("sitidle"))
                        == Some(true)
            })
        {
            return Some(54);
        }
    }
    Some(resolved)
}

fn parse_vec3(value: &str) -> Option<[f32; 3]> {
    let mut fields = value.split_whitespace();
    let result = [
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    ];
    fields.next().is_none().then_some(result)
}

fn entity_yaw(entity: &Entity) -> f32 {
    entity
        .get("angles")
        .and_then(|value| parse_vec3(value))
        .map(|angles| angles[1])
        .or_else(|| entity.get("angle").and_then(|value| value.parse().ok()))
        .unwrap_or(0.0)
}

fn landmark_origin(entities: &[Entity], name: &str) -> Option<[f32; 3]> {
    entities.iter().find_map(|entity| {
        (entity.get("classname").map(String::as_str) == Some("info_landmark")
            && entity.get("targetname").map(String::as_str) == Some(name))
        .then(|| entity.get("origin").and_then(|value| parse_vec3(value)))
        .flatten()
    })
}

/// Shortest deterministic landmark path from an actor's authored map to the
/// destination that scripts it. Each edge carries the common landmark name;
/// GoldSrc transition transforms are translations between those two origins.
fn transition_path(
    outgoing: &BTreeMap<String, Vec<(String, String)>>,
    source: &str,
    destination: &str,
) -> Option<Vec<(String, String, String)>> {
    if source == destination {
        return Some(Vec::new());
    }
    let mut queue = VecDeque::from([source.to_string()]);
    let mut previous = BTreeMap::<String, (String, String)>::new();
    let mut visited = BTreeSet::from([source.to_string()]);
    while let Some(map) = queue.pop_front() {
        for (next, landmark) in outgoing.get(&map).into_iter().flatten() {
            if !visited.insert(next.clone()) {
                continue;
            }
            previous.insert(next.clone(), (map.clone(), landmark.clone()));
            if next == destination {
                let mut path = Vec::new();
                let mut cursor = destination.to_string();
                while cursor != source {
                    let (prior, edge_landmark) = previous.get(&cursor)?.clone();
                    path.push((prior.clone(), cursor, edge_landmark));
                    cursor = prior;
                }
                path.reverse();
                return Some(path);
            }
            queue.push_back(next.clone());
        }
    }
    None
}

fn manifest_number(value: f32) -> String {
    if value.fract() == 0.0 {
        return format!("{}", value as i32);
    }
    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

fn transition_prop_lines(
    entities: &BTreeMap<String, Vec<Entity>>,
    maps: &[String],
) -> Result<Vec<String>> {
    let mut incoming = BTreeMap::<String, Vec<(String, String)>>::new();
    let mut outgoing = BTreeMap::<String, Vec<(String, String)>>::new();
    for (source, list) in entities {
        for entity in list {
            if entity.get("classname").map(String::as_str) != Some("trigger_changelevel") {
                continue;
            }
            let destination = entity.get("map").cloned().unwrap_or_default();
            let landmark = entity.get("landmark").cloned().unwrap_or_default();
            if entities.contains_key(&destination) && !landmark.is_empty() {
                incoming
                    .entry(destination.clone())
                    .or_default()
                    .push((source.clone(), landmark.clone()));
                outgoing
                    .entry(source.clone())
                    .or_default()
                    .push((destination, landmark));
            }
        }
    }
    for edges in outgoing.values_mut() {
        edges.sort();
    }

    type Identity = (u8, String);
    let mut available = BTreeMap::<String, BTreeMap<String, BTreeSet<Identity>>>::new();
    for (map, list) in entities {
        let map_available = available.entry(map.clone()).or_default();
        for entity in list {
            let Some(ty) = cooked_actor_type(entity, list) else {
                continue;
            };
            let target = entity.get("targetname").cloned().unwrap_or_default();
            if !target.is_empty() && ty != 16 && ty != 50 {
                map_available
                    .entry(target)
                    .or_default()
                    .insert((ty, map.clone()));
            }
        }
    }
    loop {
        let snapshot = available.clone();
        let mut changed = false;
        for destination in entities.keys() {
            for (source, _) in incoming.get(destination).into_iter().flatten() {
                for (target, values) in snapshot.get(source).into_iter().flat_map(|v| v.iter()) {
                    let dest = available
                        .entry(destination.clone())
                        .or_default()
                        .entry(target.clone())
                        .or_default();
                    let before = dest.len();
                    dest.extend(values.iter().cloned());
                    changed |= dest.len() != before;
                }
            }
        }
        if !changed {
            break;
        }
    }

    let mut result = Vec::new();
    for destination in maps {
        let Some(list) = entities.get(destination) else {
            continue;
        };
        let scripted: BTreeSet<String> = list
            .iter()
            .filter(|e| {
                matches!(
                    e.get("classname").map(String::as_str),
                    Some("scripted_sequence" | "aiscripted_sequence")
                )
            })
            .filter_map(|e| e.get("m_iszEntity").filter(|s| !s.is_empty()).cloned())
            .collect();
        let existing: BTreeSet<String> = list
            .iter()
            .filter(|e| cooked_actor_type(e, list).is_some())
            .filter_map(|e| e.get("targetname").filter(|s| !s.is_empty()).cloned())
            .collect();
        for target in scripted.difference(&existing) {
            let Some(hints) = available.get(destination).and_then(|m| m.get(target)) else {
                continue;
            };
            let types: BTreeSet<u8> = hints.iter().map(|v| v.0).collect();
            if types.len() != 1 {
                return Err(format!(
                    "{destination}: scripted incoming identity {target:?} has conflicting types {types:?}"
                )
                .into());
            }
            let ty = *types.iter().next().unwrap();
            let Some((source, path)) = hints
                .iter()
                .filter(|hint| hint.0 == ty)
                .filter_map(|hint| {
                    transition_path(&outgoing, &hint.1, destination)
                        .map(|path| (hint.1.clone(), path))
                })
                .min_by(|a, b| (a.1.len(), &a.0).cmp(&(b.1.len(), &b.0)))
            else {
                return Err(format!(
                    "{destination}: incoming identity {target:?} has no transition path"
                )
                .into());
            };
            let source_entities = entities
                .get(&source)
                .ok_or_else(|| format!("{source}: source entities are missing"))?;
            let actor = source_entities
                .iter()
                .find(|entity| {
                    entity.get("targetname").map(String::as_str) == Some(target)
                        && cooked_actor_type(entity, source_entities) == Some(ty)
                })
                .ok_or_else(|| format!("{source}: incoming actor {target:?} is missing"))?;
            let mut origin = actor
                .get("origin")
                .and_then(|value| parse_vec3(value))
                .ok_or_else(|| format!("{source}: incoming actor {target:?} has no origin"))?;
            for (from, to, landmark) in path {
                let from_origin =
                    landmark_origin(&entities[&from], &landmark).ok_or_else(|| {
                        format!("{from}: transition landmark {landmark:?} is missing")
                    })?;
                let to_origin = landmark_origin(&entities[&to], &landmark)
                    .ok_or_else(|| format!("{to}: transition landmark {landmark:?} is missing"))?;
                for axis in 0..3 {
                    origin[axis] += to_origin[axis] - from_origin[axis];
                }
            }
            let yaw = entity_yaw(actor);
            let spawnflags = actor
                .get("spawnflags")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            let body = actor
                .get("body")
                .and_then(|value| value.parse::<i32>().ok())
                .unwrap_or(0)
                .clamp(0, 7);
            result.push(format!(
                "{destination}|{ty}|{target}|{}|{}|{}|{}|{source}|{spawnflags}|{body}",
                manifest_number(origin[0]),
                manifest_number(origin[1]),
                manifest_number(origin[2]),
                manifest_number(yaw),
            ));
        }
    }
    Ok(result)
}

pub fn transition_props(maps_dir: &Path, output: &Path, maps: &[String]) -> Result<()> {
    let mut entities = BTreeMap::<String, Vec<Entity>>::new();
    let mut brushes = BTreeMap::<String, Vec<Bounds>>::new();
    for map in maps {
        let path = maps_dir.join(format!("{map}.bsp"));
        if path.is_file() {
            entities.insert(map.clone(), bsp_entities(&path)?);
            brushes.insert(map.clone(), bsp_model_bounds(&path)?);
        }
    }
    let result = transition_prop_lines(&entities, maps)?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        output,
        result.join("\n") + if result.is_empty() { "" } else { "\n" },
    )?;
    println!(
        "transition type hints -> {} ({} actors)",
        output.display(),
        result.len()
    );
    let carry = output.with_file_name(CARRY_CANDIDATES_FILE);
    let lines = carry_candidate_lines(&entities, &brushes, maps);
    fs::write(
        &carry,
        lines.join("\n") + if lines.is_empty() { "" } else { "\n" },
    )?;
    println!(
        "carry candidates -> {} ({} map types)",
        carry.display(),
        lines.len()
    );
    Ok(())
}

/// Written next to the transition hints: the actor types each map may receive through a
/// changelevel, for the disc layout (hl-build pack_order.rs reads it).
pub const CARRY_CANDIDATES_FILE: &str = "carry_candidates.txt";

/// Without a trigger_transition for the landmark GoldSrc carries the actors in the
/// landmark's PVS; the guess here is every actor this close to the landmark.
const CARRY_GUESS_RADIUS: f32 = 1024.0;

/// Actor types that follow the player (scientist, Barney).
const FOLLOWER_TYPES: [u8; 2] = [0, 1];

/// Axis-aligned bounds, mins then maxs, in map units.
type Bounds = ([f32; 3], [f32; 3]);

/// The bounds of every brush model (`*n` is entry n) of a BSP30 map.
fn bsp_model_bounds(path: &Path) -> Result<Vec<Bounds>> {
    const MODELS_LUMP: usize = 14;
    const MODEL_BYTES: usize = 64;
    let data = fs::read(path)?;
    let offset = i32le(&data, 4 + MODELS_LUMP * 8)?;
    let length = i32le(&data, 8 + MODELS_LUMP * 8)?;
    if offset < 0 || length < 0 || offset as usize + length as usize > data.len() {
        return Err(format!("{}: invalid models lump", path.display()).into());
    }
    let (offset, count) = (offset as usize, length as usize / MODEL_BYTES);
    (0..count)
        .map(|index| {
            let at = offset + index * MODEL_BYTES;
            let v = |k: usize| f32le(&data, at + 4 * k);
            Ok(([v(0)?, v(1)?, v(2)?], [v(3)?, v(4)?, v(5)?]))
        })
        .collect()
}

/// Model types that may arrive in each map through a changelevel: named actors of a
/// neighbouring map (only named ones keep an identity across a transition) that stand
/// inside the landmark's trigger_transition volume, or near the landmark when it has none.
/// Types that never cross (gargantua, tentacle) are left out. Lines are
/// `destination index|destination|type|source`, destinations in map order.
fn carry_candidate_lines(
    entities: &BTreeMap<String, Vec<Entity>>,
    brushes: &BTreeMap<String, Vec<Bounds>>,
    maps: &[String],
) -> Vec<String> {
    let mut found = BTreeSet::<(usize, u8, String)>::new();
    for (source, list) in entities {
        for exit in list {
            if exit.get("classname").map(String::as_str) != Some("trigger_changelevel") {
                continue;
            }
            let (Some(destination), Some(landmark)) = (exit.get("map"), exit.get("landmark"))
            else {
                continue;
            };
            let Some(index) = maps.iter().position(|map| map == destination) else {
                continue;
            };
            let Some(origin) = landmark_origin(list, landmark) else {
                continue;
            };
            let volumes: Vec<Bounds> = list
                .iter()
                .filter(|e| {
                    e.get("classname").map(String::as_str) == Some("trigger_transition")
                        && e.get("targetname") == Some(landmark)
                })
                .filter_map(|e| {
                    let model = e.get("model")?.strip_prefix('*')?.parse::<usize>().ok()?;
                    brushes.get(source)?.get(model).copied()
                })
                .collect();
            for actor in list {
                let Some(ty) = cooked_actor_type(actor, list) else {
                    continue;
                };
                let named = ["targetname", "globalname"]
                    .iter()
                    .any(|key| actor.get(*key).is_some_and(|v| !v.trim().is_empty()));
                let Some(at) = actor.get("origin").and_then(|v| parse_vec3(v)) else {
                    continue;
                };
                if !named || matches!(ty, 16 | 50) {
                    continue;
                }
                // A follower (scientist, Barney) walks with the player and may be anywhere in
                // the map when the player reaches the exit.
                let inside = if FOLLOWER_TYPES.contains(&ty) {
                    true
                } else if volumes.is_empty() {
                    let d = [at[0] - origin[0], at[1] - origin[1], at[2] - origin[2]];
                    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
                        <= CARRY_GUESS_RADIUS * CARRY_GUESS_RADIUS
                } else {
                    volumes
                        .iter()
                        .any(|(mins, maxs)| (0..3).all(|k| mins[k] <= at[k] && at[k] <= maxs[k]))
                };
                if inside {
                    found.insert((index, ty, source.clone()));
                }
            }
        }
    }
    // A follower that arrived in a map can walk on to its next exit.
    let exits: Vec<(String, usize)> = entities
        .iter()
        .flat_map(|(source, list)| {
            list.iter()
                .filter(|e| e.get("classname").map(String::as_str) == Some("trigger_changelevel"))
                .filter_map(|e| e.get("map").and_then(|d| maps.iter().position(|m| m == d)))
                .map(move |index| (source.clone(), index))
        })
        .collect();
    loop {
        let mut next = found.clone();
        for (index, ty, _) in &found {
            if !FOLLOWER_TYPES.contains(ty) {
                continue;
            }
            for (source, destination) in &exits {
                if source == &maps[*index] {
                    next.insert((*destination, *ty, source.clone()));
                }
            }
        }
        if next.len() == found.len() {
            break;
        }
        found = next;
    }
    found
        .into_iter()
        .map(|(index, ty, source)| format!("{index}|{}|{ty}|{source}", maps[index]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-sequence studio MDL whose sequence carries `events` as (frame, event id).
    fn mdl_with_events(events: &[(i32, i32)]) -> Vec<u8> {
        let table = 212;
        let event_at = table + SEQDESC_BYTES;
        let mut data = vec![0u8; event_at + events.len() * EVENT_BYTES];
        data[..4].copy_from_slice(b"IDST");
        data[164..168].copy_from_slice(&1i32.to_le_bytes());
        data[168..172].copy_from_slice(&(table as i32).to_le_bytes());
        data[table + 32..table + 36].copy_from_slice(&10.0f32.to_le_bytes());
        data[table + 48..table + 52].copy_from_slice(&(events.len() as i32).to_le_bytes());
        data[table + 52..table + 56].copy_from_slice(&(event_at as i32).to_le_bytes());
        data[table + 56..table + 60].copy_from_slice(&21i32.to_le_bytes());
        for (index, (frame, event)) in events.iter().enumerate() {
            let at = event_at + index * EVENT_BYTES;
            data[at..at + 4].copy_from_slice(&frame.to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&event.to_le_bytes());
        }
        data
    }

    #[test]
    fn a_sequence_ending_dead_emits_the_dead_event_and_a_revived_one_does_not() {
        let dies = extract_events(&mdl_with_events(&[(1, SCRIPT_EVENT_DEAD)]), 0).unwrap();
        assert_eq!(dies, vec![(2, 40, DEAD_EVENT_TARGET.to_string())]);
        let revived = extract_events(
            &mdl_with_events(&[(1, SCRIPT_EVENT_DEAD), (1, SCRIPT_EVENT_NOT_DEAD)]),
            0,
        )
        .unwrap();
        assert!(revived.is_empty());
        assert!(extract_events(&mdl_with_events(&[(1, 2000)]), 0)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn script_sound_events_name_their_sample() {
        let mut data = mdl_with_events(&[(5, SCRIPT_EVENT_SOUND), (6, SCRIPT_EVENT_SOUND_VOICE)]);
        let first = 212 + SEQDESC_BYTES + 12;
        data[first..first + 26].copy_from_slice(b"*scientist/Sci_Dragoff.wav");
        let second = first + EVENT_BYTES;
        data[second..second + 12].copy_from_slice(b"!SC_SENTENCE");
        assert_eq!(
            extract_events(&data, 0).unwrap(),
            vec![(10, 40, "*snd:scientist/sci_dragoff.wav".to_string())]
        );
    }

    #[test]
    fn entity_parser_preserves_goldsrc_keys() {
        let entities =
            parse_entities_bytes(br#"{ "classname" "monster_barney" "targetname" "guard" }"#);
        assert_eq!(entities.len(), 1);
        assert_eq!(
            entities[0].get("classname").map(String::as_str),
            Some("monster_barney")
        );
        assert_eq!(
            entities[0].get("targetname").map(String::as_str),
            Some("guard")
        );
    }

    fn entity(fields: &[(&str, &str)]) -> Entity {
        fields
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn transition_fallback_keeps_landmark_transform_and_actor_defaults() {
        let mut maps = BTreeMap::new();
        maps.insert(
            "source".to_string(),
            vec![
                entity(&[
                    ("classname", "monster_barney"),
                    ("targetname", "guard"),
                    ("origin", "10 20 30"),
                    ("angle", "90"),
                    ("spawnflags", "256"),
                    ("body", "2"),
                ]),
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "gate"),
                    ("origin", "1 2 3"),
                ]),
                entity(&[
                    ("classname", "trigger_changelevel"),
                    ("map", "destination"),
                    ("landmark", "gate"),
                ]),
            ],
        );
        maps.insert(
            "destination".to_string(),
            vec![
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "gate"),
                    ("origin", "101 202 303"),
                ]),
                entity(&[("classname", "scripted_sequence"), ("m_iszEntity", "guard")]),
            ],
        );
        let order = vec!["source".to_string(), "destination".to_string()];
        assert_eq!(
            transition_prop_lines(&maps, &order).unwrap(),
            ["destination|1|guard|110|220|330|90|source|256|2"]
        );
    }

    #[test]
    fn transition_fallback_follows_multi_hop_landmarks() {
        let mut maps = BTreeMap::new();
        maps.insert(
            "a".to_string(),
            vec![
                entity(&[
                    ("classname", "monster_scientist"),
                    ("targetname", "walker"),
                    ("origin", "10 0 0"),
                ]),
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "ab"),
                    ("origin", "5 0 0"),
                ]),
                entity(&[
                    ("classname", "trigger_changelevel"),
                    ("map", "b"),
                    ("landmark", "ab"),
                ]),
            ],
        );
        maps.insert(
            "b".to_string(),
            vec![
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "ab"),
                    ("origin", "105 0 0"),
                ]),
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "bc"),
                    ("origin", "100 10 0"),
                ]),
                entity(&[
                    ("classname", "trigger_changelevel"),
                    ("map", "c"),
                    ("landmark", "bc"),
                ]),
            ],
        );
        maps.insert(
            "c".to_string(),
            vec![
                entity(&[
                    ("classname", "info_landmark"),
                    ("targetname", "bc"),
                    ("origin", "200 20 0"),
                ]),
                entity(&[
                    ("classname", "scripted_sequence"),
                    ("m_iszEntity", "walker"),
                ]),
            ],
        );
        let order = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(
            transition_prop_lines(&maps, &order).unwrap(),
            ["c|0|walker|210|10|0|0|a|0|0"]
        );
    }

    #[test]
    fn hit_group_mask_has_a_bit_per_matching_box() {
        // A minimal studiohdr: four hitboxes at offset 200, groups 3, 10, 1, 10.
        let mut data = vec![0u8; 200 + 4 * 32];
        data[156..160].copy_from_slice(&4i32.to_le_bytes());
        data[160..164].copy_from_slice(&200i32.to_le_bytes());
        for (i, group) in [3i32, 10, 1, 10].into_iter().enumerate() {
            data[200 + i * 32 + 4..200 + i * 32 + 8].copy_from_slice(&group.to_le_bytes());
        }
        assert_eq!(hitgroup_mask(&data, 10).unwrap(), 0b1010);
        assert_eq!(hitgroup_mask(&data, 1).unwrap(), 0b0100);
        assert_eq!(hitgroup_mask(&data, 7).unwrap(), 0);
    }
}

#[cfg(test)]
mod anim_event_tests {
    use super::*;

    /// The retail models' events, think-quantized, land on the ticks the
    /// reference runtime measured for these attacks (run with HL_DIR set to
    /// a Half-Life `valve` directory; skipped without it).
    #[test]
    fn cooked_attack_events_match_the_measured_ticks() {
        let Ok(valve) = std::env::var("HL_DIR") else {
            return;
        };
        let models = Path::new(&valve).join("models");
        let ticks = |model: &str, sequence: usize| -> Vec<u8> {
            let data = fs::read(models.join(model)).expect("model");
            event_ticks(&data, sequence)
                .unwrap()
                .into_iter()
                .map(|e| e.0)
                .collect()
        };
        // zombie attack1 (sequence 8): claws +15 and +27 after the bout shows.
        assert_eq!(ticks("zombie.mdl", 8), [14, 26]);
        // vortigaunt attack1: claws at +9, +13 and +21 of the 30-tick loop.
        let data = fs::read(models.join("islave.mdl")).unwrap();
        let (labels, _, _) = sequences(&data).unwrap();
        assert_eq!(ticks("islave.mdl", labels["attack1"]), [8, 12, 20]);
        // alien grunt hornetattack: hornets 18, 14, 10, 8 and 2 ticks before
        // the end of its 24-tick volley.
        let data = fs::read(models.join("agrunt.mdl")).unwrap();
        let (labels, _, _) = sequences(&data).unwrap();
        assert_eq!(
            ticks("agrunt.mdl", labels["hornetattack"]),
            [6, 10, 14, 16, 22]
        );
    }
}
