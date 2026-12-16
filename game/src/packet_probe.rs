//! Measurement builds only (feature `packet-probe`, never in a shipping build): what the
//! studio actor pass had to draw into, and how long the suit's staged words take to copy.
//! A gate run reads the statics with `--tick-log-ram NAME=SYMBOL` (they are `#[no_mangle]`).
//! Every value is per map: `map_begin` resets them, so the last row of a map in the tick log
//! is that map's worst.
//!
//! - `PROBE_LEFT_MIN`: the fewest bytes the primitive packet buffer (80192 B on a shipping
//!   build) had left when the actor pass began. `PROBE_LEFT` is the last frame's.
//! - `PROBE_TAIL_MIN`: the smallest arena tail the actor stream was offered.
//! - `PROBE_ACTOR_MAX`: the most bytes the actor stream wrote in one frame; `PROBE_ACTOR` the
//!   last frame's. `PROBE_TAIL_FRAMES` of `PROBE_FRAMES` drew into the tail.
//! - `PROBE_ROOM_MIN`: per frame, the bytes the actor pass had beyond what it used
//!   (the larger of tail and buffer remainder, less what it wrote), at its least.
//! - `PROBE_ACTOR_DROPS`: actor triangles that found no room.
//! - `PROBE_SUIT_COPY_MAX`: the longest single suit word copy (hev.rs `stage`), in HBlank
//!   lines of Timer 1 (63.6 us each on NTSC); `PROBE_SUIT_COPY_BYTES` its size and
//!   `PROBE_SUIT_COPIES` how many words were copied.

#[cfg(feature = "packet-probe")]
mod imp {
    use psx_io::timers::{self, Timer};
    use psx_rt::interrupts;

    #[no_mangle]
    pub static mut PROBE_LEFT_MIN: u32 = u32::MAX;
    #[no_mangle]
    pub static mut PROBE_LEFT: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_TAIL_MIN: u32 = u32::MAX;
    #[no_mangle]
    pub static mut PROBE_ACTOR_MAX: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_ACTOR: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_ROOM_MIN: u32 = u32::MAX;
    #[no_mangle]
    pub static mut PROBE_FRAMES: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_TAIL_FRAMES: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_ACTOR_DROPS: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_SUIT_COPY_MAX: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_SUIT_COPY_BYTES: u32 = 0;
    #[no_mangle]
    pub static mut PROBE_SUIT_COPIES: u32 = 0;

    /// HBlank lines since boot (Timer 1 counts HBlanks and resets at VBlank during play).
    fn now() -> u32 {
        loop {
            let v = interrupts::vblank_count();
            let h = timers::counter(Timer::Timer1) as u32;
            if interrupts::vblank_count() == v {
                return v.wrapping_mul(263).wrapping_add(h.min(262));
            }
        }
    }

    pub fn map_begin() {
        unsafe {
            PROBE_LEFT_MIN = u32::MAX;
            PROBE_TAIL_MIN = u32::MAX;
            PROBE_ACTOR_MAX = 0;
            PROBE_ROOM_MIN = u32::MAX;
            PROBE_FRAMES = 0;
            PROBE_TAIL_FRAMES = 0;
            PROBE_ACTOR_DROPS = 0;
            PROBE_SUIT_COPY_MAX = 0;
            PROBE_SUIT_COPY_BYTES = 0;
            PROBE_SUIT_COPIES = 0;
        }
    }

    pub fn actor_pass(left: u32, tail: u32, used: u32, on_tail: bool) {
        unsafe {
            PROBE_LEFT = left;
            PROBE_ACTOR = used;
            PROBE_LEFT_MIN = PROBE_LEFT_MIN.min(left);
            PROBE_TAIL_MIN = PROBE_TAIL_MIN.min(tail);
            PROBE_ACTOR_MAX = PROBE_ACTOR_MAX.max(used);
            PROBE_ROOM_MIN = PROBE_ROOM_MIN.min(left.max(tail).saturating_sub(used));
            PROBE_FRAMES += 1;
            PROBE_TAIL_FRAMES += on_tail as u32;
        }
    }

    pub fn actor_drop() {
        unsafe { PROBE_ACTOR_DROPS += 1 };
    }

    pub fn copy_start() -> u32 {
        now()
    }

    pub fn copy_end(t0: u32, bytes: u32) {
        let lines = now().wrapping_sub(t0);
        unsafe {
            PROBE_SUIT_COPIES += 1;
            if lines > PROBE_SUIT_COPY_MAX {
                PROBE_SUIT_COPY_MAX = lines;
                PROBE_SUIT_COPY_BYTES = bytes;
            }
        }
    }
}

#[cfg(feature = "packet-probe")]
pub use imp::*;

#[cfg(not(feature = "packet-probe"))]
mod off {
    #[inline(always)]
    pub fn map_begin() {}
    #[inline(always)]
    pub fn actor_pass(_left: u32, _tail: u32, _used: u32, _on_tail: bool) {}
    #[inline(always)]
    pub fn actor_drop() {}
    #[inline(always)]
    pub fn copy_start() -> u32 {
        0
    }
    #[inline(always)]
    pub fn copy_end(_t0: u32, _bytes: u32) {}
}

#[cfg(not(feature = "packet-probe"))]
pub use off::*;
