//! Whose mouth moves while lines overlap. GoldSrc drives each speaker's mouth from its own
//! CHAN_VOICE; here two speech voices play at once, so two mouths can.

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
    pub const SHUT: Self = Self { speaker: NOBODY, line: 0, end: 0 };

    /// `pi` stopped its sentence.
    pub fn shut(&mut self, pi: usize) {
        if self.speaker as usize == pi {
            *self = Self::SHUT;
        }
    }
}

/// `pi` starts line `line`, a sample that ends at tick `end`, on the dialogue voice or the borrowed one:
/// whoever was heard there is cut, and so is its own last line.
pub fn start(mouths: &mut [Mouth; 2], dialogue: bool, pi: usize, line: u8, end: u16) {
    for mouth in mouths.iter_mut() {
        mouth.shut(pi);
    }
    mouths[usize::from(!dialogue)] = Mouth { speaker: pi as u8, line, end };
}

/// Whether `pi`'s sample still plays. An ended one is forgotten.
pub fn heard(mouths: &mut [Mouth; 2], pi: usize, now: u16) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_speakers_both_move_their_mouths() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, true, 3, 0, 100);
        start(&mut m, false, 4, 0, 60);
        assert!(heard(&mut m, 3, 50) && heard(&mut m, 4, 50));
        assert!(heard(&mut m, 3, 60) && !heard(&mut m, 4, 60));
        assert!(!heard(&mut m, 3, 100));
        assert_eq!(m, [Mouth::SHUT; 2]);
    }

    #[test]
    fn a_third_speaker_takes_the_dialogue_voice_from_the_first() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, true, 3, 0, 100);
        start(&mut m, false, 4, 0, 100);
        start(&mut m, true, 5, 0, 100);
        assert!(!heard(&mut m, 3, 10) && heard(&mut m, 4, 10) && heard(&mut m, 5, 10));
    }

    #[test]
    fn stopping_one_speaker_leaves_the_other_talking() {
        let mut m = [Mouth::SHUT; 2];
        start(&mut m, true, 3, 0, 5);
        start(&mut m, false, 4, 0, 5);
        for mouth in &mut m {
            mouth.shut(3);
        }
        assert!(!heard(&mut m, 3, 65_530) && heard(&mut m, 4, 65_530));
    }
}
