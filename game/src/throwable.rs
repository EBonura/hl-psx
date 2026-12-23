//! Projectile launch, flight and bounce rules. Pure integer arithmetic
//! over units per tick, so host tests run the same code as the console.
//!
//! Reference behaviour, written down rather than copied:
//! * The hand grenade leaves the hand at `(90 + elevation) * 6.5` units/s,
//!   capped at 1000, along a direction pitched up by `10 + 0.889 * look-up`
//!   degrees (looking up) or `10 + 1.111 * look-down` (looking down), and the
//!   thrower's own velocity is added on top.
//! * Grenades and satchels are `MOVETYPE_BOUNCE` with gravity 0.5 and friction
//!   0.8. The engine's toss physics bounces a contact with backoff
//!   `2 - friction` = 1.2, so the part of the velocity along the surface normal
//!   comes back at 0.2 of its size and the sliding part is untouched. A floor
//!   contact that leaves under 30 units/s overall, or that is rolling on the
//!   ground, stops the body and clears its vertical velocity.
//! * A grenade already on the ground loses 20 % of its speed on every touch
//!   (`BounceTouch`); a satchel loses 5 % (`SatchelSlide`). Those fire once per
//!   server frame, so at the 20 Hz tick they are applied for the several frames
//!   a tick spans.

use psx_math::int32::isqrt_i32;
use psx_math::{atan2_q12, cos_q12, sin_q12};

/// CHandGrenade::PrimaryAttack locks WeaponIdle for half a second. A short
/// tap must wait out the pin pull. ItemPostFrame only calls WeaponIdle with
/// both triggers up. Zero means no throw, one is the minimum projectile life.
#[inline(always)]
pub fn hand_grenade_release(cooking: bool, attack: bool, attack2: bool, age: u32) -> u8 {
    if !cooking || attack || attack2 || age < 10 {
        return 0;
    }
    crate::combat_defs::GRENADE_FUSE_TICKS
        .saturating_sub(age)
        .max(1) as u8
}

/// 400 units/s^2 (gravity 0.5 of 800) at 20 ticks/s is one unit per tick^2.
pub const LOB_GRAVITY: i32 = 1;

/// ShootTimed schedules TumbleThink 0.1 s after release, independent of
/// how long the player held the pin. ShootContact calls DangerSoundThink
/// immediately and then at 0.2 s intervals. Both sample drag on that clock.
#[inline(always)]
pub fn grenade_think(age: i16, contact: bool) -> bool {
    if contact {
        age & 3 == 0
    } else {
        age != 0 && age & 1 == 0
    }
}

/// TumbleThink and DangerSoundThink remove out-of-world grenades before
/// warning monsters or applying water drag. Enemy launch speeds have four
/// fractional bits. Compare before rounding, especially for negative speeds.
#[inline(always)]
pub fn grenade_in_world(pos: &[i32; 3], vel: &[i32; 3], enemy: bool) -> bool {
    let max = if enemy { 1599 } else { 99 }; // strictly below 2000 units/sec at 20 Hz
                                             // Bias both inclusive signed ranges to start at zero for an unsigned check.
    let mut i = 0;
    while i < 3 {
        if pos[i].wrapping_add(4095) as u32 > 8190
            || vel[i].wrapping_add(max) as u32 > (2 * max) as u32
        {
            return false;
        }
        i += 1;
    }
    true
}

#[inline(always)]
pub fn water_drag(v: [i32; 3]) -> [i32; 3] {
    [v[0] / 2, v[1] / 2, v[2] / 2]
}

/// BounceTouch checks speed before reflection. For its one early warning
/// only, vertical velocity contributes 45%. Inputs are units per 20 Hz tick.
#[inline(always)]
pub fn grenade_contact([x, y, z]: [i32; 3], age: i16, state: &mut [i16; 3]) -> (bool, bool) {
    let planar = x * x + z * z;
    let impact = age > state[1] && planar + y * y > 25;
    if impact {
        state[1] = age + 20;
    }
    let danger = state[2] == 0 && planar * 400 + y * y * 81 <= 3600;
    if danger {
        state[2] = 1;
    }
    (impact, danger)
}
/// Gravity 1.0 of 800 u/s^2, the satchel once it has touched anything.
pub const LOB_GRAVITY_FULL: i32 = 2;
/// 10 degrees in 4096-per-turn angle units.
const TEN_DEG: i32 = 114;
/// 1000 units/s in 1/16 unit per tick.
const MAX_SPEED_16: i32 = 800;
/// Floor normals steeper than 0.7 count as ground (Q12).
const GROUND_NORMAL_Y: i32 = 2867;
/// A body stops when it leaves a floor contact slower than 30 units/s; that is
/// 1.5 units/tick, 2.25 squared, and the integer velocity needs under 3.
const REST_SPEED_SQ: i32 = 3;
/// Vertical speed under one frame of gravity (40 units/s at 20 Hz): rolling.
const ROLL_VY: i32 = 2;

/// Friction per tick for a body that is already rolling: 0.8 per 1/72 s frame
/// over the 3.6 frames of a tick is 0.45, in 64ths.
pub const GRENADE_ROLL_64: i32 = 29;
/// 0.95 per frame over a tick, in 64ths.
pub const SATCHEL_ROLL_64: i32 = 53;

/// The throw's elevation (angle units, up positive) and speed in 1/16 unit per
/// tick for the q12 view direction `fwd`.
#[optimize(size)]
fn hand_grenade_throw_speed(fwd: [i32; 3]) -> (i32, i32, i32) {
    let hlen = isqrt_i32(fwd[0] * fwd[0] + fwd[2] * fwd[2]);
    // Signed look angle, up positive.
    let mut look = atan2_q12(fwd[1], hlen) as i32;
    if look > 2048 {
        look -= 4096;
    }
    let throw = TEN_DEG
        + if look >= 0 {
            look * 8 / 9
        } else {
            look * 10 / 9
        };
    // (90 + degrees) * 6.5 u/s at 20 Hz in 1/16 units: 468 + 0.457 per angle unit.
    let speed16 = (468 + ((throw * 117) >> 8)).clamp(0, MAX_SPEED_16);
    (hlen, throw, speed16)
}

/// CHandGrenade::WeaponIdle's throw clip for a throw along `fwd`: 0 (throw1)
/// under 500 u/s, 1 (throw2) under 1000, 2 (throw3) at the 1000 u/s cap.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn hand_grenade_throw(fwd: [i32; 3]) -> u8 {
    let (_, _, speed16) = hand_grenade_throw_speed(fwd);
    // 500 u/s is 25 units a tick, 400 sixteenths.
    if speed16 < 400 {
        0
    } else if speed16 < MAX_SPEED_16 {
        1
    } else {
        2
    }
}

/// WeaponIdle pitches the throw before both its 16-unit release offset and
/// its launch velocity. Only the latter inherits the thrower's motion.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn hand_grenade_launch(fwd: [i32; 3], yaw: u16, player_vel: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    let (hlen, throw, speed16) = hand_grenade_throw_speed(fwd);
    let (hx, hz) = if hlen > 0 {
        ((fwd[0] << 12) / hlen, (fwd[2] << 12) / hlen)
    } else {
        (sin_q12(yaw), cos_q12(yaw))
    };
    let a = (throw & 0xFFF) as u16;
    let flat = cos_q12(a);
    let up = sin_q12(a);
    let offset = [
        (hx * flat + (1 << 19)) >> 20,
        (up + 128) >> 8,
        (hz * flat + (1 << 19)) >> 20,
    ];
    let flat16 = (speed16 * flat) >> 12;
    let up16 = (speed16 * up) >> 12;
    let velocity = [
        player_vel[0] + ((((hx * flat16) >> 12) + 8) >> 4),
        player_vel[1] + ((up16 + 8) >> 4),
        player_vel[2] + ((((hz * flat16) >> 12) + 8) >> 4),
    ];
    (offset, velocity)
}

#[cfg(test)]
fn hand_grenade_velocity(fwd: [i32; 3], yaw: u16, player_vel: [i32; 3]) -> [i32; 3] {
    hand_grenade_launch(fwd, yaw, player_vel).1
}

/// Satchel launch: 274 units/s along the view plus the thrower's velocity.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn satchel_velocity(fwd: [i32; 3], player_vel: [i32; 3]) -> [i32; 3] {
    // 274 u/s is 13.7 units/tick, 56,115 in Q12 per unit of fwd.
    let k = 56_115;
    [
        player_vel[0] + ((fwd[0] * k + (1 << 23)) >> 24),
        player_vel[1] + ((fwd[1] * k + (1 << 23)) >> 24),
        player_vel[2] + ((fwd[2] * k + (1 << 23)) >> 24),
    ]
}

/// BSQUID_AE_SPIT uses the model's mouth, not an offset along the shot.
/// Forward and right are measured from the current facing, even mid-turn.
#[inline(always)]
pub fn squid_mouth(pos: [i32; 3], yaw: u16) -> [i32; 3] {
    let (fx, fz) = (sin_q12(yaw), cos_q12(yaw));
    [
        pos[0] + ((37 * fx + 8 * fz + 2048) >> 12),
        pos[1] + 23,
        pos[2] + ((37 * fz - 8 * fx + 2048) >> 12),
    ]
}

/// An earlier creature contact consumes the shot. A brush which takes
/// damage consumes it too, even when breaking fires a map target.
#[inline(always)]
pub fn spit_marks_surface(
    creature: bool,
    brush: i32,
    damage: u8,
    apply: impl FnOnce(usize, u8) -> bool,
) -> bool {
    !creature && (brush < 0 || !apply(brush as usize, damage))
}

/// The three spread offsets are added *after* normalizing, with no
/// second normalization. Vertical spread is downward only (world Y).
#[inline(always)]
pub fn squid_spit_dir(from: [i32; 3], eye: [i32; 3], spread: [i32; 3]) -> [i32; 3] {
    let [x, y, z] = [eye[0] - from[0], eye[1] - from[1], eye[2] - from[2]];
    let d2 = x * x + y * y + z * z;
    // Sub-unit length matters near the 64-unit ranged threshold.
    let scale = if d2 < 1 << 23 { 16 } else { 1 };
    let len = isqrt_i32(d2 * scale * scale).max(1);
    let axis = |v| (v * scale * 4096) / len;
    [
        axis(x) + spread[0],
        axis(y) + spread[1],
        axis(z) + spread[2],
    ]
}

/// Ticks after launch at which a rocket's motor lights (0.4 s) and the
/// first second of boost that follows ends.
#[allow(dead_code)] // read by the host runner
pub const ROCKET_IGNITE_AGE: u8 = 8;
pub const ROCKET_BOOST_END_AGE: u8 = 28;

/// One 0.1 s `CRpgRocket::FollowThink`: the new velocity (units/tick) from the
/// old one, the unit heading `dir` (q12) and the rocket's age in ticks. A fifth
/// of the old velocity stays; for the first second after ignition the heading
/// gets 0.8 x speed + 400 u/s (20 units/tick), capped at 2000 u/s, afterwards
/// 0.798 x speed, and below 1500 u/s in the air the rocket is spent (`true`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn rocket_think(vel: [i32; 3], dir: [i32; 3], age: u8) -> ([i32; 3], bool) {
    let s = isqrt_i32(vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2]);
    let boost = age < ROCKET_BOOST_END_AGE;
    let along = if boost {
        (s * 4 + 2) / 5 + 20
    } else {
        (s * 798 + 500) / 1000
    };
    let mut v = [0i32; 3];
    let mut a = 0;
    while a < 3 {
        v[a] = (vel[a] * 819 + dir[a] * along + 2048) >> 12;
        a += 1;
    }
    let len = isqrt_i32(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
    if boost && len > 100 {
        return (
            [v[0] * 100 / len, v[1] * 100 / len, v[2] * 100 / len],
            false,
        );
    }
    (v, !boost && len < 75)
}

/// What a bounce leaves behind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bounce {
    pub vel: [i32; 3],
    /// The body has stopped on the floor.
    pub rest: bool,
    /// The contact was ground (a floor facing up).
    pub ground: bool,
}

/// Clip `vel` against a contact with the unit q12 `normal`. `rolling` is true
/// when the body arrived already resting on the floor (its vertical velocity
/// was zero before gravity), `roll_64` the per-tick friction in 64ths that
/// then applies. A contact with no known normal (an actor) reflects the
/// velocity at the same 0.2 and keeps it flying.
pub fn bounce(vel: [i32; 3], normal: [i32; 3], rolling: bool, roll_64: i32) -> Bounce {
    bounce_with(vel, normal, rolling, roll_64, 12)
}

/// `bounce` with the engine's backoff (`2 - friction`) given in tenths: 12 for
/// friction 0.8 (grenade, satchel), 15 for friction 0.5 (the snark).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn bounce_with(
    vel: [i32; 3],
    normal: [i32; 3],
    rolling: bool,
    roll_64: i32,
    backoff_10: i32,
) -> Bounce {
    let mut v = vel;
    let ground = normal[1] > GROUND_NORMAL_Y;
    if rolling && ground {
        v = [
            (v[0] * roll_64) >> 6,
            (v[1] * roll_64) >> 6,
            (v[2] * roll_64) >> 6,
        ];
    }
    if normal == [0; 3] {
        return Bounce {
            vel: [-v[0] / 5, -v[1] / 5, -v[2] / 5],
            rest: false,
            ground: false,
        };
    }
    let along = (v[0] * normal[0] + v[1] * normal[1] + v[2] * normal[2]) >> 12;
    // remove `backoff` x the normal component (1.2 for friction 0.8).
    let cut = along * backoff_10 / 10;
    let mut out = [
        v[0] - ((normal[0] * cut) >> 12),
        v[1] - ((normal[1] * cut) >> 12),
        v[2] - ((normal[2] * cut) >> 12),
    ];
    let mut rest = false;
    if ground {
        let speed_sq = out[0] * out[0] + out[1] * out[1] + out[2] * out[2];
        if out[1] < ROLL_VY {
            out[1] = 0;
        }
        if speed_sq < REST_SPEED_SQ {
            out = [0; 3];
            rest = true;
        }
    }
    Bounce {
        vel: out,
        rest,
        ground,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grenade_world_limits_apply_per_axis_before_rounding() {
        for axis in 0..3 {
            for sign in [-1, 1] {
                let mut pos = [4095; 3];
                pos[axis] = sign * 4096;
                assert!(!grenade_in_world(&pos, &[0; 3], false));
                pos[axis] = sign * 4095;
                for (enemy, limit) in [(false, 100), (true, 1600)] {
                    let mut vel = [limit - 1; 3];
                    vel[axis] = sign * (limit - 1);
                    assert!(grenade_in_world(&pos, &vel, enemy));
                    vel[axis] = sign * limit;
                    assert!(!grenade_in_world(&pos, &vel, enemy));
                }
            }
        }
    }
    use super::*;

    #[test]
    fn squid_spit_damages_a_canal_breakable_once_and_only_marks_solid_surfaces() {
        // c1a1c model *50 has 12 health. Easy/medium spit damage is 10,
        // with neither the crowbar multiplier nor crowbar-only shattering.
        let mut hp = 12;
        for remaining in [2, 0] {
            assert!(!spit_marks_surface(false, 50, 10, |ei, dmg| {
                assert_eq!(ei, 50);
                hp = crate::logic_state::breakable_hp_after_damage(
                    hp,
                    dmg,
                    crate::logic_state::BrushStrike::Generic,
                    true,
                );
                true
            }));
            assert_eq!(hp, remaining);
        }
        assert!(!spit_marks_surface(true, 50, 10, |_, _| panic!(
            "victim shielded brush"
        )));
        assert!(spit_marks_surface(false, -1, 10, |_, _| panic!(
            "world is not a mover"
        )));
        assert!(spit_marks_surface(false, 50, 10, |_, _| false));
    }

    #[test]
    fn canal_glob_starts_at_the_mouth_and_preserves_post_aim_spread() {
        let squid = [-750, -3040, 854];
        assert_eq!(squid_mouth(squid, 2981), [-788, -3017, 857]);
        let mouth = squid_mouth(squid, 3072);
        assert_eq!(mouth, [-787, -3017, 862]);
        let ahead = [-941, -3017, 862];
        assert_eq!(
            squid_spit_dir(mouth, ahead, [204, -204, -204]),
            [-3892, -204, -204]
        );
        let standing = squid_spit_dir(mouth, [-941, -2976, 858], [0; 3]);
        let ducked = squid_spit_dir(mouth, [-941, -3010, 858], [0; 3]);
        assert_eq!(standing.map(|d| (d * 45 + 2048) >> 12), [-43, 12, -1]);
        assert_eq!(ducked.map(|d| (d * 45 + 2048) >> 12), [-45, 2, -1]);
    }

    #[test]
    fn a_grenade_warns_on_first_slow_bounce_and_debounces_hard_impacts() {
        let mut clock = [0; 3];
        assert_eq!(grenade_contact([3, 0, 4], 1, &mut clock), (false, false));
        assert_eq!(grenade_contact([0, -7, 0], 2, &mut clock), (true, false));
        assert_eq!(grenade_contact([0, -6, 0], 3, &mut clock), (false, true));
        assert_eq!(grenade_contact([3, 0, 0], 4, &mut clock), (false, false));
        assert_eq!(grenade_contact([6, 0, 0], 22, &mut clock), (false, false));
        assert_eq!(grenade_contact([6, 0, 0], 23, &mut clock), (true, false));
    }

    #[test]
    fn grenade_leaves_a_level_view_above_the_eye_and_at_the_throw_angle() {
        let (off, _) = hand_grenade_launch([0, 0, 4096], 0, [0; 3]);
        assert_eq!(off, [0, 3, 16]);
        assert_eq!(hand_grenade_launch([0, 0, 4096], 0, [6, 7, 8]).0, off);
        assert_eq!(hand_grenade_launch([0, -4096, 0], 0, [0; 3]).0, [0, -16, 0]);
        assert_eq!(hand_grenade_launch([0, 4096, 0], 0, [0; 3]).0, [0, 16, 0]);
    }

    #[test]
    fn underwater_drag_follows_the_projectile_think_not_the_global_tick() {
        for (contact, expected) in [(false, &[2, 4, 6, 8][..]), (true, &[0, 4, 8][..])] {
            let mut ticks = Vec::new();
            let mut v = [32, -64, -17];
            for age in 0..=8 {
                if grenade_think(age, contact) {
                    ticks.push(age);
                    v = water_drag(v);
                }
            }
            assert_eq!(&ticks, expected);
            assert_eq!(v, if contact { [4, -8, -2] } else { [2, -4, -1] });
        }
    }

    #[test]
    fn short_tap_waits_out_the_pin_pull_without_restarting_the_fuse() {
        // c1a1b danger-grenade's four-tick input, including a wrapping clock.
        for start in [800u32, u32::MAX - 3] {
            for tick in 0..=10 {
                let age = start.wrapping_add(tick).wrapping_sub(start);
                let life = hand_grenade_release(true, tick < 4, false, age);
                assert_eq!(life, if tick == 10 { 50 } else { 0 });
            }
        }
    }

    #[test]
    fn hold_until_idle_uses_the_time_since_the_pin_was_pulled() {
        assert_eq!(hand_grenade_release(false, false, false, 19), 0);
        assert_eq!(hand_grenade_release(true, true, false, 19), 0);
        assert_eq!(hand_grenade_release(true, false, true, 19), 0);
        assert_eq!(hand_grenade_release(true, false, false, 19), 41);
        assert_eq!(hand_grenade_release(true, true, false, 61), 0);
        assert_eq!(hand_grenade_release(true, false, false, 61), 1);
    }

    const UP: [i32; 3] = [0, 4096, 0];

    fn fwd_at(look_q12: i32) -> [i32; 3] {
        // View direction along +z pitched up by `look_q12` angle units.
        [0, sin_q12(look_q12 as u16), cos_q12(look_q12 as u16)]
    }

    /// Drop a body from `start` under `LOB_GRAVITY` the way tick_projectiles
    /// steps it (gravity first, then move) until it falls below y = 0.
    fn landing(start: [i32; 3], mut vel: [i32; 3]) -> ([i32; 3], i32) {
        let mut pos = start;
        let mut ticks = 0;
        while pos[1] > 0 && ticks < 400 {
            vel[1] -= LOB_GRAVITY;
            pos = [pos[0] + vel[0], pos[1] + vel[1], pos[2] + vel[2]];
            ticks += 1;
        }
        (pos, ticks)
    }

    #[test]
    fn level_throw_is_650_units_per_second_ten_degrees_up() {
        let v = hand_grenade_velocity(fwd_at(0), 0, [0; 3]);
        let speed_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
        // 650 u/s is 32.5 units/tick: 1056 squared, within a unit of rounding.
        assert!((speed_sq - 1056).abs() < 70, "speed^2 {speed_sq}");
        assert_eq!(v[0], 0);
        // 10 degrees up of 32.5 is 5.6.
        assert!(v[1] >= 5 && v[1] <= 6, "vy {}", v[1]);
    }

    #[test]
    fn throw_clip_follows_the_throw_speed() {
        // Level: 650 u/s, the medium throw2.
        assert_eq!(hand_grenade_throw(fwd_at(0)), 1);
        // 45 degrees down: (90 - 10 - 50) * 6.5 = 195 u/s, the toss throw1.
        assert_eq!(hand_grenade_throw(fwd_at(-512)), 0);
        // Straight up reaches the 1000 u/s cap: the hard throw3.
        assert_eq!(hand_grenade_throw(UP), 2);
    }

    #[test]
    fn level_throw_from_eye_height_lands_500_to_650_units_out() {
        let v = hand_grenade_velocity(fwd_at(0), 0, [0; 3]);
        let (pos, ticks) = landing([0, 64, 0], v);
        assert!(pos[2] >= 500 && pos[2] <= 650, "landed at {}", pos[2]);
        assert!(ticks > 15 && ticks < 22, "flight {ticks}");
    }

    #[test]
    fn looking_up_throws_harder_and_farther_capped_at_1000() {
        let level = hand_grenade_velocity(fwd_at(0), 0, [0; 3]);
        let up45 = hand_grenade_velocity(fwd_at(512), 0, [0; 3]);
        let straight_up = hand_grenade_velocity(UP, 0, [0; 3]);
        let sq = |v: [i32; 3]| v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
        assert!(sq(up45) > sq(level));
        // 1000 u/s is 50 units/tick, straight up.
        assert_eq!(straight_up[0], 0);
        assert_eq!(straight_up[2], 0);
        assert_eq!(straight_up[1], 50);
        let (far, _) = landing([0, 64, 0], up45);
        let (near, _) = landing([0, 64, 0], level);
        assert!(far[2] > near[2]);
    }

    #[test]
    fn looking_straight_down_drops_it() {
        let v = hand_grenade_velocity([0, -4096, 0], 0, [0; 3]);
        assert_eq!(v, [0; 3]);
    }

    #[test]
    fn thrower_velocity_is_added() {
        let v = hand_grenade_velocity(fwd_at(0), 0, [10, 0, 3]);
        let still = hand_grenade_velocity(fwd_at(0), 0, [0; 3]);
        assert_eq!(v[0], still[0] + 10);
        assert_eq!(v[2], still[2] + 3);
    }

    #[test]
    fn satchel_leaves_at_274_units_per_second() {
        let v = satchel_velocity([0, 0, 4096], [0; 3]);
        assert_eq!(v, [0, 0, 14]); // 13.7 units/tick
    }

    #[test]
    fn floor_bounce_keeps_the_slide_and_returns_a_fifth_of_the_drop() {
        let b = bounce([32, -14, 0], UP, false, GRENADE_ROLL_64);
        assert_eq!(b.vel[0], 32);
        assert_eq!(b.vel[2], 0);
        assert_eq!(b.vel[1], 2); // 0.2 of 14, truncated
        assert!(b.ground && !b.rest);
    }

    #[test]
    fn wall_bounce_reverses_a_fifth_of_the_normal_part() {
        let wall = [-4096, 0, 0];
        let b = bounce([30, -3, 10], wall, false, GRENADE_ROLL_64);
        assert_eq!(b.vel[0], -6);
        assert_eq!(b.vel[1], -3);
        assert_eq!(b.vel[2], 10);
        assert!(!b.ground && !b.rest);
    }

    #[test]
    fn the_snark_bounces_back_half_of_the_drop() {
        // friction 0.5: backoff 1.5, so the normal part returns at 0.5.
        let b = bounce_with([10, -14, 0], UP, false, 64, 15);
        assert_eq!(b.vel, [10, 7, 0]);
    }

    #[test]
    fn a_slow_floor_contact_stops_the_body() {
        let b = bounce([1, -1, 0], UP, false, GRENADE_ROLL_64);
        assert!(b.rest);
        assert_eq!(b.vel, [0; 3]);
    }

    #[test]
    fn a_rolling_grenade_loses_speed_every_tick_and_stops() {
        let mut v = [20, 0, 0];
        let mut dist = 0;
        let mut ticks = 0;
        while v != [0; 3] && ticks < 50 {
            // gravity pulls it into the floor, the floor answers.
            v[1] -= LOB_GRAVITY;
            let b = bounce(v, UP, true, GRENADE_ROLL_64);
            v = b.vel;
            dist += v[0];
            ticks += 1;
        }
        assert_eq!(v, [0; 3], "never stopped");
        assert!(dist < 30, "rolled {dist}");
    }

    #[test]
    fn a_satchel_keeps_sliding_longer_than_a_grenade() {
        let roll = |scale| {
            let mut v = [20, 0, 0];
            let mut dist = 0;
            let mut ticks = 0;
            while v != [0; 3] && ticks < 80 {
                v[1] -= LOB_GRAVITY_FULL;
                let b = bounce(v, UP, true, scale);
                v = b.vel;
                dist += v[0];
                ticks += 1;
            }
            dist
        };
        assert!(roll(SATCHEL_ROLL_64) > roll(GRENADE_ROLL_64));
    }

    /// The HECU grenade (species.rs throw_grenade) aims a lob to land on a
    /// point `FLIGHT` ticks after release by solving for the launch velocity
    /// under the same gravity this module defines.
    #[test]
    fn the_grunt_lob_formula_lands_on_target_under_lob_gravity() {
        const FLIGHT: i32 = 10;
        let from = [0, 40, 0];
        for aim in [[300, 0, 0], [0, -20, 600], [-450, 10, 250]] {
            let vel = [
                (aim[0] - from[0]) / FLIGHT,
                (aim[1] - from[1] + LOB_GRAVITY * FLIGHT * (FLIGHT + 1) / 2) / FLIGHT,
                (aim[2] - from[2]) / FLIGHT,
            ];
            let mut v = vel;
            let mut pos = from;
            for _ in 0..FLIGHT {
                v[1] -= LOB_GRAVITY;
                pos = [pos[0] + v[0], pos[1] + v[1], pos[2] + v[2]];
            }
            for axis in 0..3 {
                assert!(
                    (pos[axis] - aim[axis]).abs() <= FLIGHT,
                    "axis {axis}: {pos:?} vs {aim:?}"
                );
            }
        }
    }

    #[test]
    fn a_rocket_gains_400_units_a_second_per_think_then_caps_at_2000() {
        let dir = [0, 0, 4096];
        let mut v = [0, 0, 12];
        let mut speeds = Vec::new();
        let mut age = ROCKET_IGNITE_AGE + 2;
        while age < ROCKET_BOOST_END_AGE {
            v = rocket_think(v, dir, age).0;
            speeds.push(v[2]);
            age += 2;
        }
        // 250 u/s -> about 650 -> 1050 -> 1450 -> 1850 -> 2000
        assert!((30..=34).contains(&speeds[0]), "{speeds:?}");
        assert!((50..=54).contains(&speeds[1]), "{speeds:?}");
        assert_eq!(*speeds.last().unwrap(), 100);
    }

    #[test]
    fn a_coasting_rocket_holds_its_speed_then_goes_off_below_1500() {
        let dir = [0, 0, 4096];
        // At full speed it loses almost nothing per think (0.998), so it stays
        // above 1500 u/s for the rest of its life ...
        let mut v = [0, 0, 100];
        for _ in 0..120 {
            let (nv, spent) = rocket_think(v, dir, 40);
            assert!(!spent);
            v = nv;
        }
        assert!(v[2] >= 75);
        // ... and one already under 1500 u/s (75 units/tick) is spent.
        assert!(rocket_think([0, 0, 70], dir, 40).1);
    }

    #[test]
    fn a_rocket_turns_toward_a_new_heading() {
        let (v, _) = rocket_think([0, 0, 40], [4096, 0, 0], 14);
        assert!(v[0] > v[2] * 3, "{v:?}");
    }

    #[test]
    fn an_actor_contact_throws_it_back_weakly() {
        let b = bounce([30, 0, 10], [0; 3], false, GRENADE_ROLL_64);
        assert_eq!(b.vel, [-6, 0, -2]);
        assert!(!b.rest);
    }
}
