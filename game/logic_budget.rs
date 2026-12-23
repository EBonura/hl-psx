// SPDX-License-Identifier: GPL-2.0-or-later
//! Exact resident entity and monsterclip cache bounds for the cooked campaign.
//! Read all rooms even when collecting a profile on a subset of them.

use hl_format::logic::LOGIC_MONSTERCLIP;
use hl_format::map::{logic_records, LOGIC_KIND_WIDE, LOGIC_RECORD_SIZE};

#[derive(Default)]
pub struct LogicBudget {
    pub max_records: usize,
    pub max_clips: usize,
    pub wide_clip: bool,
}

impl LogicBudget {
    pub const FALLBACK: Self = Self {
        max_records: 384,
        max_clips: 32,
        wide_clip: true,
    };

    pub fn include_room(&mut self, room: &[u8]) {
        if !room.starts_with(b"HLMK") {
            // Older rooms need the previous full-width cache.
            self.max_records = self.max_records.max(Self::FALLBACK.max_records);
            self.max_clips = self.max_clips.max(Self::FALLBACK.max_clips);
            self.wide_clip = true;
            return;
        }
        let (start, count, _) = logic_records(room).expect("missing HLMK logic header");
        let records = &room[start..start + count * LOGIC_RECORD_SIZE];
        let mut clips = 0;
        for rec in records.chunks_exact(LOGIC_RECORD_SIZE) {
            if rec[0] & !LOGIC_KIND_WIDE == LOGIC_MONSTERCLIP {
                clips += 1;
                self.wide_clip |= rec[0] & LOGIC_KIND_WIDE != 0;
            }
        }
        self.max_records = self.max_records.max(count);
        self.max_clips = self.max_clips.max(clips);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hl_format::map::{HEADER_LOGIC_OFFSET, LOGIC_SECTION_HEADER_SIZE};

    fn room(kinds: &[u8]) -> Vec<u8> {
        let mut data = vec![0u8; 64 + LOGIC_SECTION_HEADER_SIZE + kinds.len() * LOGIC_RECORD_SIZE];
        data[..4].copy_from_slice(b"HLMK");
        data[HEADER_LOGIC_OFFSET] = 64;
        data[64..66].copy_from_slice(&(kinds.len() as u16).to_le_bytes());
        for (i, &kind) in kinds.iter().enumerate() {
            data[64 + LOGIC_SECTION_HEADER_SIZE + i * LOGIC_RECORD_SIZE] = kind;
        }
        data
    }

    #[test]
    fn independent_peaks_and_only_wide_clips_require_full_width() {
        let mut budget = LogicBudget::default();
        budget.include_room(&room(&[1 | LOGIC_KIND_WIDE; 356]));
        budget.include_room(&room(&[LOGIC_MONSTERCLIP; 29]));
        assert_eq!((budget.max_records, budget.max_clips), (356, 29));
        assert!(!budget.wide_clip);
        budget.include_room(&room(&[LOGIC_MONSTERCLIP | LOGIC_KIND_WIDE; 30]));
        budget.include_room(&room(&[LOGIC_MONSTERCLIP]));
        assert_eq!((budget.max_records, budget.max_clips), (356, 30));
        assert!(budget.wide_clip);
    }

    #[test]
    fn old_magic_preserves_full_bounds_in_mixed_cooks() {
        let mut budget = LogicBudget::default();
        budget.include_room(&room(&[LOGIC_MONSTERCLIP; 33]));
        budget.include_room(b"HLMJ");
        assert_eq!((budget.max_records, budget.max_clips), (384, 33));
        assert!(budget.wide_clip);
    }
}
