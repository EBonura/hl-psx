pub const WORK_BYTES: u32 = 64 * 1024;
pub const SPU_BYTES: u32 = 512 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    /// Delays in tenths of a millisecond; feedback in Q15.
    pub reflection: u16,
    pub reflection_feedback: u16,
    pub echo: u16,
    pub echo_feedback: u16,
    pub left_delay: u16,
    /// Original low-pass, modulation, reflection LP, echo LP flags.
    pub filters: u8,
}
pub const PRESETS: [Preset; 29] = [
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 0,
        echo_feedback: 0,
        left_delay: 0,
        filters: 12,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 650,
        echo_feedback: 3277,
        left_delay: 100,
        filters: 4,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 200,
        echo_feedback: 24576,
        left_delay: 100,
        filters: 4,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 300,
        echo_feedback: 25559,
        left_delay: 200,
        filters: 4,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 600,
        echo_feedback: 25231,
        left_delay: 300,
        filters: 4,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 27853,
        echo: 80,
        echo_feedback: 31457,
        left_delay: 100,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 28836,
        echo: 100,
        echo_feedback: 32113,
        left_delay: 200,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 30147,
        echo: 150,
        echo_feedback: 32604,
        left_delay: 400,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 27525,
        echo: 0,
        echo_feedback: 0,
        left_delay: 120,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 29491,
        echo: 0,
        echo_feedback: 0,
        left_delay: 80,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 31130,
        echo: 0,
        echo_feedback: 0,
        left_delay: 40,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 22938,
        echo: 0,
        echo_feedback: 0,
        left_delay: 120,
        filters: 8,
    },
    Preset {
        reflection: 550,
        reflection_feedback: 25559,
        echo: 0,
        echo_feedback: 0,
        left_delay: 80,
        filters: 8,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 28180,
        echo: 0,
        echo_feedback: 0,
        left_delay: 20,
        filters: 8,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 0,
        echo_feedback: 0,
        left_delay: 100,
        filters: 13,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 600,
        echo_feedback: 27853,
        left_delay: 200,
        filters: 13,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 2000,
        echo_feedback: 19661,
        left_delay: 500,
        filters: 13,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 26214,
        echo: 0,
        echo_feedback: 15729,
        left_delay: 160,
        filters: 12,
    },
    Preset {
        reflection: 600,
        reflection_feedback: 29491,
        echo: 0,
        echo_feedback: 17039,
        left_delay: 100,
        filters: 12,
    },
    Preset {
        reflection: 700,
        reflection_feedback: 30802,
        echo: 3000,
        echo_feedback: 19661,
        left_delay: 80,
        filters: 12,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 3000,
        echo_feedback: 13763,
        left_delay: 0,
        filters: 12,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 3500,
        echo_feedback: 15729,
        left_delay: 0,
        filters: 12,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 3800,
        echo_feedback: 19661,
        left_delay: 0,
        filters: 12,
    },
    Preset {
        reflection: 500,
        reflection_feedback: 29491,
        echo: 2000,
        echo_feedback: 9175,
        left_delay: 0,
        filters: 4,
    },
    Preset {
        reflection: 700,
        reflection_feedback: 29491,
        echo: 3000,
        echo_feedback: 13107,
        left_delay: 0,
        filters: 4,
    },
    Preset {
        reflection: 900,
        reflection_feedback: 29491,
        echo: 3500,
        echo_feedback: 16384,
        left_delay: 0,
        filters: 4,
    },
    Preset {
        reflection: 100,
        reflection_feedback: 29491,
        echo: 0,
        echo_feedback: 0,
        left_delay: 500,
        filters: 10,
    },
    Preset {
        reflection: 0,
        reflection_feedback: 0,
        echo: 90,
        echo_feedback: 32735,
        left_delay: 400,
        filters: 12,
    },
    Preset {
        reflection: 10,
        reflection_feedback: 32735,
        echo: 2000,
        echo_feedback: 26214,
        left_delay: 500,
        filters: 8,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program {
    pub registers: [u16; 32],
    pub wet: u16,
    pub used_bytes: u32,
}
#[cfg_attr(target_arch = "mips", optimize(size))]
/// SPU delay offsets address four 22.05 kHz samples per eight-byte word.
fn delay_units(tenths_ms: u32) -> u16 {
    ((tenths_ms * 22_050 + 20_000) / 40_000) as u16
}
// Retail feedback multiplies by256 and truncates before its8-bit shift.
#[cfg_attr(target_arch = "mips", optimize(size))]
fn feedback(value: u16) -> u16 {
    value & !127
}
#[cfg_attr(target_arch = "mips", optimize(size))]
fn block(cursor: &mut u16, delay: u16) -> (u16, u16) {
    let read = *cursor;
    let write = read + delay;
    *cursor = write + 2;
    (read, write)
}
#[cfg(not(target_arch = "mips"))]
pub fn program(room: u8) -> Option<Program> {
    program_for_bank(room, 0)
}
#[cfg_attr(target_arch = "mips", optimize(size))]
/// Retain the authored program wherever it fits. On tightly packed
/// banks only, shorten both channels' delay paths by the same ratio.
/// The caller must still admit the result through workspace() after
/// all dialogue, weapon and suit reservations have been included.
pub fn program_for_bank(room: u8, sample_end: u32) -> Option<Program> {
    let preset = *PRESETS.get(room as usize)?;
    let mut registers = [0u16; 32];
    if preset.echo == 0 && preset.reflection == 0 {
        return Some(Program {
            registers,
            wet: 0,
            used_bytes: 0,
        });
    }
    let echo = delay_units(preset.echo as u32);
    let reflection = delay_units(preset.reflection as u32);
    let second = delay_units(preset.reflection as u32 * 71 / 100);
    // Stereo headroom is one eight-byte word per channel per delay
    // unit, with 16 fixed words for tap separation and unused taps.
    // Only scale if the original stereo program would otherwise be dry.
    let available = (SPU_BYTES - 128).saturating_sub(sample_end) / 16;
    let total = u32::from(echo + reflection + second);
    // Require at least 1 KiB of stereo delay if a smaller program is needed.
    // Otherwise a tightly packed bank would degenerate into zero-length taps.
    // Below this floor, keep the original so workspace() refuses it.
    let [echo, reflection, second] = if available >= 64 && total > available {
        // Reserve one unit per nonzero path before scaling. A tiny
        // authored reflection must remain present beside a long echo.
        let scale = ((available - 3) << 12) / total;
        [echo, reflection, second]
            .map(|d| (((u32::from(d) * scale) >> 12) as u16).max(u16::from(d != 0)))
    } else {
        [echo, reflection, second]
    };
    let mut cursor = 2;
    let (left_read, left_write) = block(&mut cursor, echo);
    let (right_read, right_write) = block(&mut cursor, echo);
    let (_, left_first) = block(&mut cursor, reflection);
    let (_, right_first) = block(&mut cursor, reflection);
    let (_, left_second) = block(&mut cursor, second);
    let (_, right_second) = block(&mut cursor, second);
    let unused = cursor;
    cursor += 2;
    let used_bytes = cursor as u32 * 8;
    if used_bytes > WORK_BYTES {
        return None;
    }
    // Echo delay/feedback are carried by the same-side IIR loops. The two
    // reflection times/feedback use the device's all-pass stages; this is
    // audible room control, not original variable-delay comb-filter parity.
    registers[0] = reflection;
    registers[1] = second;
    registers[2] = if preset.filters & 8 != 0 {
        16_384
    } else {
        32_767
    };
    registers[3] = if echo != 0 {
        feedback(preset.echo_feedback)
    } else {
        32_767
    };
    registers[7] = if echo != 0 {
        feedback(preset.echo_feedback)
    } else {
        0
    };
    registers[8] = if reflection != 0 {
        feedback(preset.reflection_feedback)
    } else {
        0
    };
    registers[9] = registers[8];
    registers[10] = left_write;
    registers[11] = right_write;
    registers[12] = if echo != 0 { left_read } else { left_write };
    registers[13] = if echo != 0 { right_read } else { right_write };
    registers[16] = left_read;
    registers[17] = right_read;
    // Cross-side IIR writes get an isolated unobserved word. Disabled comb
    // taps cannot alias or overwrite either active echo/reflection buffer.
    registers[18] = unused;
    registers[19] = unused;
    registers[24] = unused;
    registers[25] = unused;
    registers[26] = left_first;
    registers[27] = right_first;
    registers[28] = left_second;
    registers[29] = right_second;
    registers[30] = 32_767;
    registers[31] = 32_767;
    let wet = if reflection != 0 {
        (11u32 * 32_768 / 32) as u16
    } else {
        32_767
    };
    Some(Program {
        registers,
        wet,
        used_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg_attr(target_arch = "mips", optimize(size))]
    #[test]
    fn original_numerical_controls_survive_without_named_preset_substitution() {
        assert_eq!((PRESETS[19].reflection, PRESETS[19].echo), (700, 3000));
        assert_eq!(
            (PRESETS[19].reflection_feedback, PRESETS[19].echo_feedback),
            (30_802, 19_661)
        );
        let p = program(19).unwrap();
        assert_eq!(p.registers[7], 19_584);
        assert_eq!(p.registers[8], 30_720);
        assert_eq!(p.registers[0], 386);
        assert_eq!(p.registers[1], 274);
        assert_eq!(p.wet, 11_264);
    }
    #[cfg_attr(target_arch = "mips", optimize(size))]
    #[test]
    fn all_original_presets_have_disjoint_bounded_active_buffers() {
        for room in 1..29 {
            let p = program(room).unwrap();
            if p.wet == 0 {
                assert_eq!(room, 14);
                continue;
            }
            assert!(p.used_bytes <= WORK_BYTES);
            assert!(p.registers[10] < p.registers[11]);
            assert!(p.registers[11] < p.registers[26]);
            assert!(p.registers[26] < p.registers[27]);
            assert!(p.registers[27] < p.registers[28]);
            assert!(p.registers[28] < p.registers[29]);
            assert!(p.registers[29] < p.registers[18]);
            for index in [10, 11, 12, 13, 16, 17, 18, 19, 24, 25, 26, 27, 28, 29] {
                assert!(p.registers[index] as u32 * 8 < WORK_BYTES);
            }
        }
        assert_eq!(program(0).unwrap().wet, 0);
        assert!(program(29).is_none());
    }
    #[cfg_attr(target_arch = "mips", optimize(size))]
    #[test]
    fn delay_quantization_is_bounded_by_half_a_hardware_word() {
        for value in 0..=3800u32 {
            let units = delay_units(value) as i64;
            assert!((units * 40_000 - value as i64 * 22_050).abs() <= 20_000);
        }
    }
}

/// Validate the complete bank's upload extent before any DMA. Payload decoding
/// remains the SDK's responsibility; its aligned ADPCM plus parking-tail layout
/// must stay below the independent room workspace.
/// Exact sample admission is independent of optional effect workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub base: u32,
    pub bytes: u32,
}
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn workspace(program: &Program, sample_end: u32) -> Option<Workspace> {
    if program.wet == 0
        || program.used_bytes == 0
        || program.used_bytes > WORK_BYTES
        || sample_end > SPU_BYTES
        || sample_end & 15 != 0
    {
        return None;
    }
    // Every absolute SPU tap (including disabled taps, which the hardware
    // still reads) and each delayed all-pass read stays in the reserved ring.
    if program.registers[10..30]
        .iter()
        .any(|tap| *tap as u32 * 8 + 2 > program.used_bytes)
        || program.registers[26..28]
            .iter()
            .any(|tap| *tap < program.registers[0])
        || program.registers[28..30]
            .iter()
            .any(|tap| *tap < program.registers[1])
    {
        return None;
    }
    let base = SPU_BYTES.checked_sub(program.used_bytes)?;
    if base < sample_end || base & 15 != 0 {
        return None;
    }
    Some(Workspace {
        base,
        bytes: program.used_bytes,
    })
}

// The host cooker does not link the target audio driver. Match its exact
// 5 kHz PCM silence placeholder, including the parking flag and header.
#[cfg(not(target_arch = "mips"))]
const QUIET: [u8; 48] = [
    0x50, 0x53, 0x41, 0x55, 1, 0, 3, 0, 0x24, 0, 0, 0, 1, 1, 0, 0, 0x88, 0x13, 0, 0, 28, 0, 0, 0,
    1, 0, 0, 0, 255, 255, 255, 255, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
#[cfg(not(target_arch = "mips"))]
fn is_silent_marker(sample: &[u8]) -> bool {
    sample == QUIET
}
#[cfg(target_arch = "mips")]
use psx_goldsrc::hsfx::is_silent_marker;

/// Core uploads can share the first immutable silent sample. The final
/// entry can hold mutable weapon audio and always keeps its own space.
#[cfg(not(target_arch = "mips"))]
pub fn bank_end(pack: &[u8], base: u32, limit: usize, compact: bool) -> Option<u32> {
    checked_bank_end(pack, base, limit, compact, |_| true)
}

/// Only inline samples have a payload. Validate the directory once so
/// callers never interpret a compact reference as a slice offset.
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn checked_bank_end(
    pack: &[u8],
    base: u32,
    limit: usize,
    compact: bool,
    check: impl Fn(&[u8]) -> bool,
) -> Option<u32> {
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn word(bytes: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    }
    if base > SPU_BYTES || base & 15 != 0 || pack.get(..4)? != b"HSFX" {
        return None;
    }
    let count = word(pack, 4)? as usize;
    if count > limit || 8usize.checked_add(count.checked_mul(8)?)? > pack.len() {
        return None;
    }
    let mut end = base;
    let mut quiet = false;
    for index in 0..count {
        let offset = word(pack, 8 + index * 8)? as usize;
        let length = word(pack, 12 + index * 8)? as usize;
        // Compact dialogue can point at an immutable resident shot. The
        // driver also checks the actual loaded core before binding the ID.
        if !compact && length == 0 && offset >> 24 == 0x80 && offset & 0xffff00 != 0 {
            continue;
        }
        let sample = pack.get(offset..offset.checked_add(length)?)?;
        if sample.get(..4)? != b"PSAU" || sample.len() < 32 {
            return None;
        }
        let blocks = word(sample, 24)?.checked_mul(16)?;
        if 32usize.checked_add(blocks as usize)? != sample.len() || !check(sample) {
            return None;
        }
        if compact && index + 1 < count && is_silent_marker(sample) {
            if quiet {
                continue;
            }
            quiet = true;
        }
        end = end.checked_add(blocks)?.checked_add(15)? & !15;
        end = end.checked_add(16)?;
        if end > SPU_BYTES {
            return None;
        }
    }
    Some(end)
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    #[test]
    fn scaled_rooms_keep_separation_feedback_and_existing_programs() {
        for room in 0..29 {
            let full = program(room).unwrap();
            if full.wet == 0 {
                continue;
            }
            for end in [SPU_BYTES - 64, SPU_BYTES - 12345, SPU_BYTES + 16] {
                let p = program_for_bank(room, end).unwrap();
                assert!(workspace(&p, end).is_none());
            }
            for bytes in (1152..=WORK_BYTES).step_by(16) {
                let end = SPU_BYTES - bytes;
                let fitted = program_for_bank(room, end).unwrap();
                if bytes >= full.used_bytes {
                    assert_eq!(full, fitted);
                } else {
                    assert_eq!(fitted.wet, full.wet);
                    assert_eq!(fitted.registers[2..10], full.registers[2..10]);
                }
                let w = workspace(&fitted, end).unwrap();
                assert!(w.base >= end && w.base + w.bytes == SPU_BYTES);
                let r = fitted.registers;
                let mut next = 2;
                for (index, delay) in [
                    (10, r[10] - r[16]),
                    (11, r[11] - r[17]),
                    (26, r[0]),
                    (27, r[0]),
                    (28, r[1]),
                    (29, r[1]),
                ] {
                    assert_eq!(r[index] - delay, next);
                    next = r[index] + 2;
                }
                assert_eq!(r[18], next);
                assert_eq!(r[19], next);
                assert_eq!(u32::from(next + 2) * 8, w.bytes);
            }
        }
    }
}
