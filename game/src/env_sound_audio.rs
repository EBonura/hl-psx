//! Only rooms that otherwise go dry scale their delays to the available SPU space.
//! All active rooms keep their authored feedback. The SPU has a
//! different filter graph; modulation, low-pass and stereo parity remain open.

include!("../../shared/room_effects/mod.rs");

/// Validate each PSAU before starting DMA. A compact reference has no
/// payload here, and the SDK checks its slot against the loaded core.
#[inline]
#[optimize(size)]
pub fn loaded_bank_end(pack: &[u8], base: u32, limit: usize, compact: bool) -> Option<u32> {
    checked_bank_end(pack, base, limit, compact, |sample| {
        psx_asset::Audio::from_bytes(sample).is_ok()
    })
}

#[cfg(test)]
mod bank_tests {
    use super::*;
    #[test]
    fn only_identical_immutable_core_markers_share_their_parking_block() {
        let mut bank = [0u8; 8 + 3 * (8 + 48)];
        bank[..4].copy_from_slice(b"HSFX");
        bank[4..8].copy_from_slice(&3u32.to_le_bytes());
        for i in 0..3 {
            let pos = 32 + i * 48;
            bank[8 + 8 * i..12 + 8 * i].copy_from_slice(&(pos as u32).to_le_bytes());
            bank[12 + 8 * i..16 + 8 * i].copy_from_slice(&48u32.to_le_bytes());
            bank[pos..pos + 48].copy_from_slice(&QUIET);
        }
        // The final row can be overwritten by the weapon streamer.
        assert_eq!(bank_end(&bank, 0x1010, 3, true), Some(0x1050));
        assert_eq!(bank_end(&bank, 0x1010, 3, false), Some(0x1070));
        assert_eq!(bank_end(&bank, SPU_BYTES - 64, 3, true), Some(SPU_BYTES));
        assert_eq!(bank_end(&bank, SPU_BYTES - 64, 3, false), None);
        for j in 0..48 {
            bank[80 + j] ^= 1;
            assert_ne!(bank_end(&bank, 0x1010, 3, true), Some(0x1050));
            bank[80 + j] ^= 1;
        }
    }
    #[test]
    fn core_reference_costs_no_dialogue_bytes() {
        let mut bank = one_sample();
        bank[8..12].copy_from_slice(&0x80000d17_u32.to_le_bytes());
        bank[12..16].fill(0);
        assert_eq!(bank_end(&bank[..16], 0x1010, 96, false), Some(0x1010));
        assert_eq!(
            loaded_bank_end(&bank[..16], 0x1010, 96, false),
            Some(0x1010)
        );
        // The synthetic inline fixture has the right room extent but no
        // valid audio header. The payload check is still mandatory.
        assert_eq!(loaded_bank_end(&one_sample(), 0x1010, 96, false), None);
        assert_eq!(bank_end(&bank[..16], 0x1010, 70, true), None);
        for invalid in [0_u32, 23, 0x80000017, 0x81000d17] {
            bank[8..12].copy_from_slice(&invalid.to_le_bytes());
            assert_eq!(bank_end(&bank, 0x1010, 96, false), None);
        }
    }

    #[optimize(size)]
    fn one_sample() -> [u8; 64] {
        let mut bank = [0u8; 64];
        bank[..4].copy_from_slice(b"HSFX");
        bank[4..8].copy_from_slice(&1u32.to_le_bytes());
        bank[8..12].copy_from_slice(&16u32.to_le_bytes());
        bank[12..16].copy_from_slice(&48u32.to_le_bytes());
        bank[16..20].copy_from_slice(b"PSAU");
        bank[40..44].copy_from_slice(&1u32.to_le_bytes());
        bank
    }
    #[optimize(size)]
    #[test]
    fn extent_matches_sdk_adpcm_alignment_and_parking_tail() {
        assert_eq!(bank_end(&one_sample(), 0x1010, 70, false), Some(0x1030));
        assert_eq!(
            bank_end(&one_sample(), SPU_BYTES - 32, 70, false),
            Some(SPU_BYTES)
        );
        assert_eq!(bank_end(&one_sample(), SPU_BYTES - 16, 70, false), None);
    }
    #[optimize(size)]
    #[test]
    fn optional_workspace_never_rejects_or_overwrites_valid_samples() {
        assert_eq!(
            bank_end(&one_sample(), SPU_BYTES - WORK_BYTES, 70, false),
            Some(SPU_BYTES - WORK_BYTES + 32)
        );
        let program = program(19).unwrap();
        let base = SPU_BYTES - program.used_bytes;
        assert_eq!(
            workspace(&program, base),
            Some(Workspace {
                base,
                bytes: program.used_bytes
            })
        );
        assert_eq!(workspace(&program, base + 16), None);
        assert_eq!(workspace(&super::program(0).unwrap(), SPU_BYTES), None);
        let mut invalid = program;
        invalid.registers[19] = (invalid.used_bytes / 8) as u16;
        assert_eq!(workspace(&invalid, 0x1010), None);
        invalid = program;
        invalid.registers[0] = invalid.registers[26] + 1;
        assert_eq!(workspace(&invalid, 0x1010), None);
    }
    #[optimize(size)]
    #[test]
    fn malformed_or_oversized_banks_fail_before_any_upload() {
        let mut b = one_sample();
        assert_eq!(bank_end(&b, 0x1010, 0, false), None);
        assert_eq!(bank_end(&b[..63], 0x1010, 70, false), None);
        b[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(bank_end(&b, 0x1010, 70, false), None);
        b = one_sample();
        b[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(bank_end(&b, 0x1010, 70, false), None);
    }
}

#[cfg(test)]
mod retail_bank_tests {
    use super::*;
    #[optimize(size)]
    #[test]
    #[ignore = "requires complete cooked103-map core AND dialogue banks"]
    fn all103_actual_combined_banks_preserve_samples_and_admit_only_safe_effects() {
        use hl_format::{logic, map as cooked, weapon_audio};
        // Largest working authored effect per room on the complete HLMK
        // fixture. A bigger bank may not displace an existing effect even
        // if another map gains one and the total count stays unchanged.
        const REQUIRED: [u32; 103] = [
            0, 0, 0, 0, 0, 0, 5856, 7680, 8416, 8416, 0, 5856, 8560, 0, 5856, 9184, 37152, 5856,
            9184, 5856, 7680, 5856, 0, 1888, 0, 0, 9184, 1888, 7680, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            7680, 0, 0, 7680, 7680, 1632, 5424, 7680, 5424, 5424, 7680, 5424, 0, 0, 7680, 2768, 0,
            0, 0, 5424, 5424, 5424, 7680, 0, 7680, 0, 0, 0, 0, 0, 0, 7680, 0, 0, 0, 0, 7680, 7680,
            7680, 2768, 5424, 2768, 5424, 0, 0, 0, 0, 0, 0, 0, 0, 0, 33648, 5856, 37152, 0, 0, 0,
            1888, 1888, 9184, 9184, 1888, 1888, 5424,
        ];
        let root = std::path::PathBuf::from(
            std::env::var("HL_ENV_SOUND_COOKED_DATA").expect("explicit cooked data path"),
        );
        let table = std::fs::read(root.join("sfx/chunk_3052.psxa")).unwrap();
        assert_eq!(&table[..4], b"HCPT");
        let count = u16::from_le_bytes(table[4..6].try_into().unwrap()) as usize;
        assert_eq!(count, 103);
        let mut capacity_limited = Vec::new();
        let mut resized = 0;
        for map in 0..count {
            let profile = u16::from_le_bytes(table[8 + map * 2..10 + map * 2].try_into().unwrap());
            let profile = if profile == 0 { 3000 } else { profile };
            let core = std::fs::read(root.join(format!("sfx/chunk_{profile}.psxa"))).unwrap();
            let core_end = loaded_bank_end(&core, 0x1010, weapon_audio::REGION_ENTRY + 1, true)
                .expect("complete core bank");
            // Missing dialogue is a failed fixture, not an absent allocation.
            let voice =
                std::fs::read(root.join(format!("voices/chunk_{}.psxa", 3100 + map))).unwrap();
            let dialogue_end =
                loaded_bank_end(&voice, core_end, 96, false).expect("complete dialogue bank");
            let end = dialogue_end
                .checked_add(crate::hev::spu_bytes(&voice))
                .unwrap();
            assert!(end <= SPU_BYTES, "map{map}");
            if map == 5 {
                // The scripted button shot adds 720 bytes with its tail.
                assert_eq!(end, 516_576 + 720);
                assert!(end > SPU_BYTES - WORK_BYTES);
            }
            let room = std::fs::read(root.join(format!("rooms/room_{}.psxc", map * 2))).unwrap();
            assert_eq!(&room[..4], b"HLMK");
            let (start, records, _) = cooked::logic_records(&room).unwrap();
            let mut limited = false;
            let mut largest = 0;
            for record in 0..records {
                let at = start + record * cooked::LOGIC_RECORD_SIZE;
                if room[at] & !cooked::LOGIC_KIND_WIDE != logic::ENV_SOUND {
                    continue;
                }
                let preset = u8::try_from(u16::from_le_bytes(
                    room[at + 24..at + 26].try_into().unwrap(),
                ))
                .unwrap();
                let program = program(preset).expect("original room control");
                if program.wet == 0 {
                    continue;
                }
                if let Some(work) = workspace(&program, end) {
                    assert!(work.base >= end && work.base + work.bytes == SPU_BYTES);
                    largest = largest.max(work.bytes);
                } else {
                    limited = true;
                    resized += 1;
                    let fit = program_for_bank(preset, end).unwrap();
                    let work = workspace(&fit, end).expect("authored effect went dry");
                    assert_eq!(fit.wet, program.wet);
                    assert_eq!(fit.registers[2..10], program.registers[2..10]);
                    assert!(work.base >= end && work.base + work.bytes == SPU_BYTES);
                }
            }
            if limited {
                capacity_limited.push(map);
            }
            assert!(
                largest >= REQUIRED[map],
                "map {map}: lost an authored room effect"
            );
            if map == 7 {
                // Ignoring HEV would admit an echo that overwrites speech.
                assert!(workspace(&program(19).unwrap(), dialogue_end).is_some());
                assert!(workspace(&program(19).unwrap(), end).is_none());
            }
        }
        assert!(capacity_limited.len() <= 69);
        println!("all103 combined banks admitted; {resized} shortened effects on maps {capacity_limited:?}");
    }
}
