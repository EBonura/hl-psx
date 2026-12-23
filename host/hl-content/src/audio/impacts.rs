//! Late one-shots use room left after the normal bank, staged speech,
//! the suit and room effects. Preserve IDs and rates. Only c1a1b extends
//! two one-word Vortigaunt placeholders to their full spoken lines.
use super::*;
#[path = "../../../../shared/room_effects/mod.rs"]
mod effects;
mod vort;

const EMPTY: &[&str] = &["weapons/357_cock1.wav"];
const FLASHLIGHT: &[&str] = &["buttons/latchunlocked2.wav"];
const DOOR: &[&str] = &[
    "buttons/latchunlocked1.wav",
    "buttons/latchunlocked2.wav",
    "buttons/latchlocked1.wav",
    "buttons/latchlocked2.wav",
];
const RAMP: &[&str] = &["ambience/loader_step1.wav", "ambience/loader_hydra1.wav"];
const PUSH: &[&str] = &["buttons/blip1.wav"];
const SODA: &[&str] = &["buttons/latchunlocked1.wav"];
const SPARKS: &[&str] = &["buttons/spark5.wav", "buttons/spark6.wav"];
const RUN: &[&str] = &["common/npc_step2.wav", "common/npc_step4.wav"];
const SPLAT: &[&str] = &["common/bodysplat.wav"];
const MAX: usize = 96;

// For every ordinary room keep all effects previously admitted.
pub(super) fn spare(end: u32) -> Result<usize> {
    let mut reserved = 4096;
    for i in 0..effects::PRESETS.len() {
        let p = effects::program(i as u8).ok_or("invalid room effect")?;
        if let Some(w) = effects::workspace(&p, end) {
            reserved = reserved.max(w.bytes);
        }
    }
    let free = effects::SPU_BYTES
        .checked_sub(end)
        .ok_or("sample bank overflow")?;
    Ok(free.saturating_sub(reserved) as usize)
}

// On the four fixed tram BSPs with missing studio event audio there is
// no env_sound. Room load resets the program to 0, and only submersion
// could change it (14). Keep both reachable presets and at least 4 KiB.
fn dry_tram(valve: &Path, name: &str) -> Result<bool> {
    if !matches!(name, "c0a0" | "c0a0c" | "c0a0d" | "c0a0e") {
        return Ok(false);
    }
    let bsp = valve.join("maps").join(format!("{name}.bsp"));
    Ok(!map_classes(&bsp)?.contains("env_sound")
        && [0, 14]
            .iter()
            .all(|&id| effects::program(id).is_some_and(|p| p.wet == 0)))
}

// The Office intro plays bustcrate1 through both the world and the
// scripted-sequence paths. Keep both IDs but charge the waveform once.
// Only the core slot is fixed. An alternate core can accompany an actor
// transferred from the previous map, so verify both before sharing.
const WOOD: usize = 23;
fn wood_reference(clip: &[u8]) -> Result<u32> {
    if clip.len() < 48 || &clip[..4] != b"PSAU" || clip[clip.len() - 15] & 2 != 0 {
        return Err("expected a resident one-shot".into());
    }
    let rate = u32::from_le_bytes(clip[16..20].try_into()?);
    let samples = u32::from_le_bytes(clip[20..24].try_into()?);
    if !(1..=65535).contains(&rate) {
        return Err("unsupported one-shot rate".into());
    }
    let duration = samples
        .checked_mul(20)
        .ok_or("shot duration overflow")?
        .div_ceil(rate);
    if !(1..=65535).contains(&duration) {
        return Err("unsupported one-shot duration".into());
    }
    Ok(0x80000000 | duration << 8 | WOOD as u32)
}

pub(super) fn office_end(core: &[u8], voice: &[u8]) -> Result<u32> {
    // Office uses compact aliases. Locate HEVB as the guest does,
    // without flattening or reconstructing any of the inline samples.
    let trailer = voice.last_chunk::<4>().ok_or("short voice bank")?;
    let at = u32::from_le_bytes(*trailer) as usize;
    let hev = voice.get(at..).ok_or("bad HEV offset")?;
    if !hev.starts_with(b"HEVB") || hev.len() < 16 {
        return Err("missing Office suit".into());
    }
    let suit = u32::from_le_bytes(hev[8..12].try_into()?);
    upload_end(core, voice, suit, true)
}

pub(super) fn upload_end(core: &[u8], voice: &[u8], suit: u32, compact: bool) -> Result<u32> {
    let start = effects::bank_end(core, 0x1010, weapon_audio::REGION_ENTRY + 1, compact)
        .ok_or("invalid core bank")?;
    Ok(effects::bank_end(voice, start, MAX, false)
        .ok_or("invalid voice bank")?
        .checked_add(suit)
        .ok_or("suit overflow")?)
}

// A map with no HEV suffix ends at the last sample. Otherwise the final
// word points to the suit block, whose sample charge stays unchanged.
pub(super) fn suffix<'a>(voice: &'a [u8], rows: &[Vec<u8>]) -> Result<(&'a [u8], u32)> {
    let packed = hsfx(rows);
    let tail = voice
        .strip_prefix(packed.as_slice())
        .ok_or("unsupported HSFX order")?;
    if tail.is_empty() {
        return Ok((tail, 0));
    }
    if tail.len() < 16
        || &tail[..4] != b"HEVB"
        || tail[tail.len() - 4..] != (packed.len() as u32).to_le_bytes()
    {
        return Err("invalid HEV suffix".into());
    }
    Ok((
        &tail[..tail.len() - 4],
        u32::from_le_bytes(tail[8..12].try_into()?),
    ))
}

pub(super) fn restore(
    valve: &Path,
    maps: &str,
    sfx: &Path,
    voices: &Path,
    manifest: &mut Vec<String>,
    rates: &mut Vec<String>,
) -> Result<()> {
    if !airlock::audited_maps(valve, maps)? {
        return Ok(());
    }
    let table = fs::read(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")))?;
    for (index, name) in maps.split_whitespace().enumerate().take(21) {
        // The priority follows the original entities and the reachable
        // weapons. Keep both alternatives of a random pair together.
        let groups: &[&[&str]] = match name {
            "c0a0" => &[RUN, FLASHLIGHT],
            "c0a0a" => &[SPARKS],
            "c0a0b" | "c1a0" => &[RUN],
            "c0a0c" => &[DOOR],
            "c0a0d" => &[RAMP],
            "c0a0e" => &[PUSH],
            "c1a0b" => &[RUN, SPARKS],
            "c1a0c" => &[SPARKS],
            "c1a1" => &[EMPTY, SPARKS],
            "c1a1a" => &[EMPTY, SPARKS],
            "c1a1b" | "c1a1f" => &[EMPTY, SPARKS],
            "c1a1c" | "c1a1d" => &[EMPTY, SPLAT],
            "c1a2" => &[EMPTY, RUN, SPARKS, SODA],
            "c1a2a" | "c1a2b" => &[SPARKS],
            _ => continue,
        };
        let path = voices.join(format!("chunk_{}.psxa", 3100 + index));
        let voice = fs::read(&path)?;
        let mut rows = hsfx_entries(&voice)?;
        let old = rows.len();
        let (tail, suit) = suffix(&voice, &rows)?;
        // A speech window can reserve a range ending at a later sample.
        // Exclude the entire bank if it has staged voices.
        let wood = if matches!(name, "c1a2" | "c1a2a" | "c1a2b")
            && !voices.join(format!("window_{index}.hvw")).try_exists()?
        {
            (0..old).find(|slot| {
                let entry = format!("{index}|{slot}|sfx:shot:{}", SOUNDS[WOOD].1);
                manifest.contains(&entry)
            })
        } else {
            None
        };
        let at = 8 + index * 2;
        let id = u16::from_le_bytes(table[at..at + 2].try_into()?);
        let id = if id == 0 { 3000 } else { id };
        let mut room = usize::MAX;
        let mut ends = Vec::new();
        for profile in [id, weapon_audio::choose_core(id, || true)] {
            if ends.last().is_some_and(|(seen, _, _)| *seen == profile) {
                continue;
            }
            let core = fs::read(sfx.join(format!("chunk_{profile}.psxa")))?;
            // All effects available before sharing the silent marker
            // must still fit. A shorter core frees additional sample bytes.
            let original = upload_end(&core, &voice, suit, false)?;
            let mut end = upload_end(&core, &voice, suit, true)?;
            if let Some(slot) = wood {
                let bank = hsfx_entries(&core)?;
                let clip = &rows[slot];
                if WOOD + 1 >= bank.len() || bank[WOOD] != *clip {
                    return Err(format!("{name}: mismatched wood sample in core {profile}").into());
                }
                end -= weapon_audio::spu_bytes(clip.len() - 32) as u32;
            }
            let available = if dry_tram(valve, name)? {
                effects::SPU_BYTES.saturating_sub(end + 4096) as usize
            } else {
                spare(original)? + (original - end) as usize
            };
            ends.push((profile, end, available));
            room = room.min(available);
        }
        let available = room;
        // c1a1f's VRAM-backed speaker IDs follow the resident table.
        // Never let a new map sound claim one. Reserve silent HSFX rows
        // only for IDs proven to route through the same radio window.
        if name == "c1a1f" {
            let data = fs::read(voices.join(format!("window_{index}.hvw")))?;
            let Some((_, Some(window))) = hl_format::voice_window::split(&data, index as u16)
            else {
                continue;
            };
            let quiet = cook_psau(&silent_source(), 5000, false);
            while rows.len() < MAX && window.radio(rows.len() as u8).is_some() {
                let slot = rows.len();
                if !manifest
                    .iter()
                    .any(|line| line.starts_with(&format!("{index}|{slot}|spk:")))
                {
                    return Err("radio ID without a speaker".into());
                }
                room = room.saturating_sub(weapon_audio::spu_bytes(quiet.len() - 32));
                rows.push(quiet.clone());
            }
        }
        let first = rows.len();
        for files in groups {
            if rows.len() + files.len() > MAX {
                continue;
            }
            let sound = valve.join("sound");
            if files.iter().any(|wav| !sound.join(wav).is_file()) {
                continue;
            }
            let sources = files
                .iter()
                .map(|wav| read_source(&sound.join(wav)))
                .collect::<Result<Vec<_>>>()?;
            let charge = |rate| {
                sources
                    .iter()
                    .map(|s| weapon_audio::spu_bytes(psau_size(s, rate, false) - 32))
                    .sum::<usize>()
            };
            // Leave space for the computer spark pair in two tight maps.
            let ceiling = match (name, *files) {
                ("c1a0b", RUN) | ("c1a1", EMPTY) | ("c1a2", SPARKS) => 5000,
                ("c0a0", RUN) => 9000,
                _ => 11025,
            };
            let Some(rate) = [
                11025, 10000, 9000, 8000, 7000, 6000, 5000, 4500, 4000, 3600, 3200, 2800, 2400,
            ]
            .into_iter()
            .find(|&r| r <= ceiling && charge(r) <= room) else {
                println!("  {name}: no room for {files:?} in {room} spare SPU bytes");
                continue;
            };
            room -= charge(rate);
            for (wav, source) in files.iter().zip(&sources) {
                let slot = rows.len();
                let key = format!("sfx:shot:{wav}");
                if manifest.iter().any(|line| {
                    line.starts_with(&format!("{index}|{slot}|"))
                        || (line.starts_with(&format!("{index}|"))
                            && line.ends_with(&format!("|{key}")))
                }) {
                    return Err(format!("{name}: conflicting audio slot {slot} or {key}").into());
                }
                let blob = cook_psau(source, rate, false);
                if blob.len() != psau_size(source, rate, false) {
                    return Err("unexpected sample size".into());
                }
                let loss =
                    psx_audio_cook::rate::band_loss(&source.wav.samples, source.wav.rate, &[rate]);
                manifest.push(format!("{index}|{slot}|{key}"));
                rates.push(format!(
                    "{name}|{slot}|{key}|shot|{rate}|{}|{:.2}|{:.2}|{wav}",
                    blob.len(),
                    source.seconds(),
                    loss[0]
                ));
                rows.push(blob);
            }
        }
        if rows.len() == first {
            continue;
        }
        let mut next = if let Some(slot) = wood {
            let word = wood_reference(&rows[slot])?;
            rows[slot].clear();
            let mut bank = hsfx(&rows);
            bank[8 + slot * 8..12 + slot * 8].copy_from_slice(&word.to_le_bytes());
            bank
        } else {
            hsfx(&rows)
        };
        if !tail.is_empty() {
            let len = u32::try_from(next.len())?;
            next.extend_from_slice(tail);
            next.extend_from_slice(&len.to_le_bytes());
        }
        let extra = available - room;
        for (profile, end, available) in ends {
            let core = fs::read(sfx.join(format!("chunk_{profile}.psxa")))?;
            let after = upload_end(&core, &next, suit, true)?;
            if after != end + extra as u32 || extra > available {
                return Err(format!("{name}: inconsistent SPU charge").into());
            }
        }
        println!(
            "  {name}: {} late cues and {} reserved rows in {extra} of {available} free SPU bytes",
            rows.len() - first,
            first - old
        );
        if name == "c1a1b" && id == 3061 && weapon_audio::choose_core(id, || true) == id {
            let core = fs::read(sfx.join(format!("chunk_{id}.psxa")))?;
            next = vort::complete(valve, voices, index, &next, manifest, rates, &core)?;
        }
        fs::write(path, next)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn resident_reference_carries_play_time_and_rejects_loops() {
        let mut shot = cook_psau(&silent_source(), 5000, false);
        assert_eq!(wood_reference(&shot).unwrap(), 0x80000117);
        shot[20..24].copy_from_slice(&251_u32.to_le_bytes());
        assert_eq!(wood_reference(&shot).unwrap(), 0x80000217);
        let flags = shot.len() - 15;
        shot[flags] |= 2;
        assert!(wood_reference(&shot).is_err());
    }

    #[test]
    fn late_growth_keeps_the_old_reserve_and_all_effects() {
        for end in (0..=effects::SPU_BYTES).step_by(16) {
            let after = end + spare(end).unwrap() as u32;
            assert!(after <= (effects::SPU_BYTES - 4096).max(end));
            for room in 0..effects::PRESETS.len() {
                let program = effects::program(room as u8).unwrap();
                assert_eq!(
                    effects::workspace(&program, end),
                    effects::workspace(&program, after)
                );
            }
        }
    }

    #[test]
    #[ignore = "needs HL_PRIOR_IMPACT_DATA, HL_VALVE, and an unused HL_IMPACT_TRIAL directory"]
    fn actual_impact_trials_keep_the_original_spu_speech_and_effects() -> Result<()> {
        let root = PathBuf::from(std::env::var("HL_PRIOR_IMPACT_DATA")?);
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        let trial = PathBuf::from(std::env::var("HL_IMPACT_TRIAL")?);
        let sfx = root.join("sfx");
        let voices = root.join("voices");
        let maps = include_str!("../../map-list.txt");
        fs::create_dir(&trial)?;
        fs::copy(voices.join("window_17.hvw"), trial.join("window_17.hvw"))?;
        for map in 0..21 {
            let file = format!("chunk_{}.psxa", 3100 + map);
            fs::copy(voices.join(&file), trial.join(&file))?;
        }
        let mut manifest = fs::read_to_string(voices.join("manifest.txt"))?
            .lines()
            .map(str::to_owned)
            .collect();
        let mut rates = Vec::new();
        restore(&valve, maps, &sfx, &trial, &mut manifest, &mut rates)?;
        let table = fs::read(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")))?;
        let mut changed = 0;
        for map in 0..21 {
            let file = format!("chunk_{}.psxa", 3100 + map);
            let before = fs::read(voices.join(&file))?;
            let after = fs::read(trial.join(&file))?;
            let old = hsfx_entries(&before)?;
            let mut flat = after.clone();
            let wood = match map {
                18 => Some(8),
                19 => Some(13),
                20 => Some(12),
                _ => None,
            };
            if let Some(slot) = wood {
                let offset = 8 + slot * 8;
                let word = u32::from_le_bytes(flat[offset..offset + 4].try_into()?);
                assert_eq!(word, wood_reference(&old[slot])?);
                assert_eq!(&flat[offset + 4..offset + 8], &[0; 4]);
                // Replace the compact header with an empty HSFX row to
                // independently confirm the layout of every other sample.
                let next = flat[offset + 8..offset + 12].to_vec();
                flat[offset..offset + 4].copy_from_slice(&next);
            }
            let mut new = hsfx_entries(&flat)?;
            let (tail, suit) = suffix(&before, &old)?;
            assert_eq!(suffix(&flat, &new)?, (tail, suit));
            let at = 8 + 2 * map;
            let id = u16::from_le_bytes(table[at..at + 2].try_into()?);
            let id = if id == 0 { 3000 } else { id };
            for core in [id, weapon_audio::choose_core(id, || true)] {
                let bank = fs::read(sfx.join(format!("chunk_{core}.psxa")))?;
                if let Some(slot) = wood {
                    new[slot] = hsfx_entries(&bank)?[WOOD].clone();
                }
                assert_eq!(&new[..old.len()], &old);
                let a = upload_end(&bank, &before, suit, false)?;
                let b = upload_end(&bank, &after, suit, true)?;
                assert!(b <= effects::SPU_BYTES - 4096);
                let dry = dry_tram(&valve, maps.split_whitespace().nth(map).unwrap())?;
                assert_eq!(dry, matches!(map, 0 | 3 | 4 | 5));
                for room in 0..effects::PRESETS.len() {
                    if dry && !matches!(room, 0 | 14) {
                        continue;
                    }
                    let p = effects::program(room as u8).unwrap();
                    if let Some(w) = effects::workspace(&p, a) {
                        assert_eq!(Some(w), effects::workspace(&p, b));
                    }
                }
            }
            let window = voices.join(format!("window_{map}.hvw"));
            let bytes = if window.exists() {
                fs::read(window)?
            } else {
                vec![]
            };
            let (_, window) = hl_format::voice_window::split(&bytes, map as u16).unwrap();
            for slot in old.len()..new.len() {
                if manifest
                    .iter()
                    .any(|line| line.starts_with(&format!("{map}|{slot}|spk:")))
                {
                    assert_eq!(map, 17);
                    assert!(window.unwrap().radio(slot as u8).is_some());
                    assert_eq!(new[slot], cook_psau(&silent_source(), 5000, false));
                } else {
                    if let Some(window) = window {
                        assert!(
                            window.clip(slot as u8).is_none() && window.radio(slot as u8).is_none()
                        );
                    }
                    changed += 1;
                }
            }
        }
        assert_eq!(changed, rates.len());
        assert_eq!(changed, 48);
        // These maps only had spark1 before. Both DoSpark variations must
        // be available together without displacing the dry-fire sample.
        for (name, slot, hz) in [
            ("c0a0a", 21, 6000),
            ("c1a1a", 57, 4500),
            ("c1a2a", 58, 5000),
            ("c1a2b", 56, 4500),
        ] {
            for (i, sound) in SPARKS.iter().enumerate() {
                let prefix = format!("{name}|{}|sfx:shot:{sound}|shot|{hz}|", slot + i);
                assert!(rates.iter().any(|r| r.starts_with(&prefix)), "{prefix}");
            }
        }
        for sound in FLASHLIGHT.iter().chain(DOOR).chain(RAMP).chain(PUSH) {
            let count = if FLASHLIGHT.contains(sound) || SODA.contains(sound) {
                2
            } else {
                1
            };
            assert_eq!(rates.iter().filter(|x| x.ends_with(*sound)).count(), count);
        }
        for (name, count) in [
            ("buttons/spark5.wav", 10),
            ("buttons/spark6.wav", 10),
            ("common/npc_step2.wav", 5),
            ("common/npc_step4.wav", 5),
            ("weapons/357_cock1.wav", 7),
            ("common/bodysplat.wav", 2),
        ] {
            assert_eq!(rates.iter().filter(|x| x.ends_with(name)).count(), count);
        }
        for line in rates {
            println!("added {line}");
        }
        Ok(())
    }
}
