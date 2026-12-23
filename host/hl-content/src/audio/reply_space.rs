//! Additional follow replies without enlarging either room window. The
//! packed voice directory is already an offset table, so two identical
//! lines can share one recording while retaining their original IDs.
use super::*;
use hl_format::voice_window::{self, COUNT, FOOTER, TABLE};
use sha2::{Digest, Sha256};

// Exact pre-HEV window followed by its HSFX bank. The c1a1 core has
// 4,896 SPU bytes free after the largest admitted effect. Moving back
// the original scientist reply takes 3,440. The cook also checks the
// resulting bank against the normal pre-staging budget.
const SPLIT: &str = "1fdfb125bdf43e1aaf7e39e69fc9fab0f77e5b4ad9b1f5654d2207bce753ca2e";

/// The cooker just built this table. Remove one full clip, preserve
/// footer and slot IDs, and point its entry at a preceding clip or at
/// the resident voice (offset zero). Only valid before replies and HEV.
fn remove(data: &mut Vec<u8>, id: usize, replacement: usize) -> Vec<u8> {
    let end = data.len() - FOOTER;
    assert!(!data[end + 8..end + 10].contains(&(id as u8)));
    assert!(data[COUNT * 4..TABLE].iter().all(|&b| b == 0));
    let at = u32::from_le_bytes(data[id * 4..id * 4 + 4].try_into().unwrap()) as usize;
    assert!(at >= TABLE && replacement < at);
    let len = u32::from_le_bytes(data[at + 8..at + 12].try_into().unwrap()) as usize + 12;
    assert!(at + len <= end && len % 16 == 0);
    for field in data[..COUNT * 4].chunks_exact_mut(4) {
        let old = u32::from_le_bytes(field[..].try_into().unwrap()) as usize;
        if old >= at {
            let next = if old == at { replacement } else { old - len };
            field.copy_from_slice(&(next as u32).to_le_bytes());
        }
    }
    data.drain(at..at + len).collect()
}

pub(super) fn compact(
    index: u16,
    name: &str,
    staged: &mut Staged,
    blobs: &mut [Vec<u8>],
    room: &mut usize,
) {
    let data = &mut staged.data;
    match (index, name) {
        (9, "c1a0c") => {
            let Some((_, Some(window))) = voice_window::split(data, index) else {
                return;
            };
            let Some(a) = window.clip(133) else { return };
            if a.len() != 1152 || Some(a) != window.clip(134) {
                return;
            }
            // Entries follow the cooker's placement order, which need not
            // be numeric ID order. Keep the first occurrence by offset.
            let offset = |id: usize| {
                u32::from_le_bytes(data[id * 4..id * 4 + 4].try_into().unwrap()) as usize
            };
            let (first, second) = (offset(133), offset(134));
            if first == second {
                return;
            }
            let later = if first > second { 133 } else { 134 };
            // Only the extra line uses this rate. The old clips stay bit
            // exact. Even on backtracking no extra actor packets are lost.
            *room = remove(data, later, first.min(second)).len();
            staged.hz = 2500;
        }
        (12, "c1a1") => {
            let hash = Sha256::new()
                .chain_update(&*data)
                .chain_update(hsfx(blobs))
                .finalize();
            if format!("{hash:x}") != SPLIT {
                return;
            }
            let clip = remove(data, 2, 0);
            assert_eq!((clip.len(), blobs[2].len()), (3488, 48));
            *room = clip.len();
            blobs[2] = clip;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hl_format::voice_window::{reply, split};
    use std::path::PathBuf;

    #[test]
    #[ignore = "needs HL_PREVIOUS_VOICES and HL_VALVE"]
    fn compact_original_windows_in_memory() -> Result<()> {
        let old = PathBuf::from(std::env::var("HL_PREVIOUS_VOICES")?);
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        let sentences = load_sentences(&valve)?;
        let source = concat_sources(&valve, &sentences["SC_OK5"])?.unwrap();
        for (index, name, space) in [(9u16, "c1a0c", 1152), (12, "c1a1", 3488)] {
            let original = fs::read(old.join(format!("window_{index}.hvw")))?;
            let mut data = original.clone();
            let pack = fs::read(old.join(format!("chunk_{}.psxa", 3100 + index)))?;
            let mut bank = hsfx_entries(&pack)?;
            let a = split(&original, index).unwrap().1.unwrap();
            if let Some(hev) = a.hev() {
                let footer = data.split_off(data.len() - FOOTER);
                data.truncate(data.len() - hev.len());
                data[COUNT * 4..TABLE].fill(0);
                data.extend_from_slice(&footer);
            }
            let mut staged = Staged {
                data,
                hz: 4500,
                slot_bytes: 10048,
            };
            let mut room = 0;
            compact(index, name, &mut staged, &mut bank, &mut room);
            assert_eq!(room, space);
            let clip = cook_psau(&source, staged.hz, false);
            assert!(clip.len() + reply::HEADER <= room);
            println!(
                "{name}: SC_OK5 {} Hz {} B in {room}, level {:.2} dB",
                staged.hz,
                clip.len() + reply::HEADER,
                level_kept_db(&source, staged.hz)
            );
            let b = split(&staged.data, index).unwrap().1.unwrap();
            for i in 0..COUNT {
                if let Some(old) = a.clip(i as u8) {
                    assert!(b.clip(i as u8).unwrap_or_else(|| &bank[i]) == old);
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "needs HL_ENV_SOUND_COOKED_DATA and HL_PREVIOUS_VOICES"]
    fn additional_follow_lines_preserve_all_existing_speech() -> Result<()> {
        let root = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?).join("voices");
        let old = PathBuf::from(std::env::var("HL_PREVIOUS_VOICES")?);
        for index in [9u16, 12] {
            let file = format!("window_{index}.hvw");
            let old_data = fs::read(old.join(&file))?;
            let new_data = fs::read(root.join(file))?;
            assert!(new_data.len() <= old_data.len());
            let a = split(&old_data, index).unwrap().1.unwrap();
            let b = split(&new_data, index).unwrap().1.unwrap();
            assert_eq!(a.slots, b.slots);
            assert_eq!(a.hev(), b.hev());
            let file = format!("chunk_{}.psxa", 3100 + index);
            let before = fs::read(old.join(&file))?;
            let after = fs::read(root.join(file))?;
            let bank_a = hsfx_entries(&before)?;
            let bank_b = hsfx_entries(&after)?;
            // The late pass can append one-shots, but can never hide a
            // spoken line, consume a radio ID or alter any existing sound.
            let added: &[&str] = if index == 9 {
                &["buttons/spark5.wav", "buttons/spark6.wav"]
            } else {
                &[
                    "weapons/357_cock1.wav",
                    "buttons/spark5.wav",
                    "buttons/spark6.wav",
                ]
            };
            let manifest = fs::read_to_string(root.join("manifest.txt"))?;
            assert_eq!(bank_a.len() + added.len(), bank_b.len());
            for (slot, sound) in (bank_a.len()..).zip(added) {
                assert!(manifest
                    .lines()
                    .any(|line| line == format!("{index}|{slot}|sfx:shot:{sound}")));
            }
            for i in 0..COUNT {
                if (bank_a.len()..bank_b.len()).contains(&i) {
                    for window in [a, b] {
                        assert!(window.clip(i as u8).is_none() && window.radio(i as u8).is_none());
                    }
                    continue;
                }
                let line = |bank: &Vec<Vec<u8>>| bank.get(i).cloned();
                assert!(
                    a.clip(i as u8).map(Vec::from).or_else(|| line(&bank_a))
                        == b.clip(i as u8).map(Vec::from).or_else(|| line(&bank_b)),
                    "room {index}, id {i}"
                );
            }
            assert_eq!(a.replies(2), 0);
            assert_eq!(b.replies(2), 1);
            assert!(b.clip(reply::id(2, 0)).is_some());
            println!(
                "room {index}: {} -> {} window bytes",
                old_data.len(),
                new_data.len()
            );
        }
        Ok(())
    }
}
