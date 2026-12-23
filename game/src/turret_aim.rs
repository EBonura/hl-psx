//! Turret gun timing and aiming (turret.cpp CBaseTurret: Deploy, ActiveThink,
//! MoveTurret).
//!
//! Everything runs on the retail 0.1 s think, which is two 20 Hz ticks.
//!
//! Deploy: an auto-activating turret sees its target on AutoSearchThink (0.3 s
//! cadence), waits 0.3 s, then plays its deploy clip (miniturret 31 frames at
//! 30 fps = 1.0 s, sentry 8 at 20 = 0.35 s, turret 51 at 30 = 1.67 s) one think
//! at a time, then needs a SearchThink and one ActiveThink to spin up before the
//! second ActiveThink fires. Measured in the retail oracle (hl-chain/ref/tur1,
//! tur4 and hl-parity/ref/tur1 to tur5, c1a2 miniturret): first sight to first
//! shot is 36 to 41 ticks. A hit may follow several thinks later.
//!
//! Aim: the gun swings toward the target at TURRET_TURNRATE (30 degrees per
//! second), speeding up to ten times that while it is more than 30 degrees
//! off, and shoots along its *current* barrel direction with zero spread (the
//! source's TURRET_SPREAD is the zero vector), one bullet per think once it
//! points within 30 degrees of the target. FBoxVisible overwrites the aim point
//! with a random point of the target's box on every think, and the barrel moves
//! 3 or 6 degrees a think (the turn rate alternates 30 and 60 inside 30 degrees)
//! without pegging to the goal unless it is within 1.5 degrees, so a standing
//! player is hit on about one shot in three: retail took 100 HP from a standing
//! player in 86 to 129 ticks after the first hit (five oracle runs, one hit per
//! 5.6 ticks on average). The port keeps the gun yaw in the actor's own yaw and
//! steps it once per think. A separate halfword holds elevation and turn rate.

/// TraceAttack sets a plate hit to 0.1 HP before TakeDamage divides
/// damage to an undeployed gun by ten. Retain hundredths until a complete
/// point is due. A single volley has at most twelve hits, so the pending
/// plate total fits one byte even with 99 hundredths already outstanding.
#[inline]
pub fn plate_hit(pending: u8, deployed: bool) -> u8 {
    pending + if deployed { 10 } else { 1 }
}

#[inline]
pub fn take_damage(pending: u8, deployed: bool, whole: u8) -> (u8, u8) {
    let total = pending as u32 + whole as u32 * if deployed { 100 } else { 10 };
    ((total / 100).min(255) as u8, (total % 100) as u8)
}

/// Yaw units (4096 per turn).
pub const DEG30: u16 = 341;
/// ActiveThink period: 0.1 s.
pub const THINK_TICKS: u8 = 2;
/// MoveTurret snaps the barrel onto the goal inside 0.05 x TURRET_TURNRATE =
/// 1.5 degrees.
pub const SNAP: u16 = 17;
#[cfg(test)]
/// Yaw step of one think inside 30 degrees at the low rate: 3 degrees.
pub const STEP_LOW: u16 = 34;
#[cfg(test)]
/// The same at the high rate (the rate alternates 30 and 60): 6 degrees.
pub const STEP_HIGH: u16 = 68;
/// A bullet hits when it passes within this many units of the target axis. The
/// player model's hitboxes are narrower than its 16-unit hull; 9 reproduces the
/// retail hit rate against the random aim point (see the module notes).
pub const HIT_HALF_WIDTH: i32 = 9;
/// The target box's half width: FBoxVisible picks the aim point inside it.
pub const BOX_HALF_WIDTH: i32 = 16;
/// CTurret::SpinUpCall: 1.0 s before the barrel starts plus 12 thinks of 0.1 s.
pub const SPIN_UP_TICKS: u8 = 44;
/// m_flMaxSpin: the barrel spins down after 5 s without a target.
pub const SPIN_HOLD_TICKS: u8 = 100;
/// TURRET_MAXWAIT: an open gun sweeps for 15 s without a target, then closes.
pub const SEARCH_TICKS: u16 = 300;
/// The closing clip (the deploy clip run back at a third of its speed, sequence 4).
pub const RETIRE_TICKS: u8 = 60;
/// The turret whose closed, opening and firing poses are all cooked: it sweeps and closes.
/// A sentry never closes (its m_flMaxWait is 1E6).
pub const CLOSING_KIND: u8 = 22;

/// CBaseTurret::ActiveThink waits strictly longer than half a second
/// without a visible target in range before returning to search.
pub const fn lost_sight(now: u16, last: u16) -> bool {
    now.wrapping_sub(last) > 10
}

/// How far open the gun is, 0 to `deploy_ticks`: closing while `retiring` ticks are left,
/// opening until the `cooldown` before its first shot is down to the thinks after the clip.
pub const fn opened(kind: u8, retiring: u8, cooldown: u8) -> u8 {
    let full = deploy_ticks(kind);
    if retiring != 0 {
        return (retiring as u16 * full as u16 / RETIRE_TICKS as u16) as u8;
    }
    full.saturating_sub(cooldown.saturating_sub(DEPLOYED_SHOT_TICKS))
}

/// Retail turret that spins up (monster_turret); sentries and mini turrets
/// have the inline SpinUpCall and are ready at once.
pub const SPINNING_KIND: u8 = 21;

/// Ticks of the deploy clip (sentry.mdl, miniturret.mdl and turret.mdl
/// sequence 3), rounded up to whole thinks.
#[inline(always)]
pub const fn deploy_ticks(kind: u8) -> u8 {
    match kind {
        20 => 8,
        21 => 34,
        _ => 20,
    }
}

/// Ticks from the end of the deploy clip to the first shot: SearchThink, the
/// spin-up ActiveThink and the firing one.
pub const DEPLOYED_SHOT_TICKS: u8 = 8;

/// The first shot was 36 to 41 ticks after a sighting in the c1a2 oracle.
/// Centre the cold miniturret in that interval. Elevation and lateral aim
/// determine when that shot or a later one hits.
pub const SIGHT_EXTRA_TICKS: u8 = 11;

/// Ticks from the start of deployment to the first shot, `extra` being 0 for a
/// Use (or a sentry's touch or damage) and `SIGHT_EXTRA_TICKS` for a sight.
#[inline(always)]
pub const fn shot_ticks(kind: u8, extra: u8) -> u8 {
    deploy_ticks(kind) + DEPLOYED_SHOT_TICKS + extra
}

/// Shortest angular distance between two yaws.
#[inline(always)]
pub const fn yaw_error(cur: u16, want: u16) -> u16 {
    let d = (want.wrapping_sub(cur) & 0x0fff) as i32;
    (if d > 2048 { 4096 - d } else { d }) as u16
}

/// Signed short-way yaw difference `goal - cur`, in -2048..=2048.
#[inline(always)]
const fn yaw_diff(cur: u16, goal: u16) -> i32 {
    let d = (goal.wrapping_sub(cur) & 0x0fff) as i32;
    if d > 2048 {
        d - 4096
    } else {
        d
    }
}

/// MoveTurret has two bone controllers but only one turn rate. Pitch uses
/// the old rate and stops exactly at the goal. Yaw then updates that rate
/// before moving and can overshoot. Store the signed pitch in 12 bits and
/// the rate in multiples of 30 degrees/sec above it. Zero is the rest state.
/// A gun never runs a talker's fear timer. That word stores its barrel.
#[repr(transparent)]
#[derive(Clone, Copy, Default)]
pub struct Barrel(u16);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shot {
    Hold,
    Fire,
    SelfHit,
    Hit,
}

impl Barrel {
    pub const REST: Self = Self(0);

    #[inline(always)]
    pub fn stored(word: &mut u16) -> &mut Self {
        // Transparent over a u16, with every bit pattern valid. Card data still
        // passes restore's rate check before being written to the slot.
        unsafe { &mut *(word as *mut u16).cast::<Self>() }
    }

    /// CBaseTurret::ActiveThink keeps moving toward the same random goal
    /// between damage rolls. Keep its seed in six spare bits of the save.
    /// State 1 holds the last bearing until the first damage roll.
    #[inline(always)]
    pub fn thrash(&mut self, yaw: u16, seed: u16, ceiling: bool) -> u16 {
        if seed == 1 {
            return yaw;
        }
        let goal = seed * 65;
        let elevation = (seed as i32 * 619 & 1023) - if ceiling { 1024 } else { 0 };
        self.move_to(yaw, goal, elevation)
    }

    #[inline(always)]
    pub const fn packed(self) -> u16 {
        self.0
    }

    /// The upper nibble records one less than MoveTurret's speed multiplier.
    #[inline(always)]
    pub const fn restore(bits: u16) -> Option<Self> {
        if bits >> 12 < 10 {
            Some(Self(bits))
        } else {
            None
        }
    }

    #[inline]
    pub fn pitch(self) -> i32 {
        ((self.0 << 4) as i16 >> 4) as i32
    }

    /// MoveTurret writes controller 1 with the opposite sign on a floor mount.
    #[inline]
    pub fn studio_pitch(self, ceiling: bool) -> i32 {
        if ceiling {
            self.pitch()
        } else {
            -self.pitch()
        }
    }

    #[inline]
    fn rate(self) -> i32 {
        (self.0 >> 12) as i32 + 1
    }

    #[inline]
    fn step(rate: i32) -> i32 {
        // 3 degrees for each rate increment. 4096 * 3 / 360 = 512 / 15.
        (rate * 512 + 7) / 15
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn move_to(&mut self, yaw: u16, goal: u16, elevation: i32) -> u16 {
        let mut rate = self.rate();
        let limit = Self::step(rate);
        let pitch = self.pitch();
        let next_pitch = pitch + (elevation - pitch).clamp(-limit, limit);
        let delta = yaw_diff(yaw, goal);
        let distance = delta.abs();
        if delta != 0 {
            rate = if distance > DEG30 as i32 {
                (rate + 1).min(10)
            } else if rate > 1 {
                rate - 1
            } else {
                2
            };
        } else if pitch == elevation {
            rate = 1;
        }
        self.0 = (next_pitch as u16 & 0x0fff) | (((rate - 1) as u16) << 12);
        if distance < SNAP as i32 {
            goal
        } else {
            ((yaw as i32 + delta.signum() * Self::step(rate)) & 0xfff) as u16
        }
    }

    /// ActiveThink tests the old barrel, then moves it. Mount is -1 for a
    /// ceiling turret, +1 for a floor turret and 0 for a sentry.
    #[cfg(test)]
    #[inline(never)]
    #[optimize(size)]
    pub fn track(
        &mut self,
        yaw: u16,
        bearing: u16,
        distance: i32,
        height: i32,
        half_height: i32,
        mount: i32,
        tick: u16,
        actor: u8,
    ) -> (u16, Shot) {
        self.active(
            yaw,
            bearing,
            distance,
            height,
            half_height,
            mount,
            tick,
            actor,
            &mut 0,
        )
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn active(
        &mut self,
        yaw: u16,
        bearing: u16,
        distance: i32,
        height: i32,
        half_height: i32,
        mount: i32,
        tick: u16,
        actor: u8,
        seed: &mut u16,
    ) -> (u16, Shot) {
        if *seed != 0 {
            // One draw per active think. Use upper bits for the 1-in-10
            // chance and a separate low six-bit slice for the new goal.
            let roll = ((tick as u32) ^ ((actor as u32) << 16)).wrapping_mul(0x9e37_79b1);
            if roll < u32::MAX / 10 {
                *seed = ((roll >> 10) as u16 & 63).max(2);
                return (yaw, Shot::SelfHit);
            }
            return (self.thrash(yaw, *seed, mount == -1), Shot::Fire);
        }
        use psx_math::sincos::{atan2_q12_fine, cos_q12, sin_q12};
        // Two independent components of FBoxVisible's sampled box point.
        // Retain the lateral sequence, sample the height inside the actual
        // standing or ducking hull. Aim error for damage uses the centre.
        let goal = box_goal(bearing, box_offset(tick, actor), distance);
        let rise = height + (box_offset(tick, actor ^ 0x80) * half_height >> 4);
        let elevation = yaw_diff(0, atan2_q12_fine(rise, distance));
        let pitch = self.pitch() as u16;
        let (s, c) = (sin_q12(pitch), cos_q12(pitch));
        let cos_yaw = cos_q12(yaw.wrapping_sub(goal));
        let dot = ((cos_yaw * c >> 12) * cos_q12(elevation as u16)) + s * sin_q12(elevation as u16);
        let shot = if dot <= 14_529_069 {
            // 0.866 * 4096^2
            Shot::Hold
        } else if cfg!(test)
            && bullet_hits(yaw_error(yaw, bearing), distance)
            && (height * c - distance * s).abs() <= half_height * c + HIT_HALF_WIDTH * s.abs()
        {
            // Test-only geometric prediction. In play npc_bullet actually
            // traces the muzzle ray through actors and scenery. No
            // division by cos(pitch), even when shooting straight down.
            Shot::Hit
        } else {
            Shot::Fire
        };
        let goal_pitch = match mount {
            -1 => elevation.min(171), // ceiling: -90..15 degrees
            0 => elevation.max(-683), // sentry: -60..90
            _ => elevation.max(-171), // floor: -15..90
        };
        (self.move_to(yaw, goal, goal_pitch), shot)
    }
}
/// Apply controller 1 on the barrel bone alone. GoldSrc Z becomes negative
/// cooked Y because the XZY permutation is a reflection. Sentry uses a local
/// Y controller with -90 degrees of roll, equivalent to a post-multiplied Z
/// rotation on its live clips. The cooker verifies that roll and the limits.
#[inline]
pub fn barrel_rotation(bone: usize, post: bool, pitch: i32) -> psx_asset::hma1::Jaw {
    use psx_math::sincos::{cos_q12, sin_q12};
    let angle = if post {
        pitch.clamp(-683, 683)
    } else {
        pitch.clamp(-1024, 171)
    };
    let half = (-angle / 2) as u16;
    psx_asset::hma1::Jaw {
        bone,
        post,
        q: [0, sin_q12(half), 0, cos_q12(half)],
    }
}

/// FBoxVisible stores a random point of the target's box as the aim point on
/// every think: a lateral offset of -16..=15 units from the box centre for the
/// think at `tick` of actor `pi`. A hash instead of a shared generator, so a
/// turret does not shift the random stream the rest of the game draws from.
#[inline(always)]
pub const fn box_offset(tick: u16, pi: u8) -> i32 {
    let mut h = (tick as u32).wrapping_mul(0x9E37_79B1) ^ (pi as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    ((h >> 16) & 31) as i32 - BOX_HALF_WIDTH
}

/// The yaw the barrel steers to: the bearing to the target's centre moved by
/// the lateral box offset seen from `dist` units away.
#[inline(always)]
pub const fn box_goal(want: u16, offset: i32, dist: i32) -> u16 {
    let dist = if dist < 64 { 64 } else { dist };
    ((want as i32 + offset * 652 / dist) & 0x0fff) as u16
}

/// A zero-spread bullet along the barrel reaches a target `dist` units away
/// only if the yaw error leaves the axis inside the target's width.
#[inline(always)]
pub const fn bullet_hits(err: u16, dist: i32) -> bool {
    err as i32 * dist <= HIT_HALF_WIDTH * 652
}

/// The zero-spread round leaves the barrel *before* MoveTurret turns it.
/// Use the principal reach of attachment 0 from the supplied models.
/// The turret eye approximates the pivot, omitting small off-axis and
/// animation offsets. TURRET_RANGE is 100 feet beyond the muzzle.
#[inline(never)]
#[optimize(size)]
pub fn bullet_line(eye: [i32; 3], kind: u8, yaw: u16, pitch: i32) -> ([i32; 3], [i32; 3]) {
    use psx_math::sincos::{cos_q12, sin_q12};
    let reach = match kind {
        CLOSING_KIND => 24,
        SPINNING_KIND => 46,
        _ => 17,
    };
    let c = cos_q12(pitch as u16);
    let dir = [
        sin_q12(yaw) * c >> 12,
        sin_q12(pitch as u16),
        cos_q12(yaw) * c >> 12,
    ];
    let at = |d: i32| core::array::from_fn(|i| eye[i] + ((d * dir[i] + 2048) >> 12));
    (at(reach), at(reach + 1200))
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_axis_gun_stays_quiet_until_damaged_then_spends_its_last_health() {
        let mut seed = 0;
        let mut barrel = Barrel::REST;
        assert_eq!(
            barrel.active(0, 2048, 300, 0, 36, -1, 298, 4, &mut seed).1,
            Shot::Hold
        );
        assert_eq!(seed, 0);
        seed = 1;
        let mut barrel = Barrel::REST;
        let mut yaw = 0;
        let mut hits = 0;
        for tick in (288..=442).step_by(2) {
            let old = seed;
            let (next, shot) = barrel.active(yaw, 2048, 300, 0, 36, -1, tick, 4, &mut seed);
            if shot == Shot::SelfHit {
                assert_eq!(next, yaw);
                assert!((2..=63).contains(&seed));
                hits += 1;
            } else {
                assert_eq!(shot, Shot::Fire);
                assert_eq!(seed, old);
            }
            yaw = next;
        }
        assert_eq!(hits, 8);
        assert_ne!(yaw, 0);
    }

    #[test]
    fn damaged_gun_keeps_its_random_goal_and_respects_mount() {
        for seed in 1..=63 {
            let mut floor = 0;
            let mut ceiling = 0;
            let mut yaw = 0;
            for _ in 0..30 {
                let y = Barrel::stored(&mut floor).thrash(yaw, seed, false);
                assert_eq!(Barrel::stored(&mut ceiling).thrash(yaw, seed, true), y);
                yaw = y;
            }
            assert!(Barrel::restore(floor).unwrap().pitch() >= 0);
            assert!(Barrel::restore(ceiling).unwrap().pitch() <= 0);
            if seed == 1 {
                assert_eq!((yaw, floor, ceiling), (0, 0, 0));
            }
        }
    }

    #[test]
    fn plates_and_closed_guns_keep_fractional_hits() {
        let mut debt = 0;
        for _ in 0..9 {
            debt = plate_hit(debt, true);
            assert_eq!(take_damage(debt, true, 0), (0, debt));
        }
        assert_eq!(take_damage(plate_hit(debt, true), true, 0), (1, 0));
        // One Glock hit while closed, then an armour hit on either side of deployment.
        let (damage, rem) = take_damage(0, false, 8);
        assert_eq!((damage, rem), (0, 80));
        let rem = plate_hit(plate_hit(rem, false), true);
        assert_eq!(take_damage(rem, true, 8), (8, 91));
        assert_eq!(take_damage(rem, false, 255), (26, 41));
        let volley = (0..12).fold(99, |p, _| plate_hit(p, true));
        assert_eq!(take_damage(volley, true, 0), (2, 19));
        assert_eq!(take_damage(volley, true, 255), (255, 19));
    }

    #[test]
    fn restoring_mid_sweep_keeps_signed_pitch_and_acceleration() {
        let mut live = Barrel::REST;
        let mut yaw = 4060;
        for _ in 0..4 {
            yaw = live.move_to(yaw, 1450, -430);
        }
        assert!(live.pitch() < 0 && live.rate() > 1);
        let mut saved = Barrel::restore(live.packed()).unwrap();
        for goal in [1450, 200, 500, 1000] {
            let next = live.move_to(yaw, goal, 215);
            assert_eq!(saved.move_to(yaw, goal, 215), next);
            assert_eq!(saved.packed(), live.packed());
            yaw = next;
        }
        assert!(Barrel::restore(0x9fff).is_some());
        assert!(Barrel::restore(0xa000).is_none());
    }
    #[test]
    fn turret_fires_down_its_old_barrel_from_the_muzzle() {
        let eye = [20, 90, 12];
        assert_eq!(bullet_line(eye, 22, 0, 0), ([20, 90, 36], [20, 90, 1236]));
        assert_eq!(
            bullet_line(eye, 20, 1024, 0),
            ([37, 90, 12], [1237, 90, 12])
        );
        assert_eq!(
            bullet_line(eye, 21, 0, -1024),
            ([20, 44, 12], [20, -1156, 12])
        );
        let mut barrel = Barrel::REST;
        let old_pitch = barrel.pitch();
        let (yaw, _) = barrel.track(0, 260, 400, -120, 36, -1, 0, 1);
        assert_ne!(
            bullet_line(eye, 22, 0, old_pitch),
            bullet_line(eye, 22, yaw, barrel.pitch())
        );
    }
    #[test]
    fn descending_round_crosses_a_bystander_before_gordon_unless_a_door_intervenes() {
        use crate::proj_logic::{first_body, segment_box_frac};
        let (a, b) = bullet_line([0, 120, 0], CLOSING_KIND, 0, -512);
        let player = segment_box_frac(a, b, [-9, 0, 111], [9, 72, 129]).unwrap();
        let door = segment_box_frac(a, b, [-50, 0, 30], [50, 120, 32]).unwrap();
        let actor = |i| {
            let x = if i == 0 { 48 } else { 0 };
            segment_box_frac(a, b, [x - 16, 0, 44], [x + 16, 72, 76]).map(|t| (t, 2))
        };
        let hit = first_body(2, usize::MAX, player, actor).unwrap();
        assert_eq!(hit.0, 1);
        assert!(door < hit.1 && hit.1 < player);
        assert_eq!(first_body(2, usize::MAX, door, actor), None);
        assert_eq!(first_body(2, 1, player, actor), None);
    }

    #[test]
    fn a_short_occlusion_keeps_the_target_even_across_clock_wrap() {
        for last in [0u16, 300, 65532] {
            assert!(!super::lost_sight(last.wrapping_add(10), last));
            assert!(super::lost_sight(last.wrapping_add(11), last));
        }
    }
    use super::*;

    /// Check the selected tracks, vertex groups and studio boxes across
    /// the generic, transition and map-specific versions of every gun.
    #[test]
    #[ignore = "requires HL_TURRET_COOKED_DATA pointing to the cooked data directory"]
    fn cooked_barrels_and_their_hitboxes_move_while_the_base_stays_fixed() {
        use psx_asset::hma1::Affine;
        use psx_asset::hmd8::{Model, Pose};
        let root = std::path::PathBuf::from(std::env::var("HL_TURRET_COOKED_DATA").unwrap());
        let mut models = std::collections::BTreeSet::new();
        for ty in 20..=22 {
            models.extend([(ty, 1300 + ty), (ty, 1500 + ty)]);
        }
        let variants =
            std::fs::read_to_string(root.join("modelpack/map-model-variants.txt")).unwrap();
        let mut office = false;
        for line in variants
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let mut parts = line.split('|').skip(1);
            let room = parts.next().unwrap();
            let ty: usize = parts.next().unwrap().parse().unwrap();
            if (20..=22).contains(&ty) {
                let id = parts.next().unwrap().parse().unwrap();
                models.insert((ty, id));
                office |= room == "c1a2" && ty == 22;
            }
        }
        assert!(office, "the c1a2 gun was absent from the cook");
        for (ty, id) in models {
            let data = std::fs::read(root.join(format!("modelpack/chunk_{id}.psxm"))).unwrap();
            assert_eq!(&data[..4], b"HMRG");
            let n = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
            let md = Model::from_bytes_with_vertex_cap(&data.leak()[8..8 + n], 4096);
            let t = md.tracks().unwrap();
            let j = t.jaw.unwrap();
            assert_eq!(j.post, ty == 20);
            assert!(t.model.bone_count() <= 40);
            let mut still = [Affine::ZERO; 40];
            let mut raised = [Affine::ZERO; 40];
            let mut lowered = [Affine::ZERO; 40];
            t.model.decode(2, 0, &mut still);
            t.model
                .decode_with(2, 0, &barrel_rotation(j.bone, j.post, -205), &mut raised);
            t.model
                .decode_with(2, 0, &barrel_rotation(j.bone, j.post, 170), &mut lowered);
            let forward = Pose::Tracks {
                map: t.map,
                bones: &still,
            };
            let up = Pose::Tracks {
                map: t.map,
                bones: &raised,
            };
            let down = Pose::Tracks {
                map: t.map,
                bones: &lowered,
            };
            let mut tip = (i32::MIN, [0; 3]);
            for r in 0..md.bone_range_count() {
                let range = md.bone_range(r);
                for i in range.first..range.first + range.count {
                    let v = md.vertex(i);
                    let coord = |p: &Pose, axis: usize| {
                        let b = p.bone(range.bone, false, 0);
                        let m = b.rotation.m[axis];
                        let t = b.translation;
                        [t.x, t.y, t.z][axis] as i32
                            + ((m[0] as i32 * v.x as i32
                                + m[1] as i32 * v.y as i32
                                + m[2] as i32 * v.z as i32)
                                >> 12)
                    };
                    let x = coord(&forward, 0);
                    if x > tip.0 {
                        tip = (x, [coord(&down, 1), coord(&forward, 1), coord(&up, 1)]);
                    }
                }
            }
            let [low, level, high] = tip.1;
            assert!(low < level && level < high, "chunk {id}, muzzle {tip:?}");
            let moved = (0..md.hitbox_count())
                .filter(|&i| {
                    let bone = t.map[md.hitbox(i).bone] as usize;
                    still[bone].r != raised[bone].r
                })
                .count();
            println!(
                "chunk {id} muzzle {low} {level} {high}, moved {moved}/{} boxes",
                md.hitbox_count()
            );
            assert!(moved > 0 && moved < md.hitbox_count());
        }
    }

    #[test]
    fn the_studio_bone_turns_with_the_barrel_in_both_mounts() {
        let mut b = Barrel::REST;
        for _ in 0..32 {
            b.move_to(0, 0, -1024);
        }
        let a = barrel_rotation(3, false, b.studio_pitch(true));
        assert_eq!(a.bone, 3);
        assert!(!a.post);
        assert_eq!(a.q, [0, 2896, 0, 2896]);
        b.move_to(0, 0, -136);
        assert_eq!(b.studio_pitch(false), -b.studio_pitch(true));
        assert_eq!(
            barrel_rotation(8, true, 1024).q,
            barrel_rotation(8, true, 683).q
        );
        assert_eq!(
            barrel_rotation(4, false, 500).q,
            barrel_rotation(4, false, 171).q
        );
    }

    #[test]
    fn yaw_error_takes_the_short_way() {
        assert_eq!(yaw_error(0, 100), 100);
        assert_eq!(yaw_error(100, 0), 100);
        assert_eq!(yaw_error(4000, 50), 146);
        assert_eq!(yaw_error(0, 2048), 2048);
    }

    #[test]
    fn the_deploy_clips_are_sequence_three_of_the_models() {
        // (frames - 1) / fps seconds, rounded up to 0.1 s thinks of 2 ticks.
        assert_eq!(deploy_ticks(20), 8); // sentry: 7 / 20 = 0.35 s
        assert_eq!(deploy_ticks(22), 20); // miniturret: 30 / 30 = 1.0 s
        assert_eq!(deploy_ticks(21), 34); // turret: 50 / 30 = 1.67 s
    }

    #[test]
    fn a_cold_miniturret_waits_two_seconds_from_sight_to_first_shot() {
        // The oracle: 42 to 49 ticks from first sight to the first hit, of
        // which the first shot is 36 to 41 ticks after the sight.
        let shot = shot_ticks(22, SIGHT_EXTRA_TICKS) as i32;
        assert!((36..=41).contains(&shot), "{shot}");
        assert_eq!(shot_ticks(22, 0), 28);
        assert!(shot_ticks(20, 0) < shot_ticks(22, 0));
        assert!(shot_ticks(22, 0) < shot_ticks(21, 0));
    }

    #[test]
    fn pitch_clamps_but_yaw_steps_over_small_goals_and_accelerates() {
        let mut b = Barrel::REST;
        assert_eq!(b.move_to(100, 100 + SNAP - 1, -20), 100 + SNAP - 1);
        assert_eq!(b.pitch(), -20);
        assert_eq!(b.rate(), 2);
        assert_eq!(b.move_to(100, 100 + SNAP, 80), 100 + STEP_LOW);
        assert_eq!(b.pitch(), 48);
        assert_eq!(b.move_to(4090, 20, 60), 4090 + STEP_HIGH - 4096);
        for i in 3..=10 {
            b.move_to(0, 2000, -1024);
            assert_eq!(b.rate(), i);
        }
        assert_eq!(b.pitch(), -1024);
        assert_eq!(b.move_to(0, 2000, -1024), DEG30);
        b.move_to(0, 0, -1024);
        assert_eq!(b.rate(), 1);
    }

    #[test]
    fn a_cold_ceiling_turret_fires_before_its_barrel_reaches_the_player() {
        let mut b = Barrel::REST;
        let mut yaw = 0;
        let mut hit = None;
        for i in 0..24 {
            let (turned, shot) = b.track(yaw, 0, 560, -182, 36, -1, i * 2, 4);
            if i == 0 {
                assert_eq!(shot, Shot::Fire);
                assert_eq!(b.pitch(), -34);
            }
            if shot == Shot::Hit {
                hit = Some(i * 2);
                break;
            }
            yaw = turned;
        }
        assert!((6..=18).contains(&hit.unwrap()));
    }

    #[test]
    fn floor_gun_cannot_shoot_through_its_mount() {
        let mut b = Barrel::REST;
        for tick in 0..24 {
            let (_, shot) = b.track(0, 0, 100, -300, 36, 1, tick * 2, 2);
            assert_eq!(shot, Shot::Hold);
        }
        assert_eq!(b.pitch(), -171);
        for tick in 0..24 {
            b.track(0, 0, 100, -300, 36, 0, tick * 2, 2);
        }
        assert_eq!(b.pitch(), -683);
    }

    #[test]
    fn ducking_can_put_a_target_below_the_same_bullet() {
        assert_eq!(
            Barrel::default().track(0, 0, 560, -30, 36, 1, 0, 4).1,
            Shot::Hit
        );
        assert_eq!(
            Barrel::default().track(0, 0, 560, -30, 18, 1, 0, 4).1,
            Shot::Fire
        );
    }

    #[test]
    fn vertical_bearing_does_not_need_a_horizontal_divisor() {
        let mut b = Barrel::REST;
        for _ in 0..32 {
            b.move_to(0, 0, -1024);
        }
        assert_eq!(b.track(0, 0, 0, -120, 36, -1, 0, 4).1, Shot::Hit);
        assert_eq!(b.track(0, 0, 0, 120, 36, -1, 0, 4).1, Shot::Hold);
    }

    #[test]
    fn the_box_offset_covers_the_hull_and_is_deterministic() {
        let mut lo = i32::MAX;
        let mut hi = i32::MIN;
        for t in 0..2000u16 {
            let o = box_offset(t, 3);
            assert_eq!(o, box_offset(t, 3));
            lo = lo.min(o);
            hi = hi.max(o);
        }
        assert_eq!((lo, hi), (-BOX_HALF_WIDTH, BOX_HALF_WIDTH - 1));
        assert_eq!(box_goal(1000, 0, 500), 1000);
        assert_eq!(box_goal(1000, 16, 652), 1016);
        assert_eq!(box_goal(1, -16, 652), 4081); // wraps
    }

    /// Plays 20 000 thinks against a standing player `dist` units away and
    /// returns how many shots hit.
    fn standing_hits(dist: i32) -> u32 {
        let mut cur = 300u16;
        let mut hits = 0;
        let mut b = Barrel::REST;
        for think in 0..20_000u16 {
            let (next, shot) = b.track(cur, 0, dist, -182, 36, -1, think * 2, 3);
            hits += (shot == Shot::Hit) as u32;
            cur = next;
        }
        hits
    }

    #[test]
    fn a_standing_player_is_hit_on_about_a_third_of_the_shots() {
        // Retail: one 5 HP hit per 5.6 ticks on average (five runs), that is
        // 0.36 hits per 2-tick think, at 500 to 600 units.
        for dist in [400, 560, 700] {
            let rate = standing_hits(dist) as i32; // per 20 000
            println!("{dist} units: {rate} hits in 20000 thinks");
            assert!((5_600..=9_000).contains(&rate), "{dist}: {rate}");
        }
    }

    #[test]
    fn a_strafing_target_outruns_the_barrel_up_close() {
        // The player strafes at 320 u/s = 16 units a tick at 300 units: the
        // bearing moves 16/300 rad = 0.053 rad = 35 yaw units a tick, 70 a
        // think, more than the 68 the barrel turns at its high rate.
        let dist = 300;
        let bearing_per_think = 2 * 16 * 652 / dist;
        assert!(bearing_per_think > STEP_HIGH as i32);
        let mut err = 0i32;
        for _ in 0..6 {
            err = (err + bearing_per_think - STEP_LOW as i32).max(0);
        }
        assert!(!bullet_hits(err as u16, dist));
        // At 900 units the same strafe is 23 yaw units a think and is tracked.
        assert!(2 * 16 * 652 / 900 < STEP_LOW as i32);
    }

    #[test]
    fn standing_targets_are_hit_when_the_barrel_is_on_them() {
        assert!(bullet_hits(0, 1200));
        assert!(bullet_hits(4, 1200));
        assert!(!bullet_hits(10, 1200));
        assert!(bullet_hits(100, 50));
        assert!(!bullet_hits(DEG30 + 1, 600));
    }

    #[test]
    fn a_gun_opens_before_its_first_shot_and_closes_over_three_seconds() {
        let full = deploy_ticks(CLOSING_KIND);
        assert_eq!(
            opened(CLOSING_KIND, 0, shot_ticks(CLOSING_KIND, SIGHT_EXTRA_TICKS)),
            0
        );
        assert_eq!(opened(CLOSING_KIND, 0, DEPLOYED_SHOT_TICKS + 5), full - 5);
        assert_eq!(opened(CLOSING_KIND, 0, 0), full);
        assert_eq!(opened(CLOSING_KIND, RETIRE_TICKS, 0), full);
        assert_eq!(opened(CLOSING_KIND, 1, 0), 0);
    }
}
