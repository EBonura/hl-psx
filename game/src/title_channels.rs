// SPDX-License-Identifier: GPL-2.0-or-later
//! Timed HUD messages. Trigger hints and titles.txt messages can share a
//! trigger brush but have separate screen positions and independent clocks.
use hl_format::title::{self, Style};

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Message {
    pub id: u16,
    pub elapsed: u16,
    pub len: u16,
    pub flags: u16,
    pub hold: u16,
    pub end: u16,
    pub style: Style,
}

impl Message {
    pub const EMPTY: Self = Self {
        id: 0,
        elapsed: 0,
        len: 0,
        flags: 0,
        hold: 0,
        end: 0,
        style: Style {
            fadein_ms: 0,
            fxtime_ms: 0,
            color1: [0; 3],
            color2: [0; 3],
        },
    };

    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    pub fn start(&mut self, id: u16, len: u16, flags: u16, hold: u16, style: Style) {
        let end_ms = title::end_ms(
            (flags & 3) as u8,
            &style,
            len as u32,
            hold as u32 * 50,
            (flags >> 8) as u32 * 50,
        );
        self.id = id;
        self.elapsed = 0;
        self.len = len;
        self.flags = flags;
        self.hold = hold;
        self.style = style;
        self.end = ((end_ms + 49) / 50).min(u16::MAX as u32) as u16;
    }

    #[inline]
    pub fn tick(&mut self) {
        if self.id != 0 {
            self.elapsed = self.elapsed.saturating_add(1);
            if self.elapsed > self.end {
                self.id = 0;
            }
        }
    }

    /// Preserve the authored top when possible. At 240 lines the two
    /// three-line cards at y=.65 and .70 would otherwise overlap.
    pub fn top(&self, height: i16, bottom: i16) -> i16 {
        let y = ((self.flags >> 3) & 31) as i16;
        let top = if y == 0 {
            120 - height / 2
        } else {
            (y * 240 + 15) / 31
        };
        top.min(bottom - height).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_range_and_trigger_hint_hold_and_expire_independently() {
        let mut range = Message::EMPTY;
        let mut hint = Message::EMPTY;
        hint.start(123, 85, 2 | 22 << 3 | 30 << 8, 100, title::CUSTOM);
        range.start(128, 70, 2 | 20 << 3 | 20 << 8, 70, title::CUSTOM);
        let y = hint.top(48, 240);
        assert_eq!(y, 170);
        assert_eq!(range.top(48, 240), 155);
        assert_eq!(range.top(48, y - 4), 118);
        assert_eq!(range.top(16, 240), 155);
        let end = range.end;
        assert!(end < hint.end);
        for _ in 0..=end {
            range.tick();
            hint.tick();
        }
        assert_eq!(range.id, 0);
        assert_eq!(hint.id, 123);
        assert_eq!(hint.elapsed, end + 1);
        let elapsed = hint.elapsed;
        range.start(129, 3, 0, 10, title::CUSTOM);
        assert_eq!(hint.elapsed, elapsed);
        for _ in elapsed..=hint.end {
            hint.tick();
        }
        assert_eq!(hint.id, 0);
    }
}
