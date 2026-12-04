//! Load timing marks for measurement builds (feature `load-marks`). A level load stamps the time
//! at each of its phases, with the running time spent inside CD reads (seek to pause) and inside
//! chunk loads (CD plus table lookup plus decompression), so a tick log that reads `LOAD_MARK_*` after
//! a load splits its freeze into CD, decompression and CPU work per phase. Time is in HBlanks
//! (Timer 1, reset at VBlank) plus 263 per VBlank. Without the feature every call is empty.

/// Phase marks, in the order `play` reaches them.
#[cfg_attr(not(feature = "load-marks"), allow(dead_code))]
pub mod at {
    pub const ENTRY: usize = 0;
    pub const SHARED: usize = 1;
    pub const CORE: usize = 2;
    pub const TEX_READ: usize = 3;
    pub const TEX_UPLOAD: usize = 4;
    pub const VOICE: usize = 5;
    pub const SPRITES: usize = 6;
    pub const WORLD: usize = 7;
    pub const GLOCK: usize = 8;
    pub const MAP_INIT: usize = 9;
    pub const PROPS: usize = 10;
    pub const MODELS: usize = 11;
    pub const LOADED: usize = 12;
    pub const LOGIC: usize = 13;
    pub const SURFACES: usize = 14;
    pub const FIRST_POLL: usize = 15;
}

#[cfg(feature = "load-marks")]
mod imp {
    use psx_io::timers::{self, Timer};
    use psx_rt::interrupts;

    #[no_mangle]
    pub static mut LOAD_MARK_T: [u32; 16] = [0; 16];
    #[no_mangle]
    pub static mut LOAD_MARK_CD: [u32; 16] = [0; 16];
    #[no_mangle]
    pub static mut LOAD_MARK_CHUNK: [u32; 16] = [0; 16];
    #[no_mangle]
    pub static mut LOAD_MARK_READS: [u32; 16] = [0; 16];
    /// VBlank count at the first poll mark, to place the marks on the gate's tick axis.
    #[no_mangle]
    pub static mut LOAD_MARK_VBLANK: u32 = 0;
    static mut CD: u32 = 0;
    static mut CHUNK: u32 = 0;
    static mut READS: u32 = 0;
    static mut CD_T0: u32 = 0;
    static mut CHUNK_T0: u32 = 0;
    static mut CHUNK_CD0: u32 = 0;
    static mut CHUNK_ID: u32 = 0;
    /// Per chunk load of the current load, in order: the id asked for (bit 31 when the room's own
    /// copy served it), the time in the load and the CD part of it.
    #[no_mangle]
    pub static mut LOAD_CHUNK_ID: [u32; 32] = [0; 32];
    #[no_mangle]
    pub static mut LOAD_CHUNK_T: [u32; 32] = [0; 32];
    #[no_mangle]
    pub static mut LOAD_CHUNK_CD: [u32; 32] = [0; 32];
    /// Time inside named spans of the current load (see `span`), cleared by `begin`.
    #[no_mangle]
    pub static mut LOAD_SPAN_T: [u32; 8] = [0; 8];
    #[no_mangle]
    pub static mut LOAD_SPAN_N: [u32; 8] = [0; 8];
    static mut SPANS_ON: bool = false;
    static mut CHUNKS: usize = 0;
    static mut CD_OPEN: bool = false;

    fn now() -> u32 {
        loop {
            let v = interrupts::vblank_count();
            let h = timers::counter(Timer::Timer1) as u32;
            if interrupts::vblank_count() == v {
                return v.wrapping_mul(263).wrapping_add(h.min(262));
            }
        }
    }

    pub fn begin() {
        timers::set_mode(Timer::Timer1, 0x0103);
        unsafe {
            CD = 0;
            CHUNK = 0;
            READS = 0;
            CD_OPEN = false;
            CHUNKS = 0;
            LOAD_MARK_T = [0; 16];
            LOAD_CHUNK_ID = [0; 32];
            LOAD_SPAN_T = [0; 8];
            LOAD_SPAN_N = [0; 8];
            SPANS_ON = true;
        }
        mark(super::at::ENTRY);
    }

    pub fn mark(i: usize) {
        let t = now();
        unsafe {
            LOAD_MARK_T[i] = t;
            LOAD_MARK_CD[i] = CD;
            LOAD_MARK_CHUNK[i] = CHUNK;
            LOAD_MARK_READS[i] = READS;
            if i == super::at::FIRST_POLL {
                SPANS_ON = false;
                LOAD_MARK_VBLANK = interrupts::vblank_count();
            }
        }
    }

    pub fn cd_start() {
        unsafe {
            if !CD_OPEN {
                CD_OPEN = true;
                CD_T0 = now();
                READS += 1;
            }
        }
    }

    pub fn cd_stop() {
        unsafe {
            if CD_OPEN {
                CD_OPEN = false;
                CD = CD.wrapping_add(now().wrapping_sub(CD_T0));
            }
        }
    }

    /// Start a span: returns the stamp to hand to `span_end`.
    pub fn span_start() -> u32 {
        now()
    }

    pub fn span_end(i: usize, t0: u32) {
        unsafe {
            if SPANS_ON {
                LOAD_SPAN_T[i] = LOAD_SPAN_T[i].wrapping_add(now().wrapping_sub(t0));
                LOAD_SPAN_N[i] += 1;
            }
        }
    }

    pub fn chunk_start(id: u32) {
        unsafe {
            CHUNK_ID = id;
            CHUNK_CD0 = CD;
            CHUNK_T0 = now();
        }
    }

    pub fn chunk_stop(own_copy: bool) {
        unsafe {
            let dt = now().wrapping_sub(CHUNK_T0);
            CHUNK = CHUNK.wrapping_add(dt);
            if CHUNKS < 32 {
                LOAD_CHUNK_ID[CHUNKS] = CHUNK_ID | ((own_copy as u32) << 31);
                LOAD_CHUNK_T[CHUNKS] = dt;
                LOAD_CHUNK_CD[CHUNKS] = CD.wrapping_sub(CHUNK_CD0);
                CHUNKS += 1;
            }
        }
    }
}

#[cfg(not(feature = "load-marks"))]
mod imp {
    #[inline(always)]
    pub fn begin() {}
    #[inline(always)]
    pub fn mark(_: usize) {}
    #[inline(always)]
    pub fn cd_start() {}
    #[inline(always)]
    pub fn cd_stop() {}
    #[inline(always)]
    pub fn span_start() -> u32 {
        0
    }
    #[inline(always)]
    pub fn span_end(_: usize, _: u32) {}
    #[inline(always)]
    pub fn chunk_start(_: u32) {}
    #[inline(always)]
    pub fn chunk_stop(_: bool) {}
}

pub use imp::{begin, cd_start, cd_stop, chunk_start, chunk_stop, mark, span_end, span_start};

/// Span slots (`span_start` / `span_end`).
pub mod span {
    pub const SPAWN_FLOOR: usize = 0;
    pub const FLOOR_ENT_SCAN: usize = 1;
    pub const FLOOR_WORLD_TRACE: usize = 2;
    pub const FLOOR_HEADROOM: usize = 3;
    pub const PROP_LEAF: usize = 4;
    pub const PROP_REST: usize = 5;
    pub const MODEL_BAKE: usize = 6;
}
