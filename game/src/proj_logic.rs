//! Flight rules of the player's projectiles: the RPG rocket's ignition and
//! boost, the hive hand's tracking hornets, swept contact tests and the
//! bounce of a thrown charge.
//!
//! Pure integer arithmetic so the host runner can exercise it (`hl-logic-tests`
//! includes this file by path). Velocities are world units per 20 Hz tick
//! (retail units per second divided by 20); directions are q12 unit vectors.
//!
//! The rocket, hornet and bounce rules here are proven by the host runner but not called by the
//! game, which flies rockets and bounces charges with `throwable.rs`: two versions of one job,
//! left open until one is shown to match the retail game.
#![cfg_attr(target_arch = "mips", allow(dead_code))]

use psx_math::{int32::mul_div_i32, Wide};

/// EV_GetDefaultShellInfo. The view rows are right, down, forward.
/// Return position and velocity in sixteenths of a world unit per tick.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn shell_motion(
    eye: [i32; 3],
    view: &[[i16; 3]; 3],
    movement: [i32; 3],
    shotgun: bool,
    right: i32,
    up: i32,
) -> ([i32; 3], [i16; 3]) {
    let (side, ahead) = if shotgun { (6, 32) } else { (4, 20) };
    let mut pos = [0; 3];
    let mut velocity = [0; 3];
    for i in 0..3 {
        let r = view[0][i] as i32;
        let d = view[1][i] as i32;
        let f = view[2][i] as i32;
        pos[i] = (eye[i] << 4) + ((r * side + d * 12 + f * ahead) >> 8);
        velocity[i] = ((movement[i] << 4) + (r * right - d * up + f * 25) / 5120) as i16;
    }
    (pos, velocity)
}

pub const fn shells_ejected(shotgun: bool, secondary: bool) -> u8 {
    if shotgun && secondary {
        2
    } else {
        1
    }
}

/// Entry fraction (Q12 of p1->p2) of a segment into an axis-aligned box.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn segment_box_frac(p1: [i32; 3], p2: [i32; 3], mins: [i32; 3], maxs: [i32; 3]) -> Option<i32> {
    let (mut lo, mut hi) = (0i32, 4096i32);
    let mut axis = 0usize;
    while axis < 3 {
        let d = p2[axis] - p1[axis];
        if d == 0 {
            if p1[axis] < mins[axis] || p1[axis] > maxs[axis] {
                return None;
            }
        } else {
            let a = mul_div_i32(mins[axis] - p1[axis], 4096, d);
            let b = mul_div_i32(maxs[axis] - p1[axis], 4096, d);
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
            if lo > hi {
                return None;
            }
        }
        axis += 1;
    }
    Some(lo)
}

/// Number of discrete samples and upper offset from the eyes for
/// CBasePlayer::BodyTarget (0.5 to 1.1 times the standing or ducked view).
#[inline(always)]
pub fn body_target_range(view: i32) -> (u32, i32) {
    let above = view / 10;
    ((view / 2 + above + 1) as u32, above)
}

/// A player or brush at the same fraction wins ties. Carry the hitbox
/// along with the distance so a later rejected actor cannot change damage.
#[inline(always)]
pub fn first_body(
    count: usize,
    shooter: usize,
    mut limit: i32,
    mut contact: impl FnMut(usize) -> Option<(i32, u8)>,
) -> Option<(usize, i32, u8)> {
    let mut hit = None;
    for i in 0..count {
        if i == shooter {
            continue;
        }
        if let Some((fraction, group)) = contact(i) {
            if fraction < limit {
                limit = fraction;
                hit = Some((i, fraction, group));
            }
        }
    }
    hit
}

/// Same conservative actor bounds as the laser trace. Skip pose decoding
/// for bodies well outside the segment.
#[inline(always)]
pub fn bullet_near(a: [i32; 3], b: [i32; 3], q: [i32; 3]) -> bool {
    (a[0].min(b[0]) - 64..=a[0].max(b[0]) + 64).contains(&q[0])
        && (a[2].min(b[2]) - 64..=a[2].max(b[2]) + 64).contains(&q[2])
        && (a[1].min(b[1]) - 96..=a[1].max(b[1]) + 96).contains(&q[1])
}

/// A point spit travels up to 45 units per tick. Bound the candidate by
/// the nearest obstruction so a later touch cannot override a wall hit.
/// 4097 means no obstruction, making an exact endpoint hit valid.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn point_contact(
    from: [i32; 3],
    to: [i32; 3],
    bounds: ([i32; 3], [i32; 3]),
    limit: i32,
) -> Option<i32> {
    for axis in 0..3 {
        if from[axis].min(to[axis]) > bounds.1[axis] || from[axis].max(to[axis]) < bounds.0[axis] {
            return None;
        }
    }
    segment_box_frac(from, to, bounds.0, bounds.1).filter(|&t| t < limit)
}

/// A rocket's velocity is kept in sixteenths of a unit per tick (the same
/// representation the grunt's grenade uses) so its slow decay is not eaten by
/// whole-unit rounding.
///
/// Ticks a launched rocket coasts before its motor lights (0.4 s).
pub const ROCKET_IGNITE_TICKS: u32 = 8;
/// Ticks of motor boost after ignition (1.0 s).
pub const ROCKET_BOOST_TICKS: u32 = 20;
/// Launch speed (250 u/s).
pub const ROCKET_LAUNCH_SPEED_Q4: i32 = 200;
/// Boost per 0.1 s think (400 u/s) and the top speed (2000 u/s, 300 u/s in water).
pub const ROCKET_BOOST_STEP_Q4: i32 = 320;
pub const ROCKET_TOP_SPEED_Q4: i32 = 1600;
pub const ROCKET_TOP_SPEED_WATER_Q4: i32 = 240;
/// Below this speed (1500 u/s) a coasting rocket in the air detonates.
pub const ROCKET_STALL_SPEED_Q4: i32 = 1200;
/// Half of the per-tick gravity of the coasting rocket (gravity 0.5 of
/// 800 u/s^2 is one unit per tick squared), applied either side of the move.
pub const ROCKET_COAST_HALF_GRAVITY_Q4: i32 = 8;

/// Length of a velocity.
#[optimize(size)]
pub fn speed(v: [i32; 3]) -> i32 {
    // The sum of squares, saturated at i32::MAX before the root as it always was.
    let sq = |c: i32| c.unsigned_abs().saturating_mul(c.unsigned_abs());
    let s = sq(v[0]).saturating_add(sq(v[1])).saturating_add(sq(v[2]));
    psx_math::int32::isqrt_i32(s.min(i32::MAX as u32) as i32)
}

/// One 0.1 s think of a lit rocket: `v` is its velocity (q4), `dir` the unit
/// direction it steers to (the best laser spot, else the way it points),
/// `since_ignite` the ticks since ignition. Returns the new velocity and
/// whether the rocket has run out of speed and detonates.
///
/// During the first second the old velocity keeps a fifth of its weight and the
/// new heading takes the rest, at the old speed times 0.8 plus 400 u/s; after
/// that it only holds 0.798 of its speed and detonates in air below 1500 u/s.
#[inline(never)]
#[optimize(size)]
pub fn rocket_think(
    v: [i32; 3],
    dir: [i32; 3],
    since_ignite: u32,
    in_water: bool,
) -> ([i32; 3], bool) {
    let s = speed(v);
    let boost = since_ignite < ROCKET_BOOST_TICKS;
    let along = if boost {
        (s * 4 + 2) / 5 + ROCKET_BOOST_STEP_Q4
    } else {
        (s * 798 + 500) / 1000
    };
    let mut out = [0i32; 3];
    for a in 0..3 {
        // a fifth of the old velocity (819/4096) plus the new heading, rounded
        out[a] = Wide::mul(v[a], 819)
            .mul_add(dir[a], along)
            .plus(2048)
            .shr_i32(12);
    }
    let cap = if in_water {
        ROCKET_TOP_SPEED_WATER_Q4
    } else {
        ROCKET_TOP_SPEED_Q4
    };
    let len = speed(out);
    if boost && len > cap {
        for a in 0..3 {
            out[a] = psx_math::int32::mul_div_i32(out[a], cap, len);
        }
    }
    let stalled = !boost && !in_water && len < ROCKET_STALL_SPEED_Q4;
    (out, stalled)
}

/// Advance a position by a q4 velocity for one tick, carrying the sub-unit
/// remainder, with `half_gravity_q4` taken off the vertical speed either side
/// of the move. Returns the whole-unit step.
#[inline(never)]
#[optimize(size)]
pub fn integrate_q4(vel: &mut [i32; 3], rem: &mut [i8; 3], half_gravity_q4: i32) -> [i32; 3] {
    vel[1] -= half_gravity_q4;
    let mut step = [0i32; 3];
    for a in 0..3 {
        let total = vel[a] + rem[a] as i32;
        step[a] = total.div_euclid(16);
        rem[a] = total.rem_euclid(16) as i8;
    }
    vel[1] -= half_gravity_q4;
    step
}

/// The squared distance from `p` to the segment `a`..`b`.
#[cfg(test)]
pub fn segment_point_dist2(a: [i32; 3], b: [i32; 3], p: [i32; 3]) -> i64 {
    let ab = [
        (b[0] - a[0]) as i64,
        (b[1] - a[1]) as i64,
        (b[2] - a[2]) as i64,
    ];
    let ap = [
        (p[0] - a[0]) as i64,
        (p[1] - a[1]) as i64,
        (p[2] - a[2]) as i64,
    ];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t_num = (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]).clamp(0, len2.max(0));
    let c = if len2 == 0 {
        [0, 0, 0]
    } else {
        [
            ab[0] * t_num / len2,
            ab[1] * t_num / len2,
            ab[2] * t_num / len2,
        ]
    };
    let d = [ap[0] - c[0], ap[1] - c[1], ap[2] - c[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// The point of the segment `a`..`b` nearest to `p`, and its position along
/// the segment (q12).
#[inline(never)]
#[optimize(size)]
pub fn segment_closest(a: [i32; 3], b: [i32; 3], p: [i32; 3]) -> ([i32; 3], i32) {
    // Segments here are shorter than 3,000 units, so every dot product fits 32 bits.
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    if len2 <= 0 {
        return (a, 0);
    }
    let mut t = (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]).clamp(0, len2);
    let mut l = len2;
    while l >= 1 << 19 {
        t >>= 1;
        l >>= 1;
    }
    let q12 = t * 4096 / l;
    (
        [
            a[0] + ((ab[0] * q12) >> 12),
            a[1] + ((ab[1] * q12) >> 12),
            a[2] + ((ab[2] * q12) >> 12),
        ],
        q12,
    )
}

/// Whether the actor cylinder (centre `c`, radius `r`, half-height `hh`) is
/// touched by a projectile of radius `pad` travelling `a`..`b`. Returns where
/// along the segment (q12) it first comes within reach.
#[inline(never)]
pub fn segment_hits_cylinder(
    a: [i32; 3],
    b: [i32; 3],
    c: [i32; 3],
    r: i32,
    hh: i32,
    pad: i32,
) -> Option<i32> {
    let (near, t) = segment_closest(a, b, c);
    let dx = near[0] - c[0];
    let dz = near[2] - c[2];
    let lim = r + pad;
    if dx * dx + dz * dz <= lim * lim && ((near[1] - c[1]).abs()) <= hh + pad {
        Some(t)
    } else {
        None
    }
}

/// Velocity after a bounce off a surface with unit normal `n` (q12): the part
/// along the normal is reversed and scaled to `1 - keep_q8/256` of itself
/// (the retail clip with a backoff of 2 minus the entity's friction), the
/// sliding part is kept.
#[inline(never)]
pub fn bounce(v: [i32; 3], n: [i32; 3], friction_q8: i32) -> [i32; 3] {
    let dot = Wide::dot3(v, n) >> 12;
    // backoff = 2 - friction; the clip subtracts backoff * (v.n) * n
    let backoff_q8 = 2 * 256 - friction_q8;
    let mut out = [0i32; 3];
    for a in 0..3 {
        out[a] = (Wide::of(v[a]) - (Wide::of(n[a]).mul_w(dot).times(backoff_q8) >> 20)).low();
    }
    out
}

/// Whether a bouncing charge that touched a floor-like surface (normal up
/// component above 0.7) comes to rest: its upward speed fell under 60 u/s.
pub fn comes_to_rest(n_up_q12: i32, vy_after: i32) -> bool {
    n_up_q12 > 2867 && vy_after < 3
}

/// Number of ticks a primary hornet flies before its motor kicks in; the
/// type decides the cruise speed (red 600 u/s, orange 800 u/s).
pub const HORNET_LAUNCH_SPEED: i32 = 15;
pub const HORNET_RED_SPEED: i32 = 30;
pub const HORNET_ORANGE_SPEED: i32 = 40;
/// Life of a tracking hornet (5 s) and of a dart (4 s), in ticks.
pub const HORNET_LIFE: u8 = 100;
pub const HORNET_DART_LIFE: u8 = 80;
/// A hornet sees a target within 512 units and a 25 degree half-angle (cos 0.9).
pub const HORNET_SIGHT: i32 = 512;
pub const HORNET_FOV_COS_Q12: i32 = 3686;

/// Steering of one hornet think: `flight` and `to_enemy` are unit directions
/// (q12) of the current flight and of the line to the target, `red` the hornet
/// type. Returns the new velocity. A red hornet slows in proportion to how
/// wide the turn is (never backwards); an orange one keeps its speed.
#[inline(never)]
pub fn hornet_think(flight: [i32; 3], to_enemy: [i32; 3], red: bool) -> [i32; 3] {
    let dot = Wide::dot3(flight, to_enemy).shr_i32(12);
    let sum = [
        flight[0] + to_enemy[0],
        flight[1] + to_enemy[1],
        flight[2] + to_enemy[2],
    ];
    let len = speed(sum).max(1);
    let cruise = if red {
        HORNET_RED_SPEED
    } else {
        HORNET_ORANGE_SPEED
    };
    let scale = if red {
        // a flat-out reversal still crawls at a quarter of the speed
        let d = if dot <= 0 { 1024 } else { dot };
        psx_math::int32::mul_div_i32(cruise, d, 4096)
    } else {
        cruise
    };
    sum.map(|c| psx_math::int32::mul_div_i32(c, scale, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_ejection_follows_the_gun_and_the_running_player() {
        let level = [[4096, 0, 0], [0, -4096, 0], [0, 0, 4096]];
        let moving = [8, 0, -1];
        assert_eq!(
            shell_motion([0; 3], &level, moving, true, 50, 100),
            ([96, -192, 512], [168, 80, 4])
        );
        let up = [[4096, 0, 0], [0, 0, 4096], [0, 4096, 0]];
        assert_eq!(
            shell_motion([1; 3], &up, [0; 3], false, 70, 150),
            ([80, 336, 208], [56, 20, -120])
        );
        assert_eq!(shells_ejected(true, true), 2);
        assert_eq!(shells_ejected(true, false), 1);
        assert_eq!(shells_ejected(false, true), 1);
        assert_eq!(shells_ejected(false, false), 1);
    }

    #[test]
    fn npc_round_hits_the_first_bystander_preserving_its_box() {
        let contact = |i| match i {
            0 => Some((3000, 2)), // intended target
            1 => Some((900, 6)),  // bystander
            2 => panic!("the shooter cannot stop its own bullet"),
            3 => Some((2100, 1)), // a later head box
            _ => None,
        };
        assert_eq!(first_body(5, 2, 4097, contact), Some((1, 900, 6)));
        assert_eq!(first_body(5, 2, 1200, contact), Some((1, 900, 6)));
        assert_eq!(
            first_body(5, 2, 900, contact),
            None,
            "brush or player wins a tie"
        );
        assert_eq!(first_body(5, 2, 800, contact), None);
        let a = [0, 100, 1200];
        let b = [0, 0, 0];
        assert!(bullet_near(a, b, [64, -96, 200]));
        assert!(!bullet_near(b, a, [65, 0, 200]));
    }

    #[test]
    fn a_rocket_picks_up_400_units_a_second_every_think_then_caps() {
        let mut v = [0, 0, ROCKET_LAUNCH_SPEED_Q4];
        let dir = [0, 0, 4096];
        let mut speeds = std::vec::Vec::new();
        for think in 0..10u32 {
            let (nv, stalled) = rocket_think(v, dir, think * 2, false);
            assert!(!stalled);
            v = nv;
            speeds.push(speed(v));
        }
        // 250 u/s -> 650 -> 1050 -> 1450 (the retail 400 u/s steps) -> cap 2000
        let ups: std::vec::Vec<i32> = speeds.iter().map(|q| q * 20 / 16).collect();
        assert_eq!(&ups[..4], &[650, 1050, 1450, 1850]);
        assert!(ups[4] <= 2000 && ups[4] >= 1990, "{ups:?}");
    }

    #[test]
    fn a_rocket_loses_speed_slowly_then_detonates_when_it_stalls() {
        let mut v = [0, 0, ROCKET_TOP_SPEED_Q4];
        let dir = [0, 0, 4096];
        let mut thinks = 0;
        loop {
            let (nv, stalled) = rocket_think(v, dir, 40, false);
            v = nv;
            thinks += 1;
            if stalled || thinks > 1000 {
                break;
            }
        }
        // 2000 u/s * 0.998^n falls under 1500 u/s after about 140 thinks (14 s)
        assert!((120..170).contains(&thinks), "thinks {thinks}");
        let (_, stalled_in_water) = rocket_think([0, 0, 100], dir, 40, true);
        assert!(!stalled_in_water);
    }

    #[test]
    fn q4_integration_carries_fractions_and_gravity() {
        let mut v = [0, 0, 200]; // 12.5 units per tick
        let mut r = [0i8; 3];
        let mut z = 0;
        for _ in 0..8 {
            z += integrate_q4(&mut v, &mut r, 0)[2];
        }
        assert_eq!(z, 100); // 8 ticks at 12.5
                            // the coasting rocket falls 1 unit/tick^2: after 8 ticks about 32 units
        let mut v = [0, 0, 0];
        let mut r = [0i8; 3];
        let mut y = 0;
        for _ in 0..8 {
            y += integrate_q4(&mut v, &mut r, ROCKET_COAST_HALF_GRAVITY_Q4)[1];
        }
        assert!((-36..=-28).contains(&y), "{y}");
    }

    #[test]
    fn a_rocket_turns_most_of_the_way_to_the_spot_each_think() {
        let v = [0, 0, 800];
        let (nv, _) = rocket_think(v, [4096, 0, 0], 4, false);
        // 0.8 of the new heading, a fifth of the old one remains
        assert!(nv[0] > nv[2] * 3, "{nv:?}");
    }

    #[test]
    fn swept_distance_finds_a_target_between_two_samples() {
        let a = [0, 0, 0];
        let b = [0, 0, 100];
        assert_eq!(segment_point_dist2(a, b, [10, 0, 50]), 100);
        assert_eq!(segment_point_dist2(a, b, [0, 0, 150]), 50 * 50);
        assert_eq!(segment_point_dist2(a, b, [0, 0, -30]), 900);
        assert_eq!(segment_point_dist2(a, a, [3, 4, 0]), 25);
    }

    #[test]
    fn soldier_bullets_use_the_current_eye_and_body_height() {
        assert_eq!(body_target_range(28), (17, 2));
        assert_eq!(body_target_range(12), (8, 1));
        let intersects = |y, pos, half| {
            segment_hits_cylinder([-100, y, 0], [100, y, 0], [0, pos, 0], 16, half, 0).is_some()
        };
        assert!(intersects(0, 36, 36));
        assert!(intersects(42, 36, 36));
        assert!(intersects(36, 18, 18));
        assert!(!intersects(37, 18, 18));
        assert!(!intersects(73, 36, 36));
    }

    #[test]
    fn spit_respects_stance_and_first_contact_in_a_single_step() {
        let from = [-30, 42, 0];
        let to = [15, 42, 0];
        let standing = ([-16, 0, -16], [16, 72, 16]);
        let ducked = ([-16, 0, -16], [16, 36, 16]);
        let hit = point_contact(from, to, standing, 4097).unwrap();
        assert_eq!(hit, 14 * 4096 / 45);
        assert_eq!(point_contact(from, to, ducked, 4097), None);
        assert_eq!(point_contact(from, to, standing, hit), None);
        assert_eq!(point_contact(from, to, standing, hit - 1), None);
        let nearer = ([-25, 35, -12], [-1, 59, 12]);
        assert_eq!(point_contact(from, to, nearer, hit), Some(5 * 4096 / 45));
        assert_eq!(
            point_contact([-61, 20, 0], [-16, 20, 0], standing, 4097),
            Some(4096)
        );
        assert_eq!(
            point_contact([0, 0, 0], [-45, 0, 0], standing, 4097),
            Some(0)
        );
        assert_eq!(
            point_contact([-30, 18, 17], [15, 18, 17], standing, 4097),
            None
        );
    }

    #[test]
    fn a_fast_projectile_cannot_skip_over_a_thin_target() {
        // 100 units a tick through a headcrab-sized cylinder
        let hit = segment_hits_cylinder([0, 0, 0], [0, 0, 100], [4, 2, 50], 12, 12, 2);
        assert_eq!(hit, Some(2048));
        assert!(segment_hits_cylinder([0, 0, 0], [0, 0, 100], [40, 0, 50], 12, 12, 2).is_none());
        assert!(segment_hits_cylinder([0, 0, 0], [0, 0, 100], [0, 0, 130], 12, 12, 2).is_none());
        assert!(segment_hits_cylinder([0, 0, 0], [0, 0, 100], [0, 0, 110], 12, 12, 2).is_some());
    }

    #[test]
    fn bounce_keeps_the_slide_and_gives_back_a_fifth_of_the_normal_speed() {
        // friction 0.8: backoff 1.2, so the normal part ends at -0.2 of itself
        let v = [10, -10, 0];
        let n = [0, 4096, 0];
        let out = bounce(v, n, 205);
        assert_eq!(out[0], 10);
        assert!(out[1] >= 1 && out[1] <= 3, "{out:?}");
        assert!(comes_to_rest(4096, out[1]));
        assert!(!comes_to_rest(1000, out[1]));
        // a wall: normal along -x, the satchel keeps falling
        let out = bounce([14, -3, 0], [-4096, 0, 0], 205);
        assert!(out[0] < 0 && out[0] >= -4 && out[1] == -3, "{out:?}");
    }

    #[test]
    fn red_hornets_slow_on_wide_turns_and_orange_ones_do_not() {
        let fwd = [0, 0, 4096];
        let straight = hornet_think(fwd, fwd, true);
        assert_eq!(speed(straight), HORNET_RED_SPEED);
        let turn = hornet_think(fwd, [4096, 0, 0], true);
        assert!(speed(turn) < HORNET_RED_SPEED);
        let back = hornet_think(fwd, [0, 0, -4096], true);
        assert!(speed(back) <= HORNET_RED_SPEED / 4 + 1);
        let orange = hornet_think(fwd, [4096, 0, 0], false);
        assert!((speed(orange) - HORNET_ORANGE_SPEED).abs() <= 1);
    }
}
