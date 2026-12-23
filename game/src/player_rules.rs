// SPDX-License-Identifier: GPL-2.0-or-later
//! The small player rules of the retail movement and health code, as arithmetic.
//!
//! Everything here is a pure function of numbers so the host test crate can
//! check it; `phys.rs` and `main.rs` supply the traces and the world. Units:
//! velocities are Q6 world units per 20 Hz tick (`64` = one unit per tick =
//! 20 units per second), friction and angle fractions are Q12.
//!
//! The rules were written from the behaviour of the original player movement
//! and player code, not from its source text.

use psx_math::int32::isqrt_i32;

/// Q6 per world unit per tick.
pub const Q6: i32 = 64;
/// Ticks per second of the simulation.
pub const HZ: i32 = 20;

/// Single-player fall damage starts at 580 u/s and reaches 100 at 1024.
/// Keep the fraction until after the death sound's strict comparison.
#[inline]
pub const fn fall_hit(velocity_q6: u16, health: u16) -> (u16, bool) {
    // 100 * (20 / 64) / (1024 - 580) = 125 / 1776.
    let n = velocity_q6.saturating_sub(29 * 64) as u32 * 125;
    ((n / 1776) as u16, n > health as u32 * 1776)
}

pub const WALK_Q6: i32 = ups_to_q6(320);

/// PM_CheckParameters reduces maxspeed before PM_Duck scales the input.
/// Hold Use at low stick deflections and the command stays unchanged.
#[inline(always)]
pub const fn walk_limit(using: bool, grounded: bool, ducked: bool) -> i32 {
    if using && grounded {
        if ducked {
            (WALK_Q6 + 4) / 9
        } else {
            WALK_Q6 / 3
        }
    } else {
        WALK_Q6
    }
}

/// Clamp the magnitude of the player's command, leaving velocity and
/// direction alone. A full stick has length 4096 before the speed limit.
#[inline(always)]
pub fn walk_wish_q6(magnitude_q12: i32, limit_q6: i32) -> i32 {
    if magnitude_q12 <= 0 {
        0
    } else {
        ((magnitude_q12 * WALK_Q6 + 2048) >> 12)
            .max(1)
            .min(limit_q6)
    }
}

/// Grounded CPushable::Move uses the default 15/20 pull factor. Test the
/// remaining quarter of player speed before rounding the impulse to the
/// cart's packed whole units per tick, independently on each axis.
#[inline(always)]
pub fn pushable_pull_axis(cart: i8, velocity_q6: i32) -> i32 {
    if (cart as i32).abs() * 4 * Q6 < velocity_q6.abs() {
        (velocity_q6 * 3 + velocity_q6.signum() * 2 * Q6) / (4 * Q6)
    } else {
        0
    }
}

/// ItemPostFrame checks both attacks before manual reload. During recoil a
/// held trigger cannot shoot, but CShotgun::Reload itself waits for recoil.
#[inline(always)]
pub const fn manual_reload_allowed(shotgun: bool, cooldown: u8, attack: bool) -> bool {
    if cooldown != 0 {
        !shotgun
    } else {
        !attack
    }
}

/// CGameRules::CanHavePlayerItem checks capacity before AddPrimaryAmmo
/// fills an empty magazine. GiveAmmo only reports rounds added to reserve.
/// Return the resulting clip and reserve increment, or leave the pickup.
#[inline(always)]
pub fn world_weapon_rounds(
    alive: bool,
    owned: bool,
    clip: u16,
    magazine: u16,
    reserve: u16,
    capacity: u16,
    give: u16,
) -> Option<(u16, u16)> {
    if !alive || (owned && reserve >= capacity) {
        return None;
    }
    let existing = if owned { clip } else { 0 };
    let loaded = if existing == 0 { give.min(magazine) } else { 0 };
    let added = (give - loaded).min(capacity.saturating_sub(reserve));
    Some((existing + loaded, added))
}

/// CBarnacle::TongueTouchEnt uses an eight-unit half-box against the
/// player's or standing talker's 16-unit half-hull, expanded by one unit
/// in SetObjectCollisionBox. UTIL_EntitiesInBox includes touching faces.
#[inline(always)]
pub const fn barnacle_column_overlaps(dx: i32, dz: i32) -> bool {
    const EDGE: i32 = 8 + 16 + 1;
    dx >= -EDGE && dx <= EDGE && dz >= -EDGE && dz <= EDGE
}

/// BarnacleThink places the victim six units back along their facing so
/// that the neck stays under the tongue. World yaw zero points along +Z.
#[inline]
pub fn barnacle_neck_position(origin: [i32; 3], height: i32, yaw: u16) -> [i32; 3] {
    let back = |a| (6 * psx_math::sincos::sin_q12(a) + 2048) >> 12;
    [
        origin[0] - back(yaw),
        height,
        origin[2] - back(yaw.wrapping_add(1024) & 4095),
    ]
}

/// BarnacleThink measures altitude from the eye at capture and shortens
/// the tongue by the same distance as the victim rises.
#[inline]
pub fn barnacle_lift_drop(origin_y: i32, height: i32, eye: i32) -> i32 {
    (origin_y - height - eye).max(0)
}

/// Test after each complete 0.1 s lift. The original compares a point
/// eight units below the victim's eye with the 44-unit body height.
#[inline]
pub const fn barnacle_bite_due(origin_y: i32, height: i32, eye: i32) -> bool {
    let gap = origin_y - (height + eye - 8);
    gap > -44 && gap < 44
}

/// What a kill loads a barnacle with (m_cGibs).
pub const BARNACLE_GIBS: u8 = 3;

/// Whether an idle barnacle that still owes `owed` pieces drops one now. It thinks
/// every 0.1 s, every second tick here, and each think is one chance in a hundred:
/// `roll` is a draw of 0..100.
#[inline]
pub const fn barnacle_coughs(owed: u8, tick: u16, roll: u32) -> bool {
    owed != 0 && tick & 1 == 0 && roll == 1
}

/// The first bite and random chews include suit charge in the raw slash.
/// After the deadline, BarnacleThink requests just the victim's current HP.
/// Both still pass through the ordinary player armor calculation.
#[inline]
pub const fn barnacle_bite_damage(health: u16, armor: u16, deadline: bool) -> u16 {
    if deadline {
        health
    } else {
        health.saturating_add(armor)
    }
}

/// Convert units per second to Q6 units per tick, rounding to nearest.
pub const fn ups_to_q6(ups: i32) -> i32 {
    (ups * Q6 + HZ / 2) / HZ
}

// ---------------------------------------------------------------- friction

/// Acceleration step for one tick: `gap` is the speed still missing toward the
/// wish speed, `wish` the wish speed. The retail step is
/// `accel * dt * wish * friction` with `accel * dt = 0.5`, capped by the gap,
/// where `friction` is the toucher's friction scale (1.0 except inside a
/// `func_friction` volume).
pub const fn accel_step(gap: i32, wish: i32, friction_q12: i32) -> i32 {
    let mut step = (wish * friction_q12) >> 13;
    if step == 0 && friction_q12 > 0 {
        // one Q6 count is the finest push there is
        step = 1;
    }
    if gap < step {
        gap
    } else {
        step
    }
}

/// Overbounce used when a walking player hits a wall while inside a friction
/// volume: `1 + bounce * (1 - friction)` with `sv_bounce` 1, in Q12. Floors
/// and slopes (up-component above 0.7) always clip at exactly 1.
pub const fn wall_overbounce_q12(friction_q12: i32, up_q12: i32) -> i32 {
    if up_q12 > 2867 || friction_q12 >= 4096 {
        4096
    } else {
        4096 + (4096 - friction_q12)
    }
}

// ------------------------------------------------------------- bunny hopping

/// Speed above which a ground jump is cut: 1.7 times the 320 u/s run speed.
pub const BUNNY_LIMIT_Q6: i32 = ups_to_q6(544);

/// The jump scales a horizontal velocity above the limit down to 65% of the
/// limit (`limit / speed * 0.65` of the velocity).
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn bunny_cap(vx: i32, vz: i32, using: bool) -> (i32, i32) {
    // PM_PreventMegaBunnyJumping reads the reduced maxspeed. Duck scales
    // the command separately and does not lower maxspeed again.
    let limit = if using {
        BUNNY_LIMIT_Q6 / 3
    } else {
        BUNNY_LIMIT_Q6
    };
    let speed = isqrt_i32(vx * vx + vz * vz);
    if speed <= limit {
        return (vx, vz);
    }
    let num = limit * 65;
    let den = speed * 100;
    ((vx * num) / den, (vz * num) / den)
}

// ------------------------------------------------------------------ long jump

/// Long jump launch speed: 350 * 1.6 u/s along the horizontal part of the
/// view direction.
pub const LONGJUMP_Q6: i32 = ups_to_q6(560);

/// Ticks after pressing duck during which the module can fire (1 s).
pub const LONGJUMP_WINDOW: u8 = 20;

/// Horizontal launch velocity (Q6) along the view: `sin_yaw`, `cos_yaw` and
/// `cos_pitch` are Q12. Looking up or down shortens the launch.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn longjump_velocity(sin_yaw: i32, cos_yaw: i32, cos_pitch: i32) -> (i32, i32) {
    let h = LONGJUMP_Q6 * cos_pitch >> 12;
    ((sin_yaw * h) >> 12, (cos_yaw * h) >> 12)
}

/// The module fires only for a ducked jump with duck held, inside the window
/// after the duck press, and while moving faster than 50 u/s.
pub fn longjump_ready(owned: bool, duck_held: bool, window: u8, vx: i32, vz: i32) -> bool {
    let min = ups_to_q6(50);
    owned && duck_held && window > 0 && vx * vx + vz * vz > min * min
}

/// Advance the post-press duck window one tick.
pub const fn duck_window_next(window: u8, pressed: bool, ducking: bool, requested: bool) -> u8 {
    if pressed && !ducking {
        LONGJUMP_WINDOW
    } else if !ducking && !requested {
        0
    } else if window > 0 {
        window - 1
    } else {
        0
    }
}

// ----------------------------------------------------------------- duck view

/// Ticks the duck takes on the ground.
pub const DUCK_TICKS: i32 = 8;
pub const VIEW_STAND: i32 = 28;
pub const VIEW_DUCK: i32 = 12;
/// Standing hull to ducking hull difference of the feet: 36 - 18.
pub const DUCK_DROP: i32 = 18;

/// The eye height above the origin while a grounded duck is still on its way
/// down, `elapsed` ticks after the press: the original eases the view with a
/// cubic ease in/out spline over 0.4 s toward the ducking view minus the
/// origin drop that the hull change applies at the end, so the eye is
/// continuous when the origin drops.
pub fn duck_view_height(elapsed: i32) -> i32 {
    let t = (elapsed.clamp(0, DUCK_TICKS) * 4096) / DUCK_TICKS;
    let t2 = (t * t) >> 12;
    let spline = 3 * t2 - ((2 * t2 * t) >> 12);
    let target = VIEW_DUCK - DUCK_DROP;
    (target * spline + VIEW_STAND * (4096 - spline) + 2048) >> 12
}

/// Eye rise per tick after standing up: the client smooths the 18 unit origin
/// step at 150 u/s.
pub const VIEW_RISE: i32 = 8;

/// Next eye height above the origin. `pending` is the ticks since the press
/// while a grounded duck is still on its way down; `crouch` the hull in use.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn view_height_next(cur: i32, crouch: bool, was_crouch: bool, pending: Option<i32>) -> i32 {
    if crouch {
        VIEW_DUCK
    } else if let Some(elapsed) = pending {
        duck_view_height(elapsed)
    } else if was_crouch {
        // The hull just stood up and the origin rose 18: the smoothed eye
        // starts 18 below its standing height and climbs back.
        VIEW_STAND - DUCK_DROP
    } else {
        (cur + VIEW_RISE).min(VIEW_STAND)
    }
}

// --------------------------------------------------------------------- jump

/// PM_Jump: a jump starts only from a fresh press while standing. A press in
/// the air marks the button used and a held button does not hop again, so
/// there is no early-press buffer and no auto-hop.
pub const fn jump_starts(fresh_press: bool, on_ground: bool) -> bool {
    fresh_press && on_ground
}

/// PlayerDeathThink waits for a release, then a new user-command button.
/// Movement sets button bits in the reference input adapter. Looking,
/// flashlight impulses and inventory commands do not.
#[inline]
pub fn death_retry(released: &mut bool, input: &psx_goldsrc::semantic_input::Sample) -> bool {
    use psx_goldsrc::semantic_input::*;
    const BUTTONS: u16 =
        ACTION_ATTACK | ACTION_JUMP | ACTION_DUCK | ACTION_USE | ACTION_ATTACK2 | ACTION_RELOAD;
    if input.forward == 0 && input.strafe == 0 && input.actions & BUTTONS == 0 {
        *released = true;
        false
    } else {
        *released
    }
}

/// Intensity (0..=255) the pain compass gives an edge for a damage source:
/// the dot product of the unit direction to the source with the view axis,
/// kept only above 0.3. `along` is the source's offset along that axis and
/// `distance` its length, both in world units.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn compass_intensity(along: i32, distance: i32) -> u8 {
    let v = along.abs() * 255 / distance.max(1);
    if v > 76 {
        v.min(255) as u8
    } else {
        0
    }
}

/// An edge fades by 2.0 per second (of 1.0) and is drawn while above 0.4.
pub const COMPASS_FADE: u8 = 25;
pub const COMPASS_DRAW_MIN: u8 = 102;

/// Next intensity of an edge after a tick: fades while drawn, drops to zero
/// once it is no longer drawn.
pub const fn compass_fade(v: u8) -> u8 {
    if v > COMPASS_DRAW_MIN {
        v.saturating_sub(COMPASS_FADE)
    } else {
        0
    }
}

/// Brightness an edge is drawn with: its intensity, at least one half.
pub const fn compass_shade(v: u8) -> u8 {
    if v < 128 {
        128
    } else {
        v
    }
}

// ------------------------------------------------------------------ footsteps

/// PM_PlayStepSound's families (pm_shared STEP_*). The ground ones share their
/// numbers with the cooked face materials (map::MATERIAL_*), so a material up to
/// slosh is its own family and wood, computer and glass step as concrete.
pub const STEP_CONCRETE: u8 = 0;
#[allow(dead_code)] // completes the PM_PlayStepSound family table
pub const STEP_METAL: u8 = 1;
pub const STEP_DIRT: u8 = 2;
pub const STEP_VENT: u8 = 3;
#[allow(dead_code)] // completes the PM_PlayStepSound family table
pub const STEP_GRATE: u8 = 4;
#[allow(dead_code)] // completes the PM_PlayStepSound family table
pub const STEP_TILE: u8 = 5;
pub const STEP_SLOSH: u8 = 6;
pub const STEP_WADE: u8 = 7;
pub const STEP_LADDER: u8 = 8;

/// PM_MapTextureTypeStepType: the family of a cooked face material.
pub const fn material_step(material: u8) -> u8 {
    if material <= STEP_SLOSH {
        material
    } else {
        STEP_CONCRETE
    }
}

/// Footstep clock for one tick. Returns the new clock and a gain in ten-
/// thousandths. Preserve products like the 0.35 × 0.35 crouching ladder.
/// `step` is the family under the feet (ignored on a ladder).
///
/// PM_UpdateStepSound steps whenever its clock is idle and the player is
/// moving on the ground or a ladder: a walk (under 210 u/s, 80 ducked) every
/// 0.4 s at 0.2 volume, a run every 0.3 s at 0.5; dirt 0.25/0.55, a vent duct
/// 0.4/0.7; wading (knees in water) every 0.6 s at 0.65; a ladder rung every
/// 0.35 s at 0.35. Ducking and ladders add 0.1 s, ducking cuts the volume to 35%.
#[optimize(size)]
pub fn step_tick(
    clock: u8,
    grounded: bool,
    ladder: bool,
    speed_squared_q12: i32,
    ducking: bool,
    step: u8,
) -> (u8, Option<u16>) {
    let clock = clock.saturating_sub(1);
    if clock > 0 || !(grounded || ladder) || speed_squared_q12 <= 0 {
        return (clock, None);
    }
    let threshold = ups_to_q6(if ducking || ladder { 80 } else { 210 });
    let walking = speed_squared_q12 < threshold * threshold;
    // (period in 50 ms ticks, volume in hundredths).
    let (ticks, vol): (u8, u16) = if ladder {
        (7, 35)
    } else if step == STEP_WADE {
        (12, 65)
    } else {
        let (walk, run) = match step {
            STEP_DIRT => (25, 55),
            STEP_VENT => (40, 70),
            _ => (20, 50),
        };
        if walking {
            (8, walk)
        } else {
            (6, run)
        }
    };
    let ticks = ticks + if ducking || ladder { 2 } else { 0 };
    (ticks, Some(vol * if ducking { 35 } else { 100 }))
}

/// PM_PlayStepSound suppresses the first wade of each four. The foot
/// alternates even on silent wades. Other surfaces leave this phase alone.
#[inline]
pub fn wade_phase(phase: u8, family: u8) -> (u8, bool) {
    if family == STEP_WADE {
        ((phase + 1) & 3, phase != 0)
    } else {
        (phase, true)
    }
}

/// PM_CheckFalling sets roll on touchdown and limits any existing downward
/// aim kick to eight degrees. Unlike GoldSrc, our pitch is positive up.
/// The client's separate viewmodel recoil is not part of this clamp.
#[inline]
pub const fn landing_punch(impact_q6: u16, pitch: i32) -> Option<(i32, i32)> {
    if impact_q6 < ups_to_q6(350) as u16 {
        return None;
    }
    // Q6 per tick × 20/64 × 0.013 degrees × 4096/360 per degree.
    let speed = impact_q6 as i32;
    let capped = if speed > 6400 { 6400 } else { speed };
    let down = -(8 * 4096 / 360);
    Some((if pitch < down { down } else { pitch }, capped * 52 / 1125))
}

/// PM_CheckFalling punches the camera at 350 u/s and above. Water dampens
/// the footfall even on a long drop. Speeds are Q6 units per 50 ms tick.
#[inline]
pub const fn landing_gain(impact_q6: u16, wet: bool) -> u16 {
    if impact_q6 < ups_to_q6(350) as u16 {
        0
    } else if wet {
        5000
    } else if impact_q6 > ups_to_q6(580) as u16 {
        10000
    } else {
        8500
    }
}

// ---------------------------------------------------------------------- use

/// CWallHealth and CRecharge each own their clock. At 20 Hz the next use
/// must be strictly later than +0.1 s: ticks 1 and 2 are both too early.
/// Pack the transfer wait, sound deadline and Off think into LOGIC_NEXT.
/// Decrementing here avoids stale absolute deadlines on long visits.
const CHARGE_WAIT: u16 = 3;
const SOUND_SHIFT: u16 = 2;
const OFF_SHIFT: u16 = 6;
const LOOPING: u16 = 1 << 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeCue {
    None,
    Deny,
    Start,
    Loop,
}

/// Before PlayerUse. A false return leaves the reserved voice untouched.
#[inline]
pub fn charger_tick(clock: &mut u16) -> bool {
    let wait = (*clock & 3).saturating_sub(1);
    let sound = ((*clock >> SOUND_SHIFT) & 15).saturating_sub(1);
    let off = ((*clock >> OFF_SHIFT) & 7).saturating_sub(1);
    let active = *clock & LOOPING;
    *clock = wait | (sound << SOUND_SHIFT) | (off << OFF_SHIFT);
    if off > 0 {
        *clock |= active;
    }
    off == 0 && active != 0
}

#[inline]
pub fn charger_use(
    clock: &mut u16,
    juice: &mut i16,
    suit: bool,
    value: &mut u16,
    limit: u16,
) -> ChargeCue {
    let sound_due = *clock & (15 << SOUND_SHIFT) == 0;
    if !suit || *juice <= 0 {
        if *juice <= 0 {
            *clock &= (1 << OFF_SHIFT) - 1;
        }
        if sound_due {
            *clock |= 13 << SOUND_SHIFT; // 0.62 s
            return ChargeCue::Deny;
        }
        return ChargeCue::None;
    }
    let idle = *clock & (7 << OFF_SHIFT) == 0;
    *clock = (*clock & !(7 << OFF_SHIFT)) | (5 << OFF_SHIFT); // Off at 0.25 s
    if *clock & 3 != 0 {
        return ChargeCue::None;
    }
    *clock |= CHARGE_WAIT;
    if *value < limit {
        *value += 1;
        *juice -= 1;
    }
    if idle {
        *clock = (*clock & !(15 << SOUND_SHIFT)) | (12 << SOUND_SHIFT); // 0.56 s
        ChargeCue::Start
    } else if sound_due && *clock & LOOPING == 0 {
        *clock |= LOOPING;
        ChargeCue::Loop
    } else {
        ChargeCue::None
    }
}

pub const FLASH_DRAIN_TICKS: u8 = 24; // SDK FLASH_DRAIN_TIME: 1.2 s at 20 Hz
pub const FLASH_CHARGE_TICKS: u8 = 4; // SDK FLASH_CHARGE_TIME: 0.2 s at 20 Hz

/// Advance GoldSrc's integer flashlight battery clock by one 20 Hz simulation
/// tick. The state is passed and returned by value: keeping the three byte-wide
/// fields out of adjacent mutable references avoids a bad MIPS-I codegen alias
/// on the experimental target. The final bool reports automatic shutoff.
#[inline(never)]
#[optimize(size)]
pub fn tick_flashlight_battery(on: bool, mut battery: u8, mut timer: u8) -> (bool, u8, u8, bool) {
    if timer > 0 {
        timer -= 1;
        if timer > 0 {
            return (on, battery, timer, false);
        }
    }
    if on {
        if battery > 0 {
            battery -= 1;
        }
        if battery == 0 {
            return (false, 0, FLASH_CHARGE_TICKS, true);
        }
        timer = FLASH_DRAIN_TICKS;
    } else if battery < 100 {
        battery += 1;
        timer = if battery < 100 { FLASH_CHARGE_TICKS } else { 0 };
    }
    (on, battery, timer, false)
}

// ------------------------------------------------------------------ ladders

/// Jump-off speed from a ladder: 270 u/s along the ladder normal.
pub const LADDER_DISMOUNT_Q6: i32 = ups_to_q6(270);

// ------------------------------------------------------------------- water

/// The part of a suit point the whole armour number does not show: the original keeps the
/// suit's power as a fraction (a hit of 8 costs 3.2), the HUD shows it rounded down.
/// `armor` is the whole number this was last counted against. Charging adds to the
/// existing fraction. A replacement value from a new game or save supplies its own.
#[derive(Clone, Copy)]
pub struct SuitTenths {
    pub tenths: u8,
    pub armor: u16,
}

/// Battery pickups and the wall charger add whole units to the current
/// power. Cap at 100. CItemBattery rounds for its speech, unlike the HUD.
#[inline]
pub fn recharged(mut part: SuitTenths, armor: u16) -> SuitTenths {
    if armor >= 100 {
        part.tenths = 0;
    }
    part.armor = armor;
    part
}

#[inline]
pub fn spoken_power(part: SuitTenths) -> u16 {
    part.armor + (part.tenths >= 5) as u16
}

/// CBasePlayer::TakeDamage with a suit (ARMOR_RATIO 0.2, ARMOR_BONUS 0.5): health takes a
/// fifth of the damage, rounded down, and the suit pays half of the rest, 0.4 a point, kept
/// to the tenth. A suit that cannot pay gives what it has (two points of damage a point of
/// power) and is empty. Returns the health lost; `armor` is left as the whole points.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn suit_absorb_halves(halves: u32, armor: &mut u16, part: &mut SuitTenths) -> u16 {
    let mut tenths = *armor as u32 * 10;
    // The suit holds 100 at most, so a full suit has no fraction.
    if part.armor == *armor && *armor < 100 {
        tenths += part.tenths as u32;
    }
    if tenths == 0 {
        return (halves / 2) as u16;
    }
    // HurtTouch applies half the map's damage per pulse. A half-point
    // costs two tenths of suit power. Round health only after this split.
    let cost = halves * 2;
    let lost = if cost > tenths {
        let rest = (halves * 5).saturating_sub(tenths * 2) / 10;
        tenths = 0;
        rest
    } else {
        tenths -= cost;
        halves / 10
    };
    *armor = (tenths / 10) as u16;
    *part = SuitTenths {
        tenths: (tenths % 10) as u8,
        armor: *armor,
    };
    lost as u16
}

/// The armour word of the save record: the whole points in the low byte (the suit holds 100
/// at most) and, in the high byte that was always zero, the tenths of a point the suit has
/// paid into (`SuitTenths`), when they belong to this armour number.
pub fn suit_word(armor: u16, part: SuitTenths) -> u16 {
    if part.armor == armor && armor < 100 {
        armor | (part.tenths as u16) << 8
    } else {
        armor
    }
}

/// The armour and the fraction of a loaded save's armour word. A record written before the
/// fraction was kept has a zero high byte: the whole number, as before.
pub fn suit_from_word(word: u16, max: u16) -> (u16, SuitTenths) {
    let (whole, tenths) = (word & 0xff, (word >> 8) as u8);
    if whole >= max {
        return (
            max,
            SuitTenths {
                tenths: 0,
                armor: max,
            },
        );
    }
    (
        whole,
        SuitTenths {
            tenths: if tenths < 10 { tenths } else { 0 },
            armor: whole,
        },
    )
}

/// CBasePlayer::TakeDamage gives a two degree nod up in guest Q12 turns.
pub const DAMAGE_PITCH: i32 = 23;

/// PM_DropPunchAngle at 20 Hz on one axis.
#[inline(always)]
pub fn decay_punch_axis(p: i32) -> i32 {
    let a = p.abs();
    p.signum() * ((a * 16 - 91 - a * 2 / 5 + 8) / 16).max(0)
}

/// WaterMove runs in PreThink, before PM_DropPunchAngle. The guest
/// processes breath after movement, so apply the first decay here.
/// PostThink explicitly cancels the nod from a hard landing.
#[inline(always)]
pub fn unarmored_hit_pitch(drowning: bool) -> i32 {
    if drowning {
        decay_punch_axis(DAMAGE_PITCH)
    } else {
        0
    }
}

/// Water friction: each tick keeps `1 - 0.05 * 4` of the speed, times the
/// toucher's friction scale.
pub const fn water_keep_q12(friction_q12: i32) -> i32 {
    4096 - ((4096 * 4 / 20) * friction_q12 >> 12)
}

/// Swimming wish speed: 0.8 of the 320 u/s run speed.
pub const SWIM_WISH_Q6: i32 = ups_to_q6(256);
/// Idle drift: the original adds -60 u/s then scales the wish by 0.8.
pub const SWIM_SINK_Q6: i32 = ups_to_q6(48);

// ----------------------------------------------------------------- drowning

/// Lungs: 12 s of air.
pub const AIR_TICKS: u16 = 240;

/// Drowning and the recovery after it.
#[derive(Clone, Copy, Debug)]
pub struct Breath {
    /// Air left, in ticks.
    pub air: u16,
    /// Damage of the next drowning hit minus one (the original adds one before
    /// each hit, from 2, and stops at 5).
    pub dmg: u8,
    /// Ticks to the next drowning hit once air has run out.
    pub pain_clock: u8,
    /// Health taken by drowning so far, and how much of it was handed back.
    pub drowned: u16,
    pub restored: u16,
    /// Ticks before the next two-second drowning or recovery check is due.
    pub recover_clock: u8,
}

impl Breath {
    pub const fn new() -> Self {
        Self {
            air: AIR_TICKS,
            dmg: 2,
            pain_clock: 0,
            drowned: 0,
            restored: 0,
            recover_clock: 0,
        }
    }

    /// CBasePlayer::WaterMove's "up for air" sound on the tick the eyes come
    /// back up: 0 (pl_wade1) when the air ran out, 1 (pl_wade2) after more
    /// than 3 s under, else none. Ask before `tick`, which refills the air.
    pub const fn gasp(&self, under: bool) -> Option<u8> {
        if under || self.air == AIR_TICKS {
            None
        } else if self.air == 0 {
            Some(0)
        } else if self.air < AIR_TICKS - 3 * HZ as u16 {
            Some(1)
        } else {
            None
        }
    }

    /// One tick. Returns `(damage, heal)` for this tick. `under` is "the eyes
    /// are under water", `alive` whether the player still lives.
    #[cfg_attr(target_arch = "mips", optimize(size))]
    #[inline(never)]
    pub fn tick(&mut self, under: bool, alive: bool) -> (u16, u16) {
        if !alive {
            return (0, 0);
        }
        // WaterMove precedes CheckTimeBasedDamage. DMG_DROWN itself is
        // time-based, so the first hit starts the clock underwater. A
        // fresh dive clears DMG_DROWNRECOVER but leaves m_tbdPrev alone.
        let due = self.recover_clock == 0;
        if !due {
            self.recover_clock -= 1;
        }
        if under {
            if self.air > 0 {
                self.air -= 1;
                return (0, 0);
            }
            if due {
                self.recover_clock = 2 * HZ as u8 - 1;
            }
            if self.pain_clock > 0 {
                self.pain_clock -= 1;
                return (0, 0);
            }
            self.dmg = (self.dmg + 1).min(5);
            self.pain_clock = HZ as u8 - 1;
            self.drowned += self.dmg as u16;
            return (self.dmg as u16, 0);
        }
        self.air = AIR_TICKS;
        self.dmg = 2;
        self.pain_clock = 0;
        if due && self.drowned > self.restored {
            self.recover_clock = 2 * HZ as u8 - 1;
            let give = (self.drowned - self.restored).min(10);
            self.restored += give;
            return (0, give);
        }
        (0, 0)
    }
}

// ---------------------------------------------------------- time based damage

/// `DMG_POISON` is the only time-based damage that keeps hurting after the
/// player leaves its source: 2 health every 2 s for 5 checks.
pub const POISON_DAMAGE: u16 = 2;
pub const POISON_CHECKS: u8 = 5;

/// Time-based damage tracker (only poison deals damage in the original).
#[derive(Clone, Copy, Debug)]
pub struct Poison {
    /// Checks left; zero when not poisoned.
    pub left: u8,
    /// Ticks to the next check.
    pub clock: u8,
    armed: bool,
}

impl Poison {
    pub const fn new() -> Self {
        Self {
            left: 0,
            clock: 0,
            armed: false,
        }
    }

    /// A poisonous hit: the countdown restarts at the next check.
    pub fn poison(&mut self) {
        self.armed = true;
        self.left = 0;
        if self.clock == 0 {
            self.clock = 1;
        }
    }

    /// One tick; returns the damage for this tick (a check happens at most
    /// every 2 s).
    #[cfg_attr(target_arch = "mips", optimize(size))]
    #[inline(never)]
    pub fn tick(&mut self) -> u16 {
        if !self.armed {
            return 0;
        }
        if self.clock > 0 {
            self.clock -= 1;
            if self.clock > 0 {
                return 0;
            }
        }
        self.clock = 2 * HZ as u8;
        // The first check after a hit hurts and arms the duration; every
        // later one hurts and counts down.
        let dmg = POISON_DAMAGE;
        if self.left == 0 {
            self.left = POISON_CHECKS;
        } else {
            self.left -= 1;
            if self.left == 0 {
                self.armed = false;
                self.clock = 0;
            }
        }
        dmg
    }
}

/// CHudHealth::UpdateTiles refreshes every active icon on each damage message,
/// including messages with no icon bit. All seven resident icons therefore
/// share one clock. The newest icon occupies the lowest slot.
pub struct DamageTiles {
    cells: [u8; 7],
    len: u8,
    last: u16,
}

impl DamageTiles {
    pub const EMPTY: Self = Self {
        cells: [0; 7],
        len: 0,
        last: 0,
    };

    pub fn active(&self) -> bool {
        self.len != 0
    }

    pub fn hit(&mut self, cell: Option<u8>, now: u16) {
        self.last = now;
        if let Some(cell) = cell {
            let n = self.len as usize;
            if n < self.cells.len() && !self.cells[..n].contains(&cell) {
                self.cells[n] = cell;
                self.len += 1;
            }
        }
    }

    /// Draw the last dim frame before expiring, as in CHudHealth::DrawDamage.
    pub fn frame(&mut self, now: u16, brightness: u16) -> &[u8] {
        let n = self.len as usize;
        if now.wrapping_sub(self.last) >= 40 && brightness < 40 {
            self.len = 0;
        }
        &self.cells[..n]
    }
}

/// The HUD's flash on a changed number fades by 20 a second in the original (100 for health
/// and armour: five seconds), which is one a simulation tick here whatever the frame rate.
/// `last` is the tick of the previous HUD frame; returns the faded value.
pub const fn hud_fade(fade: u8, last: u16, now: u16) -> u8 {
    let elapsed = now.wrapping_sub(last);
    if elapsed >= 0x8000 {
        // The clock went back (a new map starts it again): nothing fades this frame.
        fade
    } else if elapsed >= fade as u16 {
        0
    } else {
        fade - elapsed as u8
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dry_landing_preserves_the_fraction_for_the_splat_test() {
        use super::fall_hit;
        assert_eq!(fall_hit(29 * 64, 1), (0, false));
        assert_eq!(fall_hit(32 * 64, 13), (13, true));
        assert_eq!(fall_hit(3276, 100), (99, false));
        assert_eq!(fall_hit(3277, 100), (100, true));
        assert_eq!(fall_hit(3632, 125), (125, false));
        for q6 in 0..=255 * 64u16 {
            let speed = q6 as f32 * 20.0 / 64.0;
            let raw = (speed - 580.0).max(0.0) * (100.0 / 444.0);
            for hp in [1, 13, 50, 100, raw as u16] {
                assert_eq!(fall_hit(q6, hp), (raw as u16, raw > hp as f32));
            }
        }
    }
    use super::*;

    fn suit_absorb(dmg: u16, armor: &mut u16, part: &mut SuitTenths) -> u16 {
        suit_absorb_halves(dmg as u32 * 2, armor, part)
    }

    #[test]
    fn odd_hurt_pulses_charge_the_fraction_before_integer_health_loss() {
        let mut armor = 10;
        let mut part = SuitTenths { tenths: 0, armor };
        // c1a0c control beam, c1a0e hurt brush, c1a2 sparks.
        assert_eq!(suit_absorb_halves(15, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (7, 0));
        assert_eq!(suit_absorb_halves(25, &mut armor, &mut part), 2);
        assert_eq!((armor, part.tenths), (2, 0));
        assert_eq!(suit_absorb_halves(3, &mut armor, &mut part), 0);
        assert_eq!((armor, part.tenths), (1, 4));
        assert_eq!(suit_absorb_halves(1, &mut armor, &mut part), 0);
        assert_eq!((armor, part.tenths), (1, 2));
        // Suit runs out. Floor(7.5 - 1.2 * 2) = 5.
        assert_eq!(suit_absorb_halves(15, &mut armor, &mut part), 5);
        assert_eq!((armor, part.tenths), (0, 0));
        assert_eq!(suit_absorb_halves(15, &mut armor, &mut part), 7);
    }

    #[test]
    fn the_suit_pays_four_tenths_a_point_and_keeps_the_fraction() {
        let mut part = SuitTenths {
            tenths: 0,
            armor: 0,
        };
        // Multiples of five: whole numbers, as before.
        let mut armor = 100;
        assert_eq!(suit_absorb(10, &mut armor, &mut part), 2);
        assert_eq!(armor, 96);
        // A hit of 8 costs 3.2 and a fifth of it, 1.6, is one point of health.
        assert_eq!(suit_absorb(8, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (92, 8));
        // Five hits of 8 cost 16 points in all, not 20.
        for _ in 0..4 {
            assert_eq!(suit_absorb(8, &mut armor, &mut part), 1);
        }
        assert_eq!((armor, part.tenths), (80, 0));
        // A hit of 7 costs 2.8.
        assert_eq!(suit_absorb(7, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (77, 2));
        // A whole-number replacement from outside the suit discards the fraction.
        armor = 92;
        assert_eq!(suit_absorb(5, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (90, 0));
        // A suit that cannot pay: 3.2 points take 6.4 of a hit of 20, health loses 13.
        let mut armor = 4;
        let mut part = SuitTenths {
            tenths: 0,
            armor: 4,
        };
        assert_eq!(suit_absorb(1, &mut armor, &mut part), 0);
        assert_eq!((armor, part.tenths), (3, 6));
        assert_eq!(suit_absorb(1, &mut armor, &mut part), 0);
        assert_eq!((armor, part.tenths), (3, 2));
        assert_eq!(suit_absorb(20, &mut armor, &mut part), 13);
        assert_eq!((armor, part.tenths), (0, 0));
        // No suit power: the whole hit.
        assert_eq!(suit_absorb(9, &mut armor, &mut part), 9);
        // Less than a point left still pays its part: 0.6 points take 1.2 of a hit of 10.
        let mut armor = 1;
        let mut part = SuitTenths {
            tenths: 0,
            armor: 1,
        };
        assert_eq!(suit_absorb(1, &mut armor, &mut part), 0);
        assert_eq!((armor, part.tenths), (0, 6));
        assert_eq!(suit_absorb(10, &mut armor, &mut part), 8);
        assert_eq!((armor, part.tenths), (0, 0));
    }

    #[test]
    fn recharge_keeps_partial_power_until_the_cap_and_rounds_only_for_speech() {
        let mut part = SuitTenths {
            armor: 4,
            tenths: 6,
        };
        part = recharged(part, 19);
        assert_eq!(spoken_power(part), 20);
        assert_eq!(suit_word(19, part), 0x0613);
        assert_eq!(
            spoken_power(SuitTenths {
                armor: 19,
                tenths: 4
            }),
            19
        );
        let mut armor = 19;
        assert_eq!(suit_absorb(49, &mut armor, &mut part), 9);
        assert_eq!((armor, part.tenths), (0, 0));
        let partial = SuitTenths {
            armor: 98,
            tenths: 8,
        };
        let one = recharged(partial, 99);
        assert_eq!(suit_word(99, one), 99 | 8 << 8);
        assert_eq!(recharged(one, 100).tenths, 0);
        assert_eq!(recharged(partial, 100).tenths, 0);
    }

    #[test]
    fn a_save_keeps_the_fraction_of_a_suit_point() {
        // 50 points, a hit of 8 costs 3.2: 46.8 on the suit, 46 on the HUD.
        let mut armor = 50;
        let mut part = SuitTenths {
            tenths: 0,
            armor: 50,
        };
        assert_eq!(suit_absorb(8, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (46, 8));
        let word = suit_word(armor, part);
        assert_eq!(
            word & 0xff,
            46,
            "the whole points stay where they were in the record"
        );
        // Loaded: the next hit of 8 leaves 43.6, not 42.8.
        let (mut armor, mut part) = suit_from_word(word, 100);
        assert_eq!((armor, part.tenths), (46, 8));
        assert_eq!(suit_absorb(8, &mut armor, &mut part), 1);
        assert_eq!((armor, part.tenths), (43, 6));
        // A fraction counted against another armour number is not saved.
        assert_eq!(
            suit_word(
                60,
                SuitTenths {
                    tenths: 8,
                    armor: 46
                }
            ),
            60
        );
        // A full suit has none.
        assert_eq!(
            suit_word(
                100,
                SuitTenths {
                    tenths: 8,
                    armor: 100
                }
            ),
            100
        );
        // A record from before: whole points only. Out of range values are held to the suit.
        let (armor, part) = suit_from_word(33, 100);
        assert_eq!((armor, part.tenths, part.armor), (33, 0, 33));
        let (armor, part) = suit_from_word(0x0300 | 250, 100);
        assert_eq!((armor, part.tenths), (100, 0));
        let (armor, part) = suit_from_word(0x0f00 | 20, 100);
        assert_eq!((armor, part.tenths), (20, 0), "no such tenth");
        // Every state goes through.
        for a in 0..100u16 {
            for t in 0..10u8 {
                let (b, p) = suit_from_word(
                    suit_word(
                        a,
                        SuitTenths {
                            tenths: t,
                            armor: a,
                        },
                    ),
                    100,
                );
                assert_eq!((b, p.tenths, p.armor), (a, t, a));
            }
        }
    }

    #[test]
    fn damage_tiles_refresh_together_even_on_a_hit_without_an_icon() {
        let mut tiles = DamageTiles::EMPTY;
        tiles.hit(Some(2), 0);
        tiles.hit(Some(0), 17);
        tiles.hit(Some(2), 32);
        assert_eq!(tiles.frame(60, 0), &[2, 0]);
        tiles.hit(None, 65);
        assert_eq!(tiles.frame(104, 0), &[2, 0]);
        assert_eq!(tiles.frame(105, 40), &[2, 0]);
        assert_eq!(tiles.frame(107, 39), &[2, 0]);
        assert!(tiles.frame(108, 90).is_empty());
    }

    #[test]
    fn damage_tiles_handle_a_full_stack_and_clock_wrap() {
        let mut tiles = DamageTiles::EMPTY;
        for i in 0..7 {
            tiles.hit(Some(i), 65520);
        }
        tiles.hit(Some(1), 65530);
        assert_eq!(tiles.frame(33, 0), &[0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(tiles.frame(34, 0), &[0, 1, 2, 3, 4, 5, 6]);
        assert!(tiles.frame(35, 255).is_empty());
        assert!(!tiles.active());
    }

    #[test]
    fn hud_flash_fades_by_the_simulation_clock_not_by_frames() {
        // Two frames inside one tick fade nothing the second time; a slow frame fades its ticks.
        assert_eq!(hud_fade(100, 40, 40), 100);
        assert_eq!(hud_fade(100, 40, 41), 99);
        assert_eq!(hud_fade(100, 40, 43), 97);
        assert_eq!(hud_fade(2, 40, 43), 0);
        assert_eq!(hud_fade(200, 65535, 1), 198);
        assert_eq!(hud_fade(60, 5000, 3), 60);
        // 100 is gone in 100 ticks (five seconds at 20 a second), as in the original.
        let mut f = 100;
        let mut t = 0u16;
        while f > 0 {
            f = hud_fade(f, t, t + 1);
            t += 1;
        }
        assert_eq!(t, 100);
    }

    #[test]
    fn cart_pull_uses_actual_velocity_and_the_strict_pre_rounding_limit() {
        for cart in -20i8..=20 {
            for fine in -20 * Q6..=20 * Q6 {
                let speed = fine as f32 / Q6 as f32;
                let impulse = speed * 15.0 / HZ as f32;
                let expected = if (cart as f32).abs() < (speed - impulse).abs() {
                    impulse.round() as i32
                } else {
                    0
                };
                assert_eq!(pushable_pull_axis(cart, fine), expected);
            }
        }
    }

    #[test]
    fn an_available_shot_wins_over_reload_and_the_shotgun_waits_out_recoil() {
        for shotgun in [false, true] {
            assert!(!manual_reload_allowed(shotgun, 0, true));
            assert!(manual_reload_allowed(shotgun, 0, false));
        }
        for held in [false, true] {
            assert!(manual_reload_allowed(false, 3, held));
            assert!(!manual_reload_allowed(true, 3, held));
        }
    }

    #[test]
    fn c1a1b_duplicate_glock_checks_capacity_before_loading_an_empty_magazine() {
        let take =
            |owned, clip, reserve| world_weapon_rounds(true, owned, clip, 17, reserve, 250, 17);
        assert_eq!(take(true, 0, 250), None);
        assert_eq!(take(false, 0, 250), Some((17, 0)));
        assert_eq!(take(true, 0, 34), Some((17, 0)));
        assert_eq!(take(true, 6, 249), Some((6, 1)));
        assert_eq!(take(true, 6, 34), Some((6, 17)));
    }

    #[test]
    fn reserve_pickup_reports_only_the_rounds_that_fit() {
        // c1a1b grenades and the c1a2 shotgun.
        assert_eq!(
            world_weapon_rounds(true, false, 0, 0, 0, 10, 5),
            Some((0, 5))
        );
        assert_eq!(
            world_weapon_rounds(true, true, 0, 0, 9, 10, 5),
            Some((0, 1))
        );
        assert_eq!(
            world_weapon_rounds(true, false, 0, 8, 0, 125, 12),
            Some((8, 4))
        );
        assert_eq!(
            world_weapon_rounds(true, true, 0, 8, 123, 125, 12),
            Some((8, 2))
        );
        assert_eq!(world_weapon_rounds(false, false, 0, 8, 0, 125, 12), None);
        // A crowbar has no ammunition and can be taken just once.
        assert_eq!(
            world_weapon_rounds(true, false, 0, 0, 0, 0, 0),
            Some((0, 0))
        );
        assert_eq!(world_weapon_rounds(true, true, 0, 0, 0, 0, 0), None);
    }

    #[test]
    fn c1a1c_canal_tongue_matches_padded_hulls_on_both_axes() {
        // Two approaches to the barnacle at (-1808, 608). The previous
        // circular test caught the first and missed the second.
        assert!(!barnacle_column_overlaps(9, -26));
        assert!(barnacle_column_overlaps(13, -25));
        for dx in -32..=32 {
            for dz in -32..=32 {
                let intersects = |p: i32| p - 16 - 1 <= 8 && p + 16 + 1 >= -8;
                assert_eq!(
                    barnacle_column_overlaps(dx, dz),
                    intersects(dx) && intersects(dz)
                );
            }
        }
    }

    #[test]
    fn a_fed_barnacle_drops_its_three_pieces_one_think_in_a_hundred() {
        assert_eq!(BARNACLE_GIBS, 3);
        // Nothing owed, nothing dropped, whatever the draw.
        assert!((0..100).all(|roll| !barnacle_coughs(0, 0, roll)));
        // One draw of the hundred, and only on a think.
        assert_eq!(
            (0..100)
                .filter(|&roll| barnacle_coughs(3, 40, roll))
                .count(),
            1
        );
        assert!((0..100).all(|roll| !barnacle_coughs(3, 41, roll)));
        // Counted down by the caller, the last piece still drops.
        assert!(barnacle_coughs(1, 2, 1));
    }

    #[test]
    fn c1a2_hook_tracks_facing_and_bites_at_the_eye_threshold() {
        let b = [2800, -282, -832];
        assert_eq!(barnacle_neck_position(b, -532, 1018), [2794, -532, -832]);
        assert_eq!(barnacle_neck_position(b, -524, 3072), [2806, -524, -832]);
        assert_eq!(barnacle_neck_position(b, -516, 512), [2796, -516, -836]);
        for (eye, lifts) in [(28, 25), (12, 27)] {
            let first = (1..=32).find(|i| barnacle_bite_due(b[1], -540 + i * 8, eye));
            assert_eq!(first, Some(lifts));
            let edge = b[1] - 44 - eye + 8;
            assert!(!barnacle_bite_due(b[1], edge, eye));
            assert!(barnacle_bite_due(b[1], edge + 1, eye));
        }
    }

    #[test]
    fn barnacle_tongue_rises_with_talkers_and_both_player_stances() {
        for eye in [60, 63, 28, 12] {
            let tip = |y| barnacle_lift_drop(-280, y, eye);
            assert_eq!(tip(-540), 260 - eye);
            for y in (-540..-390).step_by(4) {
                assert_eq!(tip(y) - tip(y + 4), 4);
                assert_eq!(tip(y) - tip(y + 8), 8);
            }
            assert_eq!(tip(-280), 0);
        }
    }

    #[test]
    fn barnacle_slash_includes_suit_power_only_before_the_deadline() {
        assert_eq!(barnacle_bite_damage(50, 0, false), 50);
        assert_eq!(barnacle_bite_damage(50, 15, false), 65);
        // Full suit leaves 60 HP and 20 armor after the first bite.
        assert_eq!(barnacle_bite_damage(100, 100, false), 200);
        assert_eq!(barnacle_bite_damage(60, 20, false), 80);
        assert_eq!(barnacle_bite_damage(60, 20, true), 60);
        assert_eq!(barnacle_bite_damage(40, 0, true), 40);
    }

    #[test]
    fn c1a2_foodguy_reaches_the_mouth_after_25_lifts() {
        // North barnacle over the foodguy script. MonsterInit reads the
        // scientist's eye at 60 in the studio model, the guard's at 63.
        let lifts = |feet, eye| (1..=40).find(|i| barnacle_bite_due(-282, feet + i * 8, eye));
        assert_eq!(lifts(-576, 60), Some(25));
        assert_eq!(lifts(-580, 60), Some(26));
        assert_eq!(lifts(-580, 63), Some(25));
    }

    #[test]
    fn units_convert_like_the_rest_of_the_port() {
        assert_eq!(ups_to_q6(320), 1024);
        assert_eq!(ups_to_q6(20), 64);
        assert_eq!(LADDER_DISMOUNT_Q6, 864);
        assert_eq!(BUNNY_LIMIT_Q6, 1741);
        assert_eq!(LONGJUMP_Q6, 1792);
    }

    #[test]
    fn friction_scales_the_acceleration_step() {
        // full friction: half the wish speed per tick, as before
        assert_eq!(accel_step(10_000, 1024, 4096), 512);
        // ice at 5%: a twentieth of that
        assert_eq!(accel_step(10_000, 1024, 205), 25);
        // zero friction never accelerates
        assert_eq!(accel_step(10_000, 1024, 0), 0);
        // the gap still caps the step
        assert_eq!(accel_step(100, 1024, 4096), 100);
    }

    #[test]
    fn walls_bounce_only_inside_a_friction_volume() {
        assert_eq!(wall_overbounce_q12(4096, 0), 4096);
        // ice 5%: nearly elastic, 1.95
        assert_eq!(wall_overbounce_q12(205, 0), 4096 + 3891);
        // floors and slopes keep the plain clip
        assert_eq!(wall_overbounce_q12(205, 3000), 4096);
    }

    #[test]
    fn use_limits_only_ground_commands_and_reduces_the_ground_jump_threshold() {
        assert_eq!(walk_limit(true, true, false), 341);
        assert_eq!(walk_limit(true, true, true), 114);
        for wish in [0, 768, 4096, 5792] {
            let raw = wish / 4;
            assert_eq!(
                walk_wish_q6(wish, walk_limit(true, true, false)),
                raw.min(341)
            );
            assert_eq!(
                walk_wish_q6(wish, walk_limit(false, true, false)),
                raw.min(1024)
            );
        }
        for duck in [false, true] {
            assert_eq!(walk_limit(true, false, duck), WALK_Q6);
            assert_eq!(walk_limit(false, true, duck), WALK_Q6);
        }
        assert_eq!(bunny_cap(-580, 0, true), (-580, 0));
        assert_eq!(bunny_cap(-581, 0, true), (-377, 0));
        assert_eq!(bunny_cap(-581, 0, false), (-581, 0));
    }

    #[test]
    fn mega_bunny_cut_only_above_the_limit() {
        assert_eq!(bunny_cap(1024, 0, false), (1024, 0));
        // whatever the speed above the limit, it comes out at 65% of the limit
        for fast in [1792, 2400, 3000] {
            let (x, z) = bunny_cap(fast, 0, false);
            let want = BUNNY_LIMIT_Q6 * 65 / 100;
            assert!((isqrt_i32(x * x + z * z) - want).abs() <= 2, "{fast}");
        }
        // direction is kept
        let (x, z) = bunny_cap(1000, 1500, false);
        assert!(x > 0 && z > 0 && (z * 2 - x * 3).abs() < 8);
    }

    #[test]
    fn long_jump_follows_the_view_and_shortens_with_pitch() {
        // facing +z (yaw 0): full 560 u/s straight ahead
        let (vx, vz) = longjump_velocity(0, 4096, 4096);
        assert_eq!((vx, vz), (0, LONGJUMP_Q6));
        // 60 degrees of pitch: cos = 0.5
        let (_, vz) = longjump_velocity(0, 4096, 2048);
        assert_eq!(vz, LONGJUMP_Q6 / 2);
        // facing +x
        let (vx, vz) = longjump_velocity(4096, 0, 4096);
        assert_eq!((vx, vz), (LONGJUMP_Q6, 0));
    }

    #[test]
    fn long_jump_needs_the_window_the_module_and_speed() {
        let fast = ups_to_q6(100);
        assert!(longjump_ready(true, true, 5, fast, 0));
        assert!(!longjump_ready(false, true, 5, fast, 0));
        assert!(!longjump_ready(true, false, 5, fast, 0));
        assert!(!longjump_ready(true, true, 0, fast, 0));
        assert!(!longjump_ready(true, true, 5, ups_to_q6(40), 0));
    }

    #[test]
    fn duck_window_opens_on_the_press_and_closes_after_a_second() {
        let mut w = 0;
        w = duck_window_next(w, true, false, true);
        assert_eq!(w, LONGJUMP_WINDOW);
        for _ in 0..LONGJUMP_WINDOW {
            w = duck_window_next(w, false, true, true);
        }
        assert_eq!(w, 0);
        // releasing before the hull is active closes it at once
        let w = duck_window_next(10, false, false, false);
        assert_eq!(w, 0);
        // a press while already ducked does not reopen it
        assert_eq!(duck_window_next(0, true, true, true), 0);
    }

    #[test]
    fn duck_view_eases_down_to_the_continuous_eye() {
        assert_eq!(duck_view_height(0), VIEW_STAND);
        // the end value is the ducking view minus the hull drop
        assert_eq!(duck_view_height(DUCK_TICKS), VIEW_DUCK - DUCK_DROP);
        // halfway the spline is at one half
        let mid = duck_view_height(DUCK_TICKS / 2);
        assert_eq!(mid, (VIEW_STAND + VIEW_DUCK - DUCK_DROP) / 2);
        // monotone
        let mut prev = VIEW_STAND + 1;
        for e in 0..=DUCK_TICKS {
            let h = duck_view_height(e);
            assert!(h < prev, "tick {e}: {h} !< {prev}");
            prev = h;
        }
    }

    #[test]
    fn the_eye_follows_the_duck_and_the_stand() {
        // pressing duck on the ground: spline down
        assert_eq!(view_height_next(28, false, false, Some(0)), 28);
        let mut cur = 28;
        for e in 0..DUCK_TICKS {
            cur = view_height_next(cur, false, false, Some(e));
        }
        assert_eq!(cur, duck_view_height(DUCK_TICKS - 1));
        // the hull switches: the eye is the ducking view and no jump of the
        // world eye (origin drops by the same amount the view number rises)
        let before = 36 + duck_view_height(DUCK_TICKS);
        let after = 18 + view_height_next(cur, true, false, None);
        assert_eq!(before, after);
        // standing up: starts 18 low and climbs by the smoothing rate
        let up = view_height_next(12, false, true, None);
        assert_eq!(up, 10);
        assert_eq!(view_height_next(up, false, false, None), 18);
        assert_eq!(view_height_next(26, false, false, None), 28);
        assert_eq!(view_height_next(28, false, false, None), 28);
    }

    #[test]
    fn a_jump_needs_a_fresh_press_on_the_ground() {
        assert!(jump_starts(true, true));
        assert!(!jump_starts(true, false));
        assert!(!jump_starts(false, true));
    }

    #[test]
    fn canal_death_waits_for_movement_release_and_accepts_a_new_direction() {
        use psx_goldsrc::semantic_input::*;
        let forward = Sample {
            forward: 127,
            ..Sample::NEUTRAL
        };
        let left = Sample {
            strafe: -127,
            ..Sample::NEUTRAL
        };
        let jump = Sample {
            actions: ACTION_JUMP,
            ..Sample::NEUTRAL
        };
        let mut released = false;
        assert!(!death_retry(&mut released, &forward));
        assert!(!death_retry(&mut released, &jump));
        assert!(!death_retry(&mut released, &Sample::NEUTRAL));
        assert!(death_retry(&mut released, &forward));
        assert!(death_retry(&mut released, &left));
        assert!(death_retry(&mut released, &jump));
    }

    #[test]
    fn a_dead_player_cannot_reload_a_save_with_the_flashlight_or_inventory() {
        use psx_goldsrc::semantic_input::*;
        let mut released = false;
        for actions in [0, ACTION_FLASHLIGHT, ACTION_NEXT_WEAPON, ACTION_PREV_WEAPON] {
            let look = Sample {
                actions,
                turn: 127,
                look: -127,
                ..Sample::NEUTRAL
            };
            assert!(!death_retry(&mut released, &look));
        }
        for actions in [
            ACTION_ATTACK,
            ACTION_JUMP,
            ACTION_DUCK,
            ACTION_USE,
            ACTION_ATTACK2,
            ACTION_RELOAD,
        ] {
            let press = Sample {
                actions,
                ..Sample::NEUTRAL
            };
            assert!(death_retry(&mut released, &press));
        }
    }

    #[test]
    fn the_compass_grades_each_edge_and_fades_it_in_a_few_ticks() {
        // straight ahead: full; 45 degrees: 0.7; barely sideways: dropped
        assert_eq!(compass_intensity(100, 100), 255);
        assert_eq!(compass_intensity(-71, 100), 181);
        assert_eq!(compass_intensity(20, 100), 0);
        assert_eq!(compass_intensity(31, 100), 79);
        // a full hit is drawn for six ticks (255 -> 230 .. -> 105 -> gone)
        let (mut v, mut drawn) = (255u8, 0);
        while v > 0 {
            if v > COMPASS_DRAW_MIN {
                drawn += 1;
            }
            v = compass_fade(v);
        }
        assert_eq!(drawn, 7);
        // dim edges are drawn at half brightness at least
        assert_eq!(compass_shade(110), 128);
        assert_eq!(compass_shade(200), 200);
    }

    #[test]
    fn footsteps_walk_slowly_and_quietly_run_fast_and_loud() {
        // standing still: silent
        assert_eq!(
            step_tick(0, true, false, 0, false, STEP_CONCRETE),
            (0, None)
        );
        // creeping at 50 u/s still steps: PM_ReduceTimers clamps flTimeStepSound
        // to 0, so PM_UpdateStepSound's `speed >= velwalk || !flTimeStepSound`
        // passes at any speed (only multiplayer's PM_PlayStepSound gates on speed)
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(50).pow(2), false, STEP_CONCRETE),
            (8, Some(2000))
        );
        // walking at 150 u/s: step at once, quiet (0.2), then 8 ticks
        let (c, s) = step_tick(0, true, false, ups_to_q6(150).pow(2), false, STEP_CONCRETE);
        assert_eq!((c, s), (8, Some(2000)));
        let mut c = c;
        let mut next = 0;
        for t in 1..=8 {
            let (nc, s) = step_tick(c, true, false, ups_to_q6(150).pow(2), false, STEP_CONCRETE);
            c = nc;
            if s.is_some() {
                next = t;
                break;
            }
        }
        assert_eq!(next, 8);
        // running at 320 u/s: every 6 ticks, half volume
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(320).pow(2), false, STEP_CONCRETE),
            (6, Some(5000))
        );
        // ducked run: slower, much quieter (0.5 * 0.35 = 0.175)
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(100).pow(2), true, STEP_CONCRETE),
            (8, Some(1750))
        );
        // ladder rung: 0.35 s plus the ladder's 0.1 s (flduck), 0.35 volume
        assert_eq!(
            step_tick(0, false, true, ups_to_q6(100).pow(2), false, STEP_CONCRETE),
            (9, Some(3500))
        );
        // airborne: nothing
        assert_eq!(
            step_tick(0, false, false, ups_to_q6(300).pow(2), false, STEP_CONCRETE),
            (0, None)
        );
        // wading: every 0.6 s at 0.65 whatever the speed
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(320).pow(2), false, STEP_WADE),
            (12, Some(6500))
        );
        // dirt walk 0.25, vent run 0.7
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(150).pow(2), false, STEP_DIRT),
            (8, Some(2500))
        );
        assert_eq!(
            step_tick(0, true, false, ups_to_q6(320).pow(2), false, STEP_VENT),
            (6, Some(7000))
        );
        // wood, computer and glass floors step as concrete
        assert_eq!(material_step(1), STEP_METAL);
        assert_eq!(material_step(6), STEP_SLOSH);
        assert_eq!(material_step(7), STEP_CONCRETE);
        assert_eq!(material_step(9), STEP_CONCRETE);
    }

    #[test]
    fn charger_clock_survives_repress_and_is_local_to_the_brush() {
        let mut clock = [0; 2];
        let mut juice = [36, 36];
        let mut hp = 65;
        for (tick, station) in [0, 1, 0, 0].into_iter().enumerate() {
            for c in &mut clock {
                charger_tick(c);
            }
            charger_use(&mut clock[station], &mut juice[station], true, &mut hp, 100);
            assert_eq!(hp, [66, 67, 67, 68][tick]);
        }
        assert_eq!(juice, [34, 35]);
    }

    #[test]
    fn charger_sounds_follow_the_station_deadlines() {
        let (mut clock, mut juice, mut armor) = (0, 36, 0);
        for tick in 0..=17 {
            assert_eq!(charger_tick(&mut clock), tick == 17);
            if tick <= 12 {
                let cue = charger_use(&mut clock, &mut juice, true, &mut armor, 100);
                assert_eq!(
                    cue,
                    match tick {
                        0 => ChargeCue::Start,
                        12 => ChargeCue::Loop,
                        _ => ChargeCue::None,
                    }
                );
            }
        }
        assert_eq!((armor, juice, clock), (5, 31, 0));
    }

    #[test]
    fn water_keeps_eighty_percent_per_tick() {
        assert_eq!(water_keep_q12(4096), 3277);
        assert_eq!(water_keep_q12(0), 4096);
        assert_eq!(SWIM_WISH_Q6, 819);
        assert_eq!(SWIM_SINK_Q6, 154);
    }

    #[test]
    fn surfacing_gasps_only_after_a_long_dive() {
        let mut b = Breath::new();
        for _ in 0..40 {
            b.tick(true, true);
        }
        assert_eq!(b.gasp(true), None);
        assert_eq!(b.gasp(false), None); // two seconds under: no gasp
        b.tick(false, true);
        for _ in 0..61 {
            b.tick(true, true);
        }
        assert_eq!(b.gasp(false), Some(1));
        b.tick(false, true);
        assert_eq!(b.gasp(false), None); // once
        for _ in 0..AIR_TICKS {
            b.tick(true, true);
        }
        assert_eq!(b.gasp(false), Some(0));
    }

    #[test]
    fn c1a1b_underwater_hits_nod_the_view_but_hard_landings_do_not() {
        let mut breath = Breath::new();
        let mut pitch = 0;
        let mut hits = 0;
        for _ in 0..310 {
            pitch = decay_punch_axis(pitch);
            let (hurt, _) = breath.tick(true, true);
            if hurt > 0 {
                assert_eq!(pitch, 0);
                assert_eq!(hurt, [3, 4, 5, 5][hits]);
                pitch = unarmored_hit_pitch(true);
                assert_eq!(pitch, 17);
                hits += 1;
            }
        }
        assert_eq!(hits, 4);
        assert_eq!(unarmored_hit_pitch(false), 0);
        assert_eq!(decay_punch_axis(-DAMAGE_PITCH), -17);
        assert_eq!(decay_punch_axis(0), 0);
    }

    #[test]
    fn drowning_starts_the_moment_the_air_ends_with_three_four_five_five() {
        let mut b = Breath::new();
        let mut hits = [0u16; 8];
        let mut first = 0;
        let mut n = 0;
        for tick in 1..=400 {
            let (d, _) = b.tick(true, true);
            if d > 0 {
                if n == 0 {
                    first = tick;
                }
                hits[n] = d;
                n += 1;
            }
        }
        // 12 s of air, then the first hit on the next tick
        assert_eq!(first, 241);
        assert_eq!(&hits[..5], &[3, 4, 5, 5, 5]);
        assert_eq!(b.drowned, 3 + 4 + 5 + 5 + 5 + 5 + 5 + 5);
    }

    #[test]
    fn drowning_hits_are_a_second_apart() {
        let mut b = Breath::new();
        let mut at = [0; 3];
        let mut n = 0;
        for tick in 1..=400 {
            if b.tick(true, true).0 > 0 && n < 3 {
                at[n] = tick;
                n += 1;
            }
        }
        assert_eq!(at, [241, 261, 281]);
    }

    #[test]
    fn c1a1b_grate_redip_cannot_accelerate_recovery() {
        // First injury is tick 0. Six hits, then 13 dry ticks, six
        // submerged, then up again (the flood and grate in c1a1b).
        let mut b = Breath::new();
        for _ in 0..AIR_TICKS + 117 {
            b.tick(true, true);
        }
        assert_eq!(b.drowned, 27);
        for tick in 117..=200 {
            let under = (130..136).contains(&tick);
            let heal = match tick {
                120 | 160 => 10,
                200 => 7,
                _ => 0,
            };
            assert_eq!(b.tick(under, true), (0, heal), "tick {tick}");
        }
        assert_eq!(b.restored, 27);
    }

    #[test]
    fn a_redip_keeps_the_deadline_and_pays_overdue_health_only_on_surfacing() {
        let mut b = Breath::new();
        for _ in 0..AIR_TICKS + 80 {
            b.tick(true, true);
        }
        assert_eq!(b.tick(false, true), (0, 10));
        for submerged in 1..=48 {
            let mut dip = b;
            let next = 40.max(submerged + 1);
            for tick in 1..next {
                assert_eq!(
                    dip.tick(tick <= submerged, true),
                    (0, 0),
                    "dip {submerged}, tick {tick}"
                );
            }
            assert_eq!(dip.tick(false, true), (0, 7));
        }
    }

    #[test]
    fn surfacing_gives_the_health_back_ten_at_a_time_every_two_seconds() {
        let mut b = Breath::new();
        for _ in 0..300 {
            b.tick(true, true);
        }
        let owed = b.drowned;
        assert!(owed > 10);
        let mut healed = 0;
        let mut pulses = 0;
        let mut last_pulse = 0;
        for tick in 1..=400 {
            let (_, h) = b.tick(false, true);
            if h > 0 {
                assert!(h <= 10);
                if pulses > 0 {
                    assert_eq!(tick - last_pulse, 40);
                }
                last_pulse = tick;
                healed += h;
                pulses += 1;
            }
        }
        assert_eq!(healed, owed);
        // air and damage reset on the first breath
        assert_eq!(b.air, AIR_TICKS);
        assert_eq!(b.dmg, 2);
    }

    #[test]
    fn a_dead_player_neither_drowns_nor_heals() {
        let mut b = Breath::new();
        for _ in 0..500 {
            assert_eq!(b.tick(true, false), (0, 0));
        }
    }

    #[test]
    fn poison_hurts_every_two_seconds_for_five_checks_after_the_last_touch() {
        let mut p = Poison::new();
        assert_eq!(p.tick(), 0);
        p.poison();
        let mut total = 0;
        let mut hits = 0;
        for _ in 0..400 {
            let d = p.tick();
            if d > 0 {
                hits += 1;
                total += d;
            }
        }
        // the arming check plus five more, two health each
        assert_eq!(hits, 6);
        assert_eq!(total, 12);
        assert_eq!(p.tick(), 0);
    }

    #[test]
    fn a_fresh_poison_touch_restarts_the_countdown() {
        let mut p = Poison::new();
        p.poison();
        for _ in 0..70 {
            p.tick();
        }
        p.poison();
        let mut hits = 0;
        for _ in 0..400 {
            if p.tick() > 0 {
                hits += 1;
            }
        }
        assert_eq!(hits, 6);
    }
}

#[cfg(test)]
mod body_sound_tests {
    use super::*;

    #[test]
    fn climb_vertical_and_fractional_motion_set_the_clock() {
        let vertical = ups_to_q6(200);
        assert_eq!(
            step_tick(0, false, true, vertical * vertical, true, STEP_LADDER),
            (9, Some(1225))
        );
        assert_eq!(
            step_tick(0, true, false, 1, false, STEP_METAL),
            (8, Some(2000))
        );
        let threshold = ups_to_q6(210).pow(2);
        assert_eq!(
            step_tick(0, true, false, threshold - 1, false, STEP_DIRT),
            (8, Some(2500))
        );
        assert_eq!(
            step_tick(0, true, false, threshold, false, STEP_DIRT),
            (6, Some(5500))
        );
        assert_eq!(
            step_tick(0, true, false, threshold, true, STEP_VENT),
            (8, Some(2450))
        );
    }

    #[test]
    fn wading_silences_first_of_four_and_other_surfaces_keep_phase() {
        let mut phase = 0;
        for n in 0..12 {
            let (next, audible) = wade_phase(phase, STEP_WADE);
            assert_eq!(audible, n % 4 != 0);
            assert_eq!(wade_phase(next, STEP_SLOSH), (next, true));
            phase = next;
        }
        assert_eq!(phase, 0);
    }

    #[test]
    fn landing_punch_preserves_upward_pitch_and_limits_downward_kicks() {
        let low = ups_to_q6(350) as u16;
        assert_eq!(landing_punch(low - 1, -227), None);
        assert_eq!(landing_punch(low, -227), Some((-91, 51)));
        assert_eq!(landing_punch(low, -54), Some((-54, 51)));
        assert_eq!(landing_punch(low, 227), Some((227, 51)));
        assert_eq!(landing_punch(u16::MAX, 0), Some((0, 295)));
        for q6 in low..=6400 {
            let deg = f64::from(q6) * 20.0 / 64.0 * 0.013;
            let roll = landing_punch(q6, 0).unwrap().1 as f64;
            assert!((roll - deg * 4096.0 / 360.0).abs() < 1.0);
        }
    }

    #[test]
    fn falling_uses_dry_or_wet_gain_at_original_thresholds() {
        let low = ups_to_q6(350) as u16;
        let high = ups_to_q6(580) as u16;
        assert_eq!(landing_gain(low - 1, false), 0);
        assert_eq!(landing_gain(low, true), 5000);
        assert_eq!(landing_gain(low, false), 8500);
        assert_eq!(landing_gain(high, false), 8500);
        assert_eq!(landing_gain(high + 1, false), 10000);
        assert_eq!(landing_gain(high + 1, true), 5000);
    }
}
