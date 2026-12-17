//! CSpeaker with a sentence group (its `preset`, or a group `message`): a random
//! line of the group now and then (SpeakerThink), switched by ToggleUse.
//!
//! Aux targets are room-local speech IDs. The two opening groups include
//! clips staged on demand and consume a shuffled cycle before refilling.

use crate::map;
use hl_format::ambient::{
    SPEAKER_BEHIND_TALK_TICKS, SPEAKER_FIRST_TICKS, SPEAKER_NEXT_TICKS, SPEAKER_TALK_HOLD_TICKS,
};

/// Group speakers one map may hold (the campaign has at most six, c2a5x).
const MAX: usize = 8;
/// SPEAKER_START_SILENT.
const SF_START_SILENT: u16 = 1;

#[derive(Clone, Copy)]
struct Slot {
    li: u16,
    /// Tick of the next think while an announcement is pending.
    next: u16,
    pending: bool,
}

static mut SLOTS: [Slot; MAX] = [Slot {
    li: u16::MAX,
    next: 0,
    pending: false,
}; MAX];
static mut COUNT: usize = 0;

#[inline(always)]
unsafe fn slots() -> &'static mut [Slot; MAX] {
    &mut *core::ptr::addr_of_mut!(SLOTS)
}

unsafe fn between(range: (u16, u16)) -> u16 {
    range.0 + crate::impact_rng().below((range.1 - range.0) as u32 + 1) as u16
}

pub unsafe fn clear() {
    COUNT = 0;
}

/// Spawn and Precache: the first announcement 5 to 15 s in, unless it starts silent.
pub unsafe fn register(li: u16, spawnflags: u16, now: u16) {
    if COUNT >= MAX {
        return;
    }
    let pending = spawnflags & SF_START_SILENT == 0;
    slots()[COUNT] = Slot {
        li,
        next: if pending {
            now.wrapping_add(between(SPEAKER_FIRST_TICKS))
        } else {
            0
        },
        pending,
    };
    COUNT += 1;
}

/// ToggleUse: an announcement pending is cancelled, none pending starts one in 0.1 s.
pub unsafe fn use_speaker(li: u16, use_type: u8, now: u16) {
    let mut k = 0;
    while k < COUNT {
        let s = &mut slots()[k];
        if s.li == li {
            let on = match use_type {
                map::USE_ON => true,
                map::USE_OFF => false,
                _ => !s.pending,
            };
            if on && !s.pending {
                s.next = now.wrapping_add(2);
            }
            s.pending = on;
            return;
        }
        k += 1;
    }
}

/// SpeakerThink for every speaker whose time has come.
#[inline(never)]
pub unsafe fn tick(m: &map::Map, now: u16) {
    let mut k = 0;
    while k < COUNT {
        let s = &mut slots()[k];
        if s.pending && (now.wrapping_sub(s.next) as i16) >= 0 {
            if !crate::talk_wait_ready(now) {
                // Wait for the talker to finish first.
                s.next = crate::TALKING_UNTIL
                    .wrapping_add(crate::TALK_WAIT_TICKS)
                    .wrapping_add(between(SPEAKER_BEHIND_TALK_TICKS));
            } else {
                let rec = m.logic(s.li as usize);
                #[cfg_attr(not(feature = "interaction-probe"), allow(unused_variables))]
                let (id, played) = if rec.aux_count != 0 {
                    let pick = if crate::kit::loaded(crate::kit::kits::RADIO) {
                        crate::radio::pick(rec.aux_count, now)
                    } else {
                        crate::impact_rng().below(rec.aux_count as u32) as usize
                    };
                    let id = m.logic_aux(rec.first_aux + pick).target as u8;
                    let ticks = crate::sfx::play_voice_authored(
                        id,
                        rec.origin,
                        rec.flags,
                        rec.sound1,
                        crate::sfx::speech_owner_logic(s.li as usize),
                    );
                    (id, ticks != 0)
                } else {
                    (u8::MAX, false)
                };
                #[cfg(feature = "interaction-probe")]
                crate::reference_trace::probe_vals(
                    now as u32,
                    "spk",
                    &[s.li as i32, id as i32, rec.aux_count as i32],
                );
                s.next = now.wrapping_add(between(SPEAKER_NEXT_TICKS));
                if !played {
                    k += 1;
                    continue;
                }
                // g_talkWaitTime: no one talks for 5 s.
                crate::TALKING_PROP = crate::TALKING_PROP_SPEAKER;
                crate::TALKING_UNTIL = now
                    .wrapping_add(SPEAKER_TALK_HOLD_TICKS.saturating_sub(crate::TALK_WAIT_TICKS));
            }
        }
        k += 1;
    }
}
