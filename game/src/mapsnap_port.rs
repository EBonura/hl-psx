// SPDX-License-Identifier: GPL-2.0-or-later
/// 8: the map identity (hl_format::snapshot) and the broken globals lead.
/// 9: scripted sequences, trains, where monsters and corpses stand, sprites
/// an env_render changed. 10: the player's train. 11: multisource input masks.
/// 12: outstanding scientist heal waits. Formats 8 through 11 still load.
const VERSION: u8 = 12;
const VERSION_11: u8 = 11;
const VERSION_10: u8 = 10;
const VERSION_9: u8 = 9;
const VERSION_8: u8 = 8;
/// One walker serves both directions, so the format is written once: `read`
/// loads each field from the buffer, otherwise it stores it. A writer with no
/// buffer only counts, which is how a capture is measured before it is kept.
struct Port {
    buf: *mut u8,
    cap: usize,
    at: usize,
    read: bool,
    over: bool,
    /// The format being read (the current one when writing).
    ver: u8,
}

impl Port {
    #[optimize(size)]
    fn new(buf: *mut u8, cap: usize, at: usize, read: bool) -> Port {
        Port {
            buf,
            cap,
            at,
            read,
            over: false,
            ver: VERSION,
        }
    }
    #[inline(always)]
    fn v8(&self) -> bool {
        self.ver == VERSION_8
    }
    #[inline(never)]
    #[optimize(size)]
    unsafe fn b(&mut self, v: *mut u8) {
        if self.at >= self.cap {
            self.over = true;
            if self.read {
                *v = 0;
            }
        } else if self.read {
            *v = *self.buf.add(self.at);
        } else if !self.buf.is_null() {
            *self.buf.add(self.at) = *v;
        }
        self.at += 1;
    }
    #[inline(never)]
    #[optimize(size)]
    unsafe fn w(&mut self, v: *mut u16) {
        let mut lo = *v as u8;
        let mut hi = (*v >> 8) as u8;
        self.b(&mut lo);
        self.b(&mut hi);
        if self.read {
            *v = u16::from(lo) | (u16::from(hi) << 8);
        }
    }
    /// A map position, three signed words.
    #[optimize(size)]
    unsafe fn pos(&mut self, pos: &mut [i32; 3]) {
        let mut k = 0;
        while k < 3 {
            let mut v = pos[k] as u16;
            self.w(&mut v);
            pos[k] = v as i16 as i32;
            k += 1;
        }
    }
}

impl Port {
    /// Format 12 adds a duration only when EXT_HEAL is set. Older
    /// snapshots have no clock field, even on a following scientist.
    #[inline(always)]
    unsafe fn heal_wait(&mut self, present: bool, remaining: &mut u16) {
        if self.ver > VERSION_11 && present {
            self.w(remaining);
        }
    }

    #[inline(always)]
    unsafe fn multisource(&mut self, low: *mut u16, high: *mut u16, top: bool) {
        if self.ver > VERSION_10 {
            self.w(low);
            self.w(high);
        } else if top {
            // Legacy captures stored only the result. TOP proves all
            // registered inputs were on. Refresh masks unused bits.
            *low = u16::MAX;
            *high = u16::MAX;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic_state::{multisource_complete, multisource_toggle};

    #[test]
    fn heal_wait_is_sparse_and_legacy_actors_stay_aligned() {
        for left in [0, 1, 255, 256, 1199, 1200] {
            let mut bytes = [0x5a; 3];
            let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
            let mut value = left;
            unsafe { writer.heal_wait(left != 0, &mut value) };
            assert_eq!(writer.at, if left == 0 { 0 } else { 2 });
            assert_eq!(bytes[writer.at], 0x5a);
            for ver in VERSION_8..=VERSION {
                let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
                reader.ver = ver;
                let mut restored = 0;
                unsafe { reader.heal_wait(left != 0, &mut restored) };
                let modern = ver >= 12;
                assert_eq!(restored, if modern { left } else { 0 });
                assert_eq!(reader.at, if modern { writer.at } else { 0 });
            }
        }
        let mut bytes = [1u8];
        let mut reader = Port::new(bytes.as_mut_ptr(), 1, 0, true);
        let mut value = 0;
        unsafe { reader.heal_wait(true, &mut value) };
        assert!(reader.over);
    }

    fn restore(bytes: &mut [u8], version: u8, top: bool) -> (u32, usize, bool) {
        let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
        reader.ver = version;
        let (mut lo, mut hi) = (0, 0);
        unsafe { reader.multisource(&mut lo, &mut hi, top) };
        (
            u32::from(lo) | (u32::from(hi) << 16),
            reader.at,
            reader.over,
        )
    }

    #[test]
    fn c1a1c_elevator_inner_button_stays_unlocked_after_loading() {
        // Door *111 alone activates button_lock, the master of *113.
        let open = multisource_toggle(0, 1, 0, false, false);
        let mut bytes = [0; 4];
        let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
        let (mut lo, mut hi) = (open.bits as u16, (open.bits >> 16) as u16);
        unsafe { writer.multisource(&mut lo, &mut hi, open.complete) };
        assert_eq!(bytes, [1, 0, 0, 0]);
        let (mask, used, over) = restore(&mut bytes, VERSION, true);
        assert_eq!((used, over), (4, false));
        assert!(multisource_complete(mask, 1, false, false));
        // The next pulse from the same source must clear its bit.
        assert!(!multisource_toggle(mask, 1, 0, false, false).complete);
    }

    #[test]
    fn legacy_elevator_uses_saved_result_without_consuming_following_fields() {
        for version in 8..=10 {
            for top in [false, true] {
                let (mask, used, over) = restore(&mut [0x5a; 4], version, top);
                assert_eq!((used, over), (0, false));
                assert_eq!(multisource_complete(mask, 1, false, false), top);
            }
        }
    }

    #[test]
    fn partial_gate_retains_both_words_and_rejects_truncation() {
        let mut bytes = [0xfe, 0xff, 0xff, 0xff];
        let (mask, used, over) = restore(&mut bytes, VERSION, false);
        assert_eq!((mask, used, over), (0xffff_fffe, 4, false));
        assert!(multisource_toggle(mask, 32, 0, false, false).became_complete);
        assert!(restore(&mut bytes[..3], VERSION, false).2);
    }
}
