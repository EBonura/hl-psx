//! Keep PlayerUse's original click without charging the dialogue planner.
//! The six audited Anomalous Materials rooms have enough space after
//! replies are staged. Room 5 shares their core but has zero spare bytes.
use super::*;
use sha2::{Digest, Sha256};
use weapon_audio::{USE_CLICK_FULL as FULL, USE_CLICK_SMALL as SMALL};

const SPLIT: usize = 3094;
// Table, 3079, post-scanner 3088, then the six complete voice banks in map order.
// This pins every user of 3088, all staged sizes and all admitted effects.
const INPUTS: &str = "eae04e9998e7302fdf12b14ee0096f2b5e8145aea2e98a1d11c3011adc019be0";
const CLICK: &str = "c8473e48002f4da8bf63e72a346ac9bac375e5a57797277842d4967ae918ee31";
const EFFECTS: [usize; 6] = [7680, 9184, 17936, 9184, 9184, 9184];

fn fits(core: usize, room: usize, entries: usize, suit: usize, effect: usize) -> bool {
    let fixed = 0x1010 + suit;
    // HSFX has eight header bytes and eight directory bytes per slot.
    // A PSAU consumes its length less 16 bytes including the SPU parking block.
    let end = fixed + core + room - 16 - entries * 24;
    fixed + core + room + 4096 <= 512 * 1024 && end + effect <= 512 * 1024
}

pub(super) fn restore(sfx: &Path, voices: &Path, manifest: &[String]) -> Result<()> {
    let file = |id| sfx.join(format!("chunk_{id}.psxa"));
    if file(SPLIT).try_exists()?
        || !(6..12).all(|i| manifest.iter().any(|s| s.starts_with(&format!("{i}|0|"))))
    {
        return Ok(());
    }
    let mut table = fs::read(file(CORE_TABLE_CHUNK))?;
    if !file(3079).try_exists()? || !file(3088).try_exists()? {
        return Ok(());
    }
    let mut cores = [fs::read(file(3079))?, fs::read(file(3088))?];
    let mut hash = Sha256::new();
    hash.update(&table);
    for core in &cores {
        hash.update(core);
    }
    let mut rooms = Vec::new();
    for i in 6..12 {
        let room = fs::read(voices.join(format!("chunk_{}.psxa", 3100 + i)))?;
        hash.update(&room);
        rooms.push(room);
    }
    if format!("{:x}", hash.finalize()) != INPUTS {
        return Ok(());
    }
    let full = hsfx_entries(&fs::read(file(3000))?)?;
    let Some(click) = full.get(FULL) else {
        return Ok(());
    };
    if SOUNDS[FULL] != ("wpn_select", "common/wpn_select.wav")
        || SOUNDS[SMALL].0 != "hev_bell"
        || !RETIRED_TO_SUIT_VOICE.contains(&SOUNDS[SMALL].0)
        || format!("{:x}", Sha256::digest(click)) != CLICK
    {
        return Ok(());
    }
    for core in &mut cores {
        let mut samples = hsfx_entries(core)?;
        if samples.len() != weapon_audio::CORE_IDS
            || samples[SMALL] != cook_psau(&silent_source(), 5000, false)
        {
            return Ok(());
        }
        samples[SMALL].clone_from(click);
        *core = hsfx(&samples);
    }
    for (index, room) in rooms.iter().enumerate() {
        let at = 8 + 2 * (index + 6);
        let which = match u16::from_le_bytes(table[at..at + 2].try_into()?) {
            3079 => {
                table[at..at + 2].copy_from_slice(&(SPLIT as u16).to_le_bytes());
                0
            }
            3088 => 1,
            _ => return Ok(()),
        };
        let word = |at: usize| u32::from_le_bytes(room[at..at + 4].try_into().unwrap()) as usize;
        // The lobby has no suit bank. The exact other inputs include HEVB.
        let (prefix, suit) = if index == 0 {
            (room.len(), 0)
        } else {
            let off = word(room.len() - 4);
            (off, word(off + 8))
        };
        if !fits(
            cores[which].len(),
            prefix,
            weapon_audio::CORE_IDS + word(4),
            suit,
            EFFECTS[index],
        ) {
            return Ok(());
        }
    }
    // All checks precede publication. Keep 3079 unchanged for tram and training.
    fs::write(file(SPLIT), &cores[0])?;
    fs::write(file(3088), &cores[1])?;
    fs::write(file(CORE_TABLE_CHUNK), &table)?;
    Ok(())
}

/// In the locker room the second buysoda latch fits after the click and
/// speech staging. Never displace an earlier cue or a reverb workspace.
pub(super) fn restore_latch(
    valve: &Path,
    sfx: &Path,
    voices: &Path,
    manifest: &mut Vec<String>,
    rates: &mut Vec<String>,
) -> Result<()> {
    const WAV: &str = "buttons/latchunlocked2.wav";
    const KEY: &str = "sfx:shot:buttons/latchunlocked2.wav";
    const RATE: u32 = 8000;
    let core = sfx.join(format!("chunk_{SPLIT}.psxa"));
    if !core.try_exists()?
        || !manifest.iter().any(|s| s.starts_with("10|0|"))
        || manifest
            .iter()
            .any(|s| s.starts_with("10|69|") || (s.starts_with("10|") && s.ends_with(KEY)))
    {
        return Ok(());
    }
    let table = fs::read(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")))?;
    let path = voices.join("chunk_3110.psxa");
    let room = fs::read(&path)?;
    let core = fs::read(core)?;
    let hash = |b: &[u8]| format!("{:x}", Sha256::digest(b));
    let at = 8 + 2 * 10;
    if table.get(at..at + 2) != Some(&(SPLIT as u16).to_le_bytes()[..])
        || hash(&core) != "6fb77188c4f51775d7554633d8775c41028741478a9248ab0a2d17660c0f6fa2"
        || hash(&room) != "7451f6c82c39840d904dc869397bfd1f5d93970359ac10f4beacb16810e0e2d3"
    {
        return Ok(());
    }
    let Some(source) = concat_sources(valve, &[WAV.into()])? else {
        return Ok(());
    };
    let sound = cook_psau(&source, RATE, false);
    if hash(&sound) != "b1b4e21208f673c76282f2e502fd9a518c36ee14f932cf462ac2508d5a3ddf89" {
        return Ok(());
    }
    let end = room.len() - 4;
    let off = u32::from_le_bytes(room[end..].try_into()?) as usize;
    let suit = u32::from_le_bytes(room[off + 8..off + 12].try_into()?) as usize;
    let mut clips = hsfx_entries(&room[..off])?;
    if clips.len() != 69 {
        return Ok(());
    }
    let len = sound.len();
    clips.push(sound);
    let mut next = hsfx(&clips);
    if !fits(
        core.len(),
        next.len(),
        weapon_audio::CORE_IDS + clips.len(),
        suit,
        EFFECTS[4],
    ) {
        return Ok(());
    }
    let prefix = u32::try_from(next.len())?;
    next.extend_from_slice(&room[off..end]);
    next.extend_from_slice(&prefix.to_le_bytes());
    fs::write(path, next)?;
    manifest.push(format!("10|69|{KEY}"));
    let loss = psx_audio_cook::rate::band_loss(&source.wav.samples, source.wav.rate, &[RATE]);
    rates.push(format!(
        "c1a0d|69|{KEY}|shot|{RATE}|{len}|{:.2}|{:.2}|{WAV}",
        source.seconds(),
        loss[0]
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fingerprint(data: &[u8]) -> u32 {
        data.iter()
            .fold(2166136261u32, |h, b| (h ^ *b as u32).wrapping_mul(16777619))
    }

    #[test]
    fn serialized_and_spu_budgets_are_independent() {
        let room = 512 * 1024 - 0x1010 - 4096 - 64000;
        assert!(fits(64000, room, 100, 0, 6512));
        assert!(!fits(64001, room, 100, 0, 1000));
        assert!(!fits(64000, room, 100, 1, 1000));
        assert!(!fits(64000, room, 100, 0, 6513));
        assert_eq!(weapon_audio::bank_of(SMALL as u8), None);
        assert_eq!(weapon_audio::bank_of(FULL as u8), None);
    }

    #[test]
    fn absent_or_unrecognized_click_keeps_the_existing_menu_cue() {
        for n in [70, 71, 91] {
            let mut slots = vec![vec![0u8; 48]; n];
            slots[SMALL] = vec![0; 416];
            assert_eq!(weapon_audio::use_click(&hsfx(&slots), fingerprint), None);
        }
        assert_eq!(weapon_audio::use_click(b"", fingerprint), None);
    }

    #[test]
    fn different_inputs_do_not_change_any_core_profile() -> Result<()> {
        let root = std::env::temp_dir().join(format!("hl-click-{}", std::process::id()));
        fs::create_dir(&root)?;
        let file = |id| root.join(format!("chunk_{id}.psxa"));
        let manifest: Vec<_> = (6..12).map(|i| format!("{i}|0|fixture")).collect();
        for id in [3052, 3079, 3088, 3106, 3107, 3108, 3109, 3110, 3111] {
            fs::write(file(id), b"another campaign")?;
        }
        restore(&root, &root, &manifest)?;
        assert!(!file(SPLIT).exists());
        for id in [3052, 3079, 3088] {
            assert_eq!(fs::read(file(id))?, b"another campaign");
        }
        fs::write(file(SPLIT), b"already used")?;
        restore(&root, &root, &manifest)?;
        assert_eq!(fs::read(file(SPLIT))?, b"already used");
        for id in [3052, 3079, 3088, 3106, 3107, 3108, 3109, 3110, 3111, SPLIT] {
            fs::remove_file(file(id))?;
        }
        fs::remove_dir(root)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires original data and a fresh isolated output directory"]
    fn original_use_click() -> Result<()> {
        let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
        let scratch = std::path::PathBuf::from(std::env::var("HL_CLICK_SCRATCH")?);
        let original = std::path::PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?);
        fs::create_dir(&scratch)?;
        let sfx = scratch.join("sfx");
        fs::create_dir(&sfx)?;
        let file = |id| sfx.join(format!("chunk_{id}.psxa"));
        build_sfx(&valve.join("sound"), &file(3000))?;
        let voices = scratch.join("voices");
        let maps = include_str!("../../map-list.txt");
        cook_voices(&valve, maps, &voices, |i| (6..12).contains(&i) || i == 14)?;
        let full = fs::read(file(3000))?;
        assert_eq!(weapon_audio::use_click(&full, fingerprint), Some(89));
        let click = &hsfx_entries(&full)?[FULL];
        let mut damaged = full.clone();
        let offset = u32::from_le_bytes(damaged[8 + 8 * FULL..12 + 8 * FULL].try_into()?) as usize;
        damaged[offset + 100] ^= 1;
        assert_eq!(weapon_audio::use_click(&damaged, fingerprint), None);
        for id in CORE_PROFILE_CHUNKS {
            // 3061 is independently restored by the c1a1b scanner pass.
            let old = original.join("sfx").join(format!("chunk_{id}.psxa"));
            if !matches!(id, 3061 | 3088 | SPLIT) && old.try_exists()? {
                assert!(
                    fs::read(file(id))? == fs::read(old)?,
                    "unexpected change to {id}"
                );
            }
        }
        for id in [3079, 3088, SPLIT] {
            let bank = fs::read(file(id))?;
            let old = fs::read(original.join("sfx").join(format!(
                "chunk_{}.psxa",
                if id == SPLIT { 3079 } else { id }
            )))?;
            let expected = if id == 3079 { None } else { Some(42) };
            assert_eq!(weapon_audio::use_click(&bank, fingerprint), expected);
            let now = hsfx_entries(&bank)?;
            let before = hsfx_entries(&old)?;
            assert_eq!(now.len(), before.len());
            for (j, entry) in now.iter().enumerate() {
                if j == SMALL && expected.is_some() {
                    assert!(entry == click);
                } else if j == 18 && id == 3088 {
                    assert_eq!(entry.len(), 48); // scanner restoration
                } else {
                    assert!(entry == &before[j], "profile {id} slot {j}");
                }
            }
        }
        let mut table = fs::read(original.join("sfx/chunk_3052.psxa"))?;
        for i in [6, 7, 10] {
            table[8 + 2 * i..10 + 2 * i].copy_from_slice(&(SPLIT as u16).to_le_bytes());
        }
        assert!(fs::read(file(CORE_TABLE_CHUNK))? == table);
        let locker = fs::read(voices.join("chunk_3110.psxa"))?;
        let baseline = fs::read(original.join("voices/chunk_3110.psxa"))?;
        let split =
            |data: &[u8]| u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap()) as usize;
        let previous = hsfx_entries(&baseline[..split(&baseline)])?;
        let extended = hsfx_entries(&locker[..split(&locker)])?;
        assert_eq!(extended.len(), 70);
        assert!(extended[..69] == previous);
        assert!(
            locker[split(&locker)..locker.len() - 4]
                == baseline[split(&baseline)..baseline.len() - 4]
        );
        // The click input census precedes the new room-local latch.
        let input = scratch.join("pre-latch");
        fs::create_dir(&input)?;
        for i in 3106..3112 {
            let name = format!("chunk_{i}.psxa");
            if i == 3110 {
                fs::write(input.join(name), &baseline)?;
            } else {
                fs::copy(voices.join(&name), input.join(name))?;
            }
        }
        // Reconstruct the input with one changed byte in the original clip.
        // No directory or core may be published, even with valid map hashes.
        let rejected = scratch.join("changed");
        fs::create_dir(&rejected)?;
        let copy = |id| rejected.join(format!("chunk_{id}.psxa"));
        fs::write(copy(3000), damaged)?;
        fs::copy(original.join("sfx/chunk_3052.psxa"), copy(3052))?;
        fs::copy(file(3079), copy(3079))?;
        let mut post_scanner = hsfx_entries(&fs::read(file(3088))?)?;
        post_scanner[SMALL] = cook_psau(&silent_source(), 5000, false);
        fs::write(copy(3088), hsfx(&post_scanner))?;
        let manifest: Vec<_> = fs::read_to_string(voices.join("manifest.txt"))?
            .lines()
            .map(str::to_owned)
            .collect();
        restore(&rejected, &input, &manifest)?;
        assert!(!copy(SPLIT).exists());
        assert!(fs::read(copy(3088))? == hsfx(&post_scanner));
        assert!(fs::read(copy(3052))? == fs::read(original.join("sfx/chunk_3052.psxa"))?);
        fs::write(copy(3000), full)?;
        restore(&rejected, &input, &manifest)?;
        for id in [3052, 3079, 3088, SPLIT] {
            assert!(fs::read(copy(id))? == fs::read(file(id))?);
        }
        // Never relabel an occupied slot, overwrite an existing path, or
        // extend a bank that has drifted since the admission check.
        let check_skip = |key: &str, bytes: &[u8]| -> Result<()> {
            let path = input.join("chunk_3110.psxa");
            fs::write(&path, bytes)?;
            let mut rows = vec!["10|0|fixture".to_owned(), key.to_owned()];
            let mut rates = Vec::new();
            restore_latch(&valve, &sfx, &input, &mut rows, &mut rates)?;
            assert!(rates.is_empty() && rows.len() == 2 && fs::read(path)? == bytes);
            Ok(())
        };
        check_skip("10|69|occupied", &baseline)?;
        check_skip("10|20|sfx:shot:buttons/latchunlocked2.wav", &baseline)?;
        let mut other = baseline;
        other[1000] ^= 1;
        check_skip("10|68|last", &other)?;
        Ok(())
    }
}
