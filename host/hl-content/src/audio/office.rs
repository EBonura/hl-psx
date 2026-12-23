//! The two early Office Complex rooms contain a miniturret and no squid
//! (including makers). A named squid could follow across multiple transitions.
//! Keep the normal cores intact so the guest can select them on that path.
use super::*;
use weapon_audio::{OFFICE_ORIGINAL, OFFICE_TURRET};

const PING: &str = "turret/tu_ping.wav";
const MOTOR: &str = "turret/tu_deploy.wav";
const ALERT: &str = "turret/tu_alert.wav";
const ROACH: [(u8, &str, u32); 2] = [
    (weapon_audio::OFFICE_SMASH, "roach/rch_smash.wav", 3600),
    (weapon_audio::OFFICE_WALK, "roach/rch_walk.wav", 3400),
];

// Same sample count, parking tails and original core budget. The two
// null clips and the unused remainder from the turret pair fit both
// complete one-shots. Check actual decoded level as well as the filter.
fn with_roaches(sound: &Path, bank: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut samples = hsfx_entries(bank)?;
    for (slot, file, rate) in ROACH {
        if SOUNDS[slot as usize].1 != "common/null.wav" || !sound.join(file).is_file() {
            return Ok(bank.to_vec());
        }
        let src = read_source(&sound.join(file))?;
        let energy = level_kept_db(&src, rate);
        let played = played_level_db(&src, rate, false);
        if energy.min(played) < CORE_LEVEL_LIMIT_DB {
            return Ok(bank.to_vec());
        }
        samples[slot as usize] = cook_psau(&src, rate, false);
    }
    let out = hsfx(&samples);
    if out.len() > limit {
        return Ok(bank.to_vec());
    }
    println!(
        "office roach: both one-shots, {} bytes of {}",
        out.len(),
        limit
    );
    Ok(out)
}

// Only the first Office core carries a houndeye death slot large enough.
// Keep the exact original directory for any incoming hound. A separate
// trailer adds CD bytes only. The loader switches the slot before DMA.
fn append_alert(pack: &mut Vec<u8>, alert: &Source) -> Result<()> {
    let slot = weapon_audio::OFFICE_ALERT_SLOT;
    let entries = hsfx_entries(pack)?;
    let cue = cook_psau(alert, alert.wav.rate, false);
    if SOUNDS[slot] != ("he_die", "houndeye/he_die1.wav")
        || entries.len() != weapon_audio::REGION_ENTRY + 1
        || cue.len() > entries[slot].len()
    {
        return Ok(());
    }
    pack.extend_from_slice(weapon_audio::OFFICE_ALERT_TAG);
    pack.extend_from_slice(&cue);
    Ok(())
}

// Both replacements are one-shots. Retain the entire motor clip and use
// the highest rate that leaves the existing room and reverb budget intact.
fn variant(core: &[u8], ping: &Source, motor: &Source) -> Result<Option<Vec<u8>>> {
    let mut samples = hsfx_entries(core)?;
    if samples.len() <= 41
        || SOUNDS[40] != ("bc_pain", "bullchicken/bc_pain1.wav")
        || SOUNDS[41] != ("bc_die", "bullchicken/bc_die1.wav")
    {
        return Ok(None);
    }
    let available = samples[40].len() + samples[41].len();
    samples[40] = cook_psau(ping, ping.wav.rate, false);
    for rate in [11025, 8500, 8000, 6000] {
        if rate > motor.wav.rate || level_kept_db(motor, rate) < CORE_LEVEL_LIMIT_DB {
            continue;
        }
        let clip = cook_psau(motor, rate, false);
        if samples[40].len() + clip.len() <= available {
            samples[41] = clip;
            println!("office turret: {rate} Hz motor, {} Hz ping", ping.wav.rate);
            return Ok(Some(hsfx(&samples)));
        }
    }
    Ok(None)
}

pub(super) fn restore(valve: &Path, maps: &str, sfx: &Path) -> Result<()> {
    let file = |id| sfx.join(format!("chunk_{id}.psxa"));
    let path = file(CORE_TABLE_CHUNK as u16);
    let mut table = fs::read(&path)?;
    if table.len() < 48 || !airlock::audited_maps(valve, maps)? {
        return Ok(());
    }
    let sound = valve.join("sound");
    if !sound.join(PING).is_file() || !sound.join(MOTOR).is_file() {
        return Ok(());
    }
    let ping = read_source(&sound.join(PING))?;
    let motor = read_source(&sound.join(MOTOR))?;
    for i in 0..2 {
        let original = OFFICE_ORIGINAL + i;
        let alt = OFFICE_TURRET + i;
        let at = 8 + 2 * (18 + i as usize);
        if table[at..at + 2] != original.to_le_bytes() {
            continue;
        }
        let core = fs::read(file(original))?;
        if let Some(base) = variant(&core, &ping, &motor)? {
            let mut bank = with_roaches(&sound, &base, core.len())?;
            if i == 0 && sound.join(ALERT).is_file() {
                append_alert(&mut bank, &read_source(&sound.join(ALERT))?)?;
            }
            fs::write(file(alt), bank)?;
            table[at..at + 2].copy_from_slice(&alt.to_le_bytes());
        }
    }
    fs::write(path, table)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use weapon_audio::choose_core;

    #[test]
    fn incoming_actors_keep_their_own_samples() {
        let profile = |actors: &[u8]| weapon_audio::office_profile(3098, actors.iter().copied());
        assert_eq!(profile(&[]), (3098, true));
        assert_eq!(profile(&[0, 1, 2]), (3098, true));
        assert_eq!(profile(&[0, 6]), (3098, false));
        for actors in [&[6, 7], &[7, 6], &[19, 1]] {
            assert_eq!(profile(actors), (3061, false));
        }
        assert_eq!(
            weapon_audio::office_profile(3099, [].into_iter()),
            (3099, false)
        );
        assert_eq!(
            weapon_audio::office_profile(3061, std::iter::from_fn(|| panic!())),
            (3061, false)
        );
    }

    #[test]
    #[ignore = "requires original Office core and Valve sound assets"]
    fn office_alert_reuses_no_live_voice() -> Result<()> {
        let dir = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?);
        let sound = PathBuf::from(std::env::var("HL_VALVE")?).join("sound");
        let alert = read_source(&sound.join(ALERT))?;
        let mut bank = fs::read(dir.join("sfx/chunk_3098.psxa"))?;
        let voice = fs::read(dir.join("voices/chunk_3118.psxa"))?;
        let old_end = impacts::office_end(&bank, &voice)?;
        let original = hsfx_entries(&bank)?;
        bank = hsfx(&original);
        assert!(!weapon_audio::select_office_alert(&mut bank));
        append_alert(&mut bank, &alert)?;
        assert_eq!(hsfx_entries(&bank)?, original, "hound path changed");
        let mut damaged = bank.clone();
        let marker = hsfx(&original).len();
        damaged[marker] ^= 1;
        assert!(!weapon_audio::select_office_alert(&mut damaged));
        assert!(!weapon_audio::select_office_alert(&mut bank[..marker + 8]));
        assert!(weapon_audio::select_office_alert(&mut bank));
        let new_end = impacts::office_end(&bank, &voice)?;
        assert!(new_end <= old_end);
        println!("Office SPU end before {old_end}, after {new_end}");
        let mut expected = original;
        let slot = weapon_audio::OFFICE_ALERT_SLOT;
        let cue = cook_psau(&alert, alert.wav.rate, false);
        println!(
            "Office alert {} Hz, {} bytes replacing {} when no hound",
            alert.wav.rate,
            cue.len(),
            expected[slot].len()
        );
        assert!(cue.len() <= expected[slot].len());
        expected[slot] = cue;
        assert_eq!(hsfx_entries(&bank)?, expected);
        Ok(())
    }

    #[test]
    #[ignore = "needs original Office cores, HL_VALVE and a fresh HL_ROACH_SCRATCH"]
    fn office_roaches_use_only_retired_door_slots() -> Result<()> {
        let source = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?).join("sfx");
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        let sound = valve.join("sound");
        let out = PathBuf::from(std::env::var("HL_ROACH_SCRATCH")?);
        fs::create_dir(&out)?;
        let mut table = fs::read(source.join("chunk_3052.psxa"))?;
        for i in 0..2u16 {
            let id = OFFICE_ORIGINAL + i;
            let file = format!("chunk_{id}.psxa");
            fs::copy(source.join(&file), out.join(&file))?;
            let at = 8 + 2 * (18 + i as usize);
            table[at..at + 2].copy_from_slice(&id.to_le_bytes());
        }
        fs::write(out.join("chunk_3052.psxa"), table)?;
        restore(&valve, include_str!("../../map-list.txt"), &out)?;
        for i in 0..2u16 {
            let id = OFFICE_TURRET + i;
            let core = fs::read(source.join(format!("chunk_{}.psxa", OFFICE_ORIGINAL + i)))?;
            let bank = fs::read(out.join(format!("chunk_{id}.psxa")))?;
            let base = variant(
                &core,
                &read_source(&sound.join(PING))?,
                &read_source(&sound.join(MOTOR))?,
            )?
            .unwrap();
            let old = hsfx_entries(&base)?;
            let new = hsfx_entries(&bank)?;
            assert_eq!(old.len(), new.len());
            assert!(hsfx(&new).len() <= core.len());
            for j in 0..old.len() {
                assert_eq!(old[j] != new[j], matches!(j, 14 | 15));
            }
            for (slot, file, rate) in ROACH {
                let src = read_source(&sound.join(file))?;
                assert_eq!(new[slot as usize], cook_psau(&src, rate, false));
                assert!(played_level_db(&src, rate, false) >= CORE_LEVEL_LIMIT_DB);
                assert!(level_kept_db(&src, rate) >= CORE_LEVEL_LIMIT_DB);
            }
            assert_eq!(with_roaches(&sound, &base, base.len())?, base);
        }
        Ok(())
    }

    #[test]
    fn only_the_two_new_cores_depend_on_incoming_actors() {
        for id in 0..=u16::MAX {
            assert_eq!(choose_core(id, || false), id);
            let expect = match id {
                3098 => 3061,
                3099 => 3062,
                _ => id,
            };
            assert_eq!(choose_core(id, || true), expect);
            if expect == id {
                assert_eq!(choose_core(id, || panic!("unnecessary carry scan")), id);
            }
        }
    }

    #[test]
    #[ignore = "requires Office cores, Valve assets and a fresh HL_OFFICE_SCRATCH"]
    fn cook_both_office_profiles_from_the_pre_turret_table() -> Result<()> {
        let source = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?).join("sfx");
        let scratch = PathBuf::from(std::env::var("HL_OFFICE_SCRATCH")?);
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        fs::create_dir(&scratch)?;
        let out = scratch.join("sfx");
        fs::create_dir(&out)?;
        let path = "chunk_3052.psxa";
        let mut table = fs::read(source.join(path))?;
        for i in 0..2u16 {
            let core = OFFICE_ORIGINAL + i;
            let file = format!("chunk_{core}.psxa");
            fs::copy(source.join(&file), out.join(&file))?;
            let pos = 8 + 2 * (18 + i as usize);
            assert_eq!(&table[pos..pos + 2], &(OFFICE_TURRET + i).to_le_bytes());
            table[pos..pos + 2].copy_from_slice(&core.to_le_bytes());
        }
        fs::write(out.join(path), table)?;
        restore(&valve, include_str!("../../map-list.txt"), &out)?;
        for id in [3052, 3061, 3062, 3099] {
            let file = format!("chunk_{id}.psxa");
            assert!(fs::read(out.join(&file))? == fs::read(source.join(&file))?);
        }
        let mut first = fs::read(out.join("chunk_3098.psxa"))?;
        assert!(weapon_audio::select_office_alert(&mut first));
        Ok(())
    }

    #[test]
    #[ignore = "needs HL_ENV_SOUND_COOKED_DATA and HL_VALVE"]
    fn retail_office_audio_keeps_every_other_slot_and_fits_inside_the_original() -> Result<()> {
        let sfx = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?).join("sfx");
        let sound = PathBuf::from(std::env::var("HL_VALVE")?).join("sound");
        let ping = read_source(&sound.join(PING))?;
        let motor = read_source(&sound.join(MOTOR))?;
        let table = fs::read(sfx.join("chunk_3052.psxa"))?;
        for (room, core, alt) in [(18, 3061, 3098u16), (19, 3062, 3099u16)] {
            let at = 8 + 2 * room;
            assert_eq!(table[at..at + 2], alt.to_le_bytes());
            let old = fs::read(sfx.join(format!("chunk_{core}.psxa")))?;
            let new = fs::read(sfx.join(format!("chunk_{alt}.psxa")))?;
            let base = variant(&old, &ping, &motor)?.unwrap();
            let mut expected = with_roaches(&sound, &base, old.len())?;
            assert!(expected.len() <= old.len());
            if room == 18 {
                append_alert(&mut expected, &read_source(&sound.join(ALERT))?)?;
            }
            assert!(new == expected);
            let old = hsfx_entries(&old)?;
            let new = hsfx_entries(&new)?;
            assert_eq!(old.len(), new.len());
            for i in 0..old.len() {
                assert_eq!(old[i] != new[i], matches!(i, 14 | 15 | 40 | 41));
            }
            for (slot, file, rate) in ROACH {
                let src = read_source(&sound.join(file))?;
                assert_eq!(new[slot as usize], cook_psau(&src, rate, false));
            }
            assert_eq!(new[40], cook_psau(&ping, ping.wav.rate, false));
            assert!(
                new[41] == cook_psau(&motor, 8500, false)
                    || new[41] == cook_psau(&motor, 8000, false)
            );
        }
        Ok(())
    }
}
