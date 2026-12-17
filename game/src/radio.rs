//! Two opening PA groups, one speaker per map. Full PSAU clips occupy
//! contiguous columns of the upper texture band. No CD access during speech.
use crate::{kit, vram};

const START_X: u16 = 384;
const COL_BYTES: usize = 512;
static mut WIDTH: u16 = 0;
static mut ORDER: [u8; 23] = [0; 23];
static mut REMAINING: u8 = 0;

// The shared textures have page 0. Reserve before allocating the room, so
// the weapon checkpoint and every later switch include these reservations.
#[inline(never)]
#[link_section = ".text.overlay.load.radio_upload"]
pub unsafe fn upload(room: u16, tex: &[u8]) -> Option<&[u8]> {
    WIDTH = 0;
    REMAINING = 0;
    let pages = match room {
        7 => 10,
        17 => 7,
        _ => return Some(tex),
    };
    let tex = tex.strip_suffix(b"HPA1")?;
    let at = tex.len().checked_sub(pages * 32768)?;
    if !kit::loaded(kit::kits::RADIO) || !vram::reserve_radio(pages) {
        return None;
    }
    WIDTH = pages as u16 * 64;
    psx_vram::upload_bytes(psx_vram::VramRect::new(START_X, 0, WIDTH, 256), &tex[at..]);
    Some(&tex[..at])
}

/// One entry in the original USENTENCEG_InitLRU queue.
/// Caller checks kit ownership. The order is rebuilt only on exhaustion.
#[inline(never)]
#[link_section = ".text.kit.radio.pick"]
pub unsafe fn pick(count: usize, now: u16) -> usize {
    let mut rng = crate::LcgRng::new((now as u32) << 16 | count as u32);
    if count == 23 {
        // The previously banked group took one selection draw. Keep the
        // gameplay RNG independent of how many swaps we need. The formerly
        // empty other group took none.
        rng = crate::LcgRng::new(crate::impact_rng().next());
    }
    crate::radio_order::take(
        &mut *core::ptr::addr_of_mut!(ORDER),
        &mut *core::ptr::addr_of_mut!(REMAINING),
        count,
        |n| rng.below(n as u32) as usize,
    )
}

/// Synchronously use the same CPU-only projection workspace as a weapon
/// swap. No caller may retain a view across a new transfer or render.
#[inline(never)]
#[link_section = ".text.kit.radio.fetch"]
pub unsafe fn fetch(window: hl_format::voice_window::Window<'_>, id: u8) -> Option<&'static [u8]> {
    use psx_io::gpu;
    let (x, w) = window.radio(id)?;
    if w == 0 || w > 40 || x.checked_add(w)? > WIDTH {
        return None;
    }
    const _: () = assert!(crate::MAX_VERTS * 4 >= 40 * COL_BYTES);
    crate::finish_deferred_overlays();
    crate::driver::with(|gpu| psx_gpu::chain::wait(gpu.dma_mut()));
    gpu::write_commands_when_ready(&[0xc000_0000, (START_X + x) as u32, 0x0100_0000 | w as u32]);
    let mut timeout = 1_000_000u32;
    while !gpu::status().contains(psx_hw::gpu::GpuStat::READY_VRAM_SEND) {
        timeout = timeout.checked_sub(1)?;
    }
    let words = core::slice::from_raw_parts_mut(
        core::ptr::addr_of_mut!(crate::SCRATCH_XY).cast::<u32>(),
        w as usize * COL_BYTES / 4,
    );
    for item in words.iter_mut() {
        *item = gpu::read_data();
    }
    (*core::ptr::addr_of_mut!(crate::VERT_FRAME)).fill(0);
    let len = (words[2] as usize).checked_add(12)?;
    core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4).get(..len)
}
