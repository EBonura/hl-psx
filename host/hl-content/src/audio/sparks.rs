//! Maps without env_sound can use the free part of the sample bank
//! while leaving the full transfer reserve and both listener states intact.
use super::*;
use crate::voice_window::{pack, Plan};
use hl_format::voice_window::{split, FOOTER, TABLE};

fn stage_scientist(
    map: usize,
    dir: &Path,
    rows: &mut [Vec<u8>],
    manifest: &mut Vec<String>,
) -> Result<()> {
    // Each tram has a single scientist. Its follow and wait commands
    // already interrupt each other on the same speaker.
    let start = if map == 2 { 2 } else { 0 };
    let ids = [start, start + 1];
    let path = dir.join(format!("window_{map}.hvw"));
    if path.try_exists()?
        || !manifest.contains(&format!("{map}|{start}|use:scientist:start"))
        || !manifest.contains(&format!("{map}|{}|use:scientist:stop", start + 1))
    {
        return Err("unexpected tram voice IDs".into());
    }
    let before = ids.map(|id| rows[id].clone());
    let arena = TABLE + FOOTER + before.iter().map(Vec::len).sum::<usize>();
    if arena > 8192 {
        return Err("oversize scientist window".into());
    }
    let plan = Plan {
        slots: 1,
        slot_bytes: before.iter().map(Vec::len).max().unwrap() - 16,
        arena,
        freed: 0,
        moved: vec![],
    };
    let data = pack(map as u16, &plan, rows, &ids, &[], region_blob);
    let (_, Some(window)) = split(&data, map as u16).ok_or("invalid tram window")? else {
        return Err("lost tram window".into());
    };
    for (id, src) in ids.into_iter().zip(&before) {
        if window.clip(id as u8) != Some(src.as_slice()) {
            return Err("changed scientist clip".into());
        }
    }
    fs::write(path, data)?;
    manifest.push(format!("{map}|255|window:1"));
    Ok(())
}

// c1a0e has 96 IDs. Talk always consults the speech window first;
// DoSpark always uses the direct map sound. The two may share the
// number, never the storage, as long as neither is a mutable slot.
const QUIET_IDS: [usize; 5] = [1, 2, 3, 4, 6];
fn stage_lock(dir: &Path, rows: &mut [Vec<u8>], manifest: &[String]) -> Result<()> {
    let file = dir.join("window_11.hvw");
    let old = fs::read(&file)?;
    let (_, Some(before)) = split(&old, 11).ok_or("missing window")? else {
        return Err("missing talk".into());
    };
    if before.slots != [0, 5]
        || rows.len() != 96
        || !manifest.contains(&"11|10|SC_LOCK2A".to_owned())
        || before.clip(10).is_some()
    {
        return Err("wrong staged speakers".into());
    }
    for id in QUIET_IDS {
        if before.clip(id as u8).is_none() || rows[id] != region_blob(16) {
            return Err("occupied spark slot".into());
        }
    }
    if rows[10].len() > rows[0].len().min(rows[5].len()) {
        return Err("oversize scripted line".into());
    }
    let mut data = old.clone();
    let footer = data.split_off(data.len() - FOOTER);
    let pos = data.len() as u32;
    if data[40..44] != [0; 4] {
        return Err("occupied offset".into());
    }
    data[40..44].copy_from_slice(&pos.to_le_bytes());
    data.extend_from_slice(&rows[10]);
    data.extend(footer);
    let (_, Some(after)) = split(&data, 11).ok_or("invalid revised window")? else {
        return Err("missing revised talk".into());
    };
    if after.clip(10) != Some(rows[10].as_slice())
        || (0..=u8::MAX).any(|id| id != 10 && after.clip(id) != before.clip(id))
    {
        return Err("changed spoken clip".into());
    }
    rows[10] = region_blob(16);
    fs::write(file, data)?;
    Ok(())
}

// The elevator button is the sole spark source in c1a1c. Three
// recordings occur in both the profile and the room. Keep the higher
// sample rate of each pair and let both IDs reference that exact clip.
// Each map keeps its own profile so a higher-rate copy never changes
// a different map's SPU budget or sample addresses.
fn shared_profile(map: usize) -> Option<(u16, u16, &'static [(usize, usize)])> {
    Some(match map {
        3 => (3086, 3095, &[(23, 17)]),
        13 => (3076, 3096, &[(23, 6), (22, 8), (16, 9), (68, 46)]),
        15 => (3061, 3097, &[(23, 3), (36, 34), (68, 63)]),
        _ => return None,
    })
}
fn sample_info(clip: &[u8]) -> Result<(u32, u32)> {
    if clip.len() < 48 || &clip[..4] != b"PSAU" || clip[clip.len() - 15] != 1 {
        return Err("expected a one-shot".into());
    }
    let rate = u32::from_le_bytes(clip[16..20].try_into()?);
    let samples = u32::from_le_bytes(clip[20..24].try_into()?);
    if !(1..=65535).contains(&rate) {
        return Err("invalid rate".into());
    }
    let ticks = samples
        .checked_mul(20)
        .ok_or("duration overflow")?
        .div_ceil(rate);
    if !(1..=65535).contains(&ticks) {
        return Err("invalid ticks".into());
    }
    Ok((rate, ticks))
}
fn share_core(
    map: usize,
    sfx: &Path,
    table: &[u8],
    rows: &mut [Vec<u8>],
    manifest: &[String],
) -> Result<Vec<(usize, u32)>> {
    let (old, new, pairs) = shared_profile(map).ok_or("not a shared profile")?;
    let mut index = table.to_vec();
    let mut refs = vec![];
    let at = 8 + map * 2;
    let path = sfx.join(format!("chunk_{new}.psxa"));
    if path.try_exists()?
        || index[at..at + 2] != old.to_le_bytes()
        || index[8..].chunks_exact(2).any(|id| id == new.to_le_bytes())
    {
        return Err("no dedicated shared profile".into());
    }
    let mut core = hsfx_entries(&fs::read(sfx.join(format!("chunk_{old}.psxa")))?)?;
    for &(slot, id) in pairs {
        if !manifest.contains(&format!("{map}|{id}|sfx:shot:{}", SOUNDS[slot].1))
            || weapon_audio::bank_of(slot as u8).is_some()
        {
            return Err("expected a shared immutable recording".into());
        }
        let (cr, ct) = sample_info(&core[slot])?;
        let (vr, vt) = sample_info(&rows[id])?;
        if ct != vt {
            return Err("shared clip changes duration".into());
        }
        if vr > cr {
            core[slot] = rows[id].clone();
        }
        rows[id].clear();
        refs.push((id, 0x80000000 | (vt << 8) | (slot as u32)));
    }
    index[at..at + 2].copy_from_slice(&new.to_le_bytes());
    fs::write(path, hsfx(&core))?;
    fs::write(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")), index)?;
    Ok(refs)
}
fn referenced(rows: &[Vec<u8>], refs: &[(usize, u32)]) -> Vec<u8> {
    let mut bank = hsfx(rows);
    for &(i, word) in refs {
        let p = 8 + i * 8;
        bank[p..p + 4].copy_from_slice(&word.to_le_bytes());
    }
    bank
}

pub(super) fn restore(
    valve: &Path,
    maps: &str,
    sfx: &Path,
    dir: &Path,
    manifest: &mut Vec<String>,
    rates: &mut Vec<String>,
) -> Result<()> {
    if !airlock::audited_maps(valve, maps)? {
        return Ok(());
    }

    for map in [1, 2, 3, 11, 13, 15] {
        let name = maps.split_whitespace().nth(map).ok_or("no map")?;
        let bsp = valve.join("maps").join(format!("{name}.bsp"));
        if !matches!(map, 11 | 15) && map_classes(&bsp)?.contains("env_sound") {
            return Err("wet room".into());
        }
        if matches!(map, 2 | 3) {
            let entities = bsp_entities(&bsp)?;
            if entities
                .iter()
                .filter(|e| e.get("classname").is_some_and(|s| s == "monster_scientist"))
                .count()
                != 1
            {
                return Err("expected one scientist".into());
            }
        }
        let path = dir.join(format!("chunk_{}.psxa", 3100 + map));
        let old = fs::read(&path)?;
        let mut rows = hsfx_entries(&old)?;
        let (suffix, charge) = impacts::suffix(&old, &rows)?;
        if matches!(map, 2 | 3) {
            stage_scientist(map, dir, &mut rows, manifest)?
        }
        if map == 11 {
            stage_lock(dir, &mut rows, manifest)?;
        }
        let mut files = vec![];
        for i in 2..=6 {
            let wav = format!("buttons/spark{i}.wav");
            if manifest.iter().any(|r| {
                r.starts_with(&format!("{map}|")) && r.ends_with(&format!("sfx:shot:{wav}"))
            }) {
                continue;
            }
            let src = read_source(&valve.join("sound").join(&wav))?;
            files.push((wav, src))
        }
        if map != 11 && rows.len() + files.len() > 96 {
            return Err("spark bank exceeds slots".into());
        }
        let table = fs::read(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")))?;
        let at = 8 + map * 2;
        let profile = u16::from_le_bytes(table[at..at + 2].try_into()?);
        let ceiling = if matches!(map, 11 | 15) {
            let core = fs::read(sfx.join(format!("chunk_{profile}.psxa")))?;
            impacts::upload_end(&core, &old, charge, true)?.min(512 * 1024 - 4096)
        } else {
            512 * 1024 - 4096
        };
        let refs = if shared_profile(map).is_some() {
            share_core(map, sfx, &table, &mut rows, manifest)?
        } else {
            vec![]
        };
        if let Some((_, new, pairs)) = shared_profile(map) {
            let upgraded = hsfx_entries(&fs::read(sfx.join(format!("chunk_{new}.psxa")))?)?;
            for &(slot, id) in pairs {
                let wav = SOUNDS[slot].1;
                let key = format!("{name}|{id}|sfx:shot:{wav}|");
                if let Some(row) = rates.iter_mut().find(|r| r.starts_with(&key)) {
                    let src = read_source(&valve.join("sound").join(wav))?;
                    let rate = sample_info(&upgraded[slot])?.0;
                    let loss =
                        psx_audio_cook::rate::band_loss(&src.wav.samples, src.wav.rate, &[rate]);
                    *row = format!(
                        "{key}shot|{rate}|{}|{:.2}|{:.2}|{wav}",
                        upgraded[slot].len(),
                        src.seconds(),
                        loss[0]
                    );
                }
            }
        }
        let profile = shared_profile(map).map_or(profile, |(_, new, _)| new);
        let profiles = [profile, weapon_audio::choose_core(profile, || true)];
        let mut room = u32::MAX;
        for id in profiles {
            let core = fs::read(sfx.join(format!("chunk_{id}.psxa")))?;
            let end = impacts::upload_end(&core, &referenced(&rows, &refs), charge, true)?;
            room = room.min(ceiling.saturating_sub(end));
        }
        let cost = |hz| {
            files
                .iter()
                .map(|(_, src)| weapon_audio::spu_bytes(psau_size(src, hz, false) - 32))
                .sum::<usize>()
        };
        let rate = [
            11025, 10000, 9000, 8000, 7000, 6000, 5000, 4500, 4000, 3600, 3200, 3000, 2800, 2600,
            2400,
        ]
        .into_iter()
        .find(|&hz| cost(hz) <= room as usize)
        .ok_or_else(|| format!("{name} only {room} spare vs {}", cost(2400)))?;
        println!(
            "{name} adding {} clips at {rate} Hz: {} / {room}",
            files.len(),
            cost(rate)
        );
        for (k, (wav, src)) in files.into_iter().enumerate() {
            let slot = if map == 11 { QUIET_IDS[k] } else { rows.len() };
            let key = format!("sfx:shot:{wav}");
            if map != 11
                && manifest
                    .iter()
                    .any(|r| r.starts_with(&format!("{map}|{slot}|")))
            {
                return Err("duplicate slot".into());
            }
            let sample = cook_psau(&src, rate, false);
            let loss = psx_audio_cook::rate::band_loss(&src.wav.samples, src.wav.rate, &[rate]);
            manifest.push(format!("{map}|{slot}|{key}"));
            rates.push(format!(
                "{name}|{slot}|{key}|shot|{rate}|{}|{:.2}|{:.2}|{wav}",
                sample.len(),
                src.seconds(),
                loss[0]
            ));
            if map == 11 {
                rows[slot] = sample;
            } else {
                rows.push(sample);
            }
        }
        let mut next = referenced(&rows, &refs);
        if !suffix.is_empty() {
            let at = next.len() as u32;
            next.extend_from_slice(suffix);
            next.extend(at.to_le_bytes());
        }
        for id in profiles {
            let core = fs::read(sfx.join(format!("chunk_{id}.psxa")))?;
            let end = impacts::upload_end(&core, &next, charge, true)?;
            if end > ceiling {
                return Err("insufficient SPU reserve".into());
            }
        }
        fs::write(path, next)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires original sounds and prior banks"]
fn dry_sparks() -> Result<()> {
    let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
    let base = std::path::PathBuf::from(std::env::var("HL_BASE")?);
    let scratch = std::path::PathBuf::from(std::env::var("HL_WORD_SCRATCH")?);
    fs::create_dir_all(&scratch)?;
    let original = base.join("voices");
    let sfx = scratch.join("sfx");
    fs::create_dir_all(&sfx)?;
    for id in [3052, 3086, 3076, 3088, 3061] {
        let file = format!("chunk_{id}.psxa");
        fs::copy(base.join("sfx").join(&file), sfx.join(&file))?;
    }
    fs::copy(
        original.join("window_11.hvw"),
        scratch.join("window_11.hvw"),
    )?;
    for map in [1, 2, 3, 11, 13, 15] {
        let file = format!("chunk_{}.psxa", 3100 + map);
        fs::copy(original.join(&file), scratch.join(&file))?;
    }
    let mut rows = fs::read_to_string(original.join("manifest.txt"))?
        .lines()
        .map(str::to_owned)
        .collect();
    restore(
        &valve,
        include_str!("../../map-list.txt"),
        &sfx,
        &scratch,
        &mut rows,
        &mut Vec::new(),
    )?;
    for map in [1, 2, 3, 11, 13, 15] {
        let file = format!("chunk_{}.psxa", 3100 + map);
        let old = hsfx_entries(&fs::read(original.join(&file))?)?;
        let mut bytes = fs::read(scratch.join(&file))?;
        if let Some((source, target, pairs)) = shared_profile(map) {
            let core = hsfx_entries(&fs::read(sfx.join(format!("chunk_{target}.psxa")))?)?;
            let prev = hsfx_entries(&fs::read(sfx.join(format!("chunk_{source}.psxa")))?)?;
            for &(slot, id) in pairs {
                let p = 8 + 8 * id;
                let info = sample_info(&old[id])?;
                assert_eq!(
                    u32::from_le_bytes(bytes[p..p + 4].try_into()?),
                    0x80000000 | (info.1 << 8) | (slot as u32)
                );
                assert_eq!(&bytes[p + 4..p + 8], &[0; 4]);
                let src = if info.0 > sample_info(&prev[slot])?.0 {
                    &old[id]
                } else {
                    &prev[slot]
                };
                assert_eq!(&core[slot], src);
                bytes[p..p + 4].fill(0);
            }
        }
        let new = hsfx_entries(&bytes)?;
        for (id, sample) in old.iter().enumerate() {
            if (map == 2 && matches!(id, 2 | 3)) || (map == 3 && id <= 1) {
                continue;
            }
            if map == 11 && (id == 10 || QUIET_IDS.contains(&id)) {
                continue;
            }
            if shared_profile(map)
                .is_some_and(|(_, _, pairs)| pairs.iter().any(|pair| pair.1 == id))
            {
                continue;
            }
            assert_eq!(&new[id], sample)
        }
        for k in 1..=6 {
            assert_eq!(
                rows.iter()
                    .filter(|r| r.starts_with(&format!("{map}|"))
                        && r.ends_with(&format!("sfx:shot:buttons/spark{k}.wav")))
                    .count(),
                1
            )
        }
    }
    Ok(())
}
