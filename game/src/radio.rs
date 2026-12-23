//! Two opening PA groups, one speaker per map. Full PSAU clips occupy
//! contiguous columns of the upper texture band. No CD access during speech.
use crate::{kit, vram};

const START_X: u16 = 384;
#[cfg(hl_voice_windows)]
const COL_BYTES: usize = 512;
static mut WIDTH: u16 = 0;
static mut GROUPS: crate::radio_order::Groups = crate::radio_order::Groups::NEW;

// The shared textures have page 0. Reserve before allocating the room, so
// the weapon checkpoint and every later switch include these reservations.
#[inline(never)]
#[link_section = ".text.overlay.load.radio_upload"]
pub unsafe fn upload(room: u16, tex: &[u8]) -> Option<&[u8]> {
    let pages = hl_format::hev::speech_pages(room);
    let poses = matches!(room, 12 | 18);
    WIDTH = 0;
    if !vram::reserve_radio(pages + if poses { 2 } else { 0 }) {
        return None;
    }
    let mut tex = tex;
    if pages != 0 {
        if !kit::loaded(kit::kits::RADIO) {
            return None;
        }
        tex = tex.strip_suffix(b"HPA1")?;
        let at = tex.len().checked_sub(pages * 32768)?;
        WIDTH = pages as u16 * 64;
        psx_vram::upload_bytes(psx_vram::VramRect::new(START_X, 0, WIDTH, 256), &tex[at..]);
        tex = &tex[..at];
    }
    if poses {
        use hl_format::beam::{HEIGHT, MAGIC, VRAM_BYTES, WIDTH as POSE_WIDTH};
        tex = tex.strip_suffix(MAGIC)?;
        let at = tex.len().checked_sub(VRAM_BYTES)?;
        if !kit::loaded(kit::kits::BEAM) {
            return None;
        }
        psx_vram::upload_bytes(
            psx_vram::VramRect::new(START_X + WIDTH, 0, POSE_WIDTH as u16, HEIGHT as u16),
            &tex[at..],
        );
        tex = &tex[..at];
    }
    Some(tex)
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
    (*core::ptr::addr_of_mut!(GROUPS)).choose(count, |n| rng.below(n as u32) as usize)
}

/// Synchronously use the same CPU-only projection workspace as a weapon
/// swap. No caller may retain a view across a new transfer or render.
#[cfg(hl_voice_windows)]
#[inline(never)]
#[link_section = ".text.kit.radio.fetch"]
pub unsafe fn fetch(window: hl_format::voice_window::Window<'_>, id: u8) -> Option<&'static [u8]> {
    let (x, w) = window.radio(id)?;
    read_columns(x, w)
}

#[cfg(hl_voice_windows)]
#[inline(never)]
// Shared by the suit and radio overlays. Neither kit may depend on the other.
#[optimize(size)]
pub unsafe fn read_columns(x: u16, w: u16) -> Option<&'static [u8]> {
    use psx_io::gpu;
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
    crate::invalidate_projection_storage();
    let len = (words[2] as usize).checked_add(12)?;
    core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4).get(..len)
}

/// Read a pose from the reserved pages only after a beam touches
/// Gordon's broad-phase bounds. Never overlap a linked GPU list, and
/// do not retain a reference into the projection scratch across draws.
#[inline(never)]
#[link_section = ".text.kit.beam.read"]
pub unsafe fn read_pose(frame: usize) -> Option<&'static hl_format::beam::Pose> {
    use hl_format::beam::{tile, Pose, FRAMES, POSE_BYTES};
    use psx_io::gpu;
    if frame >= FRAMES {
        return None;
    }
    const _: () = assert!(crate::MAX_VERTS * 4 >= POSE_BYTES);
    let (x, y) = tile(frame);
    crate::finish_deferred_overlays();
    crate::driver::with(|gpu| psx_gpu::chain::wait(gpu.dma_mut()));
    gpu::write_commands_when_ready(&[
        0xc000_0000,
        u32::from(START_X + WIDTH + x) | (u32::from(y) << 16),
        0x0004_0040,
    ]);
    let mut timeout = 1_000_000u32;
    while !gpu::status().contains(psx_hw::gpu::GpuStat::READY_VRAM_SEND) {
        timeout = timeout.checked_sub(1)?;
    }
    let ptr = core::ptr::addr_of_mut!(crate::SCRATCH_XY).cast::<u32>();
    for i in 0..128 {
        let w = gpu::read_data();
        if i < POSE_BYTES / 4 {
            ptr.add(i).write(w);
        }
    }
    crate::invalidate_projection_storage();
    // Aligned u32 projection scratch. All 120 words of the i16 pose
    // have just been initialized, with no live projection references.
    Some(&*ptr.cast::<Pose>())
}
