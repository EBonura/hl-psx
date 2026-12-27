//! The one triangle core every world and brush triangle goes through.
//!
//! It works on the packed screen words of the projection cache and runs on the splitter's
//! scratchpad stack, so its saved registers and spills cost no RAM loads. One linked copy
//! serves the four callers: the 4 KiB I-cache used to refill from four inlined ones.
//! Packets, their order and their keys are those of the inlined version, which the
//! `draw-check` diagnostic build keeps and compares on every triangle.

use super::*;

/// `TriCall::tt` when the caller has filled `TriCall::tri`.
pub(crate) const LOOP_TRI: usize = usize::MAX;

/// Arguments, result and attributes of one call, in the splitter's working set: free until
/// a split starts, which reads its arguments out first.
#[repr(C)]
pub(crate) struct TriCall {
    packets: *mut PrimitivePacketArena<'static>,
    m: *const Map,
    np: *mut usize,
    tt: usize,
    result: Outcome,
    backdrop: bool,
    pub(crate) tri: map::RenderTri,
    mat: TexturedGouraudPacketMaterial,
}

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    /// A corner is clamped or behind the near plane: the near clipper's.
    Clip,
    Done,
    /// Shaded and ready, but larger than the GPU takes: `split` on the ordinary stack.
    Split,
}

const _: () = assert!(core::mem::size_of::<TriCall>() <= core::mem::size_of::<SplitWork>());

#[inline(always)]
pub(crate) unsafe fn args() -> *mut TriCall {
    scratchpad::ptr_at::<TriCall>(SPLIT_WORK_SCRATCH_OFFSET)
}

/// Hand a decoded fan triangle to the next [`emit`] with [`LOOP_TRI`].
#[inline(always)]
pub(crate) unsafe fn set(tri: &map::RenderTri) {
    core::ptr::copy_nonoverlapping(tri, core::ptr::addr_of_mut!((*args()).tri), 1);
}

/// Emit, or reject for good, the triangle whose corner indices are in `args().tri` and whose
/// corners are in the projection cache. `tt` names a raw map triangle, whose attributes are
/// decoded only once it is known to face the camera. False leaves it to the near clipper.
#[inline(always)]
pub(crate) unsafe fn emit(
    packets: &mut PrimitivePacketArena<'_>,
    m: &Map,
    tt: usize,
    np: &mut usize,
) -> bool {
    #[cfg(feature = "draw-check")]
    let before = check::sampled(true).then(|| check::before(packets, m, tt, np));
    let a = args();
    (*a).packets = (packets as *mut PrimitivePacketArena<'_>).cast();
    (*a).m = m;
    (*a).np = np;
    (*a).tt = tt;
    SplitStack::call::<TriCore>(a.cast());
    let done = (*a).result != Outcome::Clip;
    if (*a).result == Outcome::Split {
        split(a);
    }
    #[cfg(feature = "draw-check")]
    if let Some(want) = before {
        check::after(want, packets, *np, done);
    }
    done
}

/// Quarter the triangle the core shaded. The splitter's own scratchpad work overwrites the
/// arguments, so they are read out here first.
#[inline(never)]
#[optimize(size)]
unsafe fn split(a: *const TriCall) {
    let TriCall {
        packets,
        np,
        backdrop,
        ref tri,
        mat,
        ..
    } = *a;
    let p = tri.idx.map(|i| scratch_get(i as usize));
    push_tri_gpu_split(
        &mut *packets,
        &mut *np,
        p.map(|p| (p.sx, p.sy)),
        tri.uv_words,
        tri.rgb,
        p.map(|p| p.sz as i32),
        backdrop,
        mat,
        0,
    );
}

struct TriCore;

impl scratchpad::StackEntry for TriCore {
    unsafe extern "C" fn enter(context: *mut u8) {
        let call = unsafe { &mut *context.cast::<TriCall>() };
        call.result = unsafe { core_emit(call) };
    }
}

#[inline(always)]
unsafe fn core_emit(a: &mut TriCall) -> Outcome {
    let xy = core::ptr::addr_of!(SCRATCH_XY).cast::<u32>();
    let sz = core::ptr::addr_of!(SCRATCH_Z).cast::<u16>();
    let [ia, ib, ic] = a.tri.idx;
    let (ia, ib, ic) = (ia as usize, ib as usize, ic as usize);
    let (za, zb, zc) = (
        sz.add(ia).read() as i32,
        sz.add(ib).read() as i32,
        sz.add(ic).read() as i32,
    );
    if za < NEAR as i32 || zb < NEAR as i32 || zc < NEAR as i32 {
        return if za | zb | zc == 0 {
            Outcome::Done
        } else {
            Outcome::Clip
        };
    }
    let (va, vb, vc) = (xy.add(ia).read(), xy.add(ib).read(), xy.add(ic).read());
    // Inside the extent box every coordinate is unclamped and the GPU takes the triangle.
    let mut fits = true;
    if quad_bounds::extent_code(va) | quad_bounds::extent_code(vb) | quad_bounds::extent_code(vc)
        != 0
    {
        match off_box(va, vb, vc) {
            OffBox::Hidden => return Outcome::Done,
            OffBox::Clamped => return Outcome::Clip,
            OffBox::Fits => {}
            OffBox::Oversized => fits = false,
        }
    } else if TRAM_CACHE_BUILDING
        && render::tri_outside_band([
            (va as i16, (va >> 16) as i16),
            (vb as i16, (vb >> 16) as i16),
            (vc as i16, (vc >> 16) as i16),
        ])
    {
        return Outcome::Done;
    }
    if fits && !TRAM_CACHE_BUILDING && quad_bounds::tri_outside(va, vb, vc) {
        return Outcome::Done;
    }
    let (ax, ay) = (va as i16 as i32, va as i32 >> 16);
    if CULL
        && (vb as i16 as i32 - ax) * ((vc as i32 >> 16) - ay)
            - (vc as i16 as i32 - ax) * ((vb as i32 >> 16) - ay)
            >= 0
    {
        return Outcome::Done;
    }
    let m = &*a.m;
    let tt = a.tt;
    if tt != LOOP_TRI {
        a.tri.tex = m.tri_tex(tt);
    }
    let tex = a.tri.tex;
    if tex >= m.n_texs || tex >= MAX_TEX_SLOTS {
        return Outcome::Done;
    }
    let slot = &*tex_slot_ptr(tex);
    if !slot.valid() {
        return Outcome::Done;
    }
    if tt != LOOP_TRI {
        a.tri.rgb = m.tri_rgb_words(tt);
        a.tri.uv_words = m.tri_uv_words(tt);
    }
    let backdrop = slot.backdrop;
    if !backdrop && quad_core::needs_light(za.max(zb).max(zc)) {
        quad_core::light(&mut a.tri.rgb, &[va, vb, vc], &[za, zb, zc]);
    }
    let uv = sway_uv3(a.tri.uv_words);
    let mat = emit_packet_of(slot, tex);
    let packets = &mut *a.packets;
    let np = &mut *a.np;
    if !fits {
        a.tri.uv_words = uv;
        a.mat = mat;
        a.backdrop = backdrop;
        return Outcome::Split;
    }
    let otz = world_order_key(ordering::PrimitiveDepths::tri(za, zb, zc), backdrop);
    push_tri_packed_xy(packets, np, [va, vb, vc], uv, a.tri.rgb, mat, otz);
    Outcome::Done
}

#[derive(Clone, Copy)]
enum OffBox {
    Hidden,
    Clamped,
    Fits,
    Oversized,
}

/// A triangle with a corner outside the extent box: the exact tests, in their old order.
#[inline(never)]
#[optimize(size)]
unsafe fn off_box(va: u32, vb: u32, vc: u32) -> OffBox {
    let screen = |v: u32| (v as i16, (v >> 16) as i16);
    let p = [screen(va), screen(vb), screen(vc)];
    if render::tri_outside_band(p) {
        return OffBox::Hidden;
    }
    if [va, vb, vc].iter().any(|&v| quad_bounds::clamped(v)) {
        return OffBox::Clamped;
    }
    if screen_tri_fits_gpu(p) {
        OffBox::Fits
    } else {
        OffBox::Oversized
    }
}

/// `draw-check`: the inlined triangle path this core replaced draws every triangle first, its
/// effects are taken back, and the core must repeat them: result, packet words, table and counts.
#[cfg(feature = "draw-check")]
pub(crate) mod check {
    use super::*;

    #[no_mangle]
    static mut HLPSX_DRAW_CHECKED: u32 = 0;
    #[no_mangle]
    static mut HLPSX_DRAW_QUADS: u32 = 0;
    #[no_mangle]
    static mut HLPSX_DRAW_DIFFERS: u32 = 0;
    #[no_mangle]
    static mut HLPSX_DRAW_PAIRS: u32 = 0;

    static mut CALLS: u32 = 0;

    /// Walking the table for every primitive would starve the routes: one in 13, and every
    /// triangle that leaves the extent box, where the rare branches are.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn sampled(tri: bool) -> bool {
        CALLS += 1;
        let xy = core::ptr::addr_of!(SCRATCH_XY).cast::<u32>();
        let far = |i: u16| quad_bounds::extent_code(xy.add(i as usize).read()) != 0;
        CALLS % 13 == 0 || (tri && (*args()).tri.idx.iter().any(|&i| far(i)))
    }

    #[derive(Clone, Copy, PartialEq)]
    pub(crate) struct Drawn {
        from: u32,
        done: bool,
        count: usize,
        hash: u32,
        tram: (usize, usize, bool),
        budget: (u16, u16, u8),
    }

    unsafe fn ot() -> *mut u32 {
        (world_ot() as *mut OrderingTable<OT_LEN>).cast()
    }

    /// The address the arena's next packet takes, asked of a copy; 0 when it is full.
    unsafe fn next_slot(packets: &PrimitivePacketArena<'_>) -> u32 {
        let mut copy = core::mem::ManuallyDrop::new(core::ptr::read(packets));
        copy.reuse_packet::<QuadTexturedGouraud>()
            .map_or(0, |slot| core::ptr::from_mut(slot) as u32 & 0x00ff_ffff)
    }

    /// Hash what the table links from slot `from` on, and with `undo` unlink it. A packet
    /// points at the head it was added before, so past the new packets lies the old table.
    #[inline(never)]
    #[optimize(size)]
    unsafe fn drawn(
        packets: &PrimitivePacketArena<'_>,
        from: u32,
        undo: bool,
        count: usize,
        done: bool,
    ) -> Drawn {
        let to = next_slot(packets);
        // Slots go up or down, frame by frame.
        let new = |at: u32| (from <= at && at < to) || (to < at && at <= from);
        let mut hash = 0x811c_9dc5u32;
        let mut mix = |w: u32| hash = (hash ^ w).wrapping_mul(0x0100_0193).rotate_left(5);
        let mut z = 0;
        while z < OT_LEN {
            let head = ot().add(z);
            let first = head.read() & 0x00ff_ffff;
            let mut at = first;
            while new(at) {
                mix(z as u32);
                mix(at);
                let p = (0x8000_0000 | at) as *const u32;
                let words = (p.read() >> 24) as usize;
                for i in 0..=words {
                    mix(p.add(i).read());
                }
                at = p.read() & 0x00ff_ffff;
            }
            if undo && at != first {
                head.write(head.read() & 0xff00_0000 | at);
            }
            z += 1;
        }
        mix(packets.remaining() as u32);
        Drawn {
            from,
            done,
            count,
            hash,
            tram: (TRAM_TRI_COUNT, TRAM_QUAD_COUNT, TRAM_CACHE_OVERFLOW),
            budget: (
                WORLD_AFFINE_EXTRA_BUDGET_LEFT as u16,
                WORLD_CLASSIC_SOFT_ROUTES_LEFT as u16,
                WORLD_BAND_STATE as u8,
            ),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn before(
        packets: &mut PrimitivePacketArena<'_>,
        m: &Map,
        tt: usize,
        np: &mut usize,
    ) -> Drawn {
        let from = next_slot(packets);
        let arena = core::ptr::read(packets);
        let (count, tris, quads, over) =
            (*np, TRAM_TRI_COUNT, TRAM_QUAD_COUNT, TRAM_CACHE_OVERFLOW);
        let mut tri = (*args()).tri;
        let [a, b, c] = tri.idx;
        let (pa, pb, pc) = (
            scratch_get(a as usize),
            scratch_get(b as usize),
            scratch_get(c as usize),
        );
        if tt != LOOP_TRI {
            tri = m.render_tri(tt, cached_world_uv_words(m, tt));
        }
        let done = emit_proj_fast_tri(packets, m, &tri, pa, pb, pc, np);
        let result = drawn(packets, from, true, *np, done);
        core::ptr::write(packets, arena);
        *np = count;
        (TRAM_TRI_COUNT, TRAM_QUAD_COUNT, TRAM_CACHE_OVERFLOW) = (tris, quads, over);
        // The old path's split ran over the arguments.
        (*args()).tri = tri;
        result
    }

    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn after(
        want: Drawn,
        packets: &PrimitivePacketArena<'_>,
        count: usize,
        done: bool,
    ) {
        HLPSX_DRAW_CHECKED += 1;
        if drawn(packets, want.from, false, count, done) != want {
            HLPSX_DRAW_DIFFERS += 1;
        }
    }

    /// A patch the quad core settled without the fallback: the fallback draws
    /// first, its effects are taken back, and `fast` must repeat them. Every such patch.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn patch_pair(cx: *const QuadCtx, slow: impl FnOnce(), fast: impl FnOnce()) {
        let c = &*cx;
        let from = next_slot(&*c.packets);
        let arena = core::ptr::read(c.packets);
        let (nq, np) = (*c.nq, *c.np);
        slow();
        let want = (drawn(&*c.packets, from, true, *c.np, true), *c.nq);
        core::ptr::write(c.packets, arena);
        (*c.nq, *c.np) = (nq, np);
        fast();
        HLPSX_DRAW_PAIRS += 1;
        if (drawn(&*c.packets, from, false, *c.np, true), *c.nq) != want {
            HLPSX_DRAW_DIFFERS += 1;
        }
    }

    pub(crate) struct QuadBefore {
        from: u32,
        arena: PrimitivePacketArena<'static>,
        count: usize,
        tris: usize,
        flags: Option<[u16; 2]>,
        reasons: (bool, bool),
        native: u32,
    }

    unsafe fn patch_flags(m: &Map, first: usize) -> Option<[u16; 2]> {
        (first != usize::MAX).then(|| {
            let words = m.patch_words(first).0;
            [words[0] as u16, words[1] as u16]
        })
    }

    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn quad_before(cx: *const QuadCtx, first: usize) -> Option<QuadBefore> {
        if !sampled(false) {
            return None;
        }
        Some(QuadBefore {
            from: next_slot(&*(*cx).packets),
            arena: core::ptr::read((*cx).packets),
            count: *(*cx).nq,
            tris: *(*cx).np,
            flags: patch_flags(&*(*cx).m, first),
            native: WORLD_AFFINE_NATIVE_GT4,
            reasons: (WORLD_QUAD_NEEDS_SOFT_SPLIT, WORLD_QUAD_DEPTH_SPLIT),
        })
    }

    /// The core settled the quad: take it back, draw it through the general path and compare.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) unsafe fn quad_after(
        before: Option<QuadBefore>,
        cx: *const QuadCtx,
        first: usize,
        given: &[map::PackedLoopVert; 4],
        done: bool,
    ) {
        let Some(before) = before else {
            return;
        };
        let c = &*cx;
        let m = &*c.m;
        let effects = |undo| {
            (
                drawn(&*c.packets, before.from, undo, *c.nq, true),
                *c.np,
                patch_flags(m, first),
                WORLD_AFFINE_NATIVE_GT4,
                (WORLD_QUAD_NEEDS_SOFT_SPLIT, WORLD_QUAD_DEPTH_SPLIT),
            )
        };
        let got = effects(true);
        core::ptr::write(c.packets, before.arena);
        (*c.nq, *c.np) = (before.count, before.tris);
        WORLD_AFFINE_NATIVE_GT4 = before.native;
        (WORLD_QUAD_NEEDS_SOFT_SPLIT, WORLD_QUAD_DEPTH_SPLIT) = before.reasons;
        let (mut corners, mut blocked) = (*given, 0);
        if let Some(flags) = before.flags {
            m.set_patch_subdiv_active(first, flags[0] & 0x8000 != 0);
            m.set_patch_undecided(first, flags[1] & 0x8000 != 0);
            blocked = m.patch_corners(first, &mut corners);
        }
        let drew = try_emit_quad_ctx(cx, &corners, blocked, first);
        HLPSX_DRAW_QUADS += 1;
        if drew != done || effects(false) != got {
            HLPSX_DRAW_DIFFERS += 1;
        }
    }
}
