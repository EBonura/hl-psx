//! Fractional launch motion at the existing 20 Hz actor tick rate.
/// Ground-moving monster catalog entries, independent of combat AI state.
/// Includes passive G-Man/critter actors and scripted human/loader walkers;
/// excludes swimming/flying monsters, mounted turrets and decorative props.
pub fn walker(kind: u8) -> bool {
    matches!(kind, 0..=2 | 5..=10 | 14..=16 | 18 | 25 | 51..=55 | 59..=60)
}
/// Mounted turrets own bit 8 as inactivity. Keep every other class's existing
/// push/environment eligibility unchanged.
pub fn environment_eligible(kind: u8) -> bool {
    !matches!(kind, 20..=22)
}
pub fn airborne(kind: u8, flags: u8) -> bool {
    environment_eligible(kind) && flags & 8 != 0
}
pub fn touches(trigger: [[i32; 3]; 2], actor: [[i32; 3]; 2]) -> bool {
    (0..3).all(|k| actor[0][k] <= trigger[1][k] && actor[1][k] >= trigger[0][k])
}
#[derive(Clone, Copy)]
pub struct State {
    pub active: bool,
    remainder: [i8; 3],
    pub velocity: [i16; 3],
}
impl State {
    pub const EMPTY: Self = Self {
        active: false,
        remainder: [0; 3],
        velocity: [0; 3],
    };
    pub fn start(&mut self) {
        *self = Self {
            active: true,
            remainder: [0; 3],
            velocity: [0; 3],
        };
    }
    pub fn launch(&mut self, impulse: [i16; 3], grounded: bool) {
        self.velocity[0] = impulse[0];
        self.velocity[2] = impulse[2];
        if grounded {
            self.velocity[1] = impulse[1].saturating_neg();
        }
    }
    pub fn step(&mut self, velocity_q4: [i16; 3]) -> [i32; 3] {
        core::array::from_fn(|axis| {
            let value = velocity_q4[axis] as i32 + self.remainder[axis] as i32;
            self.remainder[axis] = (value % 16) as i8;
            value / 16
        })
    }
}
/// CHeadCrab::CheckRangeAttack1: on the ground, the enemy within `reach2` (256 squared, a
/// baby crab 180) and in front within cosine 0.65 (2662 in 4096ths).
pub fn crab_may_leap(on_ground: bool, d2: i32, reach2: i32, dot: i32) -> bool {
    on_ground && d2 <= reach2 && dot >= 2662
}
/// CHeadCrab::LeapTouch's contact with the player: the crab's box (half-width 12, 24 tall
/// from its origin) meets the player's (half-width 16, `half` up and down from its origin).
pub fn crab_meets_player(crab: [i32; 3], player: [i32; 3], half: i32) -> bool {
    (crab[0] - player[0]).abs() <= 28
        && (crab[2] - player[2]).abs() <= 28
        && crab[1] <= player[1] + half
        && crab[1] + 24 >= player[1] - half
}
/// CHeadCrab::RunTask clears LeapTouch when the jump sequence ends.
/// Long falls hold its final pose (timer 1) until crab_pre can finish
/// the task on landing. Only a fresh animation interval can bite.
#[inline(always)]
pub fn advance_leap(timer: &mut u8) -> bool {
    let playing = *timer > 1;
    *timer = timer.saturating_sub(1).max(1);
    playing
}

/// Whether a contact bites: LeapTouch hurts only while the crab is off the ground, and clears
/// itself after the first bite, so one leap bites once (TASK_RANGE_ATTACK1 sets it again).
pub fn leap_bites(airborne: bool, bitten: bool, meets: bool) -> bool {
    airborne && !bitten && meets
}
/// CHeadCrab::HandleAnimEvent's leap at an eye `to` away from the crab's origin, as an
/// impulse in sixteenths of a unit a tick: up as fast as gravity (800) takes back over the
/// eye's height (16 at least), over the floor so that it is there at the top, and no faster
/// than 650 units a second in all.
#[optimize(size)]
pub fn leap(to: [i32; 3]) -> [i16; 3] {
    use psx_math::int32::isqrt_i32;
    let h = to[1].clamp(16, 1024);
    // The rise lasts sqrt(h)/20 seconds, so the velocity in sixteenths
    // per tick is [dx, 2h, dz] * 16/sqrt(h). Cap the whole vector at
    // 650 u/s (520 sixteenths/tick) before rounding its components.
    let dir = [to[0], 2 * h, to[2]];
    let len2 = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
    // 520 / 16 = 65 / 2. Keep four fractional bits of the divisor to
    // avoid truncating both speed and time. Distant, already capped
    // targets use a whole-unit length if the target moved after selection.
    let divisor = if len2 <= i32::MAX / 256 {
        isqrt_i32((len2 * 256).max(65 * 65 * h * 64))
    } else {
        isqrt_i32(len2) * 16
    };
    dir.map(|d| ((d * (520 * 16) + d.signum() * (divisor / 2)) / divisor) as i16)
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Fly `v` as prop_air_tick does (one gravity before the move, one after).
    fn fly(v: [i16; 3]) -> ([i32; 3], usize) {
        let mut s = State::EMPTY;
        s.start();
        s.launch(v, true);
        let (mut p, mut top, mut t) = ([0i32; 3], [0i32; 3], 0);
        loop {
            let d = s.step([s.velocity[0], s.velocity[1] + 16, s.velocity[2]]);
            s.velocity[1] += 32;
            p = [p[0] + d[0], p[1] - d[1], p[2] + d[2]];
            t += 1;
            if p[1] > top[1] {
                top = p;
            }
            if p[1] <= 0 {
                return (top, t);
            }
        }
    }
    #[test]
    fn a_crab_leaps_in_an_arc_that_tops_out_at_the_eye() {
        // Gordon standing 160 units off: his eye is 64 over the crab's floor.
        let (top, ticks) = fly(leap([160, 64, 0]));
        assert!((62..=65).contains(&top[1]), "{top:?}");
        assert!((140..=170).contains(&top[0]), "{top:?}");
        assert!((15..=17).contains(&ticks), "{ticks}");
        // An eye below it still gets the 16 unit hop.
        let (top, _) = fly(leap([0, -40, 60]));
        assert!((14..=17).contains(&top[1]), "{top:?}");
    }
    #[test]
    fn a_crab_leaps_only_from_the_ground_within_256_and_facing() {
        let r = 256 * 256;
        assert!(crab_may_leap(true, r, r, 2662));
        assert!(!crab_may_leap(true, r + 1, r, 4096), "beyond 256");
        assert!(!crab_may_leap(true, 100, r, 2661), "not facing within cosine 0.65");
        assert!(!crab_may_leap(false, 100, r, 4096), "in the air");
    }
    #[test]
    fn a_leap_meets_the_player_when_the_hulls_touch() {
        // Standing player: origin 36 over the floor, hull 72 tall.
        let p = [0, 36, 0];
        assert!(crab_meets_player([28, 0, -28], p, 36), "corners touch at 12 + 16");
        assert!(!crab_meets_player([29, 0, 0], p, 36));
        assert!(crab_meets_player([0, 72, 0], p, 36), "on his head");
        assert!(!crab_meets_player([0, 73, 0], p, 36));
        assert!(!crab_meets_player([0, -25, 0], p, 36), "under his feet");
        // Crouched (half 18 around an origin 18 up): a crab at head height passes over.
        assert!(!crab_meets_player([0, 37, 0], [0, 18, 0], 18));
    }
    #[test]
    fn c1a1b_pipe_descent_cannot_extend_leap_touch() {
        // 31 frames at 30 fps: from pose 0 through pose 20 at 20 Hz.
        let mut timer = 21;
        for tick in 1..=32 {
            assert_eq!(advance_leap(&mut timer), tick <= 20);
        }
        assert_eq!(timer, 1);
        // Launching again arms a fresh attack.
        timer = 21;
        assert!(advance_leap(&mut timer));
        assert_eq!(timer, 20);
    }

    #[test]
    fn one_leap_bites_once_and_only_in_the_air() {
        assert!(leap_bites(true, false, true));
        assert!(!leap_bites(true, true, true), "LeapTouch cleared itself");
        assert!(!leap_bites(false, false, true), "landed beside or on him");
        assert!(!leap_bites(true, false, false), "a miss");
        // The next leap starts with the touch set again.
        let mut bitten = false;
        let mut bites = 0;
        for meets in [false, true, true, true] {
            if leap_bites(true, bitten, meets) {
                bitten = true;
                bites += 1;
            }
        }
        assert_eq!(bites, 1);
    }
    #[test]
    fn leap_matches_the_original_launch_vector_before_and_after_the_speed_cap() {
        // c1a1f: the crab takes off from [-541, -170, -108], one above
        // its perch, aiming for Gordon's eye at [-778, -151, -168].
        assert_eq!(leap([-237, 19, -60]), [-498, 80, -126]);
        for x in [-256, -237, -120, 0, 28, 129, 252] {
            for y in [-120, 0, 16, 19, 30, 63, 64, 120, 261, 1024] {
                for z in [-160, 0, 24, 103] {
                    let jump = leap([x, y, z]);
                    let up = (1600.0 * y.max(16) as f64).sqrt();
                    let v = [x as f64 * 800.0 / up, up, z as f64 * 800.0 / up];
                    let speed = v.iter().map(|c| c * c).sum::<f64>().sqrt();
                    for i in 0..3 {
                        let expected = v[i] * (650.0 / speed).min(1.0) * 0.8;
                        assert!((jump[i] as f64 - expected).abs() < 0.75, "{jump:?} {expected}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_crab_falls_at_800() {
        // Straight up at 400 u/s (320 sixteenths a tick... 400 * 4 / 5): back down after 1 s.
        let (top, ticks) = fly([0, 320, 0]);
        assert!((95..=105).contains(&top[1]), "{top:?}"); // v^2 / 2g = 100
        assert!((19..=21).contains(&ticks), "{ticks}");
    }
    #[test]
    fn a_crab_never_leaps_faster_than_650() {
        for d in [200, 256] {
            let v = leap([d, 64, 0]).map(|c| c as i32 * 5 / 4);
            assert!(v[0] * v[0] + v[1] * v[1] <= 652 * 652, "{v:?}");
        }
        let v = leap([256, 64, 0]).map(|c| c as i32 * 5 / 4);
        assert!(v[0] < 600 && v[1] < 300, "both parts are scaled: {v:?}");
    }
    #[test]
    fn airborne_contact_changes_horizontal_motion_without_vertical_reboost() {
        let mut s = State::EMPTY;
        s.start();
        s.velocity = [16, -50, 32];
        s.launch([4, 102, 7], false);
        assert_eq!(s.velocity, [4, -50, 7]);
        s.launch([-4, 102, 7], true);
        assert_eq!(s.velocity, [-4, -102, 7]);
    }
    #[test]
    fn eligibility_is_movement_based_including_idle_scripted_walkers() {
        for kind in [0, 1, 2, 14, 15, 18, 25, 52, 53, 54, 55, 59, 60] {
            assert!(walker(kind), "walker {kind}");
        }
        for kind in [
            3, 4, 11, 12, 13, 17, 19, 20, 21, 22, 23, 24, 50, 56, 57, 58, 61, 67, 75,
        ] {
            assert!(!walker(kind), "non-walker {kind}");
        }
    }
    #[test]
    fn retail_slab_touches_actor_box_without_origin_containment() {
        // c2a1 model56, remapped [HLx,HLz,HLy]. Headcrab box at
        // the edge of the pipe floor: origin is outside the slab's X range.
        let trigger = [[-1104, 56, 1304], [-1040, 64, 1392]];
        let origin = [-1028, 64, 1368];
        assert!(origin[0] > trigger[1][0]);
        let actor = [
            [origin[0] - 12, origin[1], origin[2] - 12],
            [origin[0] + 12, origin[1] + 24, origin[2] + 12],
        ];
        assert!(touches(trigger, actor));
        let outside = [[-1039, 64, 1356], [-1015, 88, 1380]];
        assert!(!touches(trigger, outside));
    }
    #[test]
    fn retail_slow_launch_and_signed_residues_are_preserved() {
        let mut s = State::EMPTY;
        s.start();
        let mut distance = [0; 3];
        for _ in 0..20 {
            let d = s.step([8, -102, -8]);
            for k in 0..3 {
                distance[k] += d[k];
            }
        }
        assert_eq!(distance, [10, -127, -10]);
        s.start();
        assert_eq!(s.step([0; 3]), [0; 3]);
    }
}

#[cfg(test)]
mod packed_airborne_tests {
    #[test]
    fn inactive_turrets_are_not_airborne_walkers() {
        for kind in [20, 21, 22] {
            assert!(!super::airborne(kind, 8));
        }
        for kind in [0, 1, 2, 8, 11, 15, 19, 23, 24, 54, 58] {
            assert!(super::airborne(kind, 8));
            assert!(!super::airborne(kind, 0));
        }
    }
}
