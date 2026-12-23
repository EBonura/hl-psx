//! An ambient_generic's pitch, spin and fades on the voice that plays it
//! (CAmbientGeneric::RampThink; the rules are hl_format::ambient's).
//!
//! A modulated map sound always plays on an owner-addressed map-loop voice
//! (a one-shot too: it gives the voice back when it ends), so its SPU voice is
//! known. Pitch is one register per voice: the sample's own value times the
//! current percentage. A fade scales the level Hsfx last gave the voice (its
//! distance falloff), so the two compose as GoldSrc's volume times
//! attenuation. Hsfx rewrites both registers when it keys the voice again;
//! [`tick`] runs right after `sfx::update_map_loops` and puts them back.

use crate::sfx;
use hl_format::ambient::{Dpv, Ramp, Think, FIRST_THINK_TICKS, THINK_TICKS};
use psx_hw::spu::voice as reg;

/// Modulated ambient_generics one map may play (the most in a retail map with
/// a banked sound is 20, c4a1a), plus the movers whose loops the game drives
/// ([`drive`]). Past it a sound plays unmodulated.
const MAX: usize = 32;
const NO_VOICE: u8 = u8::MAX;

#[derive(Clone, Copy)]
struct Slot {
    li: u16,
    dpv: Dpv,
    vol_run: u8,
    ramp: Ramp,
    next: u16,
    thinking: bool,
    /// The voice last seen holding this sound, the sample's own pitch
    /// register (0 until first seen) and the level Hsfx gave it.
    voice: u8,
    base_pitch: u16,
    base_vol: u16,
    /// The level this module last wrote, 0 when Hsfx's stands.
    vol_written: u16,
}

const PLAIN: Dpv = Dpv {
    pitch: 0,
    pitch_start: 0,
    spin_up: 0,
    spin_down: 0,
    vol_start: 0,
    fade_in: 0,
    fade_out: 0,
};

const EMPTY: Slot = Slot {
    li: u16::MAX,
    dpv: PLAIN,
    vol_run: 0,
    ramp: Ramp::start(PLAIN, 0),
    next: 0,
    thinking: false,
    voice: NO_VOICE,
    base_pitch: 0,
    base_vol: 0,
    vol_written: 0,
};

static mut SLOTS: [Slot; MAX] = [EMPTY; MAX];
static mut COUNT: usize = 0;

#[inline(always)]
unsafe fn slots() -> &'static mut [Slot; MAX] {
    &mut *core::ptr::addr_of_mut!(SLOTS)
}

/// A new map: no ambient is modulated yet.
pub unsafe fn clear() {
    COUNT = 0;
}

/// Take logic record `li` (a map sound) when its cooked pitch or ramps are
/// not plain. `vol_run` is its cooked level.
pub unsafe fn register(li: u16, words: [u16; 3], vol_run: u8) {
    let dpv = Dpv::unpack(words);
    if dpv.is_plain() || COUNT >= MAX {
        return;
    }
    slots()[COUNT] = Slot {
        li,
        dpv,
        vol_run,
        ramp: Ramp::start(dpv, vol_run),
        ..EMPTY
    };
    COUNT += 1;
}

#[inline(never)]
#[optimize(size)]
fn find(li: u16) -> Option<usize> {
    let mut k = 0;
    // SAFETY: the game thread alone touches the table.
    unsafe {
        while k < COUNT {
            if slots()[k].li == li {
                return Some(k);
            }
            k += 1;
        }
    }
    None
}

/// A loop whose pitch and level the game sets itself, every tick it plays: a
/// func_tracktrain's run sound (CFuncTrackTrain::UpdateSound) or a
/// func_rotating's motor (CFuncRotating::RampPitchVol). `pitch` is percent of
/// the sample's rate, `vol` percent of the level Hsfx gives the voice. The
/// first call takes a slot with no ramp of its own; [`tick`] writes the
/// registers like an ambient's.
#[inline(never)]
#[optimize(size)]
pub unsafe fn drive(li: u16, pitch: u8, vol: u8) {
    let k = match find(li) {
        Some(k) => k,
        None if COUNT < MAX => {
            slots()[COUNT] = Slot {
                li,
                vol_run: 100,
                ..EMPTY
            };
            COUNT += 1;
            COUNT - 1
        }
        None => return,
    };
    let s = &mut slots()[k];
    s.ramp.pitch = pitch.max(1);
    s.ramp.vol = vol.min(100);
}

/// Is `li` a modulated ambient (its sound plays on its own map-loop voice)?
pub unsafe fn modulated(li: u16) -> bool {
    find(li).is_some()
}

/// The sound of `li` (re)starts now: InitModulationParms, first think in 0.1 s.
#[inline(never)]
pub unsafe fn start(li: u16, now: u16) {
    let Some(k) = find(li) else {
        return;
    };
    let s = &mut slots()[k];
    s.ramp = Ramp::start(s.dpv, s.vol_run);
    s.thinking = true;
    s.next = now.wrapping_add(FIRST_THINK_TICKS);
    s.voice = NO_VOICE;
    s.vol_written = 0;
    apply(s);
    trace(s, now);
}

/// `li`'s loop is switched off: true when it spins down or fades out first
/// (the ramp stops it), false when the caller stops it now.
#[inline(never)]
pub unsafe fn release(li: u16, now: u16) -> bool {
    let Some(k) = find(li) else {
        return false;
    };
    let s = &mut slots()[k];
    if !s.ramp.release(s.dpv) {
        s.thinking = false;
        return false;
    }
    s.thinking = true;
    s.next = now.wrapping_add(FIRST_THINK_TICKS);
    true
}

/// Once per simulation tick, after `sfx::update_map_loops`: the thinks that
/// are due, then every playing modulated sound's registers.
#[inline(never)]
pub unsafe fn tick(now: u16) {
    let mut k = 0;
    while k < COUNT {
        let s = &mut slots()[k];
        if s.thinking && (now.wrapping_sub(s.next) as i16) >= 0 {
            match s.ramp.think(s.dpv, s.vol_run) {
                Think::Idle => s.thinking = false,
                Think::Again => s.next = now.wrapping_add(THINK_TICKS),
                Think::Stop => {
                    s.thinking = false;
                    sfx::stop_map_loop(s.li);
                }
            }
            trace(s, now);
        }
        apply(s);
        k += 1;
    }
}

#[inline(always)]
fn read(addr: u32) -> u16 {
    // SAFETY: an SPU voice register; reads have no side effect.
    unsafe { core::ptr::read_volatile(addr as *const u16) }
}

/// Pitch and level of the voice that holds `s`'s sound, if one does.
#[inline(never)]
#[optimize(size)]
unsafe fn apply(s: &mut Slot) {
    let Some(v) = sfx::map_loop_voice(s.li) else {
        s.voice = NO_VOICE;
        return;
    };
    let at = reg::base(v as u32);
    let keyed = s.voice != v;
    s.voice = v;
    if s.base_pitch == 0 {
        // The sample's own rate as Hsfx keyed it; the same for every key.
        s.base_pitch = read(at + reg::PITCH);
    }
    let pitch = (s.base_pitch as u32 * s.ramp.pitch as u32 / 100).clamp(1, 0x3fff);
    psx_spu::Voice::new(v).set_pitch(psx_spu::Pitch::raw(pitch as u16));
    if keyed {
        trace(s, crate::SIM_NOW);
    }

    let level = read(at + reg::VOL_LEFT) & 0x7fff;
    if keyed || (level != s.vol_written && !sfx::pan_holds(v)) {
        // Hsfx keyed or re-levelled the voice since the last write. A pair the placing pass
        // left there is not a level: taken as one, it would scale the fade by its own side
        // again every tick.
        s.base_vol = level;
        s.vol_written = 0;
    }
    if s.ramp.vol == s.vol_run || s.vol_run == 0 {
        if s.vol_written != 0 {
            let back = psx_spu::Volume(s.base_vol as i16);
            psx_spu::Voice::new(v).set_volume(back, back);
            s.vol_written = 0;
        }
        return;
    }
    let scaled = (s.base_vol as u32 * s.ramp.vol as u32 / s.vol_run as u32).max(1) as u16;
    let gain = psx_spu::Volume(scaled as i16);
    psx_spu::Voice::new(v).set_volume(gain, gain);
    s.vol_written = scaled;
}

/// Interaction-probe trace: `probe event=amb` with the record, the voice
/// (255 none), the pitch and level percentages, and whether it still thinks,
/// the sample's own pitch register, the level Hsfx gave the voice and the
/// level written over it (0 none).
#[cfg(feature = "interaction-probe")]
fn trace(s: &Slot, now: u16) {
    crate::reference_trace::probe_vals(
        now as u32,
        "amb",
        &[
            s.li as i32,
            s.voice as i32,
            s.ramp.pitch as i32,
            s.ramp.vol as i32,
            s.thinking as i32,
            s.base_pitch as i32,
            s.base_vol as i32,
            s.vol_written as i32,
        ],
    );
}

#[cfg(not(feature = "interaction-probe"))]
#[inline(always)]
fn trace(_s: &Slot, _now: u16) {}
