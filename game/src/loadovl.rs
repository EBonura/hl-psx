//! The load overlay: code only a map load runs (model streaming, logic, prop and train setup,
//! the transition restores), linked to run in the packet scratch (`.text.overlay.load.*`,
//! game/build.rs) instead of the resident image. Nothing draws through that scratch from a
//! load's start to its first gameplay frame, so the code costs no RAM.
//!
//! Every room's texture chunk carries the overlay's image on its end (hl-build
//! `stage_pack_family`, after the kit image): the stored bytes before it, zeros to a word, the
//! image as the pack stores a chunk (LZ4 `HLZC` frame or raw), zeros to a word, then the image's
//! length, the length before it (u32 each) and [`kits::LOAD_TAIL_MAGIC`]. [`take`] puts it in
//! place while the texture chunk is split, before any of its code runs; `play` calls into the
//! overlay only after that read, and only while [`ready`] says the image arrived. The gameplay
//! loop never calls into it: the packets it draws overwrite it.

use crate::kit::kits;

extern "C" {
    /// Linked size of the overlay (game/build.rs): only its address is taken.
    static __load_overlay_bytes: u8;
}

/// The overlay is in the host for this load.
static mut READY: bool = false;

/// Whether the overlay's code is in RAM. Always, on a link that keeps it resident.
#[inline(always)]
pub fn ready() -> bool {
    // SAFETY: single-threaded; written only by the load path below.
    crate::kit::resident() || unsafe { READY }
}

/// At the start of a map load: the host's last contents were packets.
pub fn begin_map() {
    // SAFETY: single-threaded, between maps.
    unsafe { READY = false };
}

/// Take the overlay's image off the end of a texture chunk's `len` stored bytes (`chunk`) and
/// decode it into the host (`host_bytes` at `host`), and return the stored length before it. A
/// chunk without the image is returned whole and leaves [`ready`] false.
///
/// # Safety
/// `host` must be valid for `host_bytes` and hold nothing anyone reads.
pub unsafe fn take(chunk: &[u32], len: usize, host: *mut u8, host_bytes: usize) -> usize {
    let magic = u32::from_le_bytes(kits::LOAD_TAIL_MAGIC);
    if len % 4 != 0 || len < 12 || chunk.len() * 4 < len {
        return len;
    }
    let end = len / 4;
    if chunk[end - 1] != magic {
        return len;
    }
    let inner = chunk[end - 2] as usize;
    let image = chunk[end - 3] as usize;
    let at = inner.next_multiple_of(4);
    if image > host_bytes || at + image.next_multiple_of(4) + 12 != len {
        return len;
    }
    // SAFETY: the image's words lie inside `chunk` (checked above) and the host is the
    // caller's, apart from the chunk's staging window.
    let decoded = unsafe {
        core::ptr::copy_nonoverlapping(
            chunk.as_ptr().add(at / 4),
            host.cast::<u32>(),
            image.div_ceil(4),
        );
        psx_pack::decompress_hlzc_in_place(core::slice::from_raw_parts_mut(host, host_bytes), image)
    };
    // SAFETY: only the symbol's address is read.
    let linked = core::ptr::addr_of!(__load_overlay_bytes) as usize;
    if decoded.is_some_and(|raw| raw >= linked) {
        // The words were written as data: the CPU must fetch them as code.
        psx_rt::cache::flush_instruction_cache();
        // SAFETY: single-threaded, inside a map load.
        unsafe { READY = true };
    }
    inner
}
