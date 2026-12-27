// SPDX-License-Identifier: GPL-2.0-or-later
//
// Modified for HL-PSX by Emanuele Bonura, 2025-2026.
//
//! Player physics on the BSP clip hull: hull traces, a multi-plane slide
//! move, walking, swimming and ladders. The clip hull (`hull1`) is the BSP
//! pre-expanded by the player box, so we trace the player ORIGIN as a point.
//!
//! All world units are i32; plane normals are i16 in 1.3.12 (x4096); fractions
//! along a move are Q0.12 (4096 = full). No floats (no FPU on the PS1).

use psx_gte::math::Mat3I16;
use psx_math::{int32::isqrt_i32, sincos};

use crate::map::Map;
use crate::player_rules;

const SOLID: i16 = -2; // CONTENTS_SOLID
const GROUND_NY: i32 = 2867; // floor if plane normal Y > ~0.7 (×4096)
/// Floors with a normal up-component at or below this (about 0.75) are the steep walkable ones.
const STEEP_FLOOR_NY: i16 = 3072;
/// Q12 up-component of the floor plane the player last stood on (4096 = flat).
static mut FLOOR_NY: i16 = 4096;

// Movement constants are HL values converted to per-tick units at the 20 Hz
// sim (X u/s = X/20 u/tick; accelerations scale by dt = 0.05 twice).
//
// sv_gravity 800 u/s^2 -> dv = 800*0.05 = 40 u/s = 2 u/tick per tick. Half is
// applied before the movement sweep and half after it. Keep it in Q6 so
// trigger_gravity scales and jump-launch fractions survive without floats.
const GRAVITY_Q6: i32 = 2 * 64;

// trigger_gravity zones scale gravity (q12; 4096 = normal). Sticky until the
// next zone or map load, matching GoldSrc's sv_gravity behaviour.
static mut GRAVITY_SCALE: i32 = 4096;
/// pev->friction while the player touches a func_friction volume, Q12; the
/// engine restores 1.0 each tick and the touch scan lowers it again.
static mut FRICTION_SCALE: i32 = 4096;

#[optimize(size)]
pub fn set_friction_scale(scale_q12: i32) {
    unsafe { FRICTION_SCALE = scale_q12.clamp(0, 4096 * 4) };
}

#[optimize(size)]
pub fn set_gravity_scale(scale_q12: i32) {
    unsafe { GRAVITY_SCALE = scale_q12.clamp(0, 4096 * 4) };
}

#[optimize(size)]
/// The player's gravity multiplier (pev->gravity), Q12.
pub fn gravity_scale() -> i32 {
    unsafe { GRAVITY_SCALE }
}

// GoldSrc basevelocity from trigger_push fields or a conveyor, in
// Q6 units per tick. Dry movement consumes vertical pushes as gravity.
static mut BASE_VELOCITY: [i32; 3] = [0; 3];

#[inline(always)]
pub fn base_velocity() -> [i32; 3] {
    unsafe { BASE_VELOCITY }
}

#[inline(always)]
pub fn set_base_velocity(base: [i32; 3]) {
    unsafe { BASE_VELOCITY = base };
}

// Long jump module: jumping while moving adds a strong horizontal boost
// (the Xen crossings need it). Persists for the session once picked up.
static mut LONGJUMP: bool = false;

#[optimize(size)]
pub fn set_longjump(on: bool) {
    unsafe { LONGJUMP = on };
}

#[optimize(size)]
#[inline]
fn gravity_step_q6() -> i32 {
    unsafe { (GRAVITY_Q6 * GRAVITY_SCALE) >> 12 }
}
// sqrt(2*800*45)/20 in Q6. The launch subtracts one half-gravity step before
// the first movement sweep, yielding a 12.416-unit launch displacement.
const JUMP_Q6: i32 = 859;
const STOP_SPEED: i32 = 5; // sv_stopspeed 100 u/s (friction floor)
                           // Air acceleration caps the wish speed at 30 u/s = 1.5 u/tick. Keep the half-unit:
                           // rounding this to two materially over-accelerates repeated air-control ticks.
const AIR_WISH_CAP_Q6: i32 = 96;
// Long jump module: sqrt(2*800*56) = 299 u/s up; the 560 u/s forward launch
// lives in player_rules::longjump_velocity.
const LONGJUMP_UP_Q6: i32 = 958;
// The ground check traces the player origin exactly two units down after
// movement.  This is deliberately much shorter than the separate 18-unit
// stair settle: an eight-unit probe snapped the ascending c1a1d player onto
// hanging crate 1 five ticks before the reference.
const GROUND_PROBE_DOWN: i32 = 2;
const MAX_CLIP_PLANES: usize = 5;

/// Q14 plane projection in Q27.5. Keeping five fractional bits here lets the
/// existing `i32` cooked distance preserve GoldSrc's 1/32-unit trace epsilon.
#[inline(always)]
fn dot_q5(n: [i16; 3], p: [i32; 3]) -> i32 {
    ((n[0] as i32 * p[0]) + (n[1] as i32 * p[1]) + (n[2] as i32 * p[2]))
        >> (crate::map::PLANE_NORMAL_FRAC_BITS - 5)
}

/// Exact wrapped equivalent of `(4096 * p) >> 12`, expressed as shifts so a
/// tagged positive axial plane never pays for the R3000's MULT/MFLO pair.
/// Keeping both shifts matters for out-of-range i32 inputs: returning `p`
/// directly would change the existing release-mode wrapping semantics.
#[inline(always)]
fn axial_dot_q5(p: i32) -> i32 {
    p.wrapping_shl(12) >> 7
}

#[inline(always)]
fn plane_delta(cn: &crate::map::ClipNode, p: [i32; 3]) -> i32 {
    let projection = if cn.axis == 0 {
        dot_q5(cn.n, p)
    } else {
        // `axis` comes directly from a two-bit tag, so the non-zero values are
        // exactly 1..=3. Avoid a switch/jump table in every tagged node visit.
        let coord = unsafe { *p.get_unchecked(cn.axis as usize - 1) };
        axial_dot_q5(coord)
    };
    projection.wrapping_sub(cn.dist_q5)
}

/// Materialize a tagged axial normal only when a full trace actually impacts.
/// Point-content and LOS walks never need to fetch or construct one.
#[inline(always)]
fn plane_normal(cn: &crate::map::ClipNode) -> [i32; 3] {
    match cn.axis {
        1 => [4096, 0, 0],
        2 => [0, 4096, 0],
        3 => [0, 0, 4096],
        _ => plane_normal_q12(cn.n),
    }
}

/// Recover the exact legacy Q12 impact normal from a compatible Q14 plane.
/// Plane-side walks never pay this conversion; it runs only when a trace hits.
#[inline(always)]
fn plane_normal_q12(n: [i16; 3]) -> [i32; 3] {
    #[inline(always)]
    fn component(value: i16) -> i32 {
        let value = value as i32;
        if value < 0 {
            -((-value) >> (crate::map::PLANE_NORMAL_FRAC_BITS - 12))
        } else {
            value >> (crate::map::PLANE_NORMAL_FRAC_BITS - 12)
        }
    }
    [component(n[0]), component(n[1]), component(n[2])]
}

struct Trace {
    frac: i32,        // Q0.12 along the move (4096 = reached end)
    normal: [i32; 3], // hit plane normal (×4096)
    allsolid: bool,
    startsolid: bool,
    mover: i32, // ent id of the mover hit (-1 = static world)
}

/// Exact active-player-hull result used only by the deep deterministic trace.
/// Keeping the BSP and mover result together lets a replay distinguish a bad
/// crouch hull from a stale brush mover without changing shipping telemetry.
#[cfg(feature = "deep-reference-trace")]
#[derive(Clone, Copy)]
pub struct PlayerHullProbe {
    pub frac: i32,
    pub normal: [i32; 3],
    pub startsolid: bool,
    pub mover: i32,
}

/// Deep-reference snapshot of the flat versus raised walk paths.
/// This type and every producer/consumer disappear from shipping builds.
#[cfg(feature = "deep-reference-trace")]
#[derive(Clone, Copy)]
pub struct PlayerStepProbe {
    pub head: i32,
    pub move_delta: [i32; 3],
    pub direct_frac: i32,
    pub direct_normal: [i32; 3],
    pub flat_pos: [i32; 3],
    pub up_frac: i32,
    pub up_startsolid: bool,
    pub up_pos: [i32; 3],
    pub raised_direct_frac: i32,
    pub raised_direct_normal: [i32; 3],
    pub raised_pos: [i32; 3],
    pub down_frac: i32,
    pub down_startsolid: bool,
    pub down_normal: [i32; 3],
    pub step_pos: [i32; 3],
    pub landed: bool,
    pub chose_step: bool,
}

#[cfg(feature = "deep-reference-trace")]
static mut PLAYER_STEP_TICK: u32 = 0;
#[cfg(feature = "deep-reference-trace")]
static mut PLAYER_SLIDE_CALL: u8 = 0;

#[cfg(feature = "deep-reference-trace")]
#[inline(always)]
pub fn set_player_step_tick(map_tick: u32) {
    unsafe {
        PLAYER_STEP_TICK = map_tick;
        PLAYER_SLIDE_CALL = 0;
    }
}

#[cfg(feature = "deep-reference-trace")]
#[inline(always)]
fn next_player_slide_call() -> u8 {
    unsafe {
        let call = PLAYER_SLIDE_CALL;
        PLAYER_SLIDE_CALL = PLAYER_SLIDE_CALL.wrapping_add(1);
        call
    }
}

/// Public, allocation-free result for gameplay ray casts.
#[derive(Clone, Copy)]
pub struct RayHit {
    /// Q0.12 fraction along the segment.
    pub frac: i32,
    /// World-space impact point.
    pub pos: [i32; 3],
    /// Impact plane normal in Q0.12.
    pub normal: [i32; 3],
    /// Ent id of the brush entity hit, or -1 for static world.
    pub mover: i32,
}

#[optimize(size)]
/// True when `p` is inside the clip tree rooted at `head` (a shaped brush
/// trigger's hull-1 volume; the brush-trigger overlap test).
pub fn inside_clip_hull(map: &Map, head: i16, p: [i32; 3]) -> bool {
    point_contents(map, head, p) == SOLID
}

#[path = "../../shared/trace_depth.rs"]
mod trace_depth;
/// Longest descent any trace walk follows before it gives up and fails open; the cook refuses a
/// map whose trees are deeper (shared/trace_depth.rs).
pub const MAX_TRACE_DEPTH: u8 = trace_depth::MAX_TRACE_DEPTH;

/// Where a sub-segment crosses a plane, from the signed distances (Q5) of its
/// endpoints, as a Q12 fraction. `bias` is the back-off applied to the start
/// distance (1 for the clip hull, 0 for the render tree).
#[inline(always)]
fn crossing_frac(t1: i32, t2: i32, bias: i32) -> i32 {
    let denom = t1.wrapping_sub(t2);
    if denom == 0 {
        return 0;
    }
    let nudged = if t1 < 0 {
        t1.wrapping_add(bias)
    } else {
        t1.wrapping_sub(bias)
    };
    nudged.wrapping_mul(4096).wrapping_div(denom).clamp(0, 4096)
}

/// `a + ((b - a) * f) >> 12` on every axis.
#[inline(always)]
fn lerp_q12(a: [i32; 3], b: [i32; 3], f: i32) -> [i32; 3] {
    [
        a[0] + (((b[0] - a[0]) * f) >> 12),
        a[1] + (((b[1] - a[1]) * f) >> 12),
        a[2] + (((b[2] - a[2]) * f) >> 12),
    ]
}

#[inline(always)]
fn negated(n: [i32; 3]) -> [i32; 3] {
    [-n[0], -n[1], -n[2]]
}

#[optimize(size)]
fn point_contents(map: &Map, mut num: i16, p: [i32; 3]) -> i16 {
    let mut steps = 0u16;
    while steps <= 256 {
        if num < 0 {
            return num;
        }
        if num as usize >= map.n_clip {
            return -1;
        }
        let cn = map.clipnode(num as usize);
        num = if plane_delta(&cn, p) >= 0 {
            cn.c0
        } else {
            cn.c1
        };
        steps += 1;
    }
    -1
}

/// Levels a trace walk can hold open: a level is pushed only on the way down, each
/// child one deeper than its parent, and no walk goes past `MAX_TRACE_DEPTH`.
const TRACE_LEVELS: usize = MAX_TRACE_DEPTH as usize + 1;

/// A level flag: the end point rests on the plane with solid behind it, so once the
/// near side is walked the level reports contact one step short of the end.
const LEVEL_ON_PLANE: u8 = 1;
/// A level flag: the segment starts behind the plane (near is the back child).
const LEVEL_BACK_START: u8 = 2;

/// A level of a trace walk waiting for its near half to be walked. Its far child is
/// read again from `node` and the level's own end is the end its parent handed it:
/// the crossing point of the open split below it, or the walk's end (`level_end`).
#[derive(Clone, Copy)]
struct Level {
    /// The level's node (clipnode or hull-0 node): its plane is the impact plane.
    node: u16,
    /// The level's depth.
    depth: u8,
    /// `LEVEL_ON_PLANE`, `LEVEL_BACK_START`.
    flags: u8,
    /// On the plane: the level's start fraction. Split: the crossing fraction (Q12).
    f: i16,
    /// Split: the crossing point, where the far half starts.
    mid: [i32; 3],
}

/// The end fraction and point of the level `open` levels up: the crossing point of
/// the nearest split below it, or `(end_f, end)` when there is none.
#[inline(always)]
fn level_end(
    levels: &[core::mem::MaybeUninit<Level>],
    mut open: usize,
    end_f: i32,
    end: [i32; 3],
) -> (i32, [i32; 3]) {
    while open > 0 {
        open -= 1;
        // SAFETY: every slot below the open count was written when it was pushed.
        let lv = unsafe { levels.get_unchecked(open).assume_init_ref() };
        if lv.flags & LEVEL_ON_PLANE == 0 {
            return (lv.f as i32, lv.mid);
        }
    }
    (end_f, end)
}

/// Push `lv` as open level `open`.
#[inline(always)]
fn push_level(levels: &mut [core::mem::MaybeUninit<Level>], open: &mut usize, lv: Level) {
    // SAFETY: levels are pushed at strictly increasing depths no deeper than
    // `MAX_TRACE_DEPTH`, so `open` stays below `TRACE_LEVELS`.
    unsafe { levels.get_unchecked_mut(*open) }.write(lv);
    *open += 1;
}

#[optimize(size)]
/// The clip-hull trace (SV_RecursiveHullCheck), walked with its open levels in a
/// fixed array instead of the call stack. A level that splits the segment walks
/// its near half first and stays open; a level that ends the trace (contact, or
/// solid on both sides) ends the whole query, and one that fails open hands back
/// to the nearest open level, exactly where the recursive call it replaces
/// returned `false`. Every result is the recursion's; the stack the walk takes no
/// longer grows with the tree's depth (a trace under a nine-hop trigger chain
/// nested both recursions).
fn recurse(map: &Map, head: i16, start: [i32; 3], end: [i32; 3], tr: &mut Trace) {
    let mut levels = [const { core::mem::MaybeUninit::<Level>::uninit() }; TRACE_LEVELS];
    let mut open = 0usize;
    let (mut num, mut depth) = (head, 0u8);
    let (mut p1f, mut p2f, mut p1, mut p2) = (0i32, 4096i32, start, end);
    loop {
        // Walk down from `num` until the level fails open.
        loop {
            if depth > MAX_TRACE_DEPTH {
                break;
            }
            if num < 0 {
                if num == SOLID {
                    tr.startsolid = true;
                } else {
                    tr.allsolid = false;
                }
                break;
            }
            if num as usize >= map.n_clip {
                tr.allsolid = false;
                break;
            }
            let cn = map.clipnode(num as usize);
            let t1 = plane_delta(&cn, p1);
            let t2 = plane_delta(&cn, p2);
            let back_start = t1 < 0;
            let (near, far) = if back_start {
                (cn.c1, cn.c0)
            } else {
                (cn.c0, cn.c1)
            };
            let side = if back_start { LEVEL_BACK_START } else { 0 };

            // An end point resting exactly on the plane, with solid just behind
            // it, counts as contact one step short of the end.
            if t2 == 0 && t1 != 0 && point_contents(map, far, p2) == SOLID {
                push_level(
                    &mut levels,
                    &mut open,
                    Level {
                        node: num as u16,
                        depth,
                        flags: LEVEL_ON_PLANE | side,
                        f: p1f as i16,
                        mid: p1,
                    },
                );
                num = near;
                depth += 1;
                continue;
            }

            if (t1 >= 0) == (t2 >= 0) {
                num = near;
                depth += 1;
                continue;
            }

            let f = crossing_frac(t1, t2, 1);
            let midf = p1f + (((p2f - p1f) * f) >> 12);
            let mid = lerp_q12(p1, p2, f);
            push_level(
                &mut levels,
                &mut open,
                Level {
                    node: num as u16,
                    depth,
                    flags: side,
                    f: midf as i16,
                    mid,
                },
            );
            num = near;
            p2f = midf;
            p2 = mid;
            depth += 1;
        }
        // The walk failed open: resume the nearest open level after its near half.
        if open == 0 {
            return;
        }
        open -= 1;
        // SAFETY: every slot below `open + 1` was written when it was pushed.
        let lv = unsafe { levels.get_unchecked(open).assume_init_read() };
        let cn = map.clipnode(lv.node as usize);
        let back_start = lv.flags & LEVEL_BACK_START != 0;
        let (level_f, level_end) = level_end(&levels, open, 4096, end);
        if lv.flags & LEVEL_ON_PLANE != 0 {
            let n = plane_normal(&cn);
            tr.normal = if back_start { negated(n) } else { n };
            tr.frac = (level_f - 1).max(lv.f as i32);
            tr.allsolid = false;
            return;
        }
        let far = if back_start { cn.c0 } else { cn.c1 };
        if point_contents(map, far, lv.mid) != SOLID {
            // Continue with the far half of the segment.
            num = far;
            p1f = lv.f as i32;
            p2f = level_f;
            p1 = lv.mid;
            p2 = level_end;
            depth = lv.depth + 1;
            continue;
        }
        if tr.allsolid {
            // Still all solid at the far side: the whole query is over.
            return;
        }
        let n = plane_normal(&cn);
        tr.normal = if back_start { negated(n) } else { n };
        tr.frac = lv.f as i32;
        return;
    }
}

#[optimize(size)]
#[inline(never)]
fn trace(map: &Map, head: i32, p1: [i32; 3], p2: [i32; 3]) -> Trace {
    let mut tr = Trace {
        frac: 4096,
        normal: [0; 3],
        allsolid: true,
        startsolid: false,
        mover: -1,
    };
    recurse(map, head as i16, p1, p2, &mut tr);
    tr
}

#[optimize(size)]
/// Hull 0 is the render BSP node tree, not the pre-expanded clipnode tree used
/// by hulls 1/3. Point rays walk it with node children ending in BSP leaves
/// (leaf 0 is solid). Its open levels are kept in a fixed array, as `recurse`.
fn recurse_node_trace(
    map: &Map,
    head: i32,
    depth0: u8,
    start: [i32; 3],
    end: [i32; 3],
    tr: &mut Trace,
) {
    let mut levels = [const { core::mem::MaybeUninit::<Level>::uninit() }; TRACE_LEVELS];
    let mut open = 0usize;
    let (mut num, mut depth) = (head, depth0);
    let (mut p1f, mut p2f, mut p1, mut p2) = (0i32, 4096i32, start, end);
    loop {
        // Walk down from `num` until the level fails open.
        loop {
            if depth > MAX_TRACE_DEPTH {
                break;
            }
            if num < 0 {
                if num == -1 {
                    tr.startsolid = true;
                } else {
                    tr.allsolid = false;
                }
                break;
            }
            if num as usize >= map.n_nodes {
                tr.allsolid = false;
                break;
            }
            let (t1, t2, c0, c1) = map.node_segment_q5(num as usize, p1, p2);
            let back_start = t1 < 0;
            let near = if back_start { c1 } else { c0 };
            if (t1 >= 0) == (t2 >= 0) {
                num = near;
                depth += 1;
                continue;
            }

            let f = crossing_frac(t1, t2, 0);
            let midf = p1f + (((p2f - p1f) * f) >> 12);
            let mid = lerp_q12(p1, p2, f);
            push_level(
                &mut levels,
                &mut open,
                Level {
                    node: num as u16,
                    depth,
                    flags: if back_start { LEVEL_BACK_START } else { 0 },
                    f: midf as i16,
                    mid,
                },
            );
            num = near;
            p2f = midf;
            p2 = mid;
            depth += 1;
        }
        // The walk failed open: resume the nearest open level after its near half.
        if open == 0 {
            return;
        }
        open -= 1;
        // SAFETY: every slot below `open + 1` was written when it was pushed.
        let lv = unsafe { levels.get_unchecked(open).assume_init_read() };
        let nd = map.node_inline(lv.node as usize);
        let back_start = lv.flags & LEVEL_BACK_START != 0;
        let far = if back_start { nd.c0 } else { nd.c1 };
        if !node_point_solid_from(map, far, lv.mid) {
            // The far half, as `recurse`.
            let (level_f, level_end) = level_end(&levels, open, 4096, end);
            num = far;
            p1f = lv.f as i32;
            p2f = level_f;
            p1 = lv.mid;
            p2 = level_end;
            depth = lv.depth + 1;
            continue;
        }
        if tr.allsolid {
            return;
        }
        let n = plane_normal_q12(nd.n);
        tr.normal = if back_start { negated(n) } else { n };
        tr.frac = lv.f as i32;
        return;
    }
}

#[inline(always)]
fn trace_nodes(map: &Map, head: i32, p1: [i32; 3], p2: [i32; 3]) -> Trace {
    trace_nodes_at(map, WorldStart { head, depth: 0 }, p1, p2)
}

/// Where a render-node walk may begin for every segment inside one box: the deepest node the
/// walk from `head` reaches before the box straddles a plane, with the depth it reaches it at.
/// From there a walk takes exactly the steps the walk from the root would (above it every
/// segment in the box lies wholly on the side the root walk descends), so the results agree.
#[derive(Clone, Copy)]
pub struct WorldStart {
    head: i32,
    depth: u8,
}

impl WorldStart {
    /// The world tree's root: the walk every plain trace takes.
    pub const ROOT: WorldStart = WorldStart { head: 0, depth: 0 };

    /// A brush entity's own tree, for segments in its space.
    pub const fn brush(head0: u16) -> WorldStart {
        WorldStart {
            head: head0 as i32,
            depth: 0,
        }
    }

    /// How many nodes below the root the walk begins (read by the host trace tests).
    #[allow(dead_code)]
    pub fn depth(self) -> u8 {
        self.depth
    }
}

/// The [`WorldStart`] of the world tree for segments inside `low..=high` (inclusive). The box
/// stays root-based when a corner's plane product could leave i32 (|coordinate| > 16000).
#[optimize(size)]
pub fn world_start_for_box(map: &Map, low: [i32; 3], high: [i32; 3]) -> WorldStart {
    let mut at = WorldStart { head: 0, depth: 0 };
    if map.n_nodes == 0 || (0..3).any(|k| low[k] < -16000 || high[k] > 16000 || low[k] > high[k]) {
        return at;
    }
    while at.depth < MAX_TRACE_DEPTH && at.head >= 0 && (at.head as usize) < map.n_nodes {
        let (tmin, tmax, c0, c1) = map.node_box_q5(at.head as usize, low, high);
        let next = if tmin >= 0 {
            c0
        } else if tmax < 0 {
            c1
        } else {
            break;
        };
        // An open leaf gives trace_nodes_at's empty trace. A solid leaf
        // must still enter the walk so it can report startsolid.
        if next == -1 {
            break;
        }
        at = WorldStart {
            head: next,
            depth: at.depth + 1,
        };
    }
    at
}

/// One shard's remembered world-walk start. A 32 × 64 × 32 cell and a wider
/// downward margin follow a falling shard without including distant walls.
/// A shard moves a few units a tick, so its next segment
/// usually begins in the same cell and reuses the start; a segment from another cell recomputes
/// it, and a segment that leaves its cell's box starts at the root. The start depends only on the
/// map and the cell, so the memo stays exact until the map changes: the owner empties it then.
#[derive(Clone, Copy)]
pub struct CellStart {
    /// Cell x, y, z as 8-bit two's complement in bits 0..24, the start's depth in bits 24..31;
    /// `u32::MAX` (bit 31) when empty.
    key: u32,
    head: i32,
}

impl CellStart {
    pub const EMPTY: CellStart = CellStart {
        key: u32::MAX,
        head: 0,
    };

    /// The start for the segment `p1..p2` (root when it does not fit its cell's box).
    #[optimize(size)]
    pub fn start_for(&mut self, map: &Map, p1: [i32; 3], p2: [i32; 3]) -> WorldStart {
        let cell = [p1[0] >> 5, p1[1] >> 6, p1[2] >> 5];
        let low = [(cell[0] << 5) - 2, (cell[1] << 6) - 32, (cell[2] << 5) - 2];
        let high = [low[0] + 35, low[1] + 111, low[2] + 35];
        let mut packed = 0u32;
        let mut fits = true;
        for k in 0..3 {
            if p2[k] < low[k] || p2[k] > high[k] {
                return WorldStart { head: 0, depth: 0 };
            }
            fits &= (-128..128).contains(&cell[k]);
            packed |= (cell[k] as u32 & 0xff) << (8 * k);
        }
        if fits && self.key != u32::MAX && self.key & 0x00ff_ffff == packed {
            return WorldStart {
                head: self.head,
                depth: (self.key >> 24) as u8,
            };
        }
        let start = world_start_for_box(map, low, high);
        if fits {
            self.key = packed | (start.depth as u32) << 24;
            self.head = start.head;
        }
        start
    }
}

#[optimize(size)]
#[inline(never)]
fn trace_nodes_at(map: &Map, start: WorldStart, p1: [i32; 3], p2: [i32; 3]) -> Trace {
    let head = start.head;
    let mut tr = Trace {
        frac: 4096,
        normal: [0; 3],
        allsolid: true,
        startsolid: false,
        mover: -1,
    };
    if map.n_nodes == 0 || head < 0 {
        tr.allsolid = false;
        return tr;
    }
    recurse_node_trace(map, head, start.depth, p1, p2, &mut tr);
    tr
}

/// Minimal state for a segment-visibility trace. LOS callers only ask whether
/// the segment was blocked; carrying Q12 fractions, impact normals, and mover
/// ids through every recursive split made their many AI probes pay for a full
/// gameplay ray cast.
struct ClearTrace {
    startsolid: bool,
}

#[optimize(size)]
/// Boolean twin of `recurse`. The split side, epsilon, midpoint rounding, bad
/// data guards, and start-solid convention intentionally match it exactly, and it
/// keeps its open levels the same way. `true` when the segment is blocked, `false`
/// when every level failed open.
fn recurse_clear(
    map: &Map,
    head: i16,
    start: [i32; 3],
    end: [i32; 3],
    tr: &mut ClearTrace,
) -> bool {
    let mut levels = [const { core::mem::MaybeUninit::<Level>::uninit() }; TRACE_LEVELS];
    let mut open = 0usize;
    let (mut num, mut depth, mut p1, mut p2) = (head, 0u8, start, end);
    loop {
        // Walk down from `num` until the level fails open.
        loop {
            if depth > MAX_TRACE_DEPTH {
                break;
            }
            if num < 0 {
                if num == SOLID {
                    tr.startsolid = true;
                }
                break;
            }
            if num as usize >= map.n_clip {
                break;
            }
            let cn = map.clipnode(num as usize);
            let t1 = plane_delta(&cn, p1);
            let t2 = plane_delta(&cn, p2);
            let back_start = t1 < 0;
            let (near, far) = if back_start {
                (cn.c1, cn.c0)
            } else {
                (cn.c0, cn.c1)
            };
            let side = if back_start { LEVEL_BACK_START } else { 0 };

            // End point exactly on the plane with solid behind it: blocked once
            // the near side has been walked (it may still flag a solid start).
            if t2 == 0 && t1 != 0 && point_contents(map, far, p2) == SOLID {
                push_level(
                    &mut levels,
                    &mut open,
                    Level {
                        node: num as u16,
                        depth,
                        flags: LEVEL_ON_PLANE | side,
                        f: 0,
                        mid: p1,
                    },
                );
                num = near;
                depth += 1;
                continue;
            }

            if (t1 >= 0) == (t2 >= 0) {
                num = near;
                depth += 1;
                continue;
            }

            let f = crossing_frac(t1, t2, 1);
            let mid = lerp_q12(p1, p2, f);
            push_level(
                &mut levels,
                &mut open,
                Level {
                    node: num as u16,
                    depth,
                    flags: side,
                    f: 0,
                    mid,
                },
            );
            num = near;
            p2 = mid;
            depth += 1;
        }
        // The walk failed open: resume the nearest open level after its near half.
        if open == 0 {
            return false;
        }
        open -= 1;
        // SAFETY: every slot below `open + 1` was written when it was pushed.
        let lv = unsafe { levels.get_unchecked(open).assume_init_read() };
        if lv.flags & LEVEL_ON_PLANE != 0 {
            return true;
        }
        let cn = map.clipnode(lv.node as usize);
        let far = if lv.flags & LEVEL_BACK_START != 0 {
            cn.c0
        } else {
            cn.c1
        };
        if point_contents(map, far, lv.mid) == SOLID {
            return true;
        }
        // Continue with the far half of the segment.
        num = far;
        p1 = lv.mid;
        p2 = level_end(&levels, open, 0, end).1;
        depth = lv.depth + 1;
    }
}

#[optimize(size)]
#[inline(never)]
fn trace_clear(map: &Map, head: i32, p1: [i32; 3], p2: [i32; 3]) -> bool {
    let mut tr = ClearTrace { startsolid: false };
    let blocked = recurse_clear(map, head as i16, p1, p2, &mut tr);
    tr.startsolid || !blocked
}

/// A moving/brush collider: a submodel clip hull at a world offset, optionally
/// rotated about that offset (the tram: its verts/hull are entity-local, so
/// `off` is both its world position and its rotation pivot).
#[derive(Clone, Copy)]
pub struct Mover {
    // Hull-1 (standing) clipnode root in bits 0..15; the crouch hull-3 root of
    // the same submodel (GoldSrc ducks against the model's own hull 3, so a
    // crouched player fits holes that the standing hull cannot) in bits 16..30,
    // 0 when the cooker had none. Packed so the RAM-hot layout does not grow.
    pub head: i32,
    // Point-hull root (hitscans; 0 = fall back to `head`). The high bit is a
    // zero-RAM tag that excludes a rotating brush from actor visual LOS while
    // preserving its collision root for gameplay traces.
    pub head0: i32,
    pub off: [i32; 3],
    // World-space centre of the conservative broad-phase sphere. It is
    // transformed once when the per-frame mover table is built, not once for
    // every actor/trace segment tested against this mover.
    pub center: [i32; 3],
    pub radius: u16,
    pub id: i16, // owning brush-entity index (traces report it on hit)
    /// The strips of the map the sphere reaches (`box_cells`); every one for a mover without one.
    pub cells: u32,
    // World axial rotation about `off` as the render matrix's own q12 cos/sin.
    // The axis is packed into spare high head0 bits (Y is zero/legacy) so the
    // full XYZ pendulum collision path does not grow this RAM-hot structure.
    // Identity = (4096, 0): the plain translated fast path.
    pub rc: i32,
    pub rs: i32,
}

pub const MOVER_VISUAL_DISABLED: i32 = i32::MIN;
/// Zero-RAM tag on `head0`: a brush entity whose rendermode is not kRenderNormal. Monster
/// sight (FVisible: UTIL_TraceLine with ignore_glass) passes through it; collision and
/// node traces do not.
pub const MOVER_SIGHT_GLASS: i32 = 1 << 28;
/// `Mover.rc` sentinel: `rs` then contains reflected pitch/yaw/roll q8 bytes.
/// This preserves the RAM-hot Mover layout while allowing composite authored
/// base transforms plus an animated rotation axis.
pub const MOVER_FULL_ROTATION: i32 = i32::MIN;
const MOVER_ROT_AXIS_SHIFT: u32 = 29;
const MOVER_ROT_AXIS_MASK: i32 = 3 << MOVER_ROT_AXIS_SHIFT;

/// Pack runtime axis 0=Y, 1=X, 2=Z into a mover's point-head metadata.
#[inline(always)]
pub const fn mover_rotation_axis_tag(axis: u16) -> i32 {
    ((axis as i32) & 3) << MOVER_ROT_AXIS_SHIFT
}

/// The strips, 256 units wide and wrapped to sixteen an axis, that a box reaches: X in the low
/// half, Z in the high one. Boxes that share no strip on either axis do not meet, so one word
/// turns most of a room's movers away from a trace.
#[inline(always)]
pub fn box_cells(low: &[i32; 3], high: &[i32; 3]) -> u32 {
    #[inline(never)]
    #[optimize(size)]
    fn strips(low: i32, high: i32) -> u32 {
        let first = low >> 8;
        let more = (high >> 8) - first;
        if more >= 15 {
            return 0xFFFF;
        }
        let wide = ((2u32 << more) - 1) << (first & 15);
        (wide | wide >> 16) & 0xFFFF
    }
    strips(low[0], high[0]) | strips(low[2], high[2]) << 16
}

impl Mover {
    /// The mover with its strips set from its sphere.
    #[inline(always)]
    pub fn placed(mut self) -> Mover {
        let r = self.radius as i32;
        self.cells = if r == 0 {
            u32::MAX
        } else {
            box_cells(&self.center.map(|c| c - r), &self.center.map(|c| c + r))
        };
        self
    }

    /// Whether the mover's sphere can meet a box of these `box_cells`.
    #[inline(always)]
    pub fn in_cells(&self, cells: u32) -> bool {
        let shared = self.cells & cells;
        shared & 0xFFFF != 0 && shared >> 16 != 0
    }

    /// Standing hull-1 root (0 = non-solid brush).
    #[inline(always)]
    pub fn h1(self) -> i32 {
        self.head & 0xFFFF
    }

    /// Hull root for a player trace: the crouch hull when `crouch` and the
    /// cooker emitted one, else hull 1.
    #[inline(always)]
    pub fn pick(self, crouch: bool) -> i32 {
        let h3 = (self.head >> 16) & 0x7FFF;
        if crouch && h3 > 0 {
            h3
        } else {
            self.head & 0xFFFF
        }
    }

    #[optimize(size)]
    #[inline]
    pub fn point_head(self) -> i32 {
        self.head0 & !(MOVER_VISUAL_DISABLED | MOVER_SIGHT_GLASS | MOVER_ROT_AXIS_MASK)
    }

    #[optimize(size)]
    #[inline]
    fn visual_disabled(self) -> bool {
        self.head0 & MOVER_VISUAL_DISABLED != 0
    }

    #[inline(always)]
    fn rotation_axis(self) -> u16 {
        ((self.head0 & MOVER_ROT_AXIS_MASK) >> MOVER_ROT_AXIS_SHIFT) as u16
    }
}

/// Rotate a vector by the render's matching axial matrix. Axis 0 is the legacy
/// Y path used by doors/trams/fans; 1 and 2 add X/Z pendulum hulls.
// This transform is used by five trace paths. Keeping one shared copy saves
// several kilobytes of MIPS text while the call cost is paid only for a live
// rotated mover (the identity fast paths never reach it).
#[optimize(size)]
#[inline(never)]
fn rot_axis(p: [i32; 3], c: i32, s: i32, axis: u16) -> [i32; 3] {
    match axis {
        1 => [
            p[0],
            (c * p[1] - s * p[2]) >> 12,
            (s * p[1] + c * p[2]) >> 12,
        ],
        2 => [
            (c * p[0] - s * p[1]) >> 12,
            (s * p[0] + c * p[1]) >> 12,
            p[2],
        ],
        _ => [
            (c * p[0] + s * p[2]) >> 12,
            p[1],
            (-s * p[0] + c * p[2]) >> 12,
        ],
    }
}

#[optimize(size)]
/// Inverse (transpose) of [`rot_axis`]: world -> mover-local space.
#[inline]
fn rot_axis_inv(p: [i32; 3], c: i32, s: i32, axis: u16) -> [i32; 3] {
    rot_axis(p, c, -s, axis)
}

#[optimize(size)]
/// Matrix shared by renderer and collision for reflected GoldSrc Euler bytes.
#[inline(never)]
pub fn packed_euler_rotation(packed: u32) -> Mat3I16 {
    // Ry(yaw) * Rz(pitch) * Rx(roll), expanded here instead of constructing
    // and multiplying three generic matrices. Besides being cheaper on the
    // R3000A, this keeps the all-prop orientation path inside the PS1 image.
    let pitch = (packed & 0xff) as usize;
    let yaw = ((packed >> 8) & 0xff) as usize;
    let roll = ((packed >> 16) & 0xff) as usize;
    let sp = sincos::SIN_TABLE[pitch] as i32;
    let cp = sincos::SIN_TABLE[(pitch + 64) & 0xff] as i32;
    let sy = sincos::SIN_TABLE[yaw] as i32;
    let cy = sincos::SIN_TABLE[(yaw + 64) & 0xff] as i32;
    let sr = sincos::SIN_TABLE[roll] as i32;
    let cr = sincos::SIN_TABLE[(roll + 64) & 0xff] as i32;

    // First compose Ry * Rz. Keeping these intermediate shifts before the
    // final * Rx preserves Mat3I16::mul's fixed-point rounding exactly.
    let b00 = (cy * cp) >> 12;
    let b01 = (-cy * sp) >> 12;
    let b20 = (-sy * cp) >> 12;
    let b21 = (sy * sp) >> 12;

    Mat3I16 {
        m: [
            [
                b00 as i16,
                ((b01 * cr + sy * sr) >> 12) as i16,
                ((-b01 * sr + sy * cr) >> 12) as i16,
            ],
            [
                sp as i16,
                ((cp * cr) >> 12) as i16,
                ((-cp * sr) >> 12) as i16,
            ],
            [
                b20 as i16,
                ((b21 * cr + cy * sr) >> 12) as i16,
                ((-b21 * sr + cy * cr) >> 12) as i16,
            ],
        ],
    }
}

#[optimize(size)]
#[inline(never)]
pub fn mat_world(r: &Mat3I16, p: [i32; 3]) -> [i32; 3] {
    [
        ((r.m[0][0] as i32 * p[0]) + (r.m[0][1] as i32 * p[1]) + (r.m[0][2] as i32 * p[2])) >> 12,
        ((r.m[1][0] as i32 * p[0]) + (r.m[1][1] as i32 * p[1]) + (r.m[1][2] as i32 * p[2])) >> 12,
        ((r.m[2][0] as i32 * p[0]) + (r.m[2][1] as i32 * p[1]) + (r.m[2][2] as i32 * p[2])) >> 12,
    ]
}

#[optimize(size)]
#[inline(never)]
fn mat_local(r: &Mat3I16, p: [i32; 3]) -> [i32; 3] {
    [
        ((r.m[0][0] as i32 * p[0]) + (r.m[1][0] as i32 * p[1]) + (r.m[2][0] as i32 * p[2])) >> 12,
        ((r.m[0][1] as i32 * p[0]) + (r.m[1][1] as i32 * p[1]) + (r.m[2][1] as i32 * p[2])) >> 12,
        ((r.m[0][2] as i32 * p[0]) + (r.m[1][2] as i32 * p[1]) + (r.m[2][2] as i32 * p[2])) >> 12,
    ]
}

#[optimize(size)]
#[inline(never)]
fn mover_world_vector(mv: &Mover, p: [i32; 3]) -> [i32; 3] {
    if mv.rc == MOVER_FULL_ROTATION {
        mat_world(&packed_euler_rotation(mv.rs as u32), p)
    } else if mv.rs != 0 || mv.rc != 4096 {
        rot_axis(p, mv.rc, mv.rs, mv.rotation_axis())
    } else {
        p
    }
}

#[optimize(size)]
#[inline(never)]
fn mover_local(mv: &Mover, p: [i32; 3]) -> [i32; 3] {
    let d = [p[0] - mv.off[0], p[1] - mv.off[1], p[2] - mv.off[2]];
    if mv.rc == MOVER_FULL_ROTATION {
        mat_local(&packed_euler_rotation(mv.rs as u32), d)
    } else if mv.rs != 0 || mv.rc != 4096 {
        rot_axis_inv(d, mv.rc, mv.rs, mv.rotation_axis())
    } else {
        d
    }
}

/// Where a point carried by mover `mv` lands when the mover turns from the pose
/// (`rc0`, `rs0`) to its present one: the origin rotation of GoldSrc's
/// SV_PushRotate about the pusher's pivot, expressed as the displacement to add.
/// It uses the collision transform itself, so a point the turned hull now
/// overlaps is moved along the same arc the hull travelled.
#[optimize(size)]
#[inline(never)]
pub fn mover_turn_delta(mv: &Mover, rc0: i32, rs0: i32, p: [i32; 3]) -> [i32; 3] {
    let was = Mover {
        rc: rc0,
        rs: rs0,
        ..*mv
    };
    let w = mover_world_vector(mv, mover_local(&was, p));
    [
        mv.off[0] + w[0] - p[0],
        mv.off[1] + w[1] - p[1],
        mv.off[2] + w[2] - p[2],
    ]
}

#[optimize(size)]
/// Convert a world impact point and normal into the same entity-local space
/// used by the mover's hull-0 trace. This is a cold crowbar/material lookup,
/// kept out of the movement hot paths.
pub fn mover_local_impact(mv: &Mover, p: [i32; 3], n: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    let p = mover_local(mv, p);
    let n = if mv.rc == MOVER_FULL_ROTATION {
        mat_local(&packed_euler_rotation(mv.rs as u32), n)
    } else if mv.rs != 0 || mv.rc != 4096 {
        rot_axis_inv(n, mv.rc, mv.rs, mv.rotation_axis())
    } else {
        n
    };
    (p, n)
}

#[optimize(size)]
#[inline]
pub fn longjump_enabled() -> bool {
    unsafe { LONGJUMP }
}

#[optimize(size)]
/// Transform both endpoints together so the yaw/identity dispatch and its
/// sizeable fixed-point matrix path exist once instead of being cloned into
/// every point/clip trace loop twice.
#[inline(never)]
fn mover_local_segment(mv: &Mover, p1: [i32; 3], p2: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    (mover_local(mv, p1), mover_local(mv, p2))
}

#[optimize(size)]
#[inline]
pub fn mover_bounds_center(
    center: [i32; 3],
    off: [i32; 3],
    rc: i32,
    rs: i32,
    head0: i32,
) -> [i32; 3] {
    let local = if rc == MOVER_FULL_ROTATION {
        mat_world(&packed_euler_rotation(rs as u32), center)
    } else if rs != 0 || rc != 4096 {
        let axis = ((head0 & MOVER_ROT_AXIS_MASK) >> MOVER_ROT_AXIS_SHIFT) as u16;
        rot_axis(center, rc, rs, axis)
    } else {
        center
    };
    [local[0] + off[0], local[1] + off[1], local[2] + off[2]]
}

const SWIM_PADDLE: i32 = 5; // jump in water swims up 100 u/s
                            // The water jump launches at 225 u/s. Keep the quarter-unit which the old
                            // whole-unit approximation lost: 225 / 20 Hz = 11.25 u/tick.
const WATERJUMP_UP_Q6: i32 = 225 * PLANAR_FRAC_ONE / 20;
const WATERJUMP_TICKS: u8 = 40; // GoldSrc waterjumptime is 2000 ms at 50 ms/tick
const WATERJUMP_PUSH_Q6: i32 = 50 * PLANAR_FRAC_ONE / 20;
const WATERJUMP_PROBE: i32 = 24;
const WATERJUMP_LOW_HEIGHT: i32 = 8;
const WATERJUMP_MAX_WALL_NY: i32 = 410; // fabs(normal.z) < 0.1 in GoldSrc
const WATERJUMP_MIN_FALL_Q6: i32 = -180 * PLANAR_FRAC_ONE / 20;

/// GoldSrc keeps this beside the player as `waterjumptime` + `movedir`.
/// Keeping it map-local preserves Player's deliberately fixed 36-byte layout.
pub struct WaterJumpState {
    ticks: u8,
    dir_x_q6: i16,
    dir_z_q6: i16,
}

impl WaterJumpState {
    #[optimize(size)]
    pub const fn new() -> Self {
        Self {
            ticks: 0,
            dir_x_q6: 0,
            dir_z_q6: 0,
        }
    }

    #[inline(always)]
    pub fn active(&self) -> bool {
        self.ticks != 0
    }

    #[inline(always)]
    fn clear(&mut self) {
        self.ticks = 0;
    }
}

/// All-zero twin of [`NO_MOVER`], used only so mover tables land in `.bss`
/// rather than `.data`; the real default is installed at boot.
pub const ZERO_MOVER: Mover = Mover {
    head: 0,
    head0: 0,
    off: [0, 0, 0],
    center: [0, 0, 0],
    radius: 0,
    id: 0,
    cells: 0,
    rc: 0,
    rs: 0,
};

pub const NO_MOVER: Mover = Mover {
    head: 0,
    head0: 0,
    off: [0, 0, 0],
    center: [0, 0, 0],
    radius: 0,
    id: -1,
    cells: u32::MAX,
    rc: 4096,
    rs: 0,
};

/// The plain per-axis form of `mover_may_touch_bounds`, which the tests hold it to.
#[cfg(test)]
fn mover_may_touch_segment(mv: &Mover, p1: [i32; 3], p2: [i32; 3]) -> bool {
    if mv.radius == 0 {
        return true;
    }
    let c = mv.center;
    let r = mv.radius as i32;
    // Test the segment AABB without materialising min/max for every axis.
    // `(centre + radius) < both endpoints` and the mirrored high-side test are
    // exactly equivalent to the old expanded interval, but compile to straight
    // R3000 comparisons instead of three branch-heavy min/max diamonds.
    let overlaps = |axis: usize| {
        let low = c[axis] + r;
        let high = c[axis] - r;
        !((low < p1[axis] && low < p2[axis]) || (high > p1[axis] && high > p2[axis]))
    };
    overlaps(0) && overlaps(1) && overlaps(2)
}

// Inlined into the mover loops: called once per mover per trace, the
// out-of-line version reloaded the six bounds from the caller's stack on every
// call (2.5% of c1a1b's cycles in stalls on those loads and the call).
#[inline(always)]
fn mover_may_touch_bounds(mv: &Mover, low: &[i32; 3], high: &[i32; 3]) -> bool {
    if mv.radius == 0 {
        return true;
    }
    let c = mv.center;
    let r = mv.radius as i32;
    let overlaps = |axis: usize| c[axis] + r >= low[axis] && c[axis] - r <= high[axis];
    overlaps(0) && overlaps(1) && overlaps(2)
}

/// `mover_may_touch_bounds`, the box's `box_cells` asked first.
#[inline(always)]
fn mover_in_box(mv: &Mover, cells: u32, low: &[i32; 3], high: &[i32; 3]) -> bool {
    if !mv.in_cells(cells) {
        #[cfg(feature = "skip-check")]
        strips_agree(mv, low, high);
        return false;
    }
    mover_may_touch_bounds(mv, low, high)
}

#[cfg(feature = "skip-check")]
#[inline(never)]
#[optimize(size)]
fn strips_agree(mv: &Mover, low: &[i32; 3], high: &[i32; 3]) {
    // SAFETY: the game thread alone counts.
    unsafe { crate::note_skipped(!mover_may_touch_bounds(mv, low, high)) };
}

/// How far each brush entity's point tree has solid cells from its centre along the three axes, in
/// steps of 8 units (0 = no bound known). The sphere of a long rail or a wide thin floor takes in
/// most of a room; this box does not. Its clip hulls stay within `HULL_REACH` steps more, unless
/// `HULL_WIDER` says not.
static mut SOLID_REACH: [[u8; 3]; crate::MAX_ENTS] = [[0; 3]; crate::MAX_ENTS];
const HULL_REACH: [i32; 3] = [5, 6, 5];
const HULL_WIDER: u8 = 0x80;

/// A node of a brush's tree still to visit, with the box its axial planes leave it.
#[derive(Clone, Copy)]
#[repr(align(4))]
struct ReachCell {
    node: i16,
    low: [i16; 3],
    high: [i16; 3],
}

/// Widen `reach` (from `center`) to every solid cell of the tree at `head`. Only axial planes
/// narrow a cell, so a cell cut by a slope counts whole. A trace into a cell crosses to the solid
/// side of each of its planes at a point of the segment, and every point a trace works out lies
/// in the segment's box: a segment whose box misses this one meets nothing.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.overlay.load.widen_solid_reach"
)]
fn widen_solid_reach(map: &Map, clip: bool, head: i16, center: &[i32; 3], reach: &mut [i32; 3]) {
    if head == 0 {
        return;
    }
    let mut open = [const { core::mem::MaybeUninit::<ReachCell>::uninit() }; 32];
    open[0].write(ReachCell {
        node: head,
        low: [-i16::MAX; 3],
        high: [i16::MAX; 3],
    });
    let mut n = 1;
    while n > 0 {
        n -= 1;
        // SAFETY: every slot below the old `n` was written when it was pushed.
        let mut cell = unsafe { open[n].assume_init_read() };
        while cell.node >= 0 {
            if n == open.len() {
                // Deeper than any brush: no bound.
                *reach = [i32::from(i16::MAX); 3];
                return;
            }
            let node = map.brush_node(clip, cell.node as usize);
            let mut back = cell;
            if node.axis != 0 {
                let k = node.axis as usize - 1;
                let at = (node.dist_q5 >> 5) as i16;
                cell.low[k] = cell.low[k].max(at);
                back.high[k] = back.high[k].min(at.saturating_add(1));
            }
            cell.node = node.c0;
            back.node = node.c1;
            open[n].write(back);
            n += 1;
        }
        if cell.node == if clip { SOLID } else { -1 } {
            for k in 0..3 {
                reach[k] = reach[k]
                    .max(i32::from(cell.high[k]) - center[k])
                    .max(center[k] - i32::from(cell.low[k]));
            }
        }
    }
}

/// Measure brush entity `ei` of a map just loaded. Load-only, so it runs from the load overlay.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.overlay.load.measure_solid_reach"
)]
pub unsafe fn measure_solid_reach(map: &Map, ei: usize, ent: &crate::map::Ent) {
    let mut point = [0i32; 3];
    let mut hull = [0i32; 3];
    // A head of 0 is a tree the brush does not have.
    widen_solid_reach(map, true, ent.head as i16, &ent.center, &mut hull);
    widen_solid_reach(
        map,
        true,
        (ent.head >> 16) as i16 & i16::MAX,
        &ent.center,
        &mut hull,
    );
    widen_solid_reach(map, false, ent.head0 as i16, &ent.center, &mut point);
    for k in 0..3 {
        // The next whole step past the cell's own unit of slack.
        let steps = (point[k] + 8) >> 3;
        let wider = (hull[k] + 8) >> 3 > steps + HULL_REACH[k];
        SOLID_REACH[ei][k] = match u8::try_from(steps) {
            Ok(steps) if steps < HULL_WIDER => steps | if wider { HULL_WIDER } else { 0 },
            _ => 0,
        };
    }
}

/// Leave brush entity `ei` its sphere alone.
pub unsafe fn forget_solid_reach(ei: usize) {
    SOLID_REACH[ei] = [0; 3];
}

/// `surface_below` in brush entity `ei`'s own tree (`head0`, centre `center`). A column that
/// misses the tree's measured solid box on some axis meets nothing and does not start inside it,
/// so it is answered without the walk.
#[inline(never)]
#[optimize(size)]
pub fn brush_surface_below(
    map: &Map,
    ei: usize,
    center: &[i32; 3],
    head0: u16,
    top: [i32; 3],
    bottom: i32,
) -> Option<Option<(i32, i32)>> {
    // SAFETY: only the map load writes the table.
    let reach = unsafe { &SOLID_REACH[ei] };
    if (0..3).any(|k| {
        let r = i32::from(reach[k] & !HULL_WIDER) << 3;
        r != 0 && (center[k] + r < if k == 1 { bottom } else { top[k] } || center[k] - r > top[k])
    }) {
        return Some(None);
    }
    surface_below(map, WorldStart::brush(head0), top, bottom)
}

/// `mover_may_touch_bounds`, then the brush's own box unless it is turned.
#[inline(always)]
fn mover_solid_in_bounds(mv: &Mover, cells: u32, low: &[i32; 3], high: &[i32; 3]) -> bool {
    mover_in_box(mv, cells, low, high) && solid_reach_meets(mv, true, low, high)
}

#[inline(never)]
#[optimize(size)]
fn solid_reach_meets(mv: &Mover, hulls: bool, low: &[i32; 3], high: &[i32; 3]) -> bool {
    if mv.id < 0 || mv.id as usize >= crate::MAX_ENTS || mv.rc != 4096 || mv.rs != 0 {
        return true;
    }
    // SAFETY: the index is in range, and only the map load writes the table.
    let reach = unsafe { &SOLID_REACH[mv.id as usize] };
    (0..3).all(|k| {
        if reach[k] == 0 || (hulls && reach[k] & HULL_WIDER != 0) {
            return true;
        }
        let steps = i32::from(reach[k] & !HULL_WIDER) + if hulls { HULL_REACH[k] } else { 0 };
        let r = steps << 3;
        mv.center[k] + r >= low[k] && mv.center[k] - r <= high[k]
    })
}

/// The box around a segment, for `mover_may_touch_bounds`.
#[inline(always)]
fn segment_bounds(p1: [i32; 3], p2: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    (
        [p1[0].min(p2[0]), p1[1].min(p2[1]), p1[2].min(p2[2])],
        [p1[0].max(p2[0]), p1[1].max(p2[1]), p1[2].max(p2[2])],
    )
}

/// The movers, in order, whose bounds meet a segment's box. Most miss, so every
/// trace loop shares this one tight scan and its box is worked out once.
struct MoversNear<'a> {
    rest: core::slice::Iter<'a, Mover>,
    cells: u32,
    low: [i32; 3],
    high: [i32; 3],
}

#[inline(never)]
#[optimize(size)]
fn movers_near(movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> MoversNear<'_> {
    let (low, high) = segment_bounds(p1, p2);
    MoversNear {
        rest: movers.iter(),
        cells: box_cells(&low, &high),
        low,
        high,
    }
}

impl<'a> Iterator for MoversNear<'a> {
    type Item = &'a Mover;

    #[inline(never)]
    fn next(&mut self) -> Option<&'a Mover> {
        let (cells, low, high) = (self.cells, self.low, self.high);
        // A plain loop: as a `find` closure the test went back out of line.
        for mv in self.rest.by_ref() {
            if mover_solid_in_bounds(mv, cells, &low, &high) {
                return Some(mv);
            }
        }
        None
    }
}

/// The movers, in order, that may touch a segment inside `low..=high`, copied into `out` when at
/// most `out.len()` of them do. A point trace of such a segment over the copy gives the same result
/// as over all of `movers`: every mover left out fails the box test of `trace_point_all_at` for it.
#[optimize(size)]
pub fn movers_near_box<'a>(
    movers: &[Mover],
    low: [i32; 3],
    high: [i32; 3],
    out: &'a mut [Mover],
) -> Option<&'a [Mover]> {
    let mut n = 0usize;
    let cells = box_cells(&low, &high);
    for mv in movers {
        if mover_in_box(mv, cells, &low, &high)
            && solid_reach_meets(mv, mv.point_head() <= 0, &low, &high)
        {
            if n == out.len() {
                return None;
            }
            out[n] = *mv;
            n += 1;
        }
    }
    Some(&out[..n])
}

#[optimize(size)]
/// True when the segment does not hit any shifted mover hull.
pub fn line_clear_movers(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> bool {
    line_clear_movers_except(map, movers, p1, p2, i32::MIN)
}

#[optimize(size)]
/// True when an actor-sized segment does not enter any nearby brush collider.
///
/// Actor movement must use the submodel clip hull, not hull 0: a small actor's
/// centre can pass underneath a glass pane while the top of its bounding box
/// still intersects it (c1a0c's headcrab display is exactly that shape). A
/// mover which already contains the start point is deliberately ignored so a
/// spawned actor can escape an overlapping brush; every other mover continues
/// to block entry. This matches the start-solid convention used by `trace_all`.
#[inline]
pub fn actor_line_clear_movers(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> bool {
    actor_line_through_movers(map, movers, p1, p2).is_some()
}

#[optimize(size)]
/// [`actor_line_clear_movers`]: `None` when blocked, else whether the segment goes into a hull:
/// its end lies inside one and its start inside none. A step that starts inside a hull is let
/// through (so an actor can leave an overlap), and a fast actor can reach a door's expanded plane
/// in one step and pass straight through on the next, so where the step ends counts too.
/// Only the hulls the segment met are asked: at any other both its ends are in the open.
#[inline(never)]
pub fn actor_line_through_movers(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
) -> Option<bool> {
    let (mut starts_in, mut ends_in) = (false, false);
    for mv in movers_near(movers, p1, p2) {
        if mv.h1() <= 0 {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let tr = trace(map, mv.h1(), q1, q2);
        // `NAV_CHORD_REACHED`: a step that ends exactly on a brush's expanded
        // hull plane has arrived, not collided.
        if !tr.startsolid && tr.frac < NAV_CHORD_REACHED {
            return None;
        }
        if tr.startsolid || tr.normal != [0; 3] {
            starts_in |= point_contents(map, mv.h1() as i16, q1) == SOLID;
            ends_in |= point_contents(map, mv.h1() as i16, q2) == SOLID;
        }
    }
    Some(ends_in && !starts_in)
}

/// Is `p` inside any mover's clip hull? What [`actor_line_through_movers`] is checked against.
#[cfg(any(not(target_arch = "mips"), feature = "skip-check"))]
pub fn point_in_movers(map: &Map, movers: &[Mover], p: [i32; 3]) -> bool {
    movers_near(movers, p, p).any(|mv| {
        mv.h1() > 0 && {
            let (q1, q2) = mover_local_segment(mv, p, p);
            trace(map, mv.h1(), q1, q2).startsolid
        }
    })
}

#[optimize(size)]
/// `line_clear_movers` for monster sight: brush entities tagged `MOVER_SIGHT_GLASS` (any
/// rendermode but kRenderNormal) do not block it.
#[inline(never)]
pub fn line_clear_movers_sight(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> bool {
    for mv in movers_near(movers, p1, p2) {
        if mv.head0 & MOVER_SIGHT_GLASS != 0 {
            continue;
        }
        let point_head = mv.point_head();
        if point_head <= 0 && mv.h1() <= 0 {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let clear = if point_head > 0 {
            line_clear_visual_from(map, point_head, q1, q2)
        } else {
            trace_clear(map, mv.h1(), q1, q2)
        };
        if !clear {
            return false;
        }
    }
    true
}

#[optimize(size)]
/// Like [`line_clear_movers`] but ignores the mover whose id is `exclude_id`.
/// Aim-use traces end INSIDE the target button/charger/door brush, so that
/// brush's own hull would always report "blocked" -- exclude it so line of
/// sight to the thing you're pressing isn't blocked by the thing itself.
pub fn line_clear_movers_except(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    exclude_id: i32,
) -> bool {
    for mv in movers_near(movers, p1, p2) {
        if mv.id as i32 == exclude_id {
            continue;
        }
        let point_head = mv.point_head();
        if point_head <= 0 && mv.h1() <= 0 {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let clear = if point_head > 0 {
            line_clear_visual_from(map, point_head, q1, q2)
        } else {
            trace_clear(map, mv.h1(), q1, q2)
        };
        if !clear {
            return false;
        }
    }
    true
}

#[optimize(size)]
/// True when the segment does not hit the static world point hull.
pub fn line_clear_world(map: &Map, p1: [i32; 3], p2: [i32; 3]) -> bool {
    line_clear_visual_from(map, 0, p1, p2)
}

struct VisualClearTrace {
    first_leaf: bool,
    startsolid: bool,
}

#[optimize(size)]
/// `true` when the segment from `start` to `end` reaches a solid leaf after its first one. The
/// open levels (a split whose far half is still to walk) are kept in a fixed array, as `recurse`.
fn recurse_visual_clear(
    map: &Map,
    head: i32,
    start: [i32; 3],
    end: [i32; 3],
    tr: &mut VisualClearTrace,
) -> bool {
    let mut levels = [const { core::mem::MaybeUninit::<Level>::uninit() }; TRACE_LEVELS];
    let mut open = 0usize;
    let (mut num, mut depth, mut p1, mut p2) = (head, 0u8, start, end);
    loop {
        // Walk down from `num` until a leaf (or a guard) ends the near half.
        loop {
            if depth > MAX_TRACE_DEPTH {
                break;
            }
            if num < 0 {
                let solid = num == -1;
                if tr.first_leaf {
                    tr.first_leaf = false;
                    if solid {
                        tr.startsolid = true;
                    }
                    break;
                }
                if solid {
                    return true;
                }
                break;
            }
            if num as usize >= map.n_nodes {
                break;
            }
            let (t1, t2, c0, c1) = map.node_segment_q5(num as usize, p1, p2);
            let back_start = t1 < 0;
            let near = if back_start { c1 } else { c0 };
            if (t1 >= 0) == (t2 >= 0) {
                num = near;
                depth += 1;
                continue;
            }

            let f = crossing_frac(t1, t2, 0);
            let mid = lerp_q12(p1, p2, f);
            push_level(
                &mut levels,
                &mut open,
                Level {
                    node: num as u16,
                    depth,
                    flags: if back_start { LEVEL_BACK_START } else { 0 },
                    f: 0,
                    mid,
                },
            );
            num = near;
            p2 = mid;
            depth += 1;
        }
        // The near half was clear: walk the far half of the nearest open split.
        if open == 0 {
            return false;
        }
        open -= 1;
        // SAFETY: every slot below `open + 1` was written when it was pushed.
        let lv = unsafe { levels.get_unchecked(open).assume_init_read() };
        let (c0, c1) = map.node_children(lv.node as usize);
        num = if lv.flags & LEVEL_BACK_START != 0 {
            c0
        } else {
            c1
        };
        p1 = lv.mid;
        p2 = level_end(&levels, open, 0, end).1;
        depth = lv.depth + 1;
    }
}

#[optimize(size)]
#[inline(never)]
fn line_clear_visual_from(map: &Map, head: i32, p1: [i32; 3], p2: [i32; 3]) -> bool {
    if map.n_nodes == 0 || head < 0 {
        return true;
    }
    let mut tr = VisualClearTrace {
        first_leaf: true,
        startsolid: false,
    };
    let blocked = recurse_visual_clear(map, head, p1, p2, &mut tr);
    tr.startsolid || !blocked
}

#[optimize(size)]
#[inline]
pub(crate) fn node_point_solid_from(map: &Map, mut num: i32, p: [i32; 3]) -> bool {
    let mut steps = 0u8;
    while steps <= MAX_TRACE_DEPTH {
        if num < 0 {
            return num == -1;
        }
        if num as usize >= map.n_nodes {
            return false;
        }
        let (side, c0, c1) = map.node_side_q5(num as usize, p);
        num = if side >= 0 { c0 } else { c1 };
        steps += 1;
    }
    false
}

#[optimize(size)]
fn visual_sphere_solid_from(map: &Map, num: i32, p: [i32; 3], radius: i32, depth: u8) -> bool {
    // This is a render-only exception test. Malformed/cyclic data must fail
    // open (report no overlap) so it can never make an unrelated occluder
    // disappear.
    if depth > 120 {
        return false;
    }
    if num < 0 {
        return (-num - 1) == 0;
    }
    if num as usize >= map.n_nodes {
        return false;
    }
    let nd = map.node(num as usize);
    let d = dot_q5(nd.n, p).wrapping_sub(nd.dist_q5);
    let radius_q5 = radius.wrapping_shl(5);
    if d > radius_q5 {
        return visual_sphere_solid_from(map, nd.c0, p, radius, depth + 1);
    }
    if d < -radius_q5 {
        return visual_sphere_solid_from(map, nd.c1, p, radius, depth + 1);
    }
    visual_sphere_solid_from(map, nd.c0, p, radius, depth + 1)
        || visual_sphere_solid_from(map, nd.c1, p, radius, depth + 1)
}

#[optimize(size)]
/// True when a visual point segment stays outside the static world's solid
/// leaves. Unlike `line_clear_world`, this walks the render BSP node tree rooted
/// at node 0. GoldSrc's `headnode[0]` indexes that tree, but the legacy cooker
/// fed it to the clipnode remapper, where it can alias the expanded player hull
/// and falsely hide an actor that is plainly visible around a door frame.
#[inline]
pub fn line_clear_world_visual(map: &Map, p1: [i32; 3], p2: [i32; 3]) -> bool {
    line_clear_visual_from(map, 0, p1, p2)
}

#[optimize(size)]
/// Visual point trace through active brush entities (doors, plats, grates and
/// the tram). Submodel `head0` values index the same render-node array as the
/// world tree, so they must not be interpreted as clipnode roots either.
pub fn line_clear_movers_visual(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    ignore_center: [i32; 3],
    ignore_radius: i32,
) -> bool {
    for mv in movers_near(movers, p1, p2) {
        // The synthetic tram has no cooked render-BSP root. Its inflated
        // collision hull remains valid for gameplay, but it has no accurate
        // windows and must not make actors (c0a0's torch Barney) flicker.
        if mv.id == -2 || mv.visual_disabled() {
            continue;
        }
        let point_head = mv.point_head();
        if ignore_radius > 0 && mv.radius > 0 && point_head > 0 {
            let center = mv.center;
            let reach = (mv.radius as i32).saturating_add(ignore_radius);
            // Cheap broad phase, followed by an exact sphere-vs-submodel BSP
            // overlap. The old cube-only test ignored nearby walls and
            // breakables that did not actually touch Barney.
            if (center[0] - ignore_center[0]).abs() <= reach
                && (center[1] - ignore_center[1]).abs() <= reach
                && (center[2] - ignore_center[2]).abs() <= reach
                && visual_sphere_solid_from(
                    map,
                    point_head,
                    mover_local(mv, ignore_center),
                    ignore_radius,
                    0,
                )
            {
                continue;
            }
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let clear = if point_head > 0 {
            // An actor can be authored partly inside a door/frame brush. The
            // visible portion must not be rejected merely because this probe
            // ends inside that same mover (c0a0's torch Barney is canonical).
            if node_point_solid_from(map, point_head, q2) {
                continue;
            }
            line_clear_visual_from(map, point_head, q1, q2)
        } else if mv.h1() > 0 {
            // A non-tram mover without a cooked render-node root falls back to
            // its collision hull; the synthetic tram was skipped above.
            trace_clear(map, mv.h1(), q1, q2)
        } else {
            true
        };
        if !clear {
            return false;
        }
    }
    true
}

#[optimize(size)]
/// Trace the static world render-node tree plus every brush entity's render
/// hull-0 subtree. Brush records without a point subtree fall back to their
/// clip hull, but render-node indices are never interpreted as clipnode ids.
#[inline(always)]
fn trace_point_all(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3], skip: i32) -> Trace {
    trace_point_all_at(map, movers, p1, p2, skip, WorldStart { head: 0, depth: 0 })
}

/// The part of a ray in front of the world's first hit, for leaving out brushes it cannot meet.
/// A brush that only answers past that hit never shortens the ray, so its tree need not be
/// walked. The walk's own rounding moves a crossing by at most a unit and a 4096th of the ray
/// a level: `slack` allows for more levels than any brush has.
pub(crate) struct RayReach {
    from: [i32; 3],
    ray: [i32; 3],
    low: [i32; 3],
    high: [i32; 3],
    slack: i32,
}

impl RayReach {
    #[optimize(size)]
    #[inline(never)]
    fn new(p1: [i32; 3], p2: [i32; 3], frac: i32) -> RayReach {
        let ray = [p2[0] - p1[0], p2[1] - p1[1], p2[2] - p1[2]];
        let long = ray[0].abs().max(ray[1].abs()).max(ray[2].abs());
        // Past this the products below could leave i32: meet everything.
        let (slack, hit) = if long > 8192 {
            (i32::MAX, p2)
        } else {
            (16 + (long >> 7), lerp_q12(p1, p2, frac))
        };
        let (low, high) = segment_bounds(p1, hit);
        RayReach {
            from: p1,
            ray,
            low,
            high,
            slack,
        }
    }

    /// A whole shot at a posed body: its transforms floor each product once, far less than a
    /// tree walk's rounding.
    pub(crate) fn shot(p1: [i32; 3], p2: [i32; 3]) -> RayReach {
        let reach = RayReach::new(p1, p2, 4096);
        RayReach {
            slack: if reach.slack == i32::MAX { i32::MAX } else { 8 },
            ..reach
        }
    }

    #[inline(always)]
    fn meets(&self, mv: &Mover) -> bool {
        self.meets_box(&mv.center, mv.radius as i32)
    }

    /// Whether the ray's reach can touch the box `radius` round `center`: their boxes overlap,
    /// and no plane along the ray and one axis parts them.
    #[optimize(size)]
    #[inline(never)]
    pub(crate) fn meets_box(&self, center: &[i32; 3], radius: i32) -> bool {
        if radius <= 0 || radius > 8192 || self.slack == i32::MAX {
            return true;
        }
        let r = radius + self.slack;
        let mut b = 2;
        for a in 0..3 {
            let c = center[a];
            if c + r < self.low[a] || c - r > self.high[a] {
                return false;
            }
            let (da, db) = (self.ray[a], self.ray[b]);
            let side = da * (center[b] - self.from[b]) - db * (c - self.from[a]);
            if side.abs() > r * (da.abs() + db.abs()) {
                return false;
            }
            b = a;
        }
        true
    }
}

#[inline(never)]
fn trace_point_all_at(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    skip: i32,
    world: WorldStart,
) -> Trace {
    let mut best = trace_nodes_at(map, world, p1, p2);
    let reach = RayReach::new(p1, p2, best.frac);
    // The segment's box once, then the inlined mover test: the same comparisons as
    // `movers_near`, without its call per hit: this is the hottest of the loops.
    let (low, high) = segment_bounds(p1, p2);
    let cells = box_cells(&low, &high);
    for mv in movers {
        if mv.id as i32 == skip || !mover_in_box(mv, cells, &low, &high) {
            continue;
        }
        let point_head = mv.point_head();
        if !solid_reach_meets(mv, point_head <= 0, &low, &high) {
            continue;
        }
        if point_head <= 0 && mv.h1() <= 0 {
            continue;
        }
        // Only for the brush's own surfaces: a clip hull stands out of its box.
        let missed = point_head > 0 && !reach.meets(mv);
        if missed && !cfg!(feature = "skip-check") {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let t = if point_head > 0 {
            trace_nodes(map, point_head, q1, q2)
        } else {
            trace(map, mv.h1(), q1, q2)
        };
        #[cfg(feature = "skip-check")]
        if missed {
            // SAFETY: the game thread alone counts.
            unsafe { crate::note_skipped(t.frac >= best.frac) };
        }
        // A non-solid/translated brush can contain the ray start. Match the
        // player trace convention: only the static world's startsolid state is
        // authoritative; movers still block entry through their hit fraction.
        if t.frac < best.frac {
            best.frac = t.frac;
            best.normal = mover_world_vector(mv, t.normal);
            best.mover = mv.id as i32;
        }
    }
    best
}

// Open/liquid contents along an acoustic point ray. Unlike player hull
// collision, a ray that visits both media must not select a room controller.
#[optimize(size)]
fn sound_contents(map: &Map, mut node: i32, p1: [i32; 3], p2: [i32; 3], mut depth: u8) -> u8 {
    loop {
        if depth > MAX_TRACE_DEPTH {
            return 4;
        }
        if node < 0 {
            let leaf = (-node - 1) as usize;
            if leaf == 0 || leaf > map.n_visleaves {
                return 4;
            }
            return if map.leaf_liquid(leaf) == 0 { 1 } else { 2 };
        }
        if node as usize >= map.n_nodes {
            return 4;
        }
        let nd = map.node(node as usize);
        let a = dot_q5(nd.n, p1).wrapping_sub(nd.dist_q5);
        let b = dot_q5(nd.n, p2).wrapping_sub(nd.dist_q5);
        let start_front = a >= 0;
        let (near, far) = if start_front {
            (nd.c0, nd.c1)
        } else {
            (nd.c1, nd.c0)
        };
        if start_front == (b >= 0) {
            node = near;
            depth += 1;
            continue;
        }
        let mid = lerp_q12(p1, p2, crossing_frac(a, b, 0));
        let first = sound_contents(map, near, p1, mid, depth + 1);
        if first & 4 != 0 {
            return first;
        }
        return first | sound_contents(map, far, mid, p2, depth + 1);
    }
}
#[optimize(size)]
/// Brush/world occlusion only; monsters do not obstruct the original sound ray.
pub fn sound_line_clear(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> bool {
    if trace_line(map, movers, p1, p2).is_some() {
        return false;
    }
    let contents = sound_contents(map, 0, p1, p2, 0);
    contents & 4 == 0 && contents & 3 != 3
}

#[optimize(size)]
#[inline(never)]
/// Trace a point ray through static world and active mover hulls.
pub fn trace_line(map: &Map, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> Option<RayHit> {
    trace_line_skip(map, movers, p1, p2, -1)
}

#[optimize(size)]
/// `trace_line` ignoring the brush entity `skip` (UTIL_TraceLine's ignore
/// edict: a func_tank never blocks its own shots).
pub fn trace_line_skip(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    skip: i32,
) -> Option<RayHit> {
    // A hit fraction is Q12, so one step of an 8192 unit shot is two units and
    // the shot could pass between the faces of a thin pane or vent cover. Walk
    // a long line in quarters: half a unit a step.
    let mut long = 0;
    let mut a = 0;
    while a < 3 {
        long |= ((p2[a] - p1[a]).abs() > 2048) as i32;
        a += 1;
    }
    if long == 0 {
        return trace_line_at(map, movers, p1, p2, skip, WorldStart::ROOT);
    }
    let mut from = p1;
    let mut k = 0;
    while k < 4 {
        let mut to = p2;
        a = 0;
        while a < 3 {
            to[a] = p1[a] + (((p2[a] - p1[a]) * (k + 1)) >> 2);
            a += 1;
        }
        if let Some(mut hit) = trace_line_at(map, movers, from, to, skip, WorldStart::ROOT) {
            hit.frac = (k * 4096 + hit.frac) >> 2;
            return Some(hit);
        }
        from = to;
        k += 1;
    }
    None
}

/// `trace_line_skip` with the world walk begun at `world` (from [`world_start_for_box`] for a
/// box holding the segment): the same result with the shared top of the walk done once.
#[optimize(size)]
#[inline(never)]
pub fn trace_line_at(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    skip: i32,
    world: WorldStart,
) -> Option<RayHit> {
    // Shard and floor casts only visit the static world. Skip the mover
    // bounds setup when there cannot be a brush hit.
    let t = if movers.is_empty() {
        trace_nodes_at(map, world, p1, p2)
    } else {
        trace_point_all_at(map, movers, p1, p2, skip, world)
    };
    if t.startsolid || t.frac >= 4096 {
        return None;
    }
    Some(RayHit {
        frac: t.frac,
        pos: [
            p1[0] + (((p2[0] - p1[0]) * t.frac) >> 12),
            p1[1] + (((p2[1] - p1[1]) * t.frac) >> 12),
            p1[2] + (((p2[2] - p1[2]) * t.frac) >> 12),
        ],
        normal: t.normal,
        mover: t.mover,
    })
}

/// CDecal's short diagonal can start in one wall, emerge into empty
/// space and hit a second wall. Keep that crossing. Weapon casts must
/// still reject starting in solid, and a wholly buried decal has no face.
#[cold]
#[optimize(size)]
pub fn decal_surface(map: &Map, origin: [i32; 3]) -> Option<RayHit> {
    let a = origin.map(|v| v - 5);
    let b = origin.map(|v| v + 5);
    let mut t = trace_nodes(map, 0, a, b);
    // TE_BSPDECAL sends the authored center. When the forward ray only
    // exits solid, recover the receiving plane from the other side.
    if t.frac >= 4096 {
        t = trace_nodes(map, 0, b, a);
    }
    // A diagonal parallel to the receiver never crosses it. The
    // microwave's sloped walls need the other horizontal diagonal.
    if t.frac >= 4096 {
        let c = [b[0], a[1], a[2]];
        let d = [a[0], b[1], b[2]];
        t = trace_nodes(map, 0, c, d);
        if t.frac >= 4096 {
            t = trace_nodes(map, 0, d, c);
        }
    }
    if t.allsolid || t.frac >= 4096 || t.normal == [0; 3] {
        return None;
    }
    Some(RayHit {
        frac: t.frac,
        pos: origin,
        normal: t.normal,
        mover: -1,
    })
}

/// A flying fragment must bounce even when its last point is exactly
/// on a solid plane. Next tick the sweep would start inside the wall.
/// A miss has the same fraction (4096) but no contact normal. Keep
/// sightlines and weapon range tests on their existing open endpoint.
#[optimize(size)]
pub fn debris_contact(
    map: &Map,
    from: [i32; 3],
    to: [i32; 3],
    world: WorldStart,
) -> Option<([i32; 3], [i32; 3])> {
    let hit = trace_nodes_at(map, world, from, to);
    if hit.startsolid || hit.normal == [0; 3] {
        return None;
    }
    Some((lerp_q12(from, to, hit.frac), hit.normal))
}

/// Half extents of head_hull and VEC_DUCK_HULL (-16,-16,-18)..(16,16,18), in
/// the port's (x, up, y) order.
const HEAD_HULL_HALF: [i32; 3] = [16, 18, 16];

/// CCrowbar::Swing's world and brush part (crowbar.cpp). A line from the gun
/// position `src` to `line_end` (32 units along the view); when it meets
/// nothing, head_hull (hull 3) swept along the same segment, and for a hull
/// hit FindHullIntersection: the line to twice the hull's end point, else the
/// nearest hit of the lines to that point's eight duck-hull corners (first
/// corner wins a tie, in the original's x, y, z loop order). A hull hit that
/// none of those lines meets keeps the hull's end point and normal, as the
/// original keeps the hull trace. Actors are not traced here. `frac` of the
/// result is along whichever segment produced it, so callers use `pos`.
#[inline(never)]
#[optimize(size)]
pub fn crowbar_world_hit(
    map: &Map,
    movers: &[Mover],
    src: [i32; 3],
    line_end: [i32; 3],
) -> Option<RayHit> {
    if let Some(hit) = trace_line(map, movers, src, line_end) {
        return Some(hit);
    }
    if map.hull3_head < 0 {
        return None;
    }
    let hull = trace_all(map, map.hull3_head, movers, src, line_end);
    if hull.frac >= 4096 {
        return None;
    }
    let mut hull_end = [0; 3];
    let mut far = [0; 3];
    for k in 0..3 {
        hull_end[k] = src[k] + (((line_end[k] - src[k]) * hull.frac) >> 12);
        far[k] = src[k] + 2 * (hull_end[k] - src[k]);
    }
    if let Some(hit) = trace_line(map, movers, src, far) {
        return Some(hit);
    }
    let mut best: Option<RayHit> = None;
    let mut best_d2 = i32::MAX;
    for corner in 0..8u32 {
        // GoldSrc loops x (i), y (j), z (k) with k innermost; its y is the
        // port's third axis and its z the port's up axis.
        let sign = |bit: u32| if corner & bit == 0 { -1 } else { 1 };
        let end = [
            far[0] + sign(4) * HEAD_HULL_HALF[0],
            far[1] + sign(1) * HEAD_HULL_HALF[1],
            far[2] + sign(2) * HEAD_HULL_HALF[2],
        ];
        if let Some(hit) = trace_line(map, movers, src, end) {
            let d = [
                hit.pos[0] - src[0],
                hit.pos[1] - src[1],
                hit.pos[2] - src[2],
            ];
            let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if d2 < best_d2 {
                best_d2 = d2;
                best = Some(hit);
            }
        }
    }
    best.or(Some(RayHit {
        frac: hull.frac,
        pos: hull_end,
        normal: hull.normal,
        mover: hull.mover,
    }))
}

#[optimize(size)]
/// Point sweep for a translated pushable face. Ordinary interaction/LOS rays
/// treat `startsolid` as no hit, but that lets a box sample already quantized
/// onto a wall advance farther through it. Here a startsolid sample blocks when
/// its endpoint remains in the same solid and is ignored only while escaping.
/// This is a cold func_pushable path and adds no work to player movement.
pub fn trace_pushable_sweep(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
) -> Option<RayHit> {
    let world = trace_nodes(map, 0, p1, p2);
    let world_end_solid = world.startsolid && node_point_solid_from(map, 0, p2);
    let mut best_frac =
        crate::pushable::blocking_sweep_fraction(world.startsolid, world_end_solid, world.frac);
    let mut best_normal = world.normal;
    let mut best_mover = -1;

    for mv in movers_near(movers, p1, p2) {
        let point_head = mv.point_head();
        if point_head <= 0 && mv.h1() <= 0 {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let hit = if point_head > 0 {
            trace_nodes(map, point_head, q1, q2)
        } else {
            trace(map, mv.h1(), q1, q2)
        };
        let end_solid = hit.startsolid
            && if point_head > 0 {
                node_point_solid_from(map, point_head, q2)
            } else {
                trace(map, mv.h1(), q2, q2).startsolid
            };
        let Some(frac) =
            crate::pushable::blocking_sweep_fraction(hit.startsolid, end_solid, hit.frac)
        else {
            continue;
        };
        if best_frac.map_or(true, |best| frac < best) {
            best_frac = Some(frac);
            best_normal = mover_world_vector(mv, hit.normal);
            best_mover = mv.id as i32;
        }
    }

    let frac = best_frac?;
    Some(RayHit {
        frac,
        pos: [
            p1[0] + (((p2[0] - p1[0]) * frac) >> 12),
            p1[1] + (((p2[1] - p1[1]) * frac) >> 12),
            p1[2] + (((p2[2] - p1[2]) * frac) >> 12),
        ],
        normal: best_normal,
        mover: best_mover,
    })
}

#[optimize(size)]
/// The first surface below `top` in one render tree, the world's or a brush entity's in its own
/// space: `None` when `top` is inside a solid, else its height and which way it faces (Q12 Y of
/// its normal) if one lies above `bottom`. A walk begins in the cell of its start, so only one
/// that met a solid cell has to ask about `top` again. A brush floor four units thick under a
/// sphere of a hundred is why this is a segment and not samples of the column.
pub fn surface_below(
    map: &Map,
    tree: WorldStart,
    top: [i32; 3],
    bottom: i32,
) -> Option<Option<(i32, i32)>> {
    let t = trace_nodes_at(map, tree, top, [top[0], bottom, top[2]]);
    #[cfg(feature = "skip-check")]
    // SAFETY: the game thread alone counts.
    unsafe {
        crate::note_skipped(t.startsolid || !node_point_solid_from(map, tree.head, top))
    };
    if t.startsolid {
        return (!node_point_solid_from(map, tree.head, top)).then_some(None);
    }
    let y = top[1] + (((bottom - top[1]) * t.frac) >> 12);
    Some((t.frac < 4096).then_some((y, t.normal[1])))
}

#[optimize(size)]
/// Downward point probe used by a translated bbox to discover its floor.
/// Unlike ordinary rays, a start point already touching/quantized into the
/// supporting solid is a valid hit. Generic gameplay traces intentionally
/// treat startsolid as clear, so pushables need this narrow support query.
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.kit.push.trace_down_support"
)]
pub fn trace_down_support(
    map: &Map,
    movers: &[Mover],
    p1: [i32; 3],
    p2: [i32; 3],
    ignore_mover: i32,
) -> Option<RayHit> {
    if p2[1] >= p1[1] {
        return None;
    }
    let world = trace_nodes(map, 0, p1, p2);
    if world.startsolid {
        return Some(RayHit {
            frac: 0,
            pos: p1,
            normal: [0, 4096, 0],
            mover: -1,
        });
    }
    let mut best_frac = world.frac;
    let mut best_normal = world.normal;
    let mut best_mover = -1;
    for mv in movers_near(movers, p1, p2) {
        if mv.id as i32 == ignore_mover {
            continue;
        }
        let point_head = mv.point_head();
        if point_head <= 0 && mv.h1() <= 0 {
            continue;
        }
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let hit = if point_head > 0 {
            trace_nodes(map, point_head, q1, q2)
        } else {
            trace(map, mv.h1(), q1, q2)
        };
        if hit.startsolid {
            return Some(RayHit {
                frac: 0,
                pos: p1,
                normal: [0, 4096, 0],
                mover: mv.id as i32,
            });
        }
        if hit.frac < best_frac {
            best_frac = hit.frac;
            best_normal = mover_world_vector(mv, hit.normal);
            best_mover = mv.id as i32;
        }
    }
    if best_frac >= 4096 {
        return None;
    }
    Some(RayHit {
        frac: best_frac,
        pos: [
            p1[0] + (((p2[0] - p1[0]) * best_frac) >> 12),
            p1[1] + (((p2[1] - p1[1]) * best_frac) >> 12),
            p1[2] + (((p2[2] - p1[2]) * best_frac) >> 12),
        ],
        normal: best_normal,
        mover: best_mover,
    })
}

/// The movers near the player while one player update runs: it traces five or six short segments
/// about one spot, and each scanned the whole table for the few beside it.
struct NearMovers {
    low: [i32; 3],
    high: [i32; 3],
    /// How many of `ids` are set; `NEAR_NONE` before the first trace, `NEAR_ALL` for no list.
    n: u8,
    ids: [u8; 32],
}
const NEAR_ALL: u8 = 255;
const NEAR_NONE: u8 = 254;
/// How far past the first segment the list reaches.
const NEAR_MARGIN: i32 = 40;
static mut NEAR_MOVERS: NearMovers = NearMovers {
    low: [0; 3],
    high: [0; 3],
    n: NEAR_ALL,
    ids: [0; 32],
};

/// The player's move is over: the mover table may change again.
#[inline(always)]
pub fn end_player_move() {
    keep_near_movers(false);
}

/// Let `trace_all` keep a list of the movers near the player (`on`) until it is called again.
/// The mover table must not change in between.
#[inline(always)]
fn keep_near_movers(on: bool) {
    // SAFETY: the game thread alone uses the list.
    unsafe { NEAR_MOVERS.n = if on { NEAR_NONE } else { NEAR_ALL } };
}

/// How many of `NEAR_MOVERS.ids` to look at for the box `low..=high`, or `NEAR_ALL` to look at
/// every mover. Every bound test grows with its box, so a mover left out of a wider box misses
/// this one too.
#[inline(never)]
#[optimize(size)]
fn near_movers(movers: &[Mover], low: &[i32; 3], high: &[i32; 3]) -> u8 {
    const { assert!(crate::MAX_ENTS < 256) };
    // SAFETY: the game thread alone uses the list, and nothing below keeps `near`.
    let near = unsafe { &mut *core::ptr::addr_of_mut!(NEAR_MOVERS) };
    if near.n == NEAR_ALL {
        return NEAR_ALL;
    }
    let mut inside = near.n != NEAR_NONE;
    let mut k = 0;
    while k < 3 {
        inside &= low[k] >= near.low[k] && high[k] <= near.high[k];
        k += 1;
    }
    if inside {
        return near.n;
    }
    k = 0;
    while k < 3 {
        near.low[k] = low[k] - NEAR_MARGIN;
        near.high[k] = high[k] + NEAR_MARGIN;
        k += 1;
    }
    near.n = 0;
    for mv in movers_near(movers, near.low, near.high) {
        let Some(id) = near.ids.get_mut(near.n as usize) else {
            near.n = NEAR_ALL;
            break;
        };
        // SAFETY: `mv` is one of `movers`.
        *id = unsafe { (mv as *const Mover).offset_from(movers.as_ptr()) } as u8;
        near.n += 1;
    }
    near.n
}

#[optimize(size)]
/// Trace the world hull plus every mover hull (each shifted by its offset);
/// return the nearest impact.
fn trace_all(map: &Map, world_head: i32, movers: &[Mover], p1: [i32; 3], p2: [i32; 3]) -> Trace {
    let mut best = trace(map, world_head, p1, p2);
    // Player slide traces test the same segment against every active mover.
    // Resolve its bounds once instead of repeating two endpoint comparisons
    // per axis in every broad-phase call.
    let low = [p1[0].min(p2[0]), p1[1].min(p2[1]), p1[2].min(p2[2])];
    let high = [p1[0].max(p2[0]), p1[1].max(p2[1]), p1[2].max(p2[2])];
    let crouch = map.hull3_head >= 0 && world_head == map.hull3_head;
    let cells = box_cells(&low, &high);
    let near = near_movers(movers, &low, &high);
    // SAFETY: the game thread alone uses the list, and nothing in the loop writes it.
    let ids = unsafe { &*core::ptr::addr_of!(NEAR_MOVERS.ids) };
    #[cfg(feature = "skip-check")]
    if near != NEAR_ALL {
        for (i, mv) in movers.iter().enumerate() {
            if !ids[..near as usize].contains(&(i as u8)) {
                // SAFETY: the game thread alone counts.
                unsafe { crate::note_skipped(!mover_solid_in_bounds(mv, cells, &low, &high)) };
            }
        }
    }
    let count = if near == NEAR_ALL {
        movers.len()
    } else {
        near as usize
    };
    let mut i = 0;
    while i < count {
        let mv = &movers[if near == NEAR_ALL {
            i
        } else {
            ids[i & 31] as usize
        }];
        i += 1;
        // Most are elsewhere; then those without a clip hull.
        if !mover_solid_in_bounds(mv, cells, &low, &high) || mv.h1() <= 0 {
            continue;
        }
        let head = mv.pick(crouch);
        let (q1, q2) = mover_local_segment(mv, p1, p2);
        let t = trace(map, head, q1, q2);
        // NB: do NOT propagate a mover's startsolid. If the player ends up inside
        // a brush-entity hull (a non-solid func_illusionary, or slight
        // penetration), startsolid would make slide_move break and freeze them
        // forever. Movers still block ENTRY via frac; only the world hull's
        // startsolid counts as truly stuck.
        if t.frac < best.frac {
            best.frac = t.frac;
            best.normal = mover_world_vector(mv, t.normal); // impact normal back to world space
            best.mover = mv.id as i32;
        }
    }
    best
}

#[optimize(size)]
/// True if the STANDING hull (hull-1) has room at `pos` (a point trace that is
/// not startsolid). Lets the caller keep the player crouched when they can't
/// stand under a low ceiling (HL behaviour) -- else un-ducking inside a vent
/// switches to the startsolid hull-1 and wedges the player.
pub fn standing_fits(map: &Map, pos: [i32; 3]) -> bool {
    !trace(map, map.hull1_head, pos, pos).startsolid
}

#[optimize(size)]
/// Whole-path human-hull probe used when a scripted monster chooses its route.
/// A boolean trace stops at the first solid, so it is much cheaper than the
/// fraction a triangulation needs. Callers pass hull-centre coordinates.
#[inline]
pub fn human_hull_line_clear(map: &Map, from: [i32; 3], to: [i32; 3]) -> bool {
    trace_clear(map, map.hull1_head, from, to)
}

#[optimize(size)]
/// Controller CheckLocalMove sweeps hull 2 at origin + 32, without a floor
/// settle. Legacy maps use bounded conservative standing-hull corner sweeps.
#[cfg_attr(target_arch = "mips", link_section = ".text.kit.flyer.line_clear")]
pub fn controller_world_line_clear(map: &Map, from: [i32; 3], to: [i32; 3]) -> bool {
    let center = |p: [i32; 3]| [p[0], p[1] + 32, p[2]];
    let a = center(from);
    let b = center(to);
    if map.controller_hull_head != hl_format::map::CONTROLLER_HULL_ABSENT {
        let tr = trace(map, map.controller_hull_head, a, b);
        return !tr.startsolid && tr.frac >= NAV_CHORD_REACHED;
    }
    for dx in [-16, 16] {
        for dz in [-16, 16] {
            let start = [a[0] + dx, a[1], a[2] + dz];
            let end = [b[0] + dx, b[1], b[2] + dz];
            let tr = trace(map, map.hull1_head, start, end);
            if tr.startsolid || tr.frac < NAV_CHORD_REACHED {
                return false;
            }
        }
    }
    true
}

/// An impact this close to the chord end is the exact-endpoint contact rule in
/// `recurse` (`frac = p2f - 1`) rather than real obstruction: an authored goal
/// that sits flush against a brush lands exactly on that brush's expanded hull
/// plane. The reference treats a point exactly on a plane as being on its front
/// side and reports the move valid, and its local-move check never even tests
/// the final partial step. Player movement keeps the stricter rule -- it is there
/// so integer error diffusion cannot skip a clip -- but a walker deciding
/// whether it can reach its mark must not read "touching the goal" as blocked.
/// c1a0b's retinal-scan scientist is the campaign case: his script mark is one
/// unit off the retinal button's hull, so he rejected the direct chord, failed
/// triangulation, livelocked on the node graph, and only reached the scanner
/// when the move timeout snapped him there -- eight seconds late, long after
/// the route had walked the player past the still-closed scanner door.
const NAV_CHORD_REACHED: i32 = 4095;

#[optimize(size)]
/// Whole-path hull probe used when a scripted monster chooses its route.
/// GoldSrc tests the complete local move before falling back to its node graph;
/// a short point step cannot make that decision because it walks straight up
/// to a distant obstruction first. Callers pass hull-centre coordinates.
/// Fraction of the first world/brush impact on a scripted actor-hull chord,
/// or `None` when it reaches the end. This is the allocation-free, cold-path
/// input to FTriangulate and avoids dozens of 16-unit floor probes on PS1.
#[inline(never)]
pub fn hull_blocked_fraction_movers(
    map: &Map,
    head: i32,
    movers: &[Mover],
    from: [i32; 3],
    to: [i32; 3],
) -> Option<i32> {
    hull_obstacle(map, head, movers, from, to).map(|(frac, _)| frac)
}

/// Preserve the owner of a hull impact for melee against breakable brushes.
/// A world hit (including a start in solid world) has owner -1.
#[inline]
pub fn hull_obstacle(
    map: &Map,
    head: i32,
    movers: &[Mover],
    from: [i32; 3],
    to: [i32; 3],
) -> Option<(i32, i32)> {
    let tr = trace_all(map, head, movers, from, to);
    if tr.startsolid {
        Some((0, -1))
    } else if tr.frac >= NAV_CHORD_REACHED {
        None
    } else {
        Some((tr.frac, tr.mover))
    }
}

#[optimize(size)]
#[inline]
fn dot12_i32(a: [i32; 3], b: [i32; 3]) -> i32 {
    ((a[0] * b[0]) + (a[1] * b[1]) + (a[2] * b[2])) >> 12
}

#[optimize(size)]
#[inline]
fn dot_raw(a: [i32; 3], b: [i32; 3]) -> i32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[optimize(size)]
#[inline]
fn scale12(v: [i32; 3], s: i32) -> [i32; 3] {
    [(v[0] * s) >> 12, (v[1] * s) >> 12, (v[2] * s) >> 12]
}

/// Sign-symmetric nearest-integer Q12 product. The reference accelerates in
/// floats; always flooring a small positive tangent to zero while retaining
/// the corresponding negative value biases cardinal turns in integer space.
#[inline(always)]
fn mul_q12_round(a: i32, b: i32) -> i32 {
    let product = a * b;
    if product >= 0 {
        (product + 2048) >> 12
    } else {
        -((-product + 2048) >> 12)
    }
}

const PLANAR_FRAC_BITS: i32 = 6;
const PLANAR_FRAC_ONE: i32 = 1 << PLANAR_FRAC_BITS;
const PLANAR_FRAC_HALF: i32 = PLANAR_FRAC_ONE >> 1;

/// Round ties away from zero and retain the signed remainder. Split
/// first so even the largest magnitudes can take the half-unit bias.
#[inline(never)]
#[optimize(size)]
fn split_planar_round(value: i32) -> (i32, i8) {
    let low = value & (PLANAR_FRAC_ONE - 1);
    let carry = (low + PLANAR_FRAC_HALF - i32::from(value < 0)) >> PLANAR_FRAC_BITS;
    (
        (value >> PLANAR_FRAC_BITS) + carry,
        (low - carry * PLANAR_FRAC_ONE) as i8,
    )
}

#[optimize(size)]
#[inline]
fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[optimize(size)]
fn cross12(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [
        ((a[1] * b[2] - a[2] * b[1]) >> 12),
        ((a[2] * b[0] - a[0] * b[2]) >> 12),
        ((a[0] * b[1] - a[1] * b[0]) >> 12),
    ]
}

#[optimize(size)]
/// Remove the component of `v` along `n` (×4096) -- slide along a plane.
fn clip_velocity(v: [i32; 3], n: [i32; 3]) -> [i32; 3] {
    let proj = dot12_i32(v, n);
    // GoldSrc zeros components below 0.1 u/s. Our smallest non-zero integer
    // component is 1 u/tick = 20 u/s, so every representable component must
    // survive; an integer +/-1 is the tangent needed by c0a0e's exit turn.
    [
        crate::ground_logic::clip_slide_component(v[0], n[0], proj),
        crate::ground_logic::clip_slide_component(v[1], n[1], proj),
        crate::ground_logic::clip_slide_component(v[2], n[2], proj),
    ]
}

/// `clip_velocity` with an overbounce factor (Q12, 4096 = a plain slide).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn clip_velocity_over(v: [i32; 3], n: [i32; 3], over_q12: i32) -> [i32; 3] {
    let proj = ((dot_raw(v, n) >> 6) * (over_q12 >> 6)) >> 12;
    [
        crate::ground_logic::clip_slide_component(v[0], n[0], proj),
        crate::ground_logic::clip_slide_component(v[1], n[1], proj),
        crate::ground_logic::clip_slide_component(v[2], n[2], proj),
    ]
}

#[optimize(size)]
fn clear_at(map: &Map, head: i32, movers: &[Mover], pos: [i32; 3]) -> bool {
    !trace_all(map, head, movers, pos, pos).startsolid
}

/// Validate a point against one mover's expanded player clip hull.
///
/// `trace_all` deliberately hides mover startsolid so an actor or brush that
/// overlaps the player cannot freeze them forever. A sweep that began clear
/// and just hit a mover is narrower: its rounded contact must remain on that
/// mover's clear side, or the next tangent bump would start inside the hull
/// and be allowed to pass through it. The tram rider path also uses this after
/// deliberate movement so a penetrated end wall is restored to the last safe
/// car-local seat instead of being mistaken for an open-side walk-off.
///
/// `world_head` is the world hull root the player trace used: hull 1 standing
/// or hull 3 crouched.
#[inline(never)]
#[optimize(size)]
pub fn mover_clear_at_hull(
    map: &Map,
    movers: &[Mover],
    mover_id: i32,
    pos: [i32; 3],
    world_head: i32,
) -> bool {
    match mover_by_id(movers, mover_id) {
        Some(mv) => mover_hull_clear(map, mv, pos, world_head),
        None => true,
    }
}

/// The solid mover that owns brush entity `mover_id`, if it has one. A brush
/// without a hull (`h1() <= 0`) cannot hold anything, so it has no mover here.
#[inline(always)]
pub fn mover_by_id(movers: &[Mover], mover_id: i32) -> Option<&Mover> {
    movers
        .iter()
        .find(|mv| mv.id as i32 == mover_id && mv.h1() > 0)
}

/// [`mover_clear_at_hull`] for a mover the caller has already resolved: a
/// caller testing many points against one mover finds it once instead of
/// scanning the whole table per point.
#[inline(always)]
pub fn mover_hull_clear(map: &Map, mv: &Mover, pos: [i32; 3], world_head: i32) -> bool {
    let crouch = map.hull3_head >= 0 && world_head == map.hull3_head;
    let local = mover_local(mv, pos);
    !trace(map, mv.pick(crouch), local, local).startsolid
}

/// False when `pos` is outside the mover's broad-phase bounds, so no hull
/// centred there can overlap it: the cooked radius already includes the
/// player-hull margin, which is what `trace_all` relies on to skip a mover.
/// A pusher sweep tests every nearby point against every mover that moved
/// this tick, so the cheap bounds test comes first.
#[inline(always)]
pub fn mover_may_hold(mv: &Mover, pos: [i32; 3]) -> bool {
    if mv.radius == 0 {
        return true;
    }
    let (c, r) = (mv.center, mv.radius as i32);
    c[0] + r >= pos[0]
        && c[0] - r <= pos[0]
        && c[1] + r >= pos[1]
        && c[1] - r <= pos[1]
        && c[2] + r >= pos[2]
        && c[2] - r <= pos[2]
}

/// A hull at `pos` overlaps no mover (the pusher included): the position test
/// that ends a push. `world_head` is the world
/// hull root the player trace used.
#[inline(never)]
#[optimize(size)]
pub fn movers_clear_at_hull(map: &Map, movers: &[Mover], pos: [i32; 3], world_head: i32) -> bool {
    let crouch = map.hull3_head >= 0 && world_head == map.hull3_head;
    for mv in movers {
        if mv.h1() <= 0 {
            continue;
        }
        let local = mover_local(mv, pos);
        if trace(map, mv.pick(crouch), local, local).startsolid {
            return false;
        }
    }
    true
}

#[optimize(size)]
#[inline]
fn impact_contact_clear_at(
    map: &Map,
    head: i32,
    movers: &[Mover],
    mover_id: i32,
    pos: [i32; 3],
) -> bool {
    clear_at(map, head, movers, pos)
        && (mover_id == -1 || mover_clear_at_hull(map, movers, mover_id, pos, head))
}

#[inline(never)]
#[optimize(size)]
fn try_unstick(
    map: &Map,
    head: i32,
    movers: &[Mover],
    pos: [i32; 3],
    mover_id: i32,
) -> Option<[i32; 3]> {
    // World recovery passes -1 and retains its usual clearance test. A carried
    // player also checks the supporting mover, whose startsolid flag ordinary
    // movement traces intentionally ignore. The player may be sunk further
    // than the contact offsets reach (a clip slab met beside an actor), so
    // world recovery keeps searching in rings out to 18 units while stuck.
    let reach = if mover_id == -1 {
        crate::ground_logic::RecoveryReach::Wide
    } else {
        crate::ground_logic::RecoveryReach::Local
    };
    let mut candidate = pos;
    let mut index = 0;
    loop {
        if impact_contact_clear_at(map, head, movers, mover_id, candidate) {
            return Some(candidate);
        }
        candidate = add(pos, crate::ground_logic::recovery_offset(index, reach)?);
        index += 1;
    }
}

/// Slide `vel` from `pos` for one frame, sliding along walls (4 iterations).
/// Returns the new position and the wall-clipped velocity.
// Per-update actual slide impacts. Speculative stair paths restore the chosen
// path's set before gameplay dispatch, so rejected movement cannot hurt.
pub const PLAYER_TOUCH_WORDS: usize = (crate::MAX_ENTS + 31) / 32;
static mut PLAYER_TOUCHES: [u32; PLAYER_TOUCH_WORDS] = [0; PLAYER_TOUCH_WORDS];

/// The player's move begins: no brush touched yet, and `trace_all` keeps its list of near movers
/// until `end_player_move`.
#[optimize(size)]
pub fn begin_player_move() {
    keep_near_movers(true);
    unsafe {
        PLAYER_TOUCHES = [0; PLAYER_TOUCH_WORDS];
    }
}
#[optimize(size)]
fn player_touches() -> [u32; PLAYER_TOUCH_WORDS] {
    unsafe { PLAYER_TOUCHES }
}
#[optimize(size)]
fn restore_player_touches(touches: [u32; PLAYER_TOUCH_WORDS]) {
    unsafe {
        PLAYER_TOUCHES = touches;
    }
}
#[optimize(size)]
fn note_player_touch(id: i32) {
    if id >= 0 && (id as usize) < crate::MAX_ENTS {
        unsafe {
            crate::logic_state::record_mover_contact(
                &mut *core::ptr::addr_of_mut!(PLAYER_TOUCHES),
                id,
            );
        }
    }
}
#[optimize(size)]
pub fn player_touched_mover(id: usize) -> bool {
    id < crate::MAX_ENTS
        && unsafe {
            crate::logic_state::has_mover_contact(&*core::ptr::addr_of!(PLAYER_TOUCHES), id)
        }
}

// The displacement supplied to the BSP has already been rounded to whole
// units. PM_FlyMove clips *velocity* instead. A rising jump into a vertical
// edge needs the fractional tangent even when that tick moves just one unit.
struct RisingSlide {
    xz_q6: [i32; 2],
    clipped: bool,
}

#[inline(always)]
fn slide_move(
    map: &Map,
    head: i32,
    movers: &[Mover],
    pos: [i32; 3],
    vel: [i32; 3],
) -> ([i32; 3], [i32; 3]) {
    slide_move_inner(map, head, movers, pos, vel, None)
}

#[optimize(size)]
fn slide_move_inner(
    map: &Map,
    head: i32,
    movers: &[Mover],
    mut pos: [i32; 3],
    mut vel: [i32; 3],
    mut rising: Option<&mut RisingSlide>,
) -> ([i32; 3], [i32; 3]) {
    use crate::ground_logic as gl;
    const LEGS: usize = 4;
    const ZERO: [i32; 3] = [0; 3];

    #[cfg(feature = "deep-reference-trace")]
    let call = next_player_slide_call();

    let primal_vel = vel;
    // Velocity as of the last leg that made progress; plane clips start here.
    let mut base_vel = vel;
    let mut planes = [ZERO; MAX_CLIP_PLANES];
    let mut n_planes = 0usize;
    let mut time_left = 4096i32;
    let mut remaining = vel;
    let mut stalled_on: Option<[i32; 3]> = None;

    let mut leg = 0usize;
    while leg < LEGS {
        if vel == ZERO || time_left <= 0 || remaining == ZERO {
            break;
        }
        let d = remaining;
        let end = add(pos, d);
        let tr = trace_all(map, head, movers, pos, end);
        if tr.frac < 4096 {
            note_player_touch(tr.mover);
        }
        #[cfg(feature = "deep-reference-trace")]
        crate::reference_trace::player_slide(
            unsafe { PLAYER_STEP_TICK },
            call,
            leg as u8,
            pos,
            vel,
            remaining,
            end,
            time_left,
            tr.frac,
            tr.normal,
            tr.startsolid,
            tr.mover,
        );
        leg += 1;

        if tr.startsolid {
            // Buried in the world: hop to the nearest clear spot and let the
            // next leg re-trace from there, or give up the whole move.
            match try_unstick(map, head, movers, pos, -1) {
                Some(p) => {
                    pos = p;
                    continue;
                }
                None => {
                    vel = ZERO;
                    break;
                }
            }
        }

        let mut advanced = ZERO;
        if tr.frac > 0 {
            let leg_start = pos;
            pos = lerp_q12(leg_start, end, tr.frac);
            if tr.frac < 4096 {
                // Flooring each axis can land the integer point inside a hull
                // the exact contact stayed outside of.
                let diagonal = gl::is_diagonal_contact_plane(tr.normal);
                let bad = (tr.mover != -1
                    && !mover_clear_at_hull(map, movers, tr.mover, pos, head))
                    || (diagonal && !clear_at(map, head, movers, pos));
                if bad {
                    let contact = pos;
                    pos = leg_start;
                    // A diagonal plane retries at the nearest-rounded point. On an axial plane
                    // the floored point sits on the hull plane itself, and the last clear
                    // integer point is one unit back along the normal (GoldSrc keeps its float
                    // origin an epsilon in front of the plane). Dropping the whole leg here
                    // left a player hull-flush against a 1-unit lift lip 3 units short of a
                    // func_pushable: the stair-step attempt that reaches the cart floored into
                    // its hull, was discarded, and the cart was never touched. A retreat never
                    // goes behind the leg start.
                    let cand = if diagonal {
                        [
                            gl::slide_contact_axis_q6(leg_start[0], end[0], tr.frac).0,
                            gl::slide_contact_axis_q6(leg_start[1], end[1], tr.frac).0,
                            gl::slide_contact_axis_q6(leg_start[2], end[2], tr.frac).0,
                        ]
                    } else {
                        [
                            contact[0] + tr.normal[0].signum(),
                            contact[1] + tr.normal[1].signum(),
                            contact[2] + tr.normal[2].signum(),
                        ]
                    };
                    let ahead = diagonal
                        || ((cand[0] - leg_start[0]) * d[0].signum() >= 0
                            && (cand[1] - leg_start[1]) * d[1].signum() >= 0
                            && (cand[2] - leg_start[2]) * d[2].signum() >= 0);
                    if ahead
                        && clear_at(map, head, movers, cand)
                        && (tr.mover == -1
                            || mover_clear_at_hull(map, movers, tr.mover, cand, head))
                    {
                        pos = cand;
                    }
                }
                advanced = [
                    pos[0] - leg_start[0],
                    pos[1] - leg_start[1],
                    pos[2] - leg_start[2],
                ];
            }
            base_vel = vel;
            n_planes = 0;
        }

        if tr.frac >= 4096 {
            break;
        }

        time_left = (time_left * (4096 - tr.frac)) >> 12;
        if n_planes == MAX_CLIP_PLANES {
            vel = ZERO;
            break;
        }
        planes[n_planes] = tr.normal;
        n_planes += 1;
        let planes_now = &planes[..n_planes];

        // New velocity: the first plane whose clip of the base velocity does
        // not run into any other recorded plane. Inside a func_friction
        // volume the first wall a walker hits reflects (overbounce 1 plus the
        // friction deficit) instead of sliding, and that branch never stops
        // dead on a reversed velocity.
        let vel_before = vel;
        let mut picked = false;
        let over = if n_planes == 1 {
            player_rules::wall_overbounce_q12(unsafe { FRICTION_SCALE }, tr.normal[1])
        } else {
            4096
        };
        let bounced = over > 4096;
        if bounced {
            vel = clip_velocity_over(base_vel, tr.normal, over);
            picked = true;
        }
        let mut i = 0;
        while i < n_planes && !picked {
            let c = clip_velocity(base_vel, planes_now[i]);
            let mut j = 0;
            let mut ok = true;
            while j < n_planes {
                if j != i && dot12_i32(c, planes_now[j]) < 0 {
                    ok = false;
                    break;
                }
                j += 1;
            }
            if ok {
                vel = c;
                picked = true;
                break;
            }
            i += 1;
        }
        if !picked {
            if n_planes == 2 {
                // Wedged in a crease: slide along the line where they meet.
                let dir = cross12(planes_now[0], planes_now[1]);
                vel = scale12(dir, dot12_i32(vel, dir));
            } else {
                vel = ZERO;
                break;
            }
        }

        if let Some(air) = rising.as_deref_mut() {
            if tr.normal[1] != 0 || !gl::is_diagonal_contact_plane(tr.normal) || bounced {
                // Keep ordinary clipping for slopes, ceilings, axial stops and rebounds.
                air.clipped = false;
                rising = None;
            } else {
                let [x, z] = air.xz_q6;
                let proj = dot12_i32([x, 0, z], tr.normal).min(0);
                for (v, axis) in air.xz_q6.iter_mut().zip([0, 2]) {
                    *v = gl::clip_slide_component(*v, tr.normal[axis], proj);
                    vel[axis] = split_planar_round(*v).0;
                }
                air.clipped = true;
            }
        }

        // What is left of the displacement for the next leg.
        for a in 0..3 {
            remaining[a] =
                gl::remaining_slide_axis(d[a], advanced[a], vel_before[a], vel[a], time_left);
        }
        let mut needs_nearest = false;
        for pl in planes_now {
            let into = dot_raw(remaining, *pl);
            if gl::slide_remainder_needs_nearest(tr.frac, advanced, *pl, into) {
                needs_nearest = true;
                break;
            }
        }
        if needs_nearest {
            let mut cand = ZERO;
            for a in 0..3 {
                cand[a] = gl::remaining_slide_axis_nearest(
                    d[a],
                    advanced[a],
                    vel_before[a],
                    vel[a],
                    time_left,
                );
            }
            if planes_now.iter().all(|pl| dot_raw(cand, *pl) >= 0) {
                remaining = cand;
            }
        }

        // Rounding a tangent back into a wall can consume all four bumps
        // without finishing the rise. Shorten the inward integer component
        // by one and trace the remainder normally, including any ceiling.
        if rising.is_some() && dot_raw(remaining, tr.normal) < 0 {
            for a in [0, 2] {
                if remaining[a] * tr.normal[a] < 0 {
                    remaining[a] -= remaining[a].signum();
                }
            }
        }

        // Two bumps in a row on the same diagonal face without moving a unit:
        // step one unit off it so the integer hull stops re-hitting the same
        // lattice point.
        let stalled = tr.frac > 0 && advanced == ZERO;
        if stalled && stalled_on == Some(tr.normal) && gl::is_diagonal_contact_plane(tr.normal) {
            let nudge = gl::horizontal_contact_nudge(tr.normal);
            if nudge != ZERO {
                let dest = add(pos, nudge);
                let probe = trace_all(map, head, movers, pos, dest);
                if probe.frac >= 4096
                    && !probe.startsolid
                    && !probe.allsolid
                    && clear_at(map, head, movers, dest)
                {
                    pos = dest;
                }
            }
        }
        stalled_on = if stalled { Some(tr.normal) } else { None };

        // The slide turned the motion around (or killed it): stop dead.
        if !bounced && dot_raw(vel, primal_vel) <= 0 {
            vel = ZERO;
            break;
        }
    }
    (pos, vel)
}

#[optimize(size)]
fn dist_xz(a: [i32; 3], b: [i32; 3]) -> i32 {
    let dx = b[0] - a[0];
    let dz = b[2] - a[2];
    dx * dx + dz * dz
}

const STEP_UP: i32 = 18; // max stair/ledge height the player climbs
const CLIMB_SPEED_Q6: i32 = 10 * PLANAR_FRAC_ONE; // MAX_CLIMB_SPEED / 20 Hz

pub struct Player {
    pub pos: [i32; 3],
    pub vel: [i32; 3],
    // Signed Q6 sub-unit horizontal velocity retained across 20 Hz ticks. The
    // two bytes occupy Player's former alignment padding, so this prevents
    // acceleration and friction from erasing small wall tangents at zero RAM cost.
    vel_frac_xz: [i8; 2],
    // Q6 error diffusion for the integer BSP origin. GoldSrc retains a float
    // origin, so a 15.875-unit velocity must not become 16 units every tick.
    move_frac_xz: [i8; 2],
    // Vertical velocity and origin residues keep GoldSrc's split-gravity and
    // fractional jump launch exact enough for deterministic hull-plane order.
    vel_frac_y: i8,
    move_frac_y: i8,
    pub on_ground: bool,
    // Cooked entity pools are far below i16::MAX. Narrowing this index funds
    // both vertical Q6 residues while preserving Player's 36-byte footprint.
    pub ground_mover: i16, // ent id under our feet (-1 world/none, -2 synthetic tram)
    // Keep sub-unit speed for the 64 u/s hearing threshold. The u16 fits
    // Player's existing padding and covers the 100 units/tick velocity cap.
    pub land_impact_q6: u16,
    pub crouch: bool, // hold-duck: trace the world against the shorter hull-3
}
const _: [(); 36] = [(); core::mem::size_of::<Player>()];

impl Player {
    #[inline(always)]
    pub fn saved_motion(&self) -> crate::save::Motion {
        let (x, z) = self.planar_velocity_q6();
        crate::save::Motion {
            velocity_q6: [x as i16, self.vertical_velocity_q6() as i16, z as i16],
            carry_q6: [self.move_frac_xz[0], self.move_frac_y, self.move_frac_xz[1]],
            support: if self.on_ground {
                self.ground_mover
            } else {
                crate::save::Motion::AIR
            },
        }
    }

    #[inline(always)]
    pub fn restore_motion(&mut self, motion: crate::save::Motion, nents: usize) {
        let [x, y, z] = motion.velocity_q6;
        (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(x as i32);
        self.set_vertical_velocity_q6(y as i32);
        (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(z as i32);
        self.move_frac_xz = [motion.carry_q6[0], motion.carry_q6[2]];
        self.move_frac_y = motion.carry_q6[1];
        self.on_ground = motion.support >= -2 && (motion.support as i32) < nents as i32;
        self.ground_mover = if self.on_ground { motion.support } else { -1 };
    }

    #[optimize(size)]
    /// Rotation may bring a solid brush into a stationary player before the
    /// player's slide runs. Retain that actual transformed-hull contact even
    /// though trace_all deliberately ignores mover startsolid for recovery.
    pub fn record_mover_contacts(
        &self,
        map: &Map,
        movers: &[Mover],
        eligible: impl Fn(i32) -> bool,
    ) {
        for mv in movers {
            if eligible(mv.id as i32)
                && mover_may_hold(mv, self.pos)
                && !mover_hull_clear(map, mv, self.pos, self.head(map))
            {
                note_player_touch(mv.id as i32);
            }
        }
        if self.on_ground && eligible(self.ground_mover as i32) {
            note_player_touch(self.ground_mover as i32);
        }
    }
    /// Keep a rotated rider outside both the lift and the surrounding world.
    /// The usual mover trace ignores startsolid, so repair quantization before
    /// the movement/ground traces can lose their supporting floor.
    #[inline(never)]
    #[optimize(size)]
    pub fn set_carried_position(
        &mut self,
        map: &Map,
        movers: &[Mover],
        mover_id: i32,
        pos: [i32; 3],
    ) {
        self.pos = if mover_clear_at_hull(map, movers, mover_id, pos, self.head(map)) {
            pos
        } else {
            try_unstick(map, self.head(map), movers, pos, mover_id).unwrap_or(pos)
        };
    }

    #[optimize(size)]
    pub fn new(pos: [i32; 3]) -> Player {
        Player {
            pos,
            vel: [0, 0, 0],
            vel_frac_xz: [0, 0],
            move_frac_xz: [0, 0],
            vel_frac_y: 0,
            move_frac_y: 0,
            on_ground: false,
            ground_mover: -1,
            land_impact_q6: 0,
            crouch: false,
        }
    }

    #[inline(always)]
    pub fn planar_velocity_q6(&self) -> (i32, i32) {
        (
            self.vel[0] * PLANAR_FRAC_ONE + self.vel_frac_xz[0] as i32,
            self.vel[2] * PLANAR_FRAC_ONE + self.vel_frac_xz[1] as i32,
        )
    }

    /// PM_CheckMovingGround releases the previous field exactly once
    /// at 1 + half the frame time (41/40 at this fixed 20 Hz).
    #[optimize(size)]
    pub fn release_field(&mut self, mut previous: [i32; 3]) {
        for v in &mut previous {
            *v += (*v + v.signum() * 20) / 40;
        }
        self.add_actor_impulse(previous);
    }

    /// A damage impulse adds to the velocity after this command. It does
    /// not replace the player's velocity or erase sub-unit movement.
    #[optimize(size)]
    pub fn add_actor_impulse(&mut self, delta: [i32; 3]) {
        let (x, z) = self.planar_velocity_q6();
        let y = self.vertical_velocity_q6() + delta[1];
        (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(x + delta[0]);
        (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(z + delta[2]);
        self.set_vertical_velocity_q6(y);
        // PM_CatagorizePosition rejects ground only above 180 units/s.
        if y > 9 * PLANAR_FRAC_ONE {
            self.on_ground = false;
        }
    }

    #[optimize(size)]
    /// External gameplay velocity replacement (pushables) must discard the
    /// prior PM sub-unit residue just like GoldSrc overwriting `velocity`.
    pub fn set_planar_velocity(&mut self, x: i32, z: i32) {
        self.vel[0] = x;
        self.vel[2] = z;
        self.vel_frac_xz = [0, 0];
        self.move_frac_xz = [0, 0];
    }

    #[optimize(size)]
    pub fn clear_velocity(&mut self) {
        self.vel = [0, 0, 0];
        self.vel_frac_xz = [0, 0];
        self.move_frac_xz = [0, 0];
        self.vel_frac_y = 0;
        self.move_frac_y = 0;
    }

    #[optimize(size)]
    /// Replace a scripted vertical velocity and discard PM's old fractional
    /// state, matching a GoldSrc basevelocity/trigger assignment.
    pub fn set_vertical_velocity(&mut self, y: i32) {
        self.vel[1] = y;
        self.vel_frac_y = 0;
        self.move_frac_y = 0;
    }

    /// Pusher handling for the player: mover `mover_id` moved by `delta` this
    /// tick. If it now overlaps the player, shove them the same way
    /// as a pushed entity. False when the world stops the shove or it cannot
    /// clear the pusher: it is blocked, and the player stays put.
    #[inline(never)]
    #[optimize(size)]
    pub fn push_by_mover(
        &mut self,
        map: &Map,
        movers: &[Mover],
        mover_id: i32,
        delta: [i32; 3],
    ) -> bool {
        if mover_clear_at_hull(map, movers, mover_id, self.pos, self.head(map)) {
            return true;
        }
        let moved = add(self.pos, delta);
        if !clear_at(map, self.head(map), movers, moved)
            || !movers_clear_at_hull(map, movers, moved, self.head(map))
        {
            return false;
        }
        self.pos = moved;
        true
    }

    #[optimize(size)]
    /// A push field's vertical basevelocity is an
    /// acceleration, `basevelocity.z * frametime` added to the velocity.
    pub fn add_vertical_push_q6(&mut self, per_tick: i32) {
        let fine = self.vertical_velocity_q6() + per_tick / 20;
        self.set_vertical_velocity_q6(fine);
    }

    #[inline(always)]
    pub fn vertical_velocity_q6(&self) -> i32 {
        self.vel[1] * PLANAR_FRAC_ONE + self.vel_frac_y as i32
    }

    #[inline(always)]
    fn set_vertical_velocity_q6(&mut self, fine: i32) {
        (self.vel[1], self.vel_frac_y) = split_planar_round(fine);
    }

    #[optimize(size)]
    #[cfg(feature = "deep-reference-trace")]
    pub fn hull_probe(&self, map: &Map, movers: &[Mover], delta: [i32; 3]) -> PlayerHullProbe {
        let end = add(self.pos, delta);
        let trace = trace_all(map, self.head(map), movers, self.pos, end);
        PlayerHullProbe {
            frac: trace.frac,
            normal: trace.normal,
            startsolid: trace.startsolid,
            mover: trace.mover,
        }
    }

    #[optimize(size)]
    /// Exact next pre-move ballistic displacement for differential probes.
    #[cfg(feature = "deep-reference-trace")]
    pub fn next_fall_delta(&self) -> [i32; 3] {
        let fine_x = self.vel[0] * PLANAR_FRAC_ONE + self.vel_frac_xz[0] as i32;
        let fine_y = self.vertical_velocity_q6() - gravity_step_q6() / 2;
        let fine_z = self.vel[2] * PLANAR_FRAC_ONE + self.vel_frac_xz[1] as i32;
        [
            crate::ground_logic::integrate_planar_q6(fine_x, self.move_frac_xz[0]).0,
            crate::ground_logic::integrate_planar_q6(fine_y, self.move_frac_y).0,
            crate::ground_logic::integrate_planar_q6(fine_z, self.move_frac_xz[1]).0,
        ]
    }

    #[optimize(size)]
    /// Stop one axis at a dynamic actor face and discard its sub-unit motion
    /// carry, just as a BSP plane clip inside `update` would.
    #[inline]
    pub fn block_actor_axis(&mut self, axis: usize) {
        self.vel[axis] = 0;
        if axis == 0 {
            self.vel_frac_xz[0] = 0;
            self.move_frac_xz[0] = 0;
        } else if axis == 2 {
            self.vel_frac_xz[1] = 0;
            self.move_frac_xz[1] = 0;
        } else if axis == 1 {
            self.vel_frac_y = 0;
            self.move_frac_y = 0;
        }
    }

    #[optimize(size)]
    /// Reposition a ladder mount on the horizontal plane only when the active
    /// player hull is clear at the destination. This keeps mount assistance
    /// from pulling the player through an adjacent solid brush.
    pub fn try_set_planar_position(&mut self, map: &Map, movers: &[Mover], x: i32, z: i32) -> bool {
        let target = [x, self.pos[1], z];
        if clear_at(map, self.head(map), movers, target) {
            self.pos = target;
            self.vel[0] = 0;
            self.vel[2] = 0;
            self.vel_frac_xz = [0, 0];
            self.move_frac_xz = [0, 0];
            true
        } else {
            false
        }
    }

    #[optimize(size)]
    /// The world clip-hull headnode to trace against: the shorter crouch hull
    /// (hull-3, fits low vents) while ducking, else the standing hull-1. Falls
    /// back to hull-1 if the map has no crouch hull (headnode[3] empty -> < 0).
    #[inline]
    fn head(&self, map: &Map) -> i32 {
        if self.crouch && map.hull3_head >= 0 {
            map.hull3_head
        } else {
            map.hull1_head
        }
    }

    /// PM_Friction's ledge test: a player hull dropped from feet level 16
    /// units along the ground velocity falls 34 units without touching
    /// anything (the ground there is more than 70 below the feet), so ground
    /// friction doubles (sv_edgefriction 2) and the player stops short of
    /// the drop. A hull that starts in solid (world or brush entity) is not
    /// an edge.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn at_edge(&self, map: &Map, movers: &[Mover]) -> bool {
        let (fx, fz) = self.planar_velocity_q6();
        let speed = isqrt_i32(fx * fx + fz * fz);
        if speed == 0 {
            return false;
        }
        let start = [
            self.pos[0] + fx * 16 / speed,
            self.pos[1] - self.half_height(),
            self.pos[2] + fz * 16 / speed,
        ];
        let stop = [start[0], start[1] - 34, start[2]];
        let head = self.head(map);
        let t = trace_all(map, head, movers, start, stop);
        // trace_all leaves a mover's startsolid out (a player inside a brush
        // entity must not freeze), but PM_PlayerTrace counts it: a hull that
        // starts inside the platform underfoot is no edge.
        !t.startsolid
            && !t.allsolid
            && t.frac >= 4096
            && movers_clear_at_hull(map, movers, start, head)
    }

    #[inline(always)]
    pub fn half_height(&self) -> i32 {
        if self.crouch {
            18
        } else {
            36
        }
    }

    #[optimize(size)]
    /// Duck/un-duck with HL's centred-hull origin rules
    /// Grounded switches move the origin by the
    /// 18-unit half-height difference to keep the feet fixed; airborne
    /// switches keep the origin fixed. The caller owns GoldSrc's 0.4-second
    /// activation timer. Standing up is refused if the taller hull is stuck.
    pub fn set_crouch(&mut self, map: &Map, movers: &[Mover], want: bool) {
        if want == self.crouch {
            return;
        }
        let shift = crate::ground_logic::crouch_origin_shift(self.on_ground, want);
        if want {
            self.crouch = true;
            if shift != 0 {
                let shifted = [self.pos[0], self.pos[1] + shift, self.pos[2]];
                let head = self.head(map);
                let t = trace_all(map, head, movers, self.pos, shifted);
                self.pos[1] += (shift * t.frac) >> 12;
            }
        } else {
            let stand_pos = [self.pos[0], self.pos[1] + shift, self.pos[2]];
            if clear_at(map, map.hull1_head, movers, stand_pos) {
                self.crouch = false;
                self.pos = stand_pos;
            }
        }
    }

    #[optimize(size)]
    /// Ladder-climb frame: gravity off, forward input runs up or down the
    /// ladder by view pitch (HL feel: look up + forward climbs up), strafe
    /// slides along it. The ladder move checks the current jump button
    /// directly, so a held jump detaches on contact; the
    /// old-button edge rule applies to ordinary ground jumping only.
    pub fn update_climb(
        &mut self,
        map: &Map,
        movers: &[Mover],
        fwd: i32,
        strafe: i32,
        jump_held: bool,
        yaw: u16,
        pitch: i16,
        ladder_center: [i32; 3],
        ladder_half: [i32; 3],
    ) {
        let s = sincos::sin_q12(yaw);
        let c = sincos::sin_q12((yaw + 1024) & 0xFFF);
        let (normal_axis, normal_sign) =
            crate::ladder_logic::cardinal_normal(self.pos, ladder_center, ladder_half);
        if jump_held {
            // Let go: push back off the ladder (270 u/s, kept to the Q6).
            self.vel = [0, 0, 0];
            self.vel_frac_xz = [0, 0];
            let (whole, frac) = split_planar_round(normal_sign * player_rules::LADDER_DISMOUNT_Q6);
            self.vel[normal_axis] = whole;
            if normal_axis == 0 {
                self.vel_frac_xz[0] = frac;
            } else if normal_axis == 2 {
                self.vel_frac_xz[1] = frac;
            }
            self.move_frac_xz = [0, 0];
            self.vel_frac_y = 0;
            self.move_frac_y = 0;
            self.on_ground = false;
            let head = self.head(map);
            let (p, v) = slide_move(map, head, movers, self.pos, self.vel);
            self.pos = p;
            self.vel = v;
            return;
        }
        let pitch_angle = (pitch as i32 & 0xFFF) as u16;
        let sp = sincos::sin_q12(pitch_angle);
        let cp = sincos::sin_q12((pitch_angle + 1024) & 0xFFF);
        let forward = [
            crate::ladder_logic::mul_q12_nearest(s, cp),
            sp,
            crate::ladder_logic::mul_q12_nearest(c, cp),
        ];
        let right = [c, 0, -s];
        let speed_q6 = if self.crouch {
            CLIMB_SPEED_Q6 / 3
        } else {
            CLIMB_SPEED_Q6
        };
        let mut fine = crate::ladder_logic::goldsrc_velocity_q6(
            forward,
            right,
            fwd,
            strafe,
            speed_q6,
            normal_axis,
            normal_sign,
            false, // Resolve the floor step below, after combining both inputs.
        );
        // PM_LadderMove tests one unit below the current hull. Attachment
        // clears on_ground even when standing still at the foot of a ladder.
        // A func_wall blocks descent but is not solid world contents at
        // that point. The outward step uses MAX_CLIMB_SPEED even while ducking.
        let into_normal =
            forward[normal_axis] * fwd.signum() + right[normal_axis] * strafe.signum();
        if into_normal * normal_sign > 0 {
            let mut feet = self.pos;
            feet[1] -= self.half_height() + 1;
            if node_point_solid_from(map, 0, feet) {
                fine[normal_axis] = normal_sign * CLIMB_SPEED_Q6;
            }
        }
        let fine = crate::ladder_logic::lock_small_tangent_q6(fine, normal_axis, strafe, speed_q6);
        (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(fine[0]);
        (self.vel[1], self.vel_frac_y) = split_planar_round(fine[1]);
        (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(fine[2]);
        let physical_vel = self.vel;
        let (move_x, next_move_frac_x) =
            crate::ground_logic::integrate_planar_q6(fine[0], self.move_frac_xz[0]);
        let (move_y, next_move_frac_y) =
            crate::ground_logic::integrate_planar_q6(fine[1], self.move_frac_y);
        let (move_z, next_move_frac_z) =
            crate::ground_logic::integrate_planar_q6(fine[2], self.move_frac_xz[1]);
        let move_vel = [move_x, move_y, move_z];
        let head = self.head(map);
        let start = self.pos;
        #[cfg(feature = "deep-reference-trace")]
        let first = trace_all(map, head, movers, start, add(start, move_vel));
        let preceding_touches = player_touches();
        let (mut p, mut v) = slide_move(map, head, movers, start, move_vel);
        let direct_touches = player_touches();
        if crate::ladder_logic::should_retry_vertical(start[1], p[1], move_y) {
            // A thin ladder beside an integer-quantized frame can make the
            // combined move hit a corner.  Gold's multi-plane float slide
            // keeps the vertical tangent; recover it without moving through
            // any solid by tracing the same hull vertically once.
            restore_player_touches(preceding_touches);
            let (vertical_p, vertical_v) = slide_move(map, head, movers, start, [0, move_y, 0]);
            if crate::ladder_logic::retry_improves_vertical(start[1], p[1], vertical_p[1], move_y) {
                p = vertical_p;
                v = vertical_v;
            } else {
                restore_player_touches(direct_touches);
            }
        }
        #[cfg(feature = "deep-reference-trace")]
        crate::reference_trace::player_ladder(
            unsafe { PLAYER_STEP_TICK },
            start,
            fine,
            move_vel,
            first.frac,
            first.normal,
            first.startsolid,
            first.mover,
            p,
            v,
        );
        self.pos = p;
        self.vel = v;
        // A clipped axis keeps its sub-unit origin carry: GoldSrc's float
        // origin never loses fractional progress at an impact, only the
        // blocked whole-unit motion.  Zeroing the carry here restarted the
        // error-diffusion stream whenever the climb brushed the frame, which
        // stuttered the whole-unit cadence tick to tick.
        self.move_frac_xz[0] = next_move_frac_x;
        self.move_frac_y = next_move_frac_y;
        self.move_frac_xz[1] = next_move_frac_z;
        if v[0] == move_x {
            self.vel[0] = physical_vel[0];
        } else {
            self.vel_frac_xz[0] = 0;
        }
        if v[1] == move_y {
            self.vel[1] = physical_vel[1];
        } else {
            self.vel_frac_y = 0;
        }
        if v[2] == move_z {
            self.vel[2] = physical_vel[2];
        } else {
            self.vel_frac_xz[1] = 0;
        }
        self.on_ground = false;
        self.ground_mover = -1;
    }

    #[optimize(size)]
    /// Swim physics inside a func_water volume: move along the LOOK direction
    /// (pitch included), jump paddles straight up, and idle sinks slowly.
    pub fn update_swim(
        &mut self,
        map: &Map,
        movers: &[Mover],
        water_level: u8,
        water_jump: &mut WaterJumpState,
        fwd: i32,
        strafe: i32,
        jump: bool,
        yaw: u16,
        pitch: i16,
    ) {
        use crate::ground_logic::integrate_planar_q6 as integrate;
        let head = self.head(map);
        let s = sincos::sin_q12(yaw);
        let c = sincos::sin_q12((yaw + 1024) & 0xFFF);

        let mut f = [
            self.vel[0] * PLANAR_FRAC_ONE + self.vel_frac_xz[0] as i32,
            self.vel[1] * PLANAR_FRAC_ONE + self.vel_frac_y as i32,
            self.vel[2] * PLANAR_FRAC_ONE + self.vel_frac_xz[1] as i32,
        ];

        // A water jump in flight just coasts: no input, drag or gravity, with
        // the wall push re-asserted every tick.
        if water_jump.active() {
            water_jump.ticks -= 1;
            if water_level == 0 {
                water_jump.clear();
            }
            f[0] = water_jump.dir_x_q6 as i32;
            f[2] = water_jump.dir_z_q6 as i32;
            let (mx, nx) = integrate(f[0], self.move_frac_xz[0]);
            let (my, ny) = integrate(f[1], self.move_frac_y);
            let (mz, nz) = integrate(f[2], self.move_frac_xz[1]);
            let (p, clipped) = slide_move(map, head, movers, self.pos, [mx, my, mz]);
            self.pos = p;
            (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(f[0]);
            (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(f[2]);
            self.move_frac_xz[0] = if clipped[0] == mx { nx } else { 0 };
            self.move_frac_xz[1] = if clipped[2] == mz { nz } else { 0 };
            if clipped[1] == my {
                (self.vel[1], self.vel_frac_y) = split_planar_round(f[1]);
                self.move_frac_y = ny;
            } else {
                self.vel[1] = clipped[1];
                self.vel_frac_y = 0;
                self.move_frac_y = 0;
            }
            self.on_ground = false;
            self.ground_mover = -1;
            return;
        }

        let pa = (pitch as i32 & 0xFFF) as u16;
        let sp = sincos::sin_q12(pa);
        let cp = sincos::sin_q12((pa + 1024) & 0xFFF);
        let view = [(s * cp) >> 12, sp, (c * cp) >> 12];
        let right = [c, 0, -s];

        // Waist-deep and facing a low ledge with open air above it: launch.
        let mut launched = false;
        if water_level == 2
            && f[1] >= WATERJUMP_MIN_FALL_Q6
            && ((f[0] == 0 && f[2] == 0) || f[0] * s + f[2] * c >= 0)
        {
            let reach = [(s * WATERJUMP_PROBE) >> 12, 0, (c * WATERJUMP_PROBE) >> 12];
            let low = [self.pos[0], self.pos[1] + WATERJUMP_LOW_HEIGHT, self.pos[2]];
            let wall = trace_point_all(map, movers, low, add(low, reach), -1);
            if wall.frac < 4096 && wall.normal[1].abs() < WATERJUMP_MAX_WALL_NY {
                let high = [self.pos[0], self.pos[1] + self.half_height(), self.pos[2]];
                let over = trace_point_all(map, movers, high, add(high, reach), -1);
                if !over.startsolid && !over.allsolid && over.frac == 4096 {
                    water_jump.ticks = WATERJUMP_TICKS;
                    water_jump.dir_x_q6 = ((-wall.normal[0] * WATERJUMP_PUSH_Q6) >> 12) as i16;
                    water_jump.dir_z_q6 = ((-wall.normal[2] * WATERJUMP_PUSH_Q6) >> 12) as i16;
                    f[1] = WATERJUMP_UP_Q6;
                    launched = true;
                }
            }
        }
        if jump && !launched {
            f[1] = SWIM_PADDLE * PLANAR_FRAC_ONE;
        }

        // PM_WaterMove adds the whole current before measuring drag and
        // accelerating. Keep it through the step and collision traces.
        let current = base_velocity();
        for axis in 0..3 {
            f[axis] += current[axis];
        }

        // Water friction: the original keeps 1 - 0.05 * sv_friction (4) of the
        // speed each tick, scaled by the toucher's friction.
        let speed = isqrt_i32(
            (f[0] * f[0])
                .saturating_add(f[1] * f[1])
                .saturating_add(f[2] * f[2]),
        );
        let friction = unsafe { FRICTION_SCALE };
        let mut kept = speed;
        if speed > 0 {
            kept = (speed * player_rules::water_keep_q12(friction)) >> 12;
            f[0] = f[0] * kept / speed;
            f[1] = f[1] * kept / speed;
            f[2] = f[2] * kept / speed;
        }

        // Wish: along the view (pitch included) with the stick, or a slow
        // sink when idle (-60 u/s scaled by the same 0.8 as the swim speed).
        let stick = isqrt_i32(fwd * fwd + strafe * strafe).min(128);
        let (wish_dir, wish_speed) = if stick == 0 {
            ([0, -4096, 0], player_rules::SWIM_SINK_Q6)
        } else {
            let w = [
                (view[0] * fwd + right[0] * strafe) / 128,
                (view[1] * fwd) / 128,
                (view[2] * fwd + right[2] * strafe) / 128,
            ];
            let mag = isqrt_i32(w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).max(1);
            (
                [w[0] * 4096 / mag, w[1] * 4096 / mag, w[2] * 4096 / mag],
                player_rules::SWIM_WISH_Q6 * stick / 128,
            )
        };
        // The deficit is measured against the whole speed left after the
        // friction, not its component along the wish direction.
        let gap = wish_speed - kept;
        if gap > 0 {
            let accel = player_rules::accel_step(gap, wish_speed, friction);
            f[0] += (wish_dir[0] * accel) >> 12;
            f[1] += (wish_dir[1] * accel) >> 12;
            f[2] += (wish_dir[2] * accel) >> 12;
        }

        let (mx, nx) = integrate(f[0], self.move_frac_xz[0]);
        let (my, ny) = integrate(f[1], self.move_frac_y);
        let (mz, nz) = integrate(f[2], self.move_frac_xz[1]);
        let step = [mx, my, mz];

        // Step out onto a lip: if the destination is inside a ledge but the
        // column just above it is open, drop a vertical line there instead of
        // sliding (the requested velocity is reported unclipped).
        let dest = add(self.pos, step);
        let raised = [dest[0], dest[1] + STEP_UP + 1, dest[2]];
        let down = trace_all(map, head, movers, raised, dest);
        // PM_PlayerTrace reports a start inside any solid entity as startsolid; trace_all hides
        // that for movers, so a lip step from a point already inside one (a grate lifting
        // over a swimmer, c1a1b) would walk the player through it.
        let moved = if !down.startsolid
            && !down.allsolid
            && movers_clear_at_hull(map, movers, raised, head)
        {
            self.pos = lerp_q12(raised, dest, down.frac);
            step
        } else {
            let (p, v) = slide_move(map, head, movers, self.pos, step);
            self.pos = p;
            v
        };

        // PM_PlayerMove removes base velocity after clipping. A sliding
        // axis loses its remainder, but the flow still has all six bits.
        let mut residue = [nx, ny, nz];
        for axis in 0..3 {
            if moved[axis] != step[axis] {
                f[axis] = moved[axis] * PLANAR_FRAC_ONE;
                residue[axis] = 0;
            }
            f[axis] -= current[axis];
        }
        (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(f[0]);
        self.set_vertical_velocity_q6(f[1]);
        (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(f[2]);
        self.move_frac_xz = [residue[0], residue[2]];
        self.move_frac_y = residue[1];
        self.on_ground = false;
        self.ground_mover = -1;
    }

    #[optimize(size)]
    /// Advance the player one frame. `fwd`/`strafe` are analog deltas in
    /// `-128..=127` (D-pad sends ±127) relative to `yaw` (Q0.12); `jump`
    /// triggers when grounded. Sample `player_rules::walk_limit` before
    /// changing the duck hull or starting a jump.
    ///
    /// The horizontal model (`apply_wish_motion`): friction drops speed toward
    /// zero on the ground, acceleration adds along the wish DIRECTION capped by
    /// the speed deficit, and air control can only add up to AIR_WISH_CAP along
    /// the stick -- it never brakes, so knockback/longjump momentum carries.
    #[cfg_attr(feature = "deep-reference-trace", inline(never))]
    pub fn update(
        &mut self,
        map: &Map,
        movers: &[Mover],
        fwd: i32,
        strafe: i32,
        jump: bool,
        duck_window: u8,
        yaw: u16,
        pitch: i16,
        wish_limit_q6: i32,
    ) {
        self.land_impact_q6 = 0;
        let was_air = !self.on_ground;
        // The fall speed is recorded and the first gravity half-step and the
        // jump run before choosing between ground and air movement. In
        // particular, a successful jump clears onground before friction and
        // acceleration, so its first horizontal command is capped to the
        // 30-u/s air wish speed. Doing horizontal movement first launched the
        // c1a1d crate jump at ground speed; the combined sweep hit the platform
        // edge and discarded part of the otherwise-correct vertical rise.
        let fall_speed_q6 = if was_air {
            (-self.vertical_velocity_q6()).max(0)
        } else {
            0
        };
        let gravity_q6 = gravity_step_q6();
        let gravity_pre_q6 = gravity_q6 / 2;
        let gravity_post_q6 = gravity_q6 - gravity_pre_q6;
        let mut vertical_q6 = self.vertical_velocity_q6();
        if self.on_ground {
            vertical_q6 = 0;
            if jump {
                let using = wish_limit_q6 < player_rules::WALK_Q6;
                vertical_q6 = self.jump_launch(duck_window, yaw, pitch, using);
                // One half gravity step is applied before the air-movement
                // step; the second one follows the move.
                vertical_q6 -= gravity_pre_q6;
                self.on_ground = false;
            }
        } else {
            vertical_q6 -= gravity_pre_q6;
        }
        self.set_vertical_velocity_q6(vertical_q6);

        // Wish direction, ground friction and acceleration, then the
        // integrate / step / settle tail. Both are rewritten from the specs.
        let edge = self.on_ground && self.at_edge(map, movers);
        self.apply_wish_motion(fwd, strafe, yaw, edge, wish_limit_q6);
        self.walk_move_tail(map, movers, jump, was_air, fall_speed_q6, gravity_post_q6);
    }

    /// The horizontal part of a ground jump and its vertical launch speed (Q6).
    /// The long jump module fires for a jump with duck held inside the second
    /// after the duck press (`duck_window`), while moving faster than 50 u/s,
    /// and throws Gordon along where he LOOKS: the horizontal part of the view
    /// direction at 560 u/s, so pitch shortens it and a strafing runner still
    /// goes where he faces. Any other jump above 1.7 x the run speed is cut to
    /// 65% of that first.
    #[inline(never)]
    #[cfg_attr(target_arch = "mips", optimize(size))]
    fn jump_launch(&mut self, duck_window: u8, yaw: u16, pitch: i16, using: bool) -> i32 {
        let (fx, fz) = self.planar_velocity_q6();
        if unsafe { LONGJUMP } && player_rules::longjump_ready(true, true, duck_window, fx, fz) {
            let sy = sincos::sin_q12(yaw);
            let cy = sincos::sin_q12((yaw + 1024) & 0xFFF);
            let pa = (pitch as i32 & 0xFFF) as u16;
            let cp = sincos::sin_q12((pa + 1024) & 0xFFF);
            let (lx, lz) = player_rules::longjump_velocity(sy, cy, cp);
            (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(lx);
            (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(lz);
            LONGJUMP_UP_Q6
        } else {
            let (cx, cz) = player_rules::bunny_cap(fx, fz, using);
            if (cx, cz) != (fx, fz) {
                (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(cx);
                (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(cz);
            }
            JUMP_Q6
        }
    }

    /// Wish direction, ground friction (scaled by the func_friction multiplier)
    /// and ground / air acceleration for one tick: turns `fwd`/`strafe`/`yaw`
    /// into the post-acceleration horizontal velocity in `vel` / `vel_frac_xz`.
    /// Specified in SPEC-friction-accel.
    #[inline(always)]
    fn apply_wish_motion(
        &mut self,
        fwd: i32,
        strafe: i32,
        yaw: u16,
        edge: bool,
        wish_limit_q6: i32,
    ) {
        let s = sincos::sin_q12(yaw);
        let c = sincos::sin_q12((yaw + 1024) & 0xFFF);
        let wx = (s * fwd + c * strafe) / 128;
        let wz = (c * fwd - s * strafe) / 128;
        let wish_mag = isqrt_i32(wx * wx + wz * wz);
        let wish_speed = player_rules::walk_wish_q6(wish_mag, wish_limit_q6);
        let (mut fx, mut fz) = self.planar_velocity_q6();

        if self.on_ground {
            let speed = isqrt_i32(fx * fx + fz * fz);
            if speed > 0 {
                let floor = STOP_SPEED * PLANAR_FRAC_ONE;
                let mut drop = ((speed.max(floor) / 5) * unsafe { FRICTION_SCALE }) >> 12;
                if edge {
                    drop *= 2;
                }
                let scale = (speed - drop).max(0) * 4096 / speed;
                fx = mul_q12_round(fx, scale);
                fz = mul_q12_round(fz, scale);
            }
        }

        if wish_speed > 0 {
            let dir_x = wx * 4096 / wish_mag;
            let dir_z = wz * 4096 / wish_mag;
            let dot = fx * dir_x + fz * dir_z;
            let along = if dot >= 0 {
                (dot + 2048) >> 12
            } else {
                -((-dot + 2048) >> 12)
            };
            let target = if self.on_ground {
                wish_speed
            } else {
                wish_speed.min(AIR_WISH_CAP_Q6)
            };
            let gap = target - along;
            if gap > 0 {
                let take = player_rules::accel_step(gap, wish_speed, unsafe { FRICTION_SCALE });
                fx += mul_q12_round(take, dir_x);
                fz += mul_q12_round(take, dir_z);
            }
        }

        (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(fx);
        (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(fz);
    }

    /// Displacement integration, flat move, stair-step attempt and choice,
    /// velocity / residue reconciliation and ground classification, i.e. the
    /// whole tail of `update` after acceleration. Specified in SPEC-walkstep.
    #[inline(always)]
    fn walk_move_tail(
        &mut self,
        map: &Map,
        movers: &[Mover],
        jump: bool,
        was_air: bool,
        fall_speed_q6: i32,
        gravity_post_q6: i32,
    ) {
        use crate::ground_logic as gl;
        // Only the deep trace records the jump flag.
        let _ = jump;
        let head = self.head(map);
        let start = self.pos;
        let [base_x, _, base_z] = base_velocity();

        // This tick's displacement from the Q6 velocity and the carried
        // position residue.
        let fine = [
            self.vel[0] * PLANAR_FRAC_ONE + self.vel_frac_xz[0] as i32,
            self.vertical_velocity_q6(),
            self.vel[2] * PLANAR_FRAC_ONE + self.vel_frac_xz[1] as i32,
        ];
        let prior_carry_y = self.move_frac_y;
        let (move_x, next_x) = gl::integrate_planar_q6(fine[0] + base_x, self.move_frac_xz[0]);
        let (mut move_y, next_y) = gl::integrate_planar_q6(fine[1], prior_carry_y);
        // On a steep walkable floor the settling unit of downward motion would
        // clip into a sideways slide; the floor snap restores the contact.
        if self.on_ground && move_y < 0 && unsafe { FLOOR_NY } <= STEEP_FLOOR_NY {
            move_y = 0;
        }
        let (move_z, next_z) = gl::integrate_planar_q6(fine[2] + base_z, self.move_frac_xz[1]);
        let physical_vel = self.vel;
        let move_vel = [move_x, move_y, move_z];
        #[cfg(feature = "deep-reference-trace")]
        crate::reference_trace::player_motion(
            unsafe { PLAYER_STEP_TICK },
            start,
            was_air,
            jump,
            self.ground_mover as i32,
            fine,
            prior_carry_y,
            [move_x, move_y, move_z],
            next_y,
        );

        let preceding_touches = player_touches();
        let mut rising = RisingSlide {
            xz_q6: [fine[0], fine[2]],
            clipped: false,
        };
        let track_rise = move_y > 0 && !self.on_ground && base_x == 0 && base_z == 0;
        let (flat_pos, flat_vel) = slide_move_inner(
            map,
            head,
            movers,
            start,
            move_vel,
            track_rise.then_some(&mut rising),
        );
        let flat_touches = player_touches();
        let mut new_pos = flat_pos;
        let mut moved = flat_vel;
        let mut step_ground: Option<(i16, i8)> = None;

        if self.on_ground && (move_vel[0] != 0 || move_vel[2] != 0) {
            // Try the same move from one stair higher, then settle back down.
            let lift = if prior_carry_y < 0 {
                STEP_UP - 1
            } else {
                STEP_UP
            };
            let up = trace_all(
                map,
                head,
                movers,
                start,
                [start[0], start[1] + lift, start[2]],
            );
            let up_pos = [start[0], start[1] + ((lift * up.frac) >> 12), start[2]];
            let level_vel = [move_vel[0], 0, move_vel[2]];
            restore_player_touches(preceding_touches);
            let (raised_pos, step_vel) = slide_move(map, head, movers, up_pos, level_vel);
            let floor_end = [raised_pos[0], raised_pos[1] - STEP_UP, raised_pos[2]];
            let down = trace_all(map, head, movers, raised_pos, floor_end);
            let (step_y, step_residue) =
                gl::ground_contact_q6(raised_pos[1], floor_end[1], down.frac);
            let step_pos = [raised_pos[0], step_y, raised_pos[2]];
            let landed = !down.startsolid
                && !down.allsolid
                && down.frac < 4096
                && down.normal[1] > GROUND_NY;
            let chose_step = landed && dist_xz(start, step_pos) > dist_xz(start, flat_pos);
            #[cfg(feature = "deep-reference-trace")]
            {
                let direct = trace_all(
                    map,
                    head,
                    movers,
                    start,
                    [start[0] + move_vel[0], start[1], start[2] + move_vel[2]],
                );
                let raised_direct = trace_all(
                    map,
                    head,
                    movers,
                    up_pos,
                    [up_pos[0] + move_vel[0], up_pos[1], up_pos[2] + move_vel[2]],
                );
                crate::reference_trace::player_step(
                    unsafe { PLAYER_STEP_TICK },
                    PlayerStepProbe {
                        head,
                        move_delta: move_vel,
                        direct_frac: direct.frac,
                        direct_normal: direct.normal,
                        flat_pos,
                        up_frac: up.frac,
                        up_startsolid: up.startsolid,
                        up_pos,
                        raised_direct_frac: raised_direct.frac,
                        raised_direct_normal: raised_direct.normal,
                        raised_pos,
                        down_frac: down.frac,
                        down_startsolid: down.startsolid,
                        down_normal: down.normal,
                        step_pos,
                        landed,
                        chose_step,
                    },
                );
            }
            if chose_step {
                note_player_touch(down.mover);
                new_pos = step_pos;
                moved = [step_vel[0], flat_vel[1], step_vel[2]];
                step_ground = Some((down.mover as i16, step_residue));
                unsafe { FLOOR_NY = down.normal[1] as i16 };
            } else {
                restore_player_touches(flat_touches);
            }
        }
        self.pos = new_pos;

        // Reconcile velocity and residues: an axis the world clipped loses its
        // sub-unit state, an untouched one keeps the unrounded velocity.
        if moved[0] != move_vel[0] {
            (self.vel[0], self.vel_frac_xz[0]) =
                split_planar_round(moved[0] * PLANAR_FRAC_ONE - base_x);
            self.move_frac_xz[0] = 0;
        } else {
            self.vel[0] = physical_vel[0];
            self.move_frac_xz[0] = next_x;
        }
        if moved[2] != move_vel[2] {
            (self.vel[2], self.vel_frac_xz[1]) =
                split_planar_round(moved[2] * PLANAR_FRAC_ONE - base_z);
            self.move_frac_xz[1] = 0;
        } else {
            self.vel[2] = physical_vel[2];
            self.move_frac_xz[1] = next_z;
        }
        if rising.clipped && moved[1] == move_y {
            (self.vel[0], self.vel_frac_xz[0]) = split_planar_round(rising.xz_q6[0]);
            (self.vel[2], self.vel_frac_xz[1]) = split_planar_round(rising.xz_q6[1]);
            self.move_frac_xz = [0; 2];
        }
        let vertical_q6 = if moved[1] != move_vel[1] {
            self.vel_frac_y = 0;
            self.move_frac_y = 0;
            moved[1] * PLANAR_FRAC_ONE
        } else {
            self.move_frac_y = next_y;
            fine[1]
        };

        if let Some((mover, residue)) = step_ground {
            self.on_ground = true;
            self.ground_mover = mover;
            self.move_frac_y = residue;
            self.vel[1] = 0;
            self.vel_frac_y = 0;
            return;
        }

        let probe_end = [new_pos[0], new_pos[1] - GROUND_PROBE_DOWN, new_pos[2]];
        let probe = trace_all(map, head, movers, new_pos, probe_end);
        self.on_ground = probe.frac < 4096 && probe.normal[1] > GROUND_NY;
        if self.on_ground {
            unsafe { FLOOR_NY = probe.normal[1] as i16 };
            self.ground_mover = probe.mover as i16;
            let (y, residue) = gl::ground_contact_q6(new_pos[1], probe_end[1], probe.frac);
            #[cfg(feature = "deep-reference-trace")]
            crate::reference_trace::player_ground(
                unsafe { PLAYER_STEP_TICK },
                new_pos[1],
                probe_end[1],
                probe.frac,
                probe.normal,
                y,
                residue,
            );
            self.pos[1] = y;
            self.move_frac_y = residue;
            self.vel[1] = 0;
            self.vel_frac_y = 0;
            if was_air && fall_speed_q6 > 0 {
                self.land_impact_q6 = fall_speed_q6.min(255 * PLANAR_FRAC_ONE) as u16;
            }
        } else {
            self.ground_mover = -1;
            self.set_vertical_velocity_q6(vertical_q6 - gravity_post_q6);
        }
    }
}

/// Probe-only: true when the standing player hull at `pos` is clear of the world brushes.
#[cfg(any(feature = "interaction-probe", feature = "logic-sweep"))]
pub fn probe_pos_free(map: &Map, pos: [i32; 3], crouch: bool) -> bool {
    let head = if crouch {
        map.hull3_head
    } else {
        map.hull1_head
    };
    head >= 0 && !trace(map, head, pos, pos).startsolid
}

/// Probe-only: the hull at `pos` is free and a floor lies within 40 units below it.
#[cfg(any(feature = "interaction-probe", feature = "logic-sweep"))]
pub fn probe_pos_supported(map: &Map, pos: [i32; 3], crouch: bool) -> bool {
    let head = if crouch {
        map.hull3_head
    } else {
        map.hull1_head
    };
    if head < 0 {
        return false;
    }
    let t = trace(map, head, pos, [pos[0], pos[1] - 40, pos[2]]);
    !t.startsolid && t.frac < 4096
}

#[cfg(test)]
mod impulse_tests {
    use super::Player;

    #[test]
    fn movement_rounds_half_steps_away_from_zero_and_retains_every_fraction() {
        for value in (-131072..=131072).chain([i32::MIN, i32::MAX]) {
            let (whole, rem) = super::split_planar_round(value);
            let n = i64::from(value);
            assert_eq!(i64::from(whole), n.signum() * ((n.abs() + 32) >> 6));
            assert_eq!(i64::from(whole) * 64 + i64::from(rem), n);
        }
    }

    #[test]
    fn leaving_flow_preserves_fractional_momentum_in_both_directions() {
        let mut p = Player::new([0; 3]);
        p.add_actor_impulse([15, 12, -4]);
        p.release_field([-29, -96, 160]);
        assert_eq!(p.planar_velocity_q6(), (-15, 160));
        assert_eq!(p.vertical_velocity_q6(), -86);
        p.release_field([29, 96, -160]);
        assert_eq!(p.planar_velocity_q6(), (15, -4));
        assert_eq!(p.vertical_velocity_q6(), 12);
        p.add_vertical_push_q6(-96);
        assert_eq!(p.vertical_velocity_q6(), 8);
    }

    #[test]
    fn attacks_add_to_movement_and_only_a_fast_upward_launch_clears_ground() {
        let mut p = Player::new([0; 3]);
        p.on_ground = true;
        p.add_actor_impulse([18, 0, -31]);
        p.add_actor_impulse([-317, 42, 19]);
        assert_eq!(p.planar_velocity_q6(), (-299, -12));
        assert_eq!(p.vertical_velocity_q6(), 42);
        assert!(p.on_ground);
        p.add_actor_impulse([0, 9 * 64 - 42, 0]);
        assert!(p.on_ground);
        p.add_actor_impulse([0, 1, 0]);
        assert!(!p.on_ground);
        p.add_actor_impulse([0, -1, 0]);
        assert!(!p.on_ground);
    }
}

#[cfg(test)]
mod mover_box_tests {
    use super::*;

    /// The trace loop's hoisted box test answers exactly as the per-mover segment test.
    #[test]
    fn the_hoisted_segment_box_matches_the_segment_test() {
        let mut s = 0x1234_5678u32;
        let mut r = |m: i32| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % (2 * m as u32 + 1)) as i32 - m
        };
        for _ in 0..200_000 {
            let mv = Mover {
                head: 0,
                head0: 0,
                off: [0; 3],
                center: [r(300), r(300), r(300)],
                radius: r(80).max(0) as u16,
                id: 0,
                cells: 0,
                rc: 4096,
                rs: 0,
            }
            .placed();
            let p1 = [r(400), r(400), r(400)];
            let p2 = [r(400), r(400), r(400)];
            let low = [p1[0].min(p2[0]), p1[1].min(p2[1]), p1[2].min(p2[2])];
            let high = [p1[0].max(p2[0]), p1[1].max(p2[1]), p1[2].max(p2[2])];
            assert_eq!(
                mover_may_touch_segment(&mv, p1, p2),
                mover_may_touch_bounds(&mv, &low, &high)
            );
            let shared = mv.in_cells(box_cells(&low, &high));
            assert!(shared || !mover_may_touch_bounds(&mv, &low, &high));
        }
    }
}
