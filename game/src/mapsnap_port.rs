// SPDX-License-Identifier: GPL-2.0-or-later
/// 8: the map identity (hl_format::snapshot) and the broken globals lead.
/// 9: scripted sequences, trains, where monsters and corpses stand, sprites
/// an env_render changed. 10: the player's train. 11: multisource input masks.
/// 12: outstanding scientist heal waits. 13: a scripted_sentence's pending
/// FindThink retry or rearm cooldown, the actor a scripted sequence owns and
/// the pose of a corpse. 14: remaining stock of each beverage dispenser.
/// 15: button, door, repeatable trigger and scripted actor search deadlines.
/// 16: outstanding talk and scripted Use waits on living talkers.
/// 17: living barnacle clocks, prey relationships and the pending player pull.
/// 18: hurt volume cooldown and consumed output in the existing state byte.
/// 19: living sentry and turret barrel, target and firing clocks.
/// 20: player saves preserve in-flight projectiles before the held actors.
/// 21: save the player's remaining air and drowning clocks alongside the shots.
const VERSION: u8 = 21;
const VERSION_20: u8 = 20;
const VERSION_19: u8 = 19;
const VERSION_18: u8 = 18;
const VERSION_17: u8 = 17;
const VERSION_15: u8 = 15;
const VERSION_14: u8 = 14;
const VERSION_13: u8 = 13;
const VERSION_12: u8 = 12;
const VERSION_11: u8 = 11;
const VERSION_10: u8 = 10;
const VERSION_9: u8 = 9;
const VERSION_8: u8 = 8;

// HurtTouch permits only two states, BOTTOM (0) and TOP (2). Keep that
// bit, use bit 0 for a live target and bits 2..5 for the time remaining.
// A zero byte still participates in the ordinary zero run, and the upper
// bit cannot collide with the run marker or the removed sentinel.
const _: () = assert!(crate::trigger_rules::HURT_REPEAT_TICKS <= 15);

#[inline]
fn hurt_byte(state: u8, target: u16, tick: u16, deadline: u16) -> u8 {
    let active = crate::trigger_rules::hurt_remaining(tick, deadline);
    state | (target != 0) as u8 | (active << 2)
}

#[inline]
fn hurt_fields(byte: u8, tick: u16, target: u16) -> (u8, u16, u16) {
    (
        byte & 2,
        if byte & 1 != 0 { target } else { 0 },
        tick.wrapping_add((byte >> 2) as u16),
    )
}

#[test]
fn hurt_wait_survives_the_card_in_one_state_byte() {
    for tick in [0, 2207, 32767, 65531, 65535] {
        for left in 0..=crate::trigger_rules::HURT_REPEAT_TICKS {
            for state in [0, 2] {
                for target in [0, 64] {
                    let deadline = u16::wrapping_add(tick, left);
                    let b = hurt_byte(state, target, tick, deadline);
                    assert!(b < 0x80);
                    assert_eq!(hurt_fields(b, tick, 64), (state, target, deadline));
                }
            }
        }
        assert_eq!(hurt_byte(0, 0, tick, tick.wrapping_sub(1)), 0);
    }
}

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
    /// Return timers use the same clock as the saved events. Keep the
    /// absolute deadline, including zero when a wait crosses tick wrap.
    #[inline(always)]
    unsafe fn return_deadline(&mut self, pending: bool, next: *mut u16) {
        if self.ver > VERSION_14 && pending {
            self.w(next);
        }
    }

    /// A dispenser consumes stock when a can spawns, even at full health.
    /// Earlier captures omit it. Keep the map's initial stock in that case.
    #[inline(always)]
    unsafe fn beverage_stock(&mut self, stock: *mut u16) {
        if self.ver > VERSION_13 {
            self.w(stock);
        }
    }

    /// Format 12 adds a duration only when EXT_HEAL is set. Older
    /// snapshots have no clock field, even on a following scientist.
    /// High five bits now carry CTalkMonster injury remarks. The same
    /// eleven-bit clock stores the scent deadline for a living guard.
    #[inline(always)]
    unsafe fn heal_wait(&mut self, present: bool, remaining: &mut u16) {
        if self.ver > VERSION_11 && present {
            self.w(remaining);
        }
    }

    /// Bit 3 of a live actor's extension announces a speech deadline.
    /// For corpses that bit remains part of the pose, including on v16.
    #[inline(always)]
    unsafe fn talk_wait(&mut self, flags: u8, ext: u8, remaining: &mut u16) {
        if self.ver > VERSION_15 && flags & 3 == 3 && ext & EXT_TALK != 0 {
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

impl Port {
    /// Format 13: a scripted_sentence waiting to think again (a FindThink
    /// retry, or the rearm cooldown, which GoldSrc keeps as its nextthink)
    /// keeps the ticks left before it, bit 15 saying it is a retry. Only a
    /// waiting sentence writes the word. Older formats have none: their wait
    /// ends at the load, due at the restored tick (a deadline left at 0 would
    /// not come due until the clock wrapped for a save made at 0x8000 or later).
    #[inline(always)]
    unsafe fn sentence_wait(&mut self, waiting: bool, now: u16, retry: *mut u16, next: *mut u16) {
        if !waiting {
            return;
        }
        if self.ver <= VERSION_12 {
            if self.read {
                *next = now;
            }
            return;
        }
        let left = (*next).wrapping_sub(now);
        let left = if left >= 0x8000 { 0 } else { left.min(0x7fff) };
        let mut word = left | ((*retry != 0) as u16) << 15;
        self.w(&mut word);
        if self.read {
            *retry = word >> 15;
            *next = now.wrapping_add(word & 0x7fff);
        }
    }
}

/// What a capture says of a scripted_sequence that still exists and is not
/// waiting for an actor, in its state byte: nothing (0, the state it has at
/// rest) when it owns no actor, that its idle clip holds one, or which placed
/// actor is moving or playing for it. GoldSrc saves that link both ways
/// (m_pCine, m_hTargetEnt); without it a load cannot tell a sequence that has
/// let its actor go from one still holding it, and the actor is taken back.
pub const SCRIPT_IN_FLIGHT: u8 = 1;
pub const SCRIPT_PRIMED: u8 = 0x0e;
const SCRIPT_OWNER: u8 = 0x0f;
// Below 0x80: the state section's zero runs start there.
const _: () = assert!(SCRIPT_OWNER as usize + hl_format::snapshot::PROP_SLOTS <= 0x80);

/// The state byte of a sequence that owns actor `pi`. `placed` is how many
/// actors the map placed: one that came in with the player has no lasting
/// index, so the load looks for it by name.
#[inline(always)]
pub const fn script_mark(pi: usize, primed: bool, placed: usize) -> u8 {
    if primed {
        SCRIPT_PRIMED
    } else if pi < placed && pi < hl_format::snapshot::PROP_SLOTS {
        SCRIPT_OWNER + pi as u8
    } else {
        SCRIPT_IN_FLIGHT
    }
}

/// What a load does with a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptResume {
    /// Leave the saved state alone. An unowned script can be used later,
    /// or can already have a CineThink retry scheduled on the map clock.
    Rest,
    /// Its idle clip takes its actor again.
    Prime,
    /// It starts again on this actor (CBaseMonster::Restore clears the
    /// schedule, and TASK_WAIT_FOR_SCRIPT starts the play clip at frame 0).
    Restart(usize),
    /// It starts again on whatever actor CCineMonster::FindEntity finds.
    Search,
}

/// Formats before 13 kept no link for a sequence at rest, so each one with an
/// idle clip is primed again, as on a fresh start.
#[inline(always)]
pub const fn script_resume(state: u8, waiting: u8, ver: u8) -> ScriptResume {
    // A pending CineThink keeps its own deadline from version 15. Searching
    // on spawn would let it seize an actor early and reset its retry phase.
    if (state == waiting && ver <= VERSION_14) || state == SCRIPT_IN_FLIGHT {
        ScriptResume::Search
    } else if state >= SCRIPT_OWNER && state < 0x80 {
        ScriptResume::Restart((state - SCRIPT_OWNER) as usize)
    } else if state == SCRIPT_PRIMED || (state == 0 && ver <= VERSION_12) {
        ScriptResume::Prime
    } else {
        ScriptResume::Rest
    }
}

const EXT_TALK: u8 = 1 << 3;

/// A living barnacle or stationary turret cannot also be a moved talker. Even a maker's
/// flags, extension, dormant, maker and health leave these eleven bytes.
const ACTOR_TAIL_BYTES: usize = 11;
const _: () = assert!(5 + ACTOR_TAIL_BYTES <= hl_format::snapshot::PROP_BYTES);

impl Port {
    /// Write only. Restoration validates all owners before applying any.
    #[inline(always)]
    unsafe fn actor_tail(
        &mut self,
        phase: u8,
        target: u8,
        clip: u8,
        start: u16,
        born: u16,
        extra: [u8; 4],
    ) {
        let [sl, sh] = start.to_le_bytes();
        let [bl, bh] = born.to_le_bytes();
        let [a, b, c, d] = extra;
        let mut row: [u8; ACTOR_TAIL_BYTES] = [phase, target, clip, sl, sh, bl, bh, a, b, c, d];
        for byte in &mut row {
            self.b(byte);
        }
    }
}

/// For dead monsters bits 3 to 7 of the extra byte encode what a corpse looks
/// like. 0 its usual death, 1 to 30 the clip slot of another one
/// (`pose_variants`), 31 a body that was fading away.
const CORPSE_SHIFT: u8 = 3;
pub const CORPSE_FADING: u8 = 31;

#[inline(always)]
pub const fn corpse_bits(look: u8) -> u8 {
    look << CORPSE_SHIFT
}

#[inline(always)]
pub const fn corpse_look(ext: u8) -> u8 {
    ext >> CORPSE_SHIFT
}

#[cfg(test)]
mod script_tests {
    use super::*;

    const WAITING: u8 = 4;
    const REMOVED: u8 = 255;

    /// A sequence of c1a0's argument: its idle clip, and the state.
    #[derive(Clone, Copy)]
    struct Seq {
        idle: bool,
        state: u8,
    }

    /// The map start over a capture: who each actor plays for afterwards.
    fn load(seqs: &[Seq], ver: u8) -> Vec<(usize, bool)> {
        let mut owner = Vec::new();
        for prime in [false, true] {
            for (i, s) in seqs.iter().enumerate() {
                if s.state == REMOVED {
                    continue;
                }
                let what = script_resume(s.state, WAITING, ver);
                if (what == ScriptResume::Prime) != prime || what == ScriptResume::Rest {
                    continue;
                }
                // One actor: the second taker finds it busy.
                if owner.is_empty() && (!prime || s.idle) {
                    owner.push((i, prime));
                }
            }
        }
        owner
    }

    /// c1a0's "arguments" scientist: `argument` (idle1, repeatable) has
    /// handed him to `no1`, `con2`, `think`, `no2`, and `con2` plays.
    #[test]
    fn the_argument_goes_on_after_a_load() {
        let mut seqs = [
            Seq {
                idle: true,
                state: 0,
            },
            Seq {
                idle: false,
                state: 0,
            },
            Seq {
                idle: false,
                state: 0,
            },
        ];
        seqs[2].state = script_mark(7, false, 40);
        assert_eq!(load(&seqs, VERSION), [(2, false)]);
        // An older card only knows it was in flight; it must not lose him to
        // the staged sequence either.
        seqs[2].state = SCRIPT_IN_FLIGHT;
        assert_eq!(load(&seqs, VERSION_12), [(2, false)]);
    }

    /// c1a1a's headcrab lies on its victim until it is hurt: its sequence
    /// lets go, and a load does not put it back.
    #[test]
    fn a_released_actor_is_not_taken_back() {
        assert_eq!(
            load(
                &[Seq {
                    idle: true,
                    state: 0
                }],
                VERSION
            ),
            []
        );
        assert_eq!(
            load(
                &[Seq {
                    idle: true,
                    state: 0
                }],
                VERSION_12
            ),
            [(0, true)]
        );
        let held = script_mark(3, true, 40);
        assert_eq!(
            load(
                &[Seq {
                    idle: true,
                    state: held
                }],
                VERSION
            ),
            [(0, true)]
        );
    }

    #[test]
    fn marks_are_distinct_and_name_every_placed_actor() {
        for pi in 0..hl_format::snapshot::PROP_SLOTS {
            let mark = script_mark(pi, false, hl_format::snapshot::PROP_SLOTS);
            assert!(mark < 0x80 && mark != 0 && mark != WAITING && mark != SCRIPT_PRIMED);
            assert_eq!(
                script_resume(mark, WAITING, VERSION),
                ScriptResume::Restart(pi)
            );
        }
        // An actor that rode in with the player.
        let carried = script_mark(41, false, 40);
        assert_eq!(
            script_resume(carried, WAITING, VERSION),
            ScriptResume::Search
        );
        assert_eq!(
            script_resume(WAITING, WAITING, VERSION_14),
            ScriptResume::Search
        );
        assert_eq!(script_resume(WAITING, WAITING, VERSION), ScriptResume::Rest);
    }

    #[test]
    fn a_corpse_look_leaves_the_other_announcements_alone() {
        for look in 0..32 {
            assert_eq!(corpse_look(corpse_bits(look) | 7), look);
            assert_eq!(corpse_bits(look) & 7, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic_state::{multisource_complete, multisource_toggle};

    #[test]
    fn gun_rows_keep_armor_debt_and_visibility_inside_the_existing_record() {
        let mut buf = [0; ACTOR_TAIL_BYTES + 1];
        for debt in [0, 1, 10, 99] {
            for visible in [false, true] {
                let mut w = Port::new(buf.as_mut_ptr(), ACTOR_TAIL_BYTES, 0, false);
                let flags = (debt << 1) | visible as u8;
                unsafe { w.actor_tail(2, 255, 1, 270, 4080, [31, 0, flags, 2]) };
                assert_eq!(w.at, ACTOR_TAIL_BYTES);
                assert!(!w.over);
                assert_eq!(buf[9] >> 1, debt);
                assert_eq!(buf[9] & 1 != 0, visible);
                assert_eq!(&buf[10..], &[2, 0]);
            }
        }
        let mut size = Port::new(core::ptr::null_mut(), ACTOR_TAIL_BYTES, 0, false);
        unsafe { size.actor_tail(2, 255, 1, 270, 4080, [31, 0, 199, 2]) };
        assert!(!size.over);
        assert_eq!(size.at, ACTOR_TAIL_BYTES);
    }

    #[test]
    fn captive_rows_keep_the_next_pull_and_independent_pose_clocks() {
        let mut buf = [0u8; 2 * ACTOR_TAIL_BYTES];
        let mut w = Port::new(buf.as_mut_ptr(), buf.len(), 0, false);
        unsafe {
            // Office, 166 ticks to death. A chew can restart the victim
            // at a different tick from the captor without moving that deadline.
            w.actor_tail(168, 26, 2, 808, 1, [255, 0x4d, 3, 5]);
            // Canal, player just bitten, 202 ticks left and a queued handoff.
            w.actor_tail(204, 255, 2, 1694, 0, [0, 250, 0xd5, 0xf6]);
        }
        assert!(!w.over);
        assert_eq!(w.at, buf.len());
        assert_eq!(
            &buf[..ACTOR_TAIL_BYTES],
            &[168, 26, 2, 40, 3, 1, 0, 255, 77, 3, 5]
        );
        assert_eq!(
            &buf[ACTOR_TAIL_BYTES..],
            &[204, 255, 2, 158, 6, 0, 0, 0, 250, 213, 246]
        );
        let mut short = Port::new(buf.as_mut_ptr(), ACTOR_TAIL_BYTES - 1, 0, false);
        unsafe { short.actor_tail(2, 26, 1, 65535, 0, [0; 4]) };
        assert!(short.over);
    }

    #[test]
    fn break_room_controls_resume_in_their_original_order() {
        // c1a0d at SIM 343, in logic order 51, 94, 131 with an idle control.
        let mut bytes = [0; 6];
        let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
        let pending = [true, false, true, true];
        for (wait, mut due) in pending.into_iter().zip([405, 123, 429, 396]) {
            unsafe { writer.return_deadline(wait, &mut due) };
        }
        assert_eq!(writer.at, 6);
        assert!(!writer.over);
        let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
        let mut loaded = [0; 4];
        for (wait, due) in pending.into_iter().zip(&mut loaded) {
            unsafe { reader.return_deadline(wait, due) };
        }
        assert_eq!(loaded, [405, 0, 429, 396]);
        assert_eq!(reader.at, 6);
        assert!(!reader.over);
    }

    #[test]
    fn buttons_and_script_retries_keep_their_original_deadlines() {
        // c1a0d *80, c1a1b *117, control_retinal1, and tick wrap.
        for (saved, due) in [(824u16, 941u16), (2146, 2264), (2111, 2118), (65500, 0)] {
            let mut bytes = [0; 2];
            let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
            let mut deadline = due;
            unsafe {
                writer.return_deadline(false, &mut deadline);
                writer.return_deadline(true, &mut deadline);
            }
            assert_eq!(writer.at, 2);
            assert!(!writer.over);
            let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
            let mut loaded = saved;
            unsafe {
                reader.return_deadline(false, &mut loaded);
                assert_eq!(loaded, saved);
                reader.return_deadline(true, &mut loaded);
            }
            assert_eq!(reader.at, 2);
            assert_eq!(loaded, due);
            assert!(saved.wrapping_sub(loaded) >= 0x8000);
            assert!(due.wrapping_sub(loaded) < 0x8000);
            for version in VERSION_8..=VERSION_14 {
                let mut old = Port::new(bytes.as_mut_ptr(), 0, 0, true);
                old.ver = version;
                let mut initial = saved;
                unsafe { old.return_deadline(true, &mut initial) };
                assert_eq!(initial, saved);
                assert_eq!(old.at, 0);
                assert!(!old.over);
            }
            let mut short = Port::new(bytes.as_mut_ptr(), 1, 0, true);
            unsafe { short.return_deadline(true, &mut loaded) };
            assert!(short.over);
        }
    }

    #[test]
    fn vending_stock_survives_reload_without_moving_older_counters() {
        for left in [0, 1, 2, 10, 32767] {
            let mut bytes = [0; 4];
            let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
            let (mut stock, mut next) = (left, 0x1234);
            unsafe {
                writer.beverage_stock(&mut stock);
                writer.w(&mut next);
            }
            assert!(!writer.over);
            assert_eq!(writer.at, 4);
            for ver in VERSION_8..=VERSION {
                let offset = if ver <= VERSION_13 { 2 } else { 0 };
                let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), offset, true);
                reader.ver = ver;
                let (mut loaded, mut following) = (2, 0);
                unsafe {
                    reader.beverage_stock(&mut loaded);
                    reader.w(&mut following);
                }
                assert_eq!(loaded, if ver <= VERSION_13 { 2 } else { left });
                assert_eq!(following, next);
                assert_eq!(reader.at, 4);
                assert!(!reader.over);
            }
            let mut short = Port::new(bytes.as_mut_ptr(), 1, 0, true);
            unsafe { short.beverage_stock(&mut stock) };
            assert!(short.over);
        }
    }

    #[test]
    fn speech_wait_preserves_the_desk_use_lock_without_reinterpreting_corpses() {
        // c1a0 reception guard at tick 471, scripted until 494.
        let mut bytes = [0x5a; 4];
        let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
        let mut value = 0x8000 | (494 - 471);
        unsafe { writer.talk_wait(0x83, EXT_TALK, &mut value) };
        assert_eq!(writer.at, 2);
        assert_eq!(bytes, [23, 128, 0x5a, 0x5a]);
        for ver in VERSION_8..=VERSION {
            for (flags, ext) in [(0x83, EXT_TALK), (0x81, corpse_bits(1)), (3, 0), (0, 0)] {
                let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
                reader.ver = ver;
                let mut restored = 0;
                unsafe { reader.talk_wait(flags, ext, &mut restored) };
                let present = ver >= 16 && flags == 0x83;
                assert_eq!(reader.at, if present { 2 } else { 0 });
                assert_eq!(restored, if present { value } else { 0 });
            }
        }
        let mut short = Port::new(bytes.as_mut_ptr(), 1, 0, true);
        unsafe { short.talk_wait(0x83, EXT_TALK, &mut value) };
        assert!(short.over);
    }

    #[test]
    fn heal_wait_is_sparse_and_legacy_actors_stay_aligned() {
        for left in [0, 1, 255, 256, 1199, 1200, 1201, 0xf800, 0xf800 | 1201] {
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

#[cfg(test)]
mod sentence_wait_tests {
    use super::*;
    use crate::scientist_logic::{
        find_sentence_speaker, sentence_retry_at, SentenceCandidate, SentenceFind,
    };

    /// Save at `saved`, load into a fresh map (counter 0, deadline 0 as
    /// init leaves them), with the clock restored to `saved`.
    fn round_trip(
        version: u8,
        waiting: bool,
        retry: u16,
        next: u16,
        saved: u16,
    ) -> (u16, u16, usize) {
        let mut bytes = [0x5a; 4];
        let (mut r, mut n) = (retry, next);
        let mut writer = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, false);
        unsafe { writer.sentence_wait(waiting, saved, &mut r, &mut n) };
        let mut reader = Port::new(bytes.as_mut_ptr(), bytes.len(), 0, true);
        reader.ver = version;
        let (mut r2, mut n2) = (0, 0);
        unsafe { reader.sentence_wait(waiting, saved, &mut r2, &mut n2) };
        assert_eq!(reader.at, writer.at.min(if version > 12 { 4 } else { 0 }));
        (r2, n2, reader.at)
    }

    /// FindThink after the load, one think a tick: the tick the sentence
    /// speaks and how many times it did, for the given candidates.
    fn speaks(retry: u16, next: u16, from: u16, cands: &[SentenceCandidate]) -> (Option<u16>, u32) {
        let (mut retry, mut next) = (retry, next);
        let (mut first, mut times) = (None, 0);
        let mut now = from;
        while now != from.wrapping_add(400) {
            if retry != 0 && now.wrapping_sub(next) < 0x8000 {
                retry = 0;
                match find_sentence_speaker(cands.len(), |i| cands[i]) {
                    SentenceFind::Speaker(_) | SentenceFind::Ownerless => {
                        first.get_or_insert(now);
                        times += 1;
                    }
                    SentenceFind::Retry => {
                        retry = 1;
                        next = sentence_retry_at(now, 60);
                    }
                }
            }
            now = now.wrapping_add(1);
        }
        (first, times)
    }

    fn named() -> SentenceCandidate {
        SentenceCandidate {
            named: true,
            voiced: true,
            alive: true,
            in_sphere: false,
            accepts: true,
        }
    }
    fn in_radius() -> SentenceCandidate {
        SentenceCandidate {
            named: false,
            voiced: true,
            alive: true,
            in_sphere: true,
            accepts: true,
        }
    }

    #[test]
    fn a_pending_retry_keeps_its_remaining_time_across_a_save() {
        // Refused at 990 with m_flRepeat 3 s: FindThink is due at 990 + 70.
        // Saved at 1000, so 60 ticks are left.
        let due = sentence_retry_at(990, 60);
        let (retry, next, used) = round_trip(VERSION, true, 1, due, 1000);
        assert_eq!((retry, next, used), (1, due, 2));
        for cands in [[named()], [in_radius()]] {
            assert_eq!(speaks(retry, next, 1000, &cands), (Some(due), 1));
        }
    }

    #[test]
    fn the_rearm_cooldown_is_kept_without_a_retry() {
        let (retry, next, used) = round_trip(VERSION, true, 0, 1100, 1000);
        assert_eq!((retry, next, used), (0, 1100, 2));
    }

    #[test]
    fn a_deadline_already_due_or_far_off_stays_bounded() {
        // Overdue at the save: due again at once after the load.
        assert_eq!(round_trip(VERSION, true, 1, 990, 1000).1, 1000);
        // Longer than the field: capped, still in the future.
        let (_, next, _) = round_trip(VERSION, true, 1, 1000u16.wrapping_add(0x7fff), 1000);
        assert_eq!(next, 1000u16.wrapping_add(0x7fff));
    }

    #[test]
    fn an_older_save_waiting_past_tick_0x8000_is_due_at_the_load() {
        // Format 12 kept no deadline: the load left it at 0, and with the clock
        // restored to 0x9000 the wait would not end until the tick wrapped.
        let (retry, next, used) = round_trip(VERSION_12, true, 1, 0x9100, 0x9000);
        assert_eq!((retry, next, used), (0, 0x9000, 0));
        assert!(0x9000u16.wrapping_sub(next) < 0x8000, "due at the load");
    }

    #[test]
    fn only_waiting_sentences_from_format_13_on_take_a_word() {
        for version in VERSION_8..=VERSION {
            assert_eq!(round_trip(version, false, 0, 0, 1000).2, 0);
            let (retry, next, used) = round_trip(version, true, 1, 1060, 1000);
            let expected = if version >= VERSION_13 {
                (1, 1060, 2)
            } else {
                (0, 1000, 0)
            };
            assert_eq!((retry, next, used), expected);
        }
    }
}

impl Port {
    // Nine little-endian bytes, no host layout or padding.
    #[inline(never)]
    #[optimize(size)]
    unsafe fn lungs(&mut self, b: &mut crate::player_rules::Breath) {
        self.w(&mut b.air);
        self.w(&mut b.drowned);
        self.w(&mut b.restored);
        self.b(&mut b.dmg);
        self.b(&mut b.pain_clock);
        self.b(&mut b.recover_clock);
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.overlay.load.snap_lungs")]
    unsafe fn read_lungs(&mut self) -> Option<crate::player_rules::Breath> {
        use crate::player_rules::{Breath, AIR_TICKS, HZ};
        let mut b = Breath::new();
        self.lungs(&mut b);
        if self.over
            || b.air > AIR_TICKS
            || b.restored > b.drowned
            || !(2..=5).contains(&b.dmg)
            || b.pain_clock >= HZ as u8
            || b.recover_clock >= 2 * HZ as u8
        {
            return None;
        }
        Some(b)
    }

    #[inline(never)]
    #[optimize(size)]
    unsafe fn write_shots(&mut self, shots: &[crate::projectile_state::Projectile]) {
        let mut mask = 0u16;
        for (i, shot) in shots.iter().enumerate() {
            mask |= (shot.active as u16) << i;
        }
        self.w(&mut mask);
        for shot in shots {
            if shot.active {
                for &b in shot.bytes() {
                    let mut byte = b;
                    self.b(&mut byte);
                }
            }
        }
    }

    #[inline(never)]
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.overlay.load.snap_shots")]
    unsafe fn read_shots(&mut self, shots: &mut [crate::projectile_state::Projectile]) -> bool {
        use crate::projectile_state::Projectile;
        let mut mask = 0u16;
        self.w(&mut mask);
        if self.over || mask >> shots.len() != 0 {
            return false;
        }
        // Check every length and field before publishing any slot.
        for apply in [false, true] {
            let mut at = self.at;
            for (i, shot) in shots.iter_mut().enumerate() {
                if mask & (1 << i) == 0 {
                    continue;
                }
                if self.cap - at < 40 {
                    return false;
                }
                let Some(restored) = Projectile::decode(&*self.buf.add(at).cast::<[u8; 40]>())
                else {
                    return false;
                };
                if apply {
                    *shot = restored;
                }
                at += 40;
            }
            if apply {
                self.at = at;
            }
        }
        true
    }
}

#[test]
fn saved_projectiles_keep_slots_fuses_motion_and_owner_and_reject_partial_records() {
    use crate::projectile_state::{Projectile, MAX_BYTES, MAX_PROJECTILES};
    let mut shots = [Projectile::ZERO; MAX_PROJECTILES];
    let mut data = [0u8; MAX_BYTES + 2];
    let mut test = |shots: &[Projectile; MAX_PROJECTILES]| unsafe {
        let mut count = Port::new(core::ptr::null_mut(), usize::MAX, 0, false);
        count.write_shots(shots);
        let len = count.at;
        assert_eq!(len, 2 + shots.iter().filter(|s| s.active).count() * 40);
        let mut w = Port::new(data.as_mut_ptr().add(1), len, 0, false);
        w.write_shots(shots);
        assert!(!w.over);
        assert_eq!(w.at, len);
        data[1 + len] = 93;
        for cap in 0..len {
            let mut out = [Projectile::ZERO; MAX_PROJECTILES];
            let mut r = Port::new(data.as_mut_ptr().add(1), cap, 0, true);
            assert!(!r.read_shots(&mut out));
            assert_eq!(out, [Projectile::ZERO; MAX_PROJECTILES]);
        }
        let mut out = [Projectile::ZERO; MAX_PROJECTILES];
        let mut r = Port::new(data.as_mut_ptr().add(1), len + 1, 0, true);
        assert!(r.read_shots(&mut out));
        assert_eq!(out, *shots);
        assert_eq!(r.at, len);
        assert_eq!(data[1 + r.at], 93);
        assert!(!r.over);
    };
    test(&shots);
    for i in (0..MAX_PROJECTILES).rev() {
        shots[i] = Projectile {
            active: true,
            kind: 2,
            pos: [-100, -3122, 512],
            vel: [340, -512, 180],
            dir: [12, 29, 1],
            remainder: [3, -1, 8],
            life: 40 - i as u8,
            damage: 100,
            owner: i as u8,
            from_enemy: i % 2 == 0,
            aux: 12,
        };
        test(&shots);
    }
    for (i, value) in [(30, 14), (38, 0), (39, 2), (3, 0x7f)] {
        let mut bytes = *shots[0].bytes();
        bytes[i] = value;
        assert!(Projectile::decode(&bytes).is_none());
    }
}

#[test]
fn manual_save_keeps_air_escalating_damage_and_surface_healing() {
    use crate::player_rules::{Breath, AIR_TICKS};
    let mut live = Breath::new();
    for t in 0..AIR_TICKS + 120 {
        live.tick(t < AIR_TICKS + 55, true);
        let mut buf = [0u8; 9];
        let mut loaded = unsafe {
            let mut w = Port::new(buf.as_mut_ptr(), buf.len(), 0, false);
            w.lungs(&mut live);
            assert_eq!(w.at, buf.len());
            for n in 0..buf.len() {
                assert!(Port::new(buf.as_mut_ptr(), n, 0, true)
                    .read_lungs()
                    .is_none());
            }
            Port::new(buf.as_mut_ptr(), buf.len(), 0, true)
                .read_lungs()
                .unwrap()
        };
        let mut expected = live;
        for dt in 0..160 {
            let under = t + dt < AIR_TICKS + 55;
            assert_eq!(loaded.gasp(under), expected.gasp(under));
            assert_eq!(loaded.tick(under, true), expected.tick(under, true));
        }
        for i in [1, 5, 6, 7, 8] {
            let mut bad = buf;
            bad[i] = 255;
            assert!(unsafe {
                Port::new(bad.as_mut_ptr(), bad.len(), 0, true)
                    .read_lungs()
                    .is_none()
            });
        }
    }
}
