//! Left and right level of a world sound, by where it is around the listener.
//!
//! The original's mixer (the Quake family's `SND_Spatialize`) takes the unit vector
//! from the listener to the source, its dot product with the listener's right
//! vector, and scales the right channel by `1 + dot` and the left by `1 - dot`,
//! each cut off at full scale: a sound straight to the right is silent on the left
//! and up to twice its level on the right, one ahead, behind, above or at the
//! listener is the same on both sides.

/// Full scale of an SPU voice volume in fixed mode.
pub const FULL: u32 = 0x3fff;

/// `(left, right)` for a voice whose level on both sides is `base`, heard at
/// `delta` (source less listener; x, up, z; each within +-65535, which two points
/// of a cooked map always are) by a listener whose yaw has sine `sin_q12` and
/// cosine `cos_q12`: its right vector is `(cos, 0, -sin)`. The direction is taken
/// from a quarter of `delta`, so that its squared length fits 31 bits, or from
/// sixteen times a `delta` within 1023 a side, so that a near source keeps its angle.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn levels(base: u16, sin_q12: i32, cos_q12: i32, delta: [i32; 3]) -> (u16, u16) {
    let near = delta[0].abs().max(delta[1].abs()).max(delta[2].abs()) < 1024;
    let d = if near {
        [delta[0] << 4, delta[1] << 4, delta[2] << 4]
    } else {
        [delta[0] >> 2, delta[1] >> 2, delta[2] >> 2]
    };
    let length = psx_math::int32::isqrt_i32(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    let dot = if length == 0 {
        0
    } else {
        (cos_q12 * d[0] - sin_q12 * d[2]) / length
    };
    let side = |scale: i32| ((base as u32 * scale.clamp(0, 8192) as u32) >> 12).min(FULL) as u16;
    (side(4096 - dot), side(4096 + dot))
}

/// Whether a sound with this cooked attenuation byte is placed at all. The
/// original does not pan a sound with no falloff ("play everywhere"): it takes the
/// dot product as zero when the distance multiplier is zero, so such a sound is
/// level on both sides wherever its entity stands. Class 3 of the low three bits is
/// that case (`authored_gain_milli` in the engine crate).
#[inline]
pub const fn placed(packed_attenuation: u8) -> bool {
    packed_attenuation & 7 != 3
}

/// GoldSrc ATTN_NORM = 0.8 and ATTN_IDLE = 2. The bullsquid alone
/// uses SQUID_ATTN_IDLE = 1.5 for its idle calls.
pub const NORMAL_REACH: i32 = 1250;
pub const IDLE_REACH: i32 = 500;

pub const fn resident_reach(id: u8) -> i32 {
    use crate::sfx::*;
    match id {
        HC_ATTACK | HC_PAIN | HC_DIE | GR_DIE => IDLE_REACH,
        _ => NORMAL_REACH,
    }
}

pub const fn setpiece_reach(slot: u8) -> i32 {
    use hl_format::setpiece_audio::*;
    match slot {
        HC_BITE | HC_ALERT | HC_IDLE => IDLE_REACH,
        BC_IDLE => 667,
        _ => NORMAL_REACH,
    }
}

/// Level on both sides of a world loop or one-shot heard at `delta`,
/// before `levels` places it. The original's falloff is linear from
/// `full` at the source to silence at `reach` units (1000 over the attenuation: 1250 for
/// the normal class these sounds use). The cooked maps of the opening keep source units
/// (the cook only scales a map whose coordinates pass 32767).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn world_level(full: u16, reach: i32, delta: [i32; 3]) -> u16 {
    // A side at or past the reach (2550 at most) is silent, so the squares below fit.
    if delta[0].abs().max(delta[1].abs()).max(delta[2].abs()) >= reach {
        return 0;
    }
    let distance =
        psx_math::int32::isqrt_i32(delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]);
    if distance >= reach {
        0
    } else {
        (full as i32 * (reach - distance) / reach) as u16
    }
}

/// Level on both sides of a brush's move loop (a door, a platform, a train, the ridden tram,
/// a rotating brush) this tick, before `levels` places it: `percent` of full scale where the
/// brush is now, `at`, falling in a line to silence `reach` tens of units from it. The
/// original keys these on the brush itself, so the mixer follows it wherever it moves: a
/// rider hears the authored level for the whole ride, a bystander hears the train leave.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn brush_loop_level(percent: u8, reach: u8, at: [i32; 3], ear: [i32; 3]) -> u16 {
    world_level(
        (FULL * percent as u32 / 100) as u16,
        reach as i32 * 10,
        [at[0] - ear[0], at[1] - ear[1], at[2] - ear[2]],
    )
}

/// Percent of full scale of a rotating brush's motor at `speed_percent` of its full speed
/// (CFuncRotating::RampPitchVol: the authored volume times the fraction of full speed), never
/// under one percent while it turns.
pub const fn spin_percent(authored: u8, speed_percent: u16) -> u8 {
    let speed = if speed_percent > 100 {
        100
    } else {
        speed_percent as u32
    };
    let percent = authored as u32 * speed / 100;
    if percent == 0 {
        1
    } else {
        percent as u8
    }
}

/// Percent of full scale of a func_train's move loop: the original's 0.85 when the map
/// authors no volume, which no map of the opening does (the cook keeps no volume for it).
pub const TRAIN_PERCENT: u8 = 85;

/// Brush kind of a func_platrot and of a func_trackautochange in the cooked room (the two
/// platform classes a room of the game holds; no room has a func_plat).
pub const PLAT_BRUSH_KIND: u16 = 8;

/// Percent of full scale of the move loop of a brush on the door machinery: a door plays at
/// full (CBaseDoor: volume 1), a platform at the original's 0.85 (CFuncPlat::Setup and
/// CFuncTrackChange through it, when the map authors no volume; no platform up to Office
/// Complex authors one, and the cooked record keeps none).
pub const fn door_loop_percent(brush_kind: u16) -> u8 {
    if brush_kind == PLAT_BRUSH_KIND {
        TRAIN_PERCENT
    } else {
        100
    }
}

/// Where a brush with an origin sounds from, as an offset from that origin: the middle of
/// its bounds (the original's mixer places a brush model's sound at origin + (mins + maxs) / 2).
/// `mins` and `maxs` are the bounds with the brush at `origin`.
pub const fn bounds_middle_from(origin: [i32; 3], mins: [i32; 3], maxs: [i32; 3]) -> [i32; 3] {
    [
        (mins[0] - origin[0] + maxs[0] - origin[0]) / 2,
        (mins[1] - origin[1] + maxs[1] - origin[1]) / 2,
        (mins[2] - origin[2] + maxs[2] - origin[2]) / 2,
    ]
}

/// Reach of a door's move sound in tens of units: the normal attenuation class, 1250 units.
pub const DOOR_REACH: u8 = 125;

/// Reach of a rotating brush's sound in tens of units, by its radius flags: small 500
/// units, medium 800, large or none 1250 (the first flag set wins, in that order).
pub const fn rotating_reach(spawnflags: u16) -> u8 {
    if spawnflags & 128 != 0 {
        50
    } else if spawnflags & 256 != 0 {
        80
    } else {
        DOOR_REACH
    }
}

/// BarneyFirePistol draws an inclusive 0..20. Only the first eleven
/// results apply a shift, including zero at the midpoint.
#[inline]
pub const fn guard_shot_pitch(draw: u32) -> u8 {
    if draw > 10 {
        100
    } else {
        95 + draw as u8
    }
}

/// CShotgun::Reload and the two scock1 events use separate pitch ranges.
/// A local draw keeps weapon sounds independent of projectile spread.
#[inline(always)]
pub fn shotgun_action_pitch(tick: u16, pump: bool) -> u8 {
    let draw = ((tick as u32).wrapping_mul(0x9e37_79b1) >> 27) as u8;
    (if pump { 95 } else { 85 }) + draw
}

/// CBullsquid::AlertSound uses the same recordings as an idle squid,
/// played much higher. Pain uses a wider range around the original rate.
#[inline(always)]
pub fn squid_cry_pitch(tick: u16, actor: usize, alert: bool) -> u8 {
    let draw = ((tick as u32) ^ ((actor as u32) << 8)).wrapping_mul(0x9e37_79b1) >> 16;
    let (base, span) = if alert { (140, 21) } else { (85, 36) };
    base + ((draw * span) >> 16) as u8
}

/// CSquidSpit::Touch and BSQUID_AE_THROW truncate a 90..110 float.
#[inline(always)]
pub fn squid_contact_pitch(tick: u16) -> u8 {
    let draw = (tick as u32).wrapping_mul(0x9e37_79b1) >> 16;
    90 + ((draw * 20) >> 16) as u8
}

/// CZombie::AlertSound and PainSound use 95..104 percent. Idle, attack and
/// both claw sounds use 95..105. Vary the two sounds on a hit independently
/// without changing the random stream that selects the swing.
#[inline(always)]
pub fn zombie_draw(actor: usize, tick: u32, channel: u32) -> u32 {
    let key = tick ^ ((actor as u32) << 8) ^ (channel << 20);
    key.wrapping_mul(0x9e37_79b1)
}

#[inline(always)]
pub fn zombie_pitch(draw: u32, wide: bool) -> u8 {
    95 + (((draw >> 16) * (10 + wide as u32)) >> 16) as u8
}

/// Two independent one-in-three pain rolls produce an audible cry
/// five times in nine. Reserve the high bits for the pitch.
#[inline(always)]
pub fn fatal_zombie_cry(draw: u32) -> bool {
    (draw & 0xffff) * 9 < 5 << 16
}

/// CISlave chooses a pitch from 85 through 110 once. Hash the stable
/// actor slot instead of consuming simulation randomness or a voice table.
/// The SLV_ALERT2 word has p105, added to the base pitch by VOX.
pub const fn slave_pitch(actor: usize, alert: bool) -> u8 {
    let mix = (actor as u32 + 1).wrapping_mul(0x9e37_79b1) >> 16;
    85 + ((mix * 26) >> 16) as u8 + if alert { 5 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_guard_fires_at_normal_pitch_for_eleven_of_twenty_one_draws() {
        let pitches = (0..=20).map(guard_shot_pitch);
        assert_eq!(pitches.clone().filter(|&p| p == 100).count(), 11);
        assert!(pitches.clone().take(11).eq(95..=105));
        assert!(pitches.skip(11).all(|p| p == 100));
    }

    #[test]
    fn shotgun_actions_and_bullsquid_calls_span_the_authored_pitch_ranges() {
        let rates = (0..=u16::MAX).map(squid_contact_pitch);
        assert_eq!(rates.clone().min(), Some(90));
        assert_eq!(rates.max(), Some(109));
        for (pump, base) in [(true, 95), (false, 85)] {
            let rates = (0..=u16::MAX).map(|t| shotgun_action_pitch(t, pump));
            assert_eq!(rates.clone().min(), Some(base));
            assert_eq!(rates.max(), Some(base + 31));
        }
        for (alert, lo, hi) in [(true, 140, 160), (false, 85, 120)] {
            let rates = (0..=u16::MAX).map(|t| squid_cry_pitch(t, 3, alert));
            assert_eq!(rates.clone().min(), Some(lo));
            assert_eq!(rates.max(), Some(hi));
        }
    }

    #[test]
    fn zombie_swings_and_cries_keep_their_pitch_ranges() {
        for wide in [false, true] {
            let mut pitches = 0u16;
            for tick in 0..256 {
                let pitch = zombie_pitch(zombie_draw(13, tick, 1), wide);
                assert!((95..=if wide { 105 } else { 104 }).contains(&pitch));
                pitches |= 1 << (pitch - 95);
            }
            assert_eq!(pitches, if wide { 2047 } else { 1023 });
        }
        assert!((0..50).any(|t| zombie_pitch(zombie_draw(9, t, 4), true)
            != zombie_pitch(zombie_draw(9, t, 5), true)));
        let voiced = (0..65536).filter(|&draw| fatal_zombie_cry(draw)).count();
        assert_eq!(voiced, 36409);
    }

    #[test]
    fn slave_voice_stays_with_the_actor_and_applies_the_alert_word_pitch() {
        let mut seen = 0u32;
        for actor in 0..113 {
            let pitch = slave_pitch(actor, false);
            assert!((85..=110).contains(&pitch));
            assert_eq!(slave_pitch(actor, true), pitch + 5);
            seen |= 1 << (pitch - 85);
        }
        assert_eq!(seen, (1 << 26) - 1);
    }

    #[test]
    fn a_rotating_brush_reaches_as_far_as_its_radius_flag_says() {
        assert_eq!(rotating_reach(0), 125);
        assert_eq!(rotating_reach(512), 125);
        assert_eq!(rotating_reach(256), 80);
        assert_eq!(rotating_reach(128 | 256 | 512), 50);
        assert_eq!(rotating_reach(1 | 16 | 64), 125);
    }

    #[test]
    fn a_platform_loop_plays_at_85_percent_and_a_door_at_full() {
        assert_eq!(door_loop_percent(PLAT_BRUSH_KIND), 85);
        for door in [0, 1, 7] {
            assert_eq!(door_loop_percent(door), 100);
        }
        let ear = [0, 0, 0];
        assert_eq!(
            brush_loop_level(door_loop_percent(PLAT_BRUSH_KIND), DOOR_REACH, ear, ear),
            (FULL * 85 / 100) as u16
        );
    }

    #[test]
    fn the_tram_sounds_from_the_middle_of_the_car() {
        // The car of the opening: origin -3054 -2637 -2516, model -144 -75 -6 to 144 75 131,
        // here in the room's axes (x, up, y). Its middle is 62 above the origin.
        let origin = [-3054, -2516, -2637];
        let mins = [-3054 - 144, -2516 - 6, -2637 - 75];
        let maxs = [-3054 + 144, -2516 + 131, -2637 + 75];
        assert_eq!(bounds_middle_from(origin, mins, maxs), [0, 62, 0]);
        // A brush whose origin is at one end.
        assert_eq!(
            bounds_middle_from([10, 20, 30], [10, 0, 30], [110, 20, 50]),
            [50, -10, 10]
        );
    }

    #[test]
    fn an_idle_crab_dies_out_before_the_bullsquid_and_normal_shots() {
        use crate::sfx;
        use hl_format::setpiece_audio as sp;
        let full = FULL as u16;
        for r in [
            resident_reach(sfx::HC_DIE),
            resident_reach(sfx::HC_ATTACK),
            resident_reach(sfx::HC_PAIN),
            resident_reach(sfx::GR_DIE),
            setpiece_reach(sp::HC_BITE),
            setpiece_reach(sp::HC_ALERT),
            setpiece_reach(sp::HC_IDLE),
        ] {
            assert_eq!(world_level(full, r, [0, 300, 400]), 0);
            assert_eq!(world_level(full, r, [0, 150, 200]), full / 2);
        }
        assert_eq!(
            world_level(full, setpiece_reach(sp::BC_IDLE), [667, 0, 0]),
            0
        );
        assert!(world_level(full, setpiece_reach(sp::BC_IDLE), [666, 0, 0]) > 0);
        for r in [
            resident_reach(sfx::GR_PAIN),
            resident_reach(sfx::GLOCK),
            setpiece_reach(sp::BC_BITE),
        ] {
            assert_eq!(world_level(full, r, [0, 0, 625]), full / 2);
        }
    }

    #[test]
    fn a_brush_loop_follows_its_brush_at_the_authored_level() {
        // The tram of the opening: volume 4 of 10. The rider sits a few units from the
        // car's middle for the whole ride, wherever the car is on the map.
        let full = (FULL * 40 / 100) as u16;
        let mut car = [-3000, 120, 2000];
        for _ in 0..2000 {
            car[0] += 9;
            car[2] -= 4;
            let rider = [car[0] + 3, car[1] - 4, car[2]];
            assert_eq!(
                brush_loop_level(40, DOOR_REACH, car, rider),
                (full as i32 * 1245 / 1250) as u16
            );
        }
        // A bystander hears a train drive off: in a line to silence at the reach.
        let ear = [0, 0, 0];
        let train_full = (FULL * TRAIN_PERCENT as u32 / 100) as u16;
        assert_eq!(
            brush_loop_level(TRAIN_PERCENT, DOOR_REACH, ear, ear),
            train_full
        );
        let mut last = train_full;
        for d in (50..=1300).step_by(50) {
            let now = brush_loop_level(TRAIN_PERCENT, DOOR_REACH, [d, 0, 0], ear);
            let want = if d >= 1250 {
                0
            } else {
                (train_full as i32 * (1250 - d) / 1250) as u16
            };
            assert_eq!(now, want, "at {d}");
            assert!(now <= last);
            last = now;
        }
        // A fan spinning up: its authored 30 percent times the fraction of full speed.
        assert_eq!(spin_percent(30, 0), 1);
        assert_eq!(spin_percent(30, 50), 15);
        assert_eq!(spin_percent(30, 100), 30);
        assert_eq!(spin_percent(30, 180), 30);
        assert_eq!(
            brush_loop_level(spin_percent(100, 50), 80, ear, ear),
            (FULL / 2) as u16
        );
        // A platform that carries the listener up keeps its level; the same loop left at
        // the bottom of the shaft would have faded.
        assert_eq!(
            brush_loop_level(100, DOOR_REACH, [0, 900, 0], [0, 900, 0]),
            FULL as u16
        );
        assert!(brush_loop_level(100, DOOR_REACH, [0, 0, 0], [0, 900, 0]) < FULL as u16 / 3);
    }

    #[test]
    fn a_world_loop_fades_in_a_line_to_silence_at_its_reach() {
        let full = FULL as u16;
        assert_eq!(world_level(full, 1250, [0, 0, 0]), full);
        // 300 units: 0.76 of full (the engine crate's own curve gives a half there).
        let at_300 = world_level(full, 1250, [300, 0, 0]) as i32;
        assert!((at_300 - full as i32 * 76 / 100).abs() <= 40, "{at_300}");
        // Halfway, in any direction.
        let half = world_level(full, 1250, [-500, 0, 375]) as i32;
        assert!((half - full as i32 / 2).abs() <= 40, "{half}");
        assert!(world_level(full, 1250, [0, 1240, 0]) > 0);
        assert_eq!(world_level(full, 1250, [0, 0, 1250]), 0);
        assert_eq!(world_level(full, 1250, [3000, -200, 4000]), 0);
        // It only ever falls with distance.
        let mut last = full;
        let mut x = 0;
        while x <= 1300 {
            let now = world_level(full, 1250, [x, 0, 0]);
            assert!(now <= last);
            last = now;
            x += 7;
        }
    }

    /// Yaw 0 looks along +z; the right vector is +x.
    const AHEAD: (i32, i32) = (0, 4096);

    #[test]
    fn a_sound_ahead_behind_above_or_here_is_centred() {
        for delta in [[0, 0, 300], [0, 0, -300], [0, 500, 0], [0, 0, 0]] {
            assert_eq!(
                levels(0x1000, AHEAD.0, AHEAD.1, delta),
                (0x1000, 0x1000),
                "{delta:?}"
            );
        }
    }

    #[test]
    fn a_sound_to_the_right_leaves_the_left_and_doubles_the_right() {
        assert_eq!(levels(0x1000, AHEAD.0, AHEAD.1, [300, 0, 0]), (0, 0x2000));
        assert_eq!(levels(0x1000, AHEAD.0, AHEAD.1, [-300, 0, 0]), (0x2000, 0));
    }

    #[test]
    fn the_louder_side_stops_at_full_scale() {
        assert_eq!(levels(0x3fff, AHEAD.0, AHEAD.1, [300, 0, 0]), (0, 0x3fff));
        assert_eq!(levels(0x3000, AHEAD.0, AHEAD.1, [300, 0, 300]).1, 0x3fff);
    }

    #[test]
    fn height_and_depth_pull_a_side_sound_toward_the_centre() {
        // 3-4-5: 300 to the right, 400 up, so the dot product is 0.6.
        let (left, right) = levels(0x1000, AHEAD.0, AHEAD.1, [300, 400, 0]);
        assert!(
            (left as i32 - 0x666).abs() <= 2 && (right as i32 - 0x199a).abs() <= 2,
            "{left:x} {right:x}"
        );
    }

    #[test]
    fn turning_the_listener_moves_the_sound_across() {
        // Facing +x (yaw a quarter turn: sine 4096, cosine 0) the right vector is -z.
        assert_eq!(levels(0x1000, 4096, 0, [0, 0, -300]), (0, 0x2000));
        assert_eq!(levels(0x1000, 4096, 0, [300, 0, 0]), (0x1000, 0x1000));
        // Facing -z, a sound at +x is on the left.
        assert_eq!(levels(0x1000, 0, -4096, [300, 0, 0]), (0x2000, 0));
    }

    #[test]
    fn far_sources_do_not_overflow() {
        let (left, right) = levels(0x2000, AHEAD.0, AHEAD.1, [65535, -65535, 65535]);
        // Up and ahead by as much as to the right: the dot product is 1 / sqrt(3).
        assert!(
            (left as i32 - 0x0d86).abs() <= 2 && (right as i32 - 0x327a).abs() <= 2,
            "{left:x} {right:x}"
        );
    }

    #[test]
    fn the_two_sides_always_add_up_to_twice_the_level_until_one_is_cut() {
        for x in (-900..=900).step_by(75) {
            let (left, right) = levels(0x0800, AHEAD.0, AHEAD.1, [x, 40, 250]);
            assert!((left as i32 + right as i32 - 0x1000).abs() <= 1, "{x}");
            assert_eq!(right > left, x > 0, "{x}");
        }
    }

    /// The engine crate's authored level, as it computes it: per mille of full scale
    /// from the volume and the linear falloff `1 - distance x attenuation / 1000`.
    fn authored_base(volume_percent: i32, attenuation_x100: i32, distance: i32) -> u16 {
        let milli = volume_percent * (1000 - distance * attenuation_x100 / 100).max(0) / 100;
        (milli as u32 * FULL / 1000) as u16
    }

    /// The original's two sides in one step: master x (1 - dist x attn / 1000) x (1 +- dot),
    /// each side cut off at full scale. The port does it in two (the engine crate's
    /// falloff, then `levels`); the result is the same number within rounding.
    #[test]
    fn falloff_and_pan_combine_as_the_original_does() {
        // (volume %, attenuation x 100, offset right, offset ahead)
        for (volume, attn, x, z) in [
            (100, 80, 300, 400), // 500 away, dot 0.6, normal attenuation
            (100, 80, -300, 400),
            (100, 125, 400, 300), // static attenuation, dot 0.8
            (60, 200, 150, 200),  // idle attenuation at 250: half gone
            (100, 80, 1250, 0),   // at the clip distance: silent on both sides
            (100, 80, 2000, 0),   // beyond it: still silent, never negative
            (100, 30, 30, 40),    // close and loud: the near side is cut off
        ] {
            let distance = psx_math::int32::isqrt_i32(x * x + z * z);
            let (left, right) = levels(
                authored_base(volume, attn, distance),
                AHEAD.0,
                AHEAD.1,
                [x, 0, z],
            );
            let dot = x as f64 / (distance as f64).max(1.0);
            let gain =
                volume as f64 / 100.0 * (1.0 - distance as f64 * attn as f64 / 100_000.0).max(0.0);
            let want = |side: f64| (FULL as f64 * gain * side).clamp(0.0, FULL as f64);
            let (want_left, want_right) = (want(1.0 - dot), want(1.0 + dot));
            assert!(
                (left as f64 - want_left).abs() <= 40.0,
                "left {left} {want_left} at {x} {z}"
            );
            assert!(
                (right as f64 - want_right).abs() <= 40.0,
                "right {right} {want_right} at {x} {z}"
            );
        }
    }

    #[test]
    fn a_sound_with_no_falloff_is_not_placed() {
        for shift in 0..8u8 {
            assert!(!placed(3 | shift << 3));
            for class in [0u8, 1, 2, 4] {
                assert!(placed(class | shift << 3));
            }
        }
    }
}
