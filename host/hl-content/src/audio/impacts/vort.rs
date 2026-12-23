//! Restore the complete SLV_ALERT0 and SLV_IDLE0 calls in the opening
//! Vortigaunt encounter after the other effects have taken their slots.
use super::*;

// No generic reservation is reduced. For this fingerprinted map compare
// each actual room program before and after growing only these two shots.
fn preserves_rooms(before: u32, after: u32, rooms: &[u8]) -> bool {
    after <= effects::SPU_BYTES - 4096
        && rooms.iter().all(|&id| {
            effects::program(id)
                .is_some_and(|p| effects::workspace(&p, before) == effects::workspace(&p, after))
        })
}

pub(super) fn complete(
    valve: &Path,
    voices: &Path,
    index: usize,
    bank: &[u8],
    manifest: &[String],
    rates: &mut [String],
    core: &[u8],
) -> Result<Vec<u8>> {
    let window_path = voices.join(format!("window_{index}.hvw"));
    if !window_path.try_exists()? {
        return Ok(bank.to_vec());
    }
    let window_bytes = fs::read(window_path)?;
    let (_, Some(window)) = hl_format::voice_window::split(&window_bytes, index as u16)
        .ok_or("bad Vortigaunt map window")?
    else {
        return Err("missing Vortigaunt map window".into());
    };
    // apply_room(0) on load, 14 underwater, otherwise the authored
    // env_sound room of the listener. No synthetic room is selected.
    let mut rooms = vec![0, 14];
    for entity in bsp_entities(&valve.join("maps/c1a1b.bsp"))? {
        if entity
            .get("classname")
            .is_some_and(|s| s.eq_ignore_ascii_case("env_sound"))
        {
            rooms.push(
                entity
                    .get("roomtype")
                    .ok_or("missing roomtype")?
                    .parse::<u8>()?,
            );
        }
    }
    let sentences = load_sentences(valve)?;
    let mut rows = hsfx_entries(bank)?;
    let (tail, suit) = suffix(bank, &rows)?;
    let before = upload_end(core, bank, suit, true)?;
    let mut updates = Vec::new();
    for (path, name, pitch) in [
        ("aslave/slv_alert3.wav", "SLV_ALERT0", 105),
        ("aslave/slv_word1.wav", "SLV_IDLE0", 100),
    ] {
        let key = format!("sfx:shot:{path}");
        let Some(slot) =
            (0..rows.len()).find(|slot| manifest.contains(&format!("{index}|{slot}|{key}")))
        else {
            return Ok(bank.to_vec());
        };
        if window.slots.contains(&(slot as u8)) || window.radio(slot as u8).is_some() {
            return Err(format!("{name} would overwrite a staged voice").into());
        }
        let Some(parts) = sentences.get(name) else {
            return Ok(bank.to_vec());
        };
        // The guest applies p105 as an additive change to actor pitch.
        // Baking it into the waveform as well would count it twice.
        if parts.len() != 2
            || parts.iter().any(|w| {
                VoxParams::of_word(w)
                    != (VoxParams {
                        pitch,
                        ..VOX_DEFAULT
                    })
            })
        {
            return Ok(bank.to_vec());
        }
        let wavs: Vec<_> = parts.iter().map(|s| normalized_sound_path(s)).collect();
        let Some(source) = concat_sources(valve, &wavs)? else {
            return Ok(bank.to_vec());
        };
        let rate = u32::from_le_bytes(
            rows[slot]
                .get(16..20)
                .ok_or("short Vortigaunt shot")?
                .try_into()?,
        );
        if rate == 0 {
            return Err("invalid Vortigaunt rate".into());
        }
        let clip = cook_psau(&source, rate, false);
        if clip.len() != psau_size(&source, rate, false) {
            return Err("unexpected Vortigaunt sentence length".into());
        }
        let loss = psx_audio_cook::rate::band_loss(&source.wav.samples, source.wav.rate, &[rate]);
        let prefix = format!("c1a1b|{slot}|{key}|shot|{rate}|");
        let row = rates
            .iter()
            .position(|s| s.starts_with(&prefix))
            .ok_or("missing shot rate")?;
        updates.push((
            row,
            format!(
                "{prefix}{}|{:.2}|{:.2}|{}",
                clip.len(),
                source.seconds(),
                loss[0],
                wavs.join("+")
            ),
        ));
        rows[slot] = clip;
    }
    let mut next = hsfx(&rows);
    if !tail.is_empty() {
        let off = u32::try_from(next.len())?;
        next.extend_from_slice(tail);
        next.extend_from_slice(&off.to_le_bytes());
    }
    let after = upload_end(core, &next, suit, true)?;
    if !preserves_rooms(before, after, &rooms) {
        return Ok(bank.to_vec());
    }
    println!("  c1a1b: full alert and idle calls, SPU end {before} to {after}, rooms {rooms:?}");
    for (row, text) in updates {
        rates[row] = text;
    }
    Ok(next)
}

#[test]
fn keeps_every_reachable_workspace_and_four_kib() {
    assert!(preserves_rooms(514880, 517088, &[0, 14, 1, 2, 3]));
    assert!(!preserves_rooms(514880, 517088, &[18]));
    assert!(!preserves_rooms(514880, effects::SPU_BYTES - 4095, &[0]));
    assert!(!preserves_rooms(514880, 517088, &[255]));
}

#[test]
#[ignore = "needs VALVE and COOKED campaign directories"]
fn complete_calls_preserve_other_slots_and_rates() -> Result<()> {
    use std::path::PathBuf;
    let valve = PathBuf::from(std::env::var("VALVE")?);
    let data = PathBuf::from(std::env::var("COOKED")?);
    let voices = data.join("voices");
    let bank = fs::read(voices.join("chunk_3114.psxa"))?;
    let core = fs::read(data.join("sfx/chunk_3061.psxa"))?;
    let lines = |name: &str| -> Result<Vec<String>> {
        Ok(fs::read_to_string(voices.join(name))?
            .lines()
            .map(str::to_owned)
            .collect())
    };
    let manifest = lines("manifest.txt")?;
    let mut rates = lines("rates.txt")?;
    let updated = complete(&valve, &voices, 14, &bank, &manifest, &mut rates, &core)?;
    let old = hsfx_entries(&bank)?;
    let new = hsfx_entries(&updated)?;
    assert_eq!(old.len(), new.len());
    for (slot, row) in new.iter().enumerate() {
        match slot {
            76 => assert_eq!(row.len(), 1840),
            77 => assert_eq!(row.len(), 2448),
            _ => assert_eq!(*row, old[slot]),
        }
        assert_eq!(&row[16..20], &old[slot][16..20]);
    }
    assert_eq!(suffix(&bank, &old)?, suffix(&updated, &new)?);
    assert_eq!(
        complete(&valve, &voices, 14, &updated, &manifest, &mut rates, &core)?,
        updated
    );
    Ok(())
}
