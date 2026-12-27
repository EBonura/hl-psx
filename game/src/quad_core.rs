//! The world quad, decided and drawn from packed vertices in one pass.
//!
//! A cooked patch, or a pair of fan triangles, is projected, tested and packed here on a
//! scratchpad stack. The core gives the final answer for every ordinary quad, drawn or not;
//! only a patch to subdivide, a wave or a tram cache build goes on to `try_emit_quad_ctx`,
//! which then starts afresh: nothing done here before that answer changes what it decides.
//! Keeping both on the common path would only make them evict each other from the 4 KiB
//! I-cache.

use super::*;

/// Above the arguments, up to the affine workspace: the splitter never runs under this core.
type QuadStack = scratchpad::ScratchpadStack<
    { (SPLIT_WORK_SCRATCH_OFFSET + core::mem::size_of::<QuadCall>() + 7) & !7 },
    AFFINE_WORKSPACE_SCRATCH_OFFSET,
>;

/// Diagnostic overlays recolour or replace quads in the general path only.
const ENABLED: bool = !cfg!(any(
    feature = "seam-census",
    feature = "performance-telemetry"
));

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Outcome {
    /// Drawn, or rightly not drawn.
    Done,
    /// Not one quad: the caller's clip, depth-split and two-triangle fallbacks. The reason
    /// is in `WORLD_QUAD_NEEDS_SOFT_SPLIT` and `WORLD_QUAD_DEPTH_SPLIT`, as ever.
    Reject,
    /// `try_emit_quad_ctx` decides.
    General,
    /// The patch record is a triangle.
    Triangle,
    /// A patch whose two hardware triangles both face away: the fallback would draw nothing.
    Culled,
}

#[repr(C)]
struct QuadCall {
    cx: *const QuadCtx,
    /// The cooked patch's first loop vertex, or `usize::MAX` for the corners given.
    first: usize,
    outcome: Outcome,
    /// Blocked edges of a drawn patch, whose skirts are still to be pushed.
    skirts: u8,
    mat: TexturedGouraudPacketMaterial,
    corners: [map::PackedLoopVert; 4],
    /// Screen position and depth of each corner.
    xy: [u32; 4],
    z: [i32; 4],
    /// Packet order: corners b, a, c, d.
    rgb: [u32; 4],
}

#[inline(always)]
unsafe fn args() -> *mut QuadCall {
    scratchpad::ptr_at::<QuadCall>(SPLIT_WORK_SCRATCH_OFFSET)
}

/// The cooked patch at loop vertex `first`.
#[inline(always)]
pub(crate) unsafe fn patch(cx: *const QuadCtx, first: usize) -> Outcome {
    if !ENABLED {
        return if (*(*cx).m).patch_words(first).0[3] & 0x8000 != 0 {
            Outcome::Triangle
        } else {
            Outcome::General
        };
    }
    run(cx, first)
}

/// Two triangles sharing a diagonal, by their corners a, b, c, d.
#[inline(always)]
pub(crate) unsafe fn corners(cx: *const QuadCtx, corners: &[map::PackedLoopVert; 4]) -> Outcome {
    if !ENABLED {
        return Outcome::General;
    }
    (*args()).corners = *corners;
    run(cx, usize::MAX)
}

#[inline(always)]
unsafe fn run(cx: *const QuadCtx, first: usize) -> Outcome {
    let a = args();
    #[cfg(feature = "draw-check")]
    let given = (*a).corners;
    #[cfg(feature = "draw-check")]
    let before = tri_core::check::quad_before(cx, first);
    (*a).cx = cx;
    (*a).first = first;
    QuadStack::call::<QuadCore>(a.cast());
    let outcome = (*a).outcome;
    if (*a).skirts != 0 {
        QuadStack::call::<Skirts>(a.cast());
    }
    #[cfg(feature = "draw-check")]
    if matches!(outcome, Outcome::Done | Outcome::Reject | Outcome::Culled) {
        tri_core::check::quad_after(before, cx, first, &given, outcome == Outcome::Done);
    }
    outcome
}

/// Closes the blocked edges of the patch just drawn, on the stack the core has left.
struct Skirts;

impl scratchpad::StackEntry for Skirts {
    unsafe extern "C" fn enter(context: *mut u8) {
        unsafe { skirts(context.cast()) }
    }
}

#[inline(always)]
unsafe fn skirts(a: *const QuadCall) {
    let cx = &*(*a).cx;
    // Packet order: corners b, a, c, d.
    let (c, xy) = (&(*a).corners, &(*a).xy);
    push_blocked_edge_skirts(
        &mut *cx.packets,
        &[xy[1], xy[0], xy[2], xy[3]],
        &[c[1].uv, c[0].uv, c[2].uv, c[3].uv],
        &(*a).rgb,
        &(*a).mat,
        (*a).skirts,
        &mut *cx.nq,
    );
}

struct QuadCore;

impl scratchpad::StackEntry for QuadCore {
    unsafe extern "C" fn enter(context: *mut u8) {
        let a = unsafe { &mut *context.cast::<QuadCall>() };
        a.skirts = 0;
        a.outcome = unsafe { core_emit(a) };
    }
}

/// Quad fallback diagnostic: 0 bad texture, 1 near, 2 clamped, 3 too wide, 4 depth keys
/// diverge, 5 a zero-area half, 6 bow-tie, 7 of 5 and 6 both halves back-facing; 8 fallback
/// entered, 9 soft split drawn, 10 depth split drawn, 11 depth split refused, 12 two loop
/// triangles, 13 fallback after the general path, 14 core entered, 15 core drew a GT4.
#[cfg(feature = "quadfb-diag")]
#[no_mangle]
pub(crate) static mut HLPSX_QF: [u32; 16] = [0; 16];

#[inline(always)]
pub(crate) unsafe fn qf(_i: usize) {
    #[cfg(feature = "quadfb-diag")]
    {
        HLPSX_QF[_i] += 1;
    }
}

#[inline(always)]
unsafe fn core_emit(a: &mut QuadCall) -> Outcome {
    let cx = &*a.cx;
    let m = &*cx.m;
    let first = a.first;
    qf(14);
    // `patch_corners`, with the patch's two decision bits from the same words.
    let mut decided = false;
    let mut blocked = 0;
    let mut split = false;
    if first != usize::MAX {
        let (words, lights) = m.patch_words(first);
        if words[3] & 0x8000 != 0 {
            return Outcome::Triangle;
        }
        let bit = |i: usize| (words[i] as u16 >> 14) as u8 & 1;
        blocked = bit(0) | (bit(1) << 1) | (bit(3) << 2) | (bit(2) << 3);
        decided = !WORLD_AFFINE_RANK_FRAME && words[1] & 0x8000 == 0;
        split = decided && words[0] & 0x8000 != 0;
        let mut i = 0;
        while i < 4 {
            let corner = a.corners.as_mut_ptr().add(i);
            let word = *words.as_ptr().add(i);
            (*corner).idx = word as u16 & 0x3fff;
            (*corner).uv = (word >> 16) as u16;
            (*corner).rgb = m.light_word((lights >> (8 * i)) as u8);
            i += 1;
        }
    }
    let tex = cx.tex;
    if tex >= m.n_texs || tex >= MAX_TEX_SLOTS {
        qf(0);
        return Outcome::Reject;
    }
    let slot = &*tex_slot_ptr(tex);
    if !slot.valid() {
        return Outcome::Done;
    }
    let policy = EMIT_POLICY;
    if split || TRAM_CACHE_BUILDING || policy.wave() || policy.tram_grid() {
        return Outcome::General;
    }
    let (near, far) = project(a, m, cx.frame);
    if near {
        qf(1);
        WORLD_QUAD_NEEDS_SOFT_SPLIT = true;
        return Outcome::Reject;
    }
    let [za, zb, zc, zd] = a.z;
    let [va, vb, vc, vd] = a.xy;
    if far && [va, vb, vc, vd].iter().any(|&v| quad_bounds::clamped(v)) {
        qf(2);
        WORLD_QUAD_NEEDS_SOFT_SPLIT = true;
        return Outcome::Reject;
    }
    if quad_bounds::outside([va, vb, vc, vd]) {
        if WORLD_AFFINE_RANK_FRAME && first != usize::MAX {
            m.set_patch_undecided(first, true);
        }
        return Outcome::Done;
    }
    if far && !quad_fits(va, vb, vc, vd) {
        qf(3);
        WORLD_QUAD_NEEDS_SOFT_SPLIT = true;
        return Outcome::Reject;
    }
    let backdrop = slot.backdrop;
    let mut otz = 0;
    if policy.local_depth() || policy.cutout() {
        otz = pair_key([za, zb, zc, zd], backdrop);
        if otz == 0 {
            qf(4);
            WORLD_QUAD_DEPTH_SPLIT = true;
            return Outcome::Reject;
        }
    }
    // The two hardware triangles (b, a, c) and (a, d, c) share the diagonal.
    let x = |v: u32| v as i16 as i32;
    let y = |v: u32| v as i32 >> 16;
    let (cax, cay) = (x(vc) - x(va), y(vc) - y(va));
    let w_bac = (x(va) - x(vb)) * (y(vc) - y(vb)) - (y(va) - y(vb)) * (x(vc) - x(vb));
    let w_adc = (x(vd) - x(va)) * cay - (y(vd) - y(va)) * cax;
    if w_bac == 0 || w_adc == 0 || (w_bac ^ w_adc) < 0 {
        qf(if w_bac == 0 || w_adc == 0 { 5 } else { 6 });
        // A bow-tie or a half with no area goes to the fallback's two triangles, each culled
        // on its own winding, which is the one computed here from the same words: when both
        // face away there is nothing to draw.
        if CULL && first != usize::MAX {
            if w_bac >= 0 && w_adc >= 0 {
                qf(7);
                return Outcome::Culled;
            }
            // Exactly one half faces the eye. No corner is near or clamped here, so the
            // triangle core would reach its winding test for the other half and draw nothing.
            WORLD_QUAD_HALVES = if w_bac < 0 { 1 } else { 2 };
        }
        return Outcome::Reject;
    }
    if CULL && w_bac >= 0 {
        return Outcome::Done;
    }
    if !decided {
        if !quad_bounds::small_patch([vb, va, vc, vd], PATCH_PX_Q3)
            && rank(a, [vb, va, vc, vd], [zb, za, zc, zd], backdrop, blocked)
        {
            return Outcome::General;
        }
        if first != usize::MAX {
            m.set_patch_subdiv_active(first, false);
            m.set_patch_undecided(first, false);
        }
    }
    if first != usize::MAX && Map::dynamic_loop_active() {
        // A switchable light: the general decoder's colours, on the corners already decoded.
        m.light_patch_vertices(first, &mut a.corners);
    }
    let c = &a.corners;
    a.rgb = [c[1].rgb, c[0].rgb, c[2].rgb, c[3].rgb];
    if !backdrop && needs_light(za.max(zb).max(zc).max(zd)) {
        light(&mut a.rgb, &[vb, va, vc, vd], &[zb, za, zc, zd]);
    }
    let mat = emit_packet_of(slot, tex);
    if otz == 0 {
        otz = world_order_key(ordering::PrimitiveDepths::quad(za, zb, zc, zd), backdrop);
    }
    let Some(packet) = (*cx.packets).reuse_packet::<QuadTexturedGouraud>() else {
        return Outcome::General;
    };
    let packet = core::ptr::from_mut(packet);
    let (c, rgb) = (&a.corners, &a.rgb);
    (*packet).tag = 0;
    (*packet).tex_window = mat.tex_window_word;
    (*packet).color0_cmd = (mat.color0_command_word | psx_hw::gpu::packet::QUAD) | rgb[0];
    (*packet).v0 = vb;
    (*packet).uv0_clut = c[1].uv as u32 | mat.clut_high_word;
    (*packet).color1 = rgb[1];
    (*packet).v1 = va;
    (*packet).uv1_tpage = c[0].uv as u32 | mat.tpage_high_word;
    (*packet).color2 = rgb[2];
    (*packet).v2 = vc;
    (*packet).uv2 = c[2].uv as u32;
    (*packet).color3 = rgb[3];
    (*packet).v3 = vd;
    (*packet).uv3 = c[3].uv as u32;
    #[cfg(feature = "order-trace")]
    order_trace::note_packet(2, otz, packet.cast::<u32>(), QuadTexturedGouraud::WORDS);
    world_ot()
        .resume_frame()
        .add_raw(otz, packet.cast(), QuadTexturedGouraud::WORDS);
    *cx.nq += 1;
    qf(15);
    if cx.native_patch {
        WORLD_AFFINE_NATIVE_GT4 = WORLD_AFFINE_NATIVE_GT4.saturating_add(1);
        if blocked != 0 && !backdrop {
            a.mat = mat;
            a.skirts = blocked;
        }
    }
    Outcome::Done
}

/// Screen position and depth of the four corners: whether one is nearer than the near test,
/// and whether one is outside the extent box. Kept a loop, by a bound the compiler cannot
/// see: a projection that is already cached is a few loads, and unrolled with the misses this
/// was a quarter of the core.
#[inline(always)]
unsafe fn project(a: &mut QuadCall, m: &Map, frame: u16) -> (bool, bool) {
    // The general path's near-band split never runs: it asks for less than the near test.
    const N: i32 = NEAR as i32;
    const _: () = assert!(SOFT_NEAR_BAND_Z <= N);
    let mut corners = 4usize;
    core::arch::asm!("/* {0} */", inout(reg) corners, options(nomem, nostack, preserves_flags));
    let (mut near, mut far) = (0, 0);
    let mut i = 0;
    while i != corners {
        let index = a.corners.get_unchecked(i).idx as usize;
        proj_vert(m, index, frame);
        let z = core::ptr::addr_of!(SCRATCH_Z)
            .cast::<u16>()
            .add(index)
            .read() as i32;
        let xy = core::ptr::addr_of!(SCRATCH_XY)
            .cast::<u32>()
            .add(index)
            .read();
        *a.z.get_unchecked_mut(i) = z;
        *a.xy.get_unchecked_mut(i) = xy;
        near |= z - N;
        far |= quad_bounds::extent_code(xy);
        i += 1;
    }
    (near < 0, far != 0)
}

#[inline(never)]
fn quad_fits(a: u32, b: u32, c: u32, d: u32) -> bool {
    render::quad_fits_gpu_xy(a, b, c, d)
}

/// The key a depth-keyed quad's two triangles agree on, or 0 (never a key) when one shared
/// key would hide a depth step between them.
#[inline(never)]
#[optimize(size)]
unsafe fn pair_key([a, b, c, d]: [i32; 4], backdrop: bool) -> usize {
    let first = world_order_key(ordering::PrimitiveDepths::tri(b, a, c), backdrop);
    let second = world_order_key(ordering::PrimitiveDepths::tri(a, d, c), backdrop);
    if render::refined_pair_depth_compatible(first, second) {
        (first + second) / 2
    } else {
        0
    }
}

/// Whether the patch is one to subdivide (packet order).
#[inline(never)]
#[optimize(size)]
unsafe fn rank(a: &QuadCall, xy: [u32; 4], z: [i32; 4], backdrop: bool, blocked: u8) -> bool {
    let c = &a.corners;
    let projected = core::array::from_fn(|i| unpack(xy[i], z[i]));
    rank_affine_patch(
        [c[1].idx, c[0].idx, c[2].idx, c[3].idx],
        projected,
        [c[1].uv, c[0].uv, c[2].uv, c[3].uv],
        backdrop,
        blocked,
        AFFINE_PATCH_KIND_NATIVE,
    ) != 0
}

#[inline(always)]
pub(crate) fn unpack(xy: u32, z: i32) -> Projected {
    Projected {
        sx: xy as i16,
        sy: (xy >> 16) as i16,
        sz: z as u16,
    }
}

/// Whether fog or a light of the frame's own reaches a primitive whose farthest corner is
/// at `z`. Under water the fog starts before the eye, so it always does.
#[inline(always)]
pub(crate) unsafe fn needs_light(z: i32) -> bool {
    z > FOG_START_NOW || WORLD_SHADE_ON
}

/// Fog each corner's colour, then add the flashlight, the dynamic lights or a brush tint.
/// Shared by both cores, out of the path of an unfogged primitive.
#[inline(never)]
pub(crate) unsafe fn light(rgb: &mut [u32], xy: &[u32], z: &[i32]) {
    let mut p = [unpack(0, 0); 4];
    let mut i = 0;
    while i < rgb.len() {
        rgb[i] = fog_rgb_word_no_flash(rgb[i], z[i]);
        p[i] = unpack(xy[i], z[i]);
        i += 1;
    }
    if WORLD_SHADE_ON {
        shade_world_rgb(rgb, &p[..i]);
    }
}
