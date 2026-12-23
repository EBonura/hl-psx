//! The broken scanner fires !NA8 twice. Four other scanners share !NA0.
//! Admit both after normal allocation so the extra space goes to these lines.
use super::*;
use sha2::{Digest, Sha256};

// Pin the supplied BSPs in campaign order, including every entity lump, all
// transition volumes and the long-jump pickup's source map. A different release
// needs a fresh carry audit before the core can be changed.
const CAMPAIGN: &str = "1df6b99b57848d59d7603f70a56bbb6e946a20e642b485366169dd4ceb7f0989";
const PROFILE_TABLE: &str = "98ccfffb81e0894e9a9b658223a8aaa4bd4ff885842a2a31316cbad9de21bd20";
const CORE: &str = "21d7f1e2c40714c015bdd914329ee6803254a5c3b204121dcd4e747feddff4a2";
const ROOM: &str = "9ce280daa3031bc2be0214b54541444dec01cc90088cffeb924e767a6034453b";
const CORE_3061: &str = "c1cb27b4b3c6c3e350b0f919aeb3ab5e4ece0f106261d5deacfb57c89d8d2d04";
const ROOM_3114: &str = "7700432d284f637fc45803c94fbc9e18cc6587910f90a8677f1c5b64ffe06eb8";
const NA8: &str = "d9197153831e292b4259b346bb9c1f2502fae6f079730d312c90403dd021e65a";
// The exact 4 kHz access-denied sample in c1a0e, slot 87.
const NA0: &str = "edc48bdf3e24429c8874cc5c0ba77457cfbb72d8a11c6c241f528166446ce932";
const RATE: u32 = 4000;

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn audited_maps(valve: &Path, maps: &str) -> Result<bool> {
    if !maps
        .split_whitespace()
        .eq(include_str!("../../map-list.txt").split_whitespace())
    {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    for map in maps.split_whitespace() {
        let path = valve.join("maps").join(format!("{map}.bsp"));
        if !path.is_file() {
            return Ok(false);
        }
        hash.update(fs::read(path)?);
    }
    Ok(format!("{:x}", hash.finalize()) == CAMPAIGN)
}

// Slot 18 (suitchargeok1) can only be emitted by a wall charger or the
// long-jump fallback. Core 3088 serves c1a0b/c/e only, 3061 serves c1a1b,
// c1a1c and c1a2. None has a charger or a maker for either emitter.
// The only campaign module is in c3a2d, outside the outgoing transition
// volume and outside the return landmark's PVS (leaf 525 excludes 41,172).
// A battery uses slot 17. Preserve all sample numbers and both staging slots.
fn exchange(
    core: &[u8],
    room: &[u8],
    line: Vec<u8>,
    denied: Option<Vec<u8>>,
) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    let slot = match (
        digest(core).as_str(),
        digest(room).as_str(),
        digest(&line).as_str(),
    ) {
        (CORE, ROOM, NA8) => 55,
        (CORE_3061, ROOM_3114, NA0) if denied.is_none() => 79,
        _ => return Ok(None),
    };
    if SOUNDS[18] != ("suit", "items/suitchargeok1.wav") {
        return Ok(None);
    }
    let mut resident = hsfx_entries(core)?;
    let end = room.len() - 4;
    let offset = u32::from_le_bytes(room[end..].try_into()?) as usize;
    let mut clips = hsfx_entries(&room[..offset])?;
    let silent = cook_psau(&silent_source(), 5000, false);
    // An HSFX clip consumes its length less 16 bytes on the SPU. Charge the
    // entire new clip plus its directory row, even before this allowance.
    if clips.len() != slot || silent.len() + line.len() + 8 > resident[18].len() {
        return Ok(None);
    }
    resident[18] = silent;
    clips.push(line);
    if let Some(clip) = denied {
        if digest(&clip) != NA0 {
            return Ok(None);
        }
        clips.push(clip);
    }
    let mut bank = hsfx(&clips);
    let core = hsfx(&resident);
    // Charge both HSFX directories against the ordinary cooker budget.
    // Also check the guest allocation. Each entry uses its PSAU length
    // less 16 (32-byte header, 16-byte parked block). The largest effect
    // admitted on either original bank uses at most 9184 bytes.
    let suit = u32::from_le_bytes(room[offset + 8..offset + 12].try_into()?) as usize;
    let payload = |entries: &[Vec<u8>]| entries.iter().map(|clip| clip.len() - 16).sum::<usize>();
    let fixed = 0x1010 + suit;
    if bank.len() + core.len() + fixed + 4096 > 512 * 1024
        || payload(&clips) + payload(&resident) + fixed + 9184 > 512 * 1024
    {
        return Ok(None);
    }
    let next = u32::try_from(bank.len())?;
    bank.extend_from_slice(&room[offset..end]);
    bank.extend_from_slice(&next.to_le_bytes());
    Ok(Some((core, bank)))
}

fn report(map: &str, slot: u8, key: &str, words: &[String], source: &Source, len: usize) -> String {
    let loss = psx_audio_cook::rate::band_loss(&source.wav.samples, source.wav.rate, &[RATE]);
    format!(
        "{map}|{slot}|{key}|dialogue|{RATE}|{len}|{:.2}|{:.2}|{}",
        source.seconds(),
        loss[0],
        words.join("+")
    )
}

pub(super) fn restore(
    valve: &Path,
    maps: &str,
    sfx: &Path,
    output: &Path,
    manifest: &mut Vec<String>,
    unbanked: &mut Vec<String>,
    rates: &mut Vec<String>,
) -> Result<()> {
    let airlock = unbanked.iter().any(|s| s == "9|NA8")
        && !manifest
            .iter()
            .any(|s| s.starts_with("9|55|") || (s.starts_with("9|") && s.ends_with("|NA8")));
    let scanner = unbanked.iter().any(|s| s == "14|NA0")
        && !manifest
            .iter()
            .any(|s| s.starts_with("14|79|") || (s.starts_with("14|") && s.ends_with("|NA0")));
    if !(airlock || scanner)
        || digest(&fs::read(sfx.join("chunk_3052.psxa"))?) != PROFILE_TABLE
        || !audited_maps(valve, maps)?
    {
        return Ok(());
    }
    let sentences = load_sentences(valve)?;
    let denial = |map, slot| -> Result<Option<(String, Vec<u8>)>> {
        let Some(words) = sentences.get("NA0") else {
            return Ok(None);
        };
        let Some(source) = concat_sources(valve, words)? else {
            return Ok(None);
        };
        let clip = cook_psau(&source, RATE, false);
        if digest(&clip) != NA0 {
            return Ok(None);
        }
        Ok(Some((
            report(map, slot, "NA0", words, &source, clip.len()),
            clip,
        )))
    };
    // c1a1b's *117 fires retinal_blip1_denied two seconds after use.
    // Keep this admission independent of what fits in c1a0c.
    if scanner {
        if let Some((row, clip)) = denial("c1a1b", 79)? {
            let core_path = sfx.join("chunk_3061.psxa");
            let room_path = output.join("chunk_3114.psxa");
            if let Some((core, room)) =
                exchange(&fs::read(&core_path)?, &fs::read(&room_path)?, clip, None)?
            {
                fs::write(core_path, core)?;
                fs::write(room_path, room)?;
                unbanked.retain(|s| s != "14|NA0");
                manifest.push("14|79|NA0".into());
                rates.push(row);
                println!("c1a1b: retinal denial NA0 bound to voice 79");
            }
        }
    }
    if !airlock {
        return Ok(());
    }
    let Some(words) = sentences.get("NA8") else {
        return Ok(());
    };
    let Some(source) = concat_sources(valve, words)? else {
        return Ok(());
    };
    let line = cook_psau(&source, RATE, false);
    let len = line.len();
    let mut denied = None;
    if unbanked.iter().any(|s| s == "9|NA0")
        && !manifest
            .iter()
            .any(|s| s.starts_with("9|56|") || (s.starts_with("9|") && s.ends_with("|NA0")))
    {
        denied = denial("c1a0c", 56)?;
    }
    let (denied_rate, denied_clip) = denied.unzip();
    let core_path = sfx.join("chunk_3088.psxa");
    let room_path = output.join("chunk_3109.psxa");
    let Some((core, room)) = exchange(
        &fs::read(&core_path)?,
        &fs::read(&room_path)?,
        line,
        denied_clip,
    )?
    else {
        eprintln!("c1a0c: audio differs from the audited scanner profile, leaving banks unchanged");
        return Ok(());
    };
    fs::write(core_path, core)?;
    fs::write(room_path, room)?;
    unbanked.retain(|s| s != "9|NA8");
    manifest.push("9|55|NA8".into());
    rates.push(report("c1a0c", 55, "NA8", words, &source, len));
    println!("c1a0c: broken airlock NA8 bound to voice 55 ({len} B at {RATE} Hz)");
    if let Some(row) = denied_rate {
        unbanked.retain(|s| s != "9|NA0");
        manifest.push("9|56|NA0".into());
        rates.push(row);
        println!("c1a0c: retinal denial NA0 bound to voice 56");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn different_campaign_cannot_claim_scanner_space() {
        assert!(!audited_maps(Path::new("."), "c1a0c").unwrap());
        assert!(exchange(b"other", b"", vec![], None).unwrap().is_none());
    }

    #[test]
    #[ignore = "requires original game, fresh scratch path and the chapter SFX banks"]
    fn original_airlock() -> Result<()> {
        let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
        let scratch = std::path::PathBuf::from(std::env::var("HL_AIRLOCK_SCRATCH")?);
        let original = std::path::PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?);
        fs::create_dir(&scratch)?;
        let sfx = scratch.join("sfx");
        fs::create_dir(&sfx)?;
        for id in [3000, 3050, 3051] {
            let file = format!("chunk_{id}.psxa");
            fs::copy(original.join("sfx").join(&file), sfx.join(file))?;
        }
        let output = scratch.join("voices");
        let maps = include_str!("../../map-list.txt");
        cook_voices(&valve, maps, &output, |i| i == 9 || i == 14)?;
        let original_core = hsfx_entries(&fs::read(original.join("sfx/chunk_3088.psxa"))?)?;
        let core = hsfx_entries(&fs::read(sfx.join("chunk_3088.psxa"))?)?;
        assert_eq!(core.len(), original_core.len());
        for (i, (old, new)) in original_core.iter().zip(&core).enumerate() {
            assert_eq!(old == new, i != 18);
        }
        assert_eq!(core[18].len(), 48);
        let bank = fs::read(output.join("chunk_3109.psxa"))?;
        let original_bank = fs::read(original.join("voices/chunk_3109.psxa"))?;
        let clips = hsfx_entries(&bank)?;
        assert_eq!(clips.len(), 57);
        assert!(clips[..55] == hsfx_entries(&original_bank)?);
        assert_eq!(digest(&clips[55]), NA8);
        assert_eq!(digest(&clips[56]), NA0);
        let reference = hsfx_entries(&fs::read(original.join("voices/chunk_3111.psxa"))?)?;
        assert!(clips[56] == reference[87]);
        // The optional denial must never displace the two broken-airlock cues.
        let old_core = fs::read(original.join("sfx/chunk_3088.psxa"))?;
        let (_, na8_only) = exchange(&old_core, &original_bank, clips[55].clone(), None)?.unwrap();
        assert!(hsfx_entries(&na8_only)? == clips[..56]);
        let suit = |b: &[u8]| u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap()) as usize;
        assert!(
            bank[suit(&bank)..bank.len() - 4]
                == original_bank[suit(&original_bank)..original_bank.len() - 4]
        );
        assert!(
            fs::read(output.join("window_9.hvw"))?
                == fs::read(original.join("voices/window_9.hvw"))?
        );
        let bindings = fs::read_to_string(output.join("manifest.txt"))?;
        let missed = fs::read_to_string(output.join("unbanked.txt"))?;
        for (slot, key) in [(55, "NA8"), (56, "NA0")] {
            assert!(bindings.lines().any(|s| s == format!("9|{slot}|{key}")));
            assert!(!missed.lines().any(|s| s == format!("9|{key}")));
        }
        let original_3061 = fs::read(original.join("sfx/chunk_3061.psxa"))?;
        let original_3114 = fs::read(original.join("voices/chunk_3114.psxa"))?;
        let mut expected = hsfx_entries(&original_3061)?;
        assert_eq!(expected[18].len(), 6800);
        expected[18] = cook_psau(&silent_source(), 5000, false);
        assert!(hsfx_entries(&fs::read(sfx.join("chunk_3061.psxa"))?)? == expected);
        let denial = hsfx_entries(&fs::read(output.join("chunk_3114.psxa"))?)?;
        assert_eq!(denial.len(), 80);
        assert!(denial[..79] == hsfx_entries(&original_3114)?);
        assert!(denial[79] == reference[87]);
        assert!(bindings.lines().any(|s| s == "14|79|NA0"));
        assert!(!missed.lines().any(|s| s == "14|NA0"));
        assert!(missed
            .lines()
            .any(|s| s == "14|sfx:shot:buttons/button2.wav"));
        assert!(exchange(&original_3061, &original_3114, clips[55].clone(), None)?.is_none());
        assert!(exchange(&original_3061, &original_bank, clips[56].clone(), None)?.is_none());
        // A different entity census must keep the old bank *and* the old binding.
        // Use a scratch BSP with a long-jump pickup instead of the health kit.
        #[cfg(unix)]
        {
            let dir = scratch.join("maps");
            fs::create_dir(&dir)?;
            for map in maps.split_whitespace() {
                let name = format!("{map}.bsp");
                let path = valve.join("maps").join(&name);
                if map == "c1a0c" {
                    let mut bsp = fs::read(path)?;
                    let at = bsp
                        .windows(15)
                        .position(|w| w == br#"item_healthkit""#)
                        .unwrap();
                    bsp[at..at + 15].copy_from_slice(br#"item_longjump" "#);
                    fs::write(dir.join(name), bsp)?;
                } else {
                    std::os::unix::fs::symlink(path.canonicalize()?, dir.join(name))?;
                }
            }
            let mut missed = vec!["9|NA8".to_owned(), "14|NA0".to_owned()];
            let (mut ids, mut rates) = (vec![], vec![]);
            let absent = scratch.join("no-output");
            // No sound sources or output directory exist in this second fixture.
            // Only the early guard can return successfully.
            assert!(!audited_maps(&scratch, maps)?);
            restore(
                &scratch,
                maps,
                &sfx,
                &absent,
                &mut ids,
                &mut missed,
                &mut rates,
            )?;
            assert!(ids.is_empty() && rates.is_empty() && missed == ["9|NA8", "14|NA0"]);
            assert!(!absent.exists());
        }
        Ok(())
    }
}
