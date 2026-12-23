//! Shared GoldSrc projection/clipping; local state selects the current view.
use psx_goldsrc::render as shared;
pub use shared::*;
static mut VIEW: FullView = FullView::new();
/// The view being drawn.
///
/// # Safety
/// Rendering is serialised: nothing changes the view while the reference is live.
#[inline(always)]
pub unsafe fn view() -> &'static FullView {
    &*core::ptr::addr_of!(VIEW)
}
static mut SCRATCH: ClipScratch = ClipScratch::new();
#[inline(always)]
pub unsafe fn set_projection_h(h: i32) {
    (*core::ptr::addr_of_mut!(VIEW)).set_projection_h(h);
}
#[inline(always)]
pub fn projection_h() -> i32 {
    unsafe { (&*core::ptr::addr_of!(VIEW)).projection_h() }
}
pub const OFX: i32 = 160;
pub const OFY: i32 = 120;
#[inline(always)]
pub fn close_inv_q12(z: i32) -> i32 {
    unsafe { shared::close_inv_q12(&*core::ptr::addr_of!(VIEW), z) }
}
#[inline(always)]
pub fn project_soft(v: &CVert) -> SVert {
    unsafe { shared::project_soft(&*core::ptr::addr_of!(VIEW), v) }
}
// No caller in the game at present; the shared clipper keeps the test itself.
#[allow(dead_code)]
#[inline(always)]
pub fn quad_outside_vertical(c: &[&CVert; 4]) -> bool {
    unsafe { shared::quad_outside_vertical(&*core::ptr::addr_of!(VIEW), c) }
}
/// Consume the result before the next clipping call; rendering is serialized.
#[inline]
pub unsafe fn visible_clip(poly: [&CVert; 3]) -> (*const SVert, usize) {
    shared::visible_clip(
        &*core::ptr::addr_of!(VIEW),
        &mut *core::ptr::addr_of_mut!(SCRATCH),
        poly,
    )
}
#[inline]
pub fn guard_clip(poly: &[SVert], n: usize, out: &mut [SVert; 8]) -> usize {
    unsafe { shared::guard_clip(&mut *core::ptr::addr_of_mut!(SCRATCH), poly, n, out) }
}

/// Screen-space splits round each channel up at a half step. Subtract half
/// the differing bits from the union, clearing each lane's low bit before
/// shifting so no bit crosses into its neighbour. The high byte is unused.
#[inline(always)]
pub fn split_midpoint_rgb(a: u32, b: u32) -> u32 {
    ((a | b) - (((a ^ b) & 0x00fe_fefe) >> 1)) & 0x00ff_ffff
}

#[cfg(test)]
mod tests {
    use super::split_midpoint_rgb;

    #[test]
    fn split_rounds_every_channel_pair_up_without_cross_lane_carry() {
        // Each channel visits all 65,536 pairs, with distinct neighbours
        // and unrelated high bytes that must not reach the colour word.
        for a in 0..=255u32 {
            for b in 0..=255u32 {
                let left = 0xab00_0000 | a | ((255 - a) << 8) | ((a ^ 0x55) << 16);
                let right = 0xcd00_0000 | b | ((b ^ 0xaa) << 8) | ((255 - b) << 16);
                let channel = |shift: u32| {
                    let x = (left >> shift) & 255;
                    let y = (right >> shift) & 255;
                    ((x + y + 1) >> 1) << shift
                };
                let expected = channel(0) | channel(8) | channel(16);
                assert_eq!(split_midpoint_rgb(left, right), expected);
            }
        }
    }
}
