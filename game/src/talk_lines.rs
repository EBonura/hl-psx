//! Whose mouth moves while lines overlap. GoldSrc drives each speaker's mouth from its own
//! CHAN_VOICE; each active mixer slot drives its own mouth.

const NOBODY: u8 = u8::MAX;

/// The actor heard on one speech voice, the line it says (its bank or window id) and the
/// tick its sample ends. C layout, so a route reads byte 0 (speaker), byte 1 (line) and the
/// u16 at byte 2 (end) of each `MOUTHS` entry.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(C)]
pub struct Mouth {
    pub speaker: u8,
    line: u8,
    end: u16,
}

impl Mouth {
    pub const SHUT: Self = Self {
        speaker: NOBODY,
        line: 0,
        end: 0,
    };

    /// `pi` stopped its sentence.
    pub fn shut(&mut self, pi: usize) {
        if self.speaker as usize == pi {
            *self = Self::SHUT;
        }
    }
}

/// `pi` starts line `line`, a sample that ends at tick `end`, on the selected voice:
/// whoever was heard there is cut, and so is its own last line.
pub fn start(mouths: &mut [Mouth], slot: usize, pi: usize, line: u8, end: u16) {
    for mouth in mouths.iter_mut() {
        mouth.shut(pi);
    }
    mouths[slot] = Mouth {
        speaker: pi as u8,
        line,
        end,
    };
}

/// Whether `pi`'s sample still plays. An ended one is forgotten.
pub fn heard(mouths: &mut [Mouth], pi: usize, now: u16) -> bool {
    for mouth in mouths.iter_mut() {
        if mouth.speaker as usize == pi {
            if (now.wrapping_sub(mouth.end) as i16) < 0 {
                return true;
            }
            *mouth = Mouth::SHUT;
        }
    }
    false
}

/// CTalkMonster rolls inclusively, with a tenfold longer interval
/// during TASK_WAIT_FOR_MOVEMENT than in the idle stand schedule.
#[inline(always)]
pub fn banter_due(spoke: u8, walking: bool, roll: u32) -> bool {
    roll % (u32::from(spoke) * if walking { 20 } else { 2 } + 1) == 0
}

/// For living actors the snapshot extension's top nibble is free. Put
/// three count bits there with a marker, and five in the wait word.
/// Keep the script flag and ten duration bits (51.15 s). All native
/// sentences fit except the 9999 s gagged dying guard, who never starts
/// idle conversations. Preserve a long modded wait in full if necessary.
#[inline(always)]
pub fn pack_banter(ext: &mut u8, wait: u16, spoke: u8) -> u16 {
    if spoke == 0 || wait & 0x7c00 != 0 {
        return wait;
    }
    *ext |= 0x80 | ((spoke & 0xe0) >> 1);
    wait | (u16::from(spoke & 31) << 10)
}

#[inline(always)]
pub fn unpack_banter(ext: u8, word: u16) -> (u16, u8) {
    if ext & 0x80 == 0 {
        (word, 0)
    } else {
        (
            word & 0x83ff,
            ((ext & 0x70) << 1) | ((word >> 10) as u8 & 31),
        )
    }
}

/// A rolling 16-bit deadline must stay inside the signed half-range.
/// Include the two seconds CTalkMonster adds to the room's talk lock.
/// The cooker splits longer one-shots into intervals. Keep the clamp
/// for older maps and unsplit repeatable lines.
#[inline(always)]
pub fn sentence_ticks(rearm: u16, refire: u16, quiet: u16) -> u16 {
    rearm.saturating_sub(refire).min(0x7fff - quiet)
}

pub const SAID_SMELL: u8 = 1 << 5;
const SMELL_TICKS: u16 = 60 * 20;
const CLOCK_MASK: u16 = 0x7ff;
const _: () = assert!(crate::scientist_logic::HEAL_COOLDOWN_TICKS <= CLOCK_MASK);
const _: () = assert!(SMELL_TICKS < CLOCK_MASK);

/// The snapshot has room for a single per-actor cooldown beside the line
/// deadline. Only scientists heal and only guards react to carcasses.
/// Store the five one-shot injury remarks above the 11-bit cooldown.
#[inline(always)]
pub fn save_remarks(said: u8, last: u16, now: u16, heal: u16) -> u16 {
    let left = if said & SAID_SMELL != 0 {
        (SMELL_TICKS + 1).saturating_sub(now.wrapping_sub(last))
    } else {
        heal
    };
    (u16::from(said) << 11) | left
}

/// Return the one-shot bits, scent stamp and remaining healing time.
/// The first eligible scent tick is strictly after the original deadline.
#[inline(always)]
pub fn load_remarks(saved: u16, now: u16, guard: bool) -> (u8, u16, u16) {
    let said = (saved >> 11) as u8;
    let left = saved & CLOCK_MASK;
    if guard && left != 0 && left <= SMELL_TICKS + 1 {
        (
            said | SAID_SMELL,
            now.wrapping_sub(SMELL_TICKS + 1 - left),
            0,
        )
    } else {
        (said, 0, left)
    }
}

/// TrySmellTalk uses a strict 60-second deadline. SAID distinguishes
/// a fresh actor (including tick zero) from one whose line just started.
#[inline]
pub fn smell_ready(last: u16, now: u16, said: bool) -> bool {
    !said || now.wrapping_sub(last) > SMELL_TICKS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturated_legacy_sentence_stays_inside_the_clock_half_range() {
        for now in [0u16, 156, 64500, 65535] {
            let ticks = sentence_ticks(u16::MAX, 60, 40);
            assert_eq!(ticks, 32727);
            for delay in [ticks, ticks + 40] {
                let until = now.wrapping_add(delay);
                for elapsed in [0, 1, 128, 900, delay - 1] {
                    assert!(now.wrapping_add(elapsed).wrapping_sub(until) >= 0x8000);
                }
            }
        }
        assert_eq!(sentence_ticks(660, 60, 40), 600);
        assert_eq!(sentence_ticks(59, 60, 40), 0);
    }

    #[test]
    fn banter_never_changes_a_script_lock_or_a_long_deadline() {
        for count in 0..=255 {
            for wait in [0u16, 1, 60, 600, 1023, 1024, 32727] {
                for script in [0, 0x8000] {
                    let raw = wait | script;
                    let mut ext = 7;
                    let word = pack_banter(&mut ext, raw, count);
                    assert_eq!(ext & 15, 7);
                    let (duration, spoken) = unpack_banter(ext, word);
                    assert_eq!(duration, raw);
                    assert_eq!(spoken, if wait > 1023 { 0 } else { count });
                }
            }
        }
    }

    #[test]
    fn movement_has_its_own_banter_interval_after_the_first_remark() {
        for moving in [true, false] {
            assert!(banter_due(0, moving, u32::MAX));
            for spoke in [1, 2, 15, 255] {
                let span = u32::from(spoke) * if moving { 20 } else { 2 } + 1;
                assert!(banter_due(spoke, moving, 0));
                assert!((1..span).all(|r| !banter_due(spoke, moving, r)));
                assert!(banter_due(spoke, moving, span));
            }
        }
    }

    #[test]
    fn guards_keep_their_injury_flags_and_banter_count_across_landmarks() {
        use crate::scientist_logic::{carried_speech, carry_speech};
        let mut row = [0x5a01, 0x9e23, 0xabfa, 4711, 123, 456, 789, 2345];
        for spoke in [0, 1, 16, 255] {
            let said = 0b10101 | SAID_SMELL;
            carry_speech(&mut row, save_remarks(said, 65530, 10, 0), spoke);
            let (saved, count) = carried_speech(&row);
            assert_eq!(count, spoke);
            assert_eq!((row[0] as u8, row[1] as u8, row[2] as u8), (1, 35, 250));
            assert_eq!(&row[3..], &[4711, 123, 456, 789, 2345]);
            for arrival in [0u16, 1, 8000, 65530] {
                let (got, stamp, heal) = load_remarks(saved, arrival, true);
                assert_eq!((got, heal), (said, 0));
                assert!(!smell_ready(stamp, arrival.wrapping_add(1184), true));
                assert!(smell_ready(stamp, arrival.wrapping_add(1185), true));
            }
        }
    }

    #[test]
    fn guards_and_scientists_keep_their_own_remarks_and_clock() {
        use crate::scientist_logic::{player_hurt_remark, HEAL_COOLDOWN_TICKS};
        let start = 65_520u16;
        for bits in 0..32 {
            for elapsed in [0, 16, 800, 1199, 1200, 1201, 1202] {
                let tick = start.wrapping_add(elapsed);
                let saved = save_remarks(bits | SAID_SMELL, start, tick, 0);
                let (said, stamp, heal) = load_remarks(saved, 8, true);
                assert_eq!(said & 31, bits);
                assert_eq!(heal, 0);
                for extra in [0, 1, 400, 401, 1200, 1201] {
                    assert_eq!(
                        smell_ready(stamp, 8 + extra, said & SAID_SMELL != 0),
                        elapsed + extra > SMELL_TICKS
                    );
                }
                let left = HEAL_COOLDOWN_TICKS.saturating_sub(elapsed);
                let scientist = save_remarks(bits, start, tick, left);
                assert_eq!(load_remarks(scientist, 8, false), (bits, 0, left));
                assert_eq!(player_hurt_remark(10, bits), player_hurt_remark(10, said));
            }
        }
    }

    #[test]
    fn smell_first_and_repeat_across_clock_wrap() {
        assert!(smell_ready(0, 0, false));
        let then = 65_000_u16;
        assert!(!smell_ready(then, then, true));
        assert!(!smell_ready(then, then.wrapping_add(1200), true));
        assert!(smell_ready(then, then.wrapping_add(1201), true));
    }

    #[test]
    fn overlapping_speakers_both_move_their_mouths() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, 0, 3, 0, 100);
        start(&mut m, 1, 4, 0, 60);
        assert!(heard(&mut m, 3, 50) && heard(&mut m, 4, 50));
        assert!(heard(&mut m, 3, 60) && !heard(&mut m, 4, 60));
        assert!(!heard(&mut m, 3, 100));
        assert_eq!(m, [Mouth::SHUT; 2]);
    }

    #[test]
    fn every_borrowed_voice_has_an_independent_mouth() {
        let mut m = [Mouth::SHUT; 14];
        for i in 0..m.len() {
            start(&mut m, i, i + 20, 1, (100 + i) as u16);
        }
        for i in 0..m.len() {
            assert!(heard(&mut m, i + 20, 99));
        }
        start(&mut m, 0, 23, 2, 201);
        assert!(!heard(&mut m, 20, 100));
        assert_eq!(m[3], Mouth::SHUT);
        assert!(heard(&mut m, 23, 200));
        assert!(!heard(&mut m, 23, 201));
    }

    #[test]
    fn reusing_a_voice_closes_the_previous_mouth() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, 0, 3, 0, 100);
        start(&mut m, 1, 4, 0, 100);
        start(&mut m, 0, 5, 0, 100);
        assert!(!heard(&mut m, 3, 10) && heard(&mut m, 4, 10) && heard(&mut m, 5, 10));
    }

    #[test]
    fn stopping_one_speaker_leaves_the_other_talking() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, 0, 3, 0, 5);
        start(&mut m, 1, 4, 0, 5);
        for mouth in &mut m {
            mouth.shut(3);
        }
        assert!(!heard(&mut m, 3, 65_530) && heard(&mut m, 4, 65_530));
    }
}
