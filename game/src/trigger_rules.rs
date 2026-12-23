// SPDX-License-Identifier: GPL-2.0-or-later
//! Small rules of the map trigger entities, as arithmetic the host tests can
//! run. The game supplies the world; these decide who is touched, how often
//! and what a flag means.

/// Player origins sit at hull centre. A crouch changes both the origin and
/// the half height. Beams, trigger touches and transitions need the same box.
#[inline(always)]
pub fn player_bounds([x, y, z]: [i32; 3], half_height: i32) -> ([i32; 3], [i32; 3]) {
    (
        [x - 16, y - half_height, z - 16],
        [x + 16, y + half_height, z + 16],
    )
}

// ------------------------------------------------------------ firing chains

/// How deep a zero-delay chain of fired targets may go. The original calls
/// straight through (a trigger fires an entity that fires another, without
/// limit); the port recurses on the PS1 stack, and a chain hop costs two depth
/// counts (one in the target scan, one in the entity's own use). The deepest
/// chain the inventory found is the c3a1 snark nests (trigger, breakable,
/// breakable, breakable, monstermaker), so twelve hops leave room to spare
/// while still stopping a map that fires itself in a loop.
pub const MAX_FIRE_DEPTH: u8 = 24;

// ------------------------------------------------------------- trigger_camera

/// CTriggerCamera::FollowTarget sets the turn rate to the angle error times
/// 0.4 per second: 2% of the error each 50 ms tick, i.e. an error divided by
/// this.
pub const CAMERA_TURN_DIVISOR: i32 = 50;

// -------------------------------------------------------------- changelevel

/// ChangeLevelNow: a second touch in the same frame does nothing, and a player
/// outside the landmark's transition volume aborts before anything fires.
/// Only a level change that goes ahead fires the changelevel's own target.
pub const fn changelevel_goes_ahead(
    already_requested: bool,
    has_volume: bool,
    inside_volume: bool,
) -> bool {
    !already_requested && (!has_volume || inside_volume)
}

// ---------------------------------------------------------------- use types

/// CBaseEntity::ShouldToggle: an ON use does nothing to something already on,
/// an OFF use nothing to something already off; toggle and set always act.
pub const fn should_toggle(use_type: u8, is_on: bool) -> bool {
    !((use_type == USE_ON && is_on) || (use_type == USE_OFF && !is_on))
}

pub const USE_OFF: u8 = 0;
pub const USE_ON: u8 = 1;

pub const SF_DOOR_START_OPEN: u16 = 1;
pub const SF_DOOR_TOGGLE: u16 = 32;

/// The return timer runs at the far end of travel. START_OPEN swaps the ends.
#[inline(always)]
pub const fn door_auto_returns(flags: u16, wait_ticks: i16, at_bottom: bool) -> bool {
    wait_ticks >= 0 && flags & SF_DOOR_TOGGLE == 0 && (flags & SF_DOOR_START_OPEN != 0) == at_bottom
}

/// A walker found a closed door and tried to open it. An unmoved door
/// without a return timer should count towards a failed route. Rotating
/// platforms share the door logic but can wait at the bottom for a rider.
#[inline(always)]
pub const fn wait_at_closed_door(
    flags: u16,
    wait_ticks: i16,
    started_moving: bool,
    platform: bool,
) -> bool {
    started_moving || platform || door_auto_returns(flags, wait_ticks, true)
}

// --------------------------------------------------------------- trigger_push

/// How a push volume treats what stands in it: a conveyor belt always carries
/// (backwards once its Use has reversed it, `reversed`), a plain push field
/// pushes only while switched on. `None` means no push.
pub const fn push_sign(is_belt: bool, off_or_reversed: bool) -> Option<i32> {
    match (is_belt, off_or_reversed) {
        (true, true) => Some(-1),
        (false, true) => None,
        _ => Some(1),
    }
}

// --------------------------------------------------------------- buttons

pub const SF_BUTTON_DONTMOVE: u16 = 1;
pub const SF_BUTTON_TOGGLE: u16 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    Press,
    Return,
    Latch,
    Release,
    Wait,
}

/// CBaseButton::ButtonUse and ButtonResponseToTouch both honour m_fStayPushed
/// even on a toggle. The caller filters moving, waiting and removed buttons.
pub const fn button_action(top: bool, flags: u16, wait: i16) -> Option<ButtonAction> {
    if top {
        if wait < 0 || flags & SF_BUTTON_TOGGLE == 0 {
            return None;
        }
        return Some(if flags & SF_BUTTON_DONTMOVE != 0 {
            ButtonAction::Release
        } else {
            ButtonAction::Return
        });
    }
    if flags & SF_BUTTON_DONTMOVE == 0 {
        Some(ButtonAction::Press)
    } else if wait < 0 || flags & SF_BUTTON_TOGGLE != 0 {
        Some(ButtonAction::Latch)
    } else {
        Some(ButtonAction::Wait)
    }
}

/// CBaseButton::ButtonBackHome runs only at the bottom of a return stroke.
/// A stationary toggle already fired synchronously in button_action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonHome {
    FireTargets,
    ReleaseMultisource,
}

pub const fn button_home(flags: u16, wait: i16) -> Option<ButtonHome> {
    if flags & SF_BUTTON_DONTMOVE != 0 || wait < 0 {
        None
    } else if flags & SF_BUTTON_TOGGLE != 0 {
        Some(ButtonHome::FireTargets)
    } else {
        Some(ButtonHome::ReleaseMultisource)
    }
}

/// What one use or touch of a button plays. CBaseButton::ButtonActivate sounds
/// the button's own noise before it looks at the master, then the locked or
/// unlocked sound if the map names one. ButtonUse's return stroke plays only
/// the noise and never asks the master; ButtonTouch asks it first, silently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonCue {
    pub noise: bool,
    pub locked: bool,
    pub unlocked: bool,
}

pub const fn button_cue(action: ButtonAction, master_ok: bool, touched: bool) -> ButtonCue {
    let returning = matches!(action, ButtonAction::Return | ButtonAction::Release);
    let locked = !master_ok && (touched || !returning);
    ButtonCue {
        noise: !(locked && touched),
        locked,
        unlocked: !locked && !returning,
    }
}

// ----------------------------------------------------------------- doors

/// CBaseDoor::DoorTouch: a player's touch opens only a door nothing targets,
/// and only past its master. Any other touched door plays its locked sound.
pub const fn door_touch_opens(named: bool, master_ok: bool) -> bool {
    !named && master_ok
}

/// The locked sound a touched door that does not open answers with: the record's id for a
/// door, none for a platform (CFuncPlat has no locked sound; its cooked record keeps no id,
/// and the zero left there is not a sound of the room to play).
pub const fn door_locked_cue(record_id: u8, platform: bool) -> u8 {
    if platform {
        u8::MAX
    } else {
        record_id
    }
}

/// DOOR_SOUNDWAIT (3 s) and BUTTON_SOUNDWAIT (0.5 s) in 20 Hz ticks.
pub const DOOR_LOCK_CUE_TICKS: u8 = 60;
pub const BUTTON_LOCK_CUE_TICKS: u8 = 10;

/// Each control has its own flwaitSound, shared by locked and unlocked
/// cues. Count up to the unlinked sentinel, including the deadline itself
/// because PlayLockSounds checks time > flwaitSound.
#[inline]
pub fn lock_cue_due(clock: &mut u8, wait: u8) -> bool {
    if *clock != u8::MAX {
        return false;
    }
    *clock = u8::MAX - (wait + 1);
    true
}

#[inline]
pub fn lock_cue_tick(clock: &mut u8) {
    if *clock != u8::MAX {
        *clock += 1;
    }
}

// ------------------------------------------------------------- globalname

/// The recent 16 global breakables stored on a card or at map entry.
/// IDs use the cooker's actor_carry_id(global=true) namespace, including its
/// reserved values. The breakable itself already holds the folded global_hash.
#[derive(Clone, Copy)]
pub struct SavedDeaths {
    pub ids: [u16; 16],
    pub count: u8,
}

impl SavedDeaths {
    pub const EMPTY: Self = Self {
        ids: [0; 16],
        count: 0,
    };
}

pub fn saved_breakable_id(hash: u16) -> u16 {
    if hash == 0 {
        return 0;
    }
    (hash & 0x7fff).clamp(1, 0x7ffe) | 0x8000
}

/// Keep the first N removals through map transitions and entry restarts.
/// Only a fresh start or loading a saved world replaces this history.
pub struct DeadGlobals<const N: usize> {
    first: [u16; N],
    count: u8,
    entry_count: u8,
    pub saved: SavedDeaths,
}

impl<const N: usize> DeadGlobals<N> {
    const NO_ENTRY: u8 = u8::MAX;

    pub const fn new() -> Self {
        assert!(N < Self::NO_ENTRY as usize);
        Self {
            first: [0; N],
            count: 0,
            entry_count: Self::NO_ENTRY,
            saved: SavedDeaths::EMPTY,
        }
    }

    pub fn contains(&self, id: u16) -> bool {
        id != 0
            && (listed(&self.saved.ids[..self.saved.count as usize], id)
                || listed(&self.first[..self.count as usize], id))
    }

    pub fn kill(&mut self, id: u16) -> bool {
        if id == 0 || self.contains(id) {
            return false;
        }
        if (self.count as usize) < N {
            self.first[self.count as usize] = id;
            self.count += 1;
        }
        // Keep the eviction order across a card round trip without adding
        // a cursor to the existing count + ID list on disk.
        let ids = &mut self.saved.ids;
        if self.saved.count as usize == ids.len() {
            let mut i = 1;
            while i < ids.len() {
                ids[i - 1] = ids[i];
                i += 1;
            }
        } else {
            self.saved.count += 1;
        }
        ids[self.saved.count as usize - 1] = id;
        true
    }

    /// The first list only appends during play. Its old prefix survives
    /// unchanged, so the entry only needs a copy of the sliding list.
    pub fn note_entry(&mut self) -> SavedDeaths {
        self.entry_count = self.count;
        self.saved
    }

    pub fn rollback_to_entry(&mut self, saved: SavedDeaths) {
        if self.entry_count != Self::NO_ENTRY {
            self.count = self.entry_count;
            self.saved = saved;
        }
    }

    pub fn restore(&mut self, saved: SavedDeaths) {
        // A card can replace the prefix. Reject any earlier entry until
        // the restored room has taken its own snapshot.
        self.entry_count = Self::NO_ENTRY;
        self.count = 0;
        self.saved = saved;
    }
}

// ------------------------------------------------------------ target_cdaudio

/// CTargetCDAudio::Think: the first look comes a second after spawn, then
/// every half second.
pub const CDAUDIO_FIRST_POLL_TICKS: u16 = 20;
pub const CDAUDIO_POLL_TICKS: u16 = 10;

/// The track starts once the player is within `radius` of the target
/// (`distance_sq` and `radius` share a unit; a zero radius never polls).
pub const fn cdaudio_in_range(radius: u16, distance_sq: i32) -> bool {
    // radius * radius is below 2^32; a wrapped (negative) squared distance is in range.
    radius > 0 && (distance_sq < 0 || distance_sq as u32 <= (radius as u32) * (radius as u32))
}

// ----------------------------------------------------------- trigger_multiple

/// What a trigger_multiple does after it fires: wait that long before it may
/// fire again (`Some`), or, with a negative wait, never fire again (`None`).
/// The cook has already replaced an authored zero wait by 0.2 s.
pub const fn multiple_after_fire(wait_ticks: i16) -> Option<u16> {
    if wait_ticks < 0 {
        None
    } else {
        Some(wait_ticks as u16)
    }
}

// ------------------------------------------------------------- env_explosion

/// CEnvExplosion::Use applies a signed offset to the traced point.
pub const fn explosion_lift(magnitude: u16) -> i32 {
    (magnitude as i32 - 24) * 3 / 5
}

/// CShower::Spawn. Q12 plane normal, speed roll 0..100, horizontal rolls
/// 0..200. Convert units per second to sixteenths per tick at 20 Hz.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn shower_launch(n: [i32; 3], speed: u32, x: u32, z: u32) -> [i16; 3] {
    let axis = |v: i32, add: i32| ((v * (200 + speed as i32) + (add << 12)) / 5120) as i16;
    [
        axis(n[0], x as i32 - 100),
        axis(n[1], if n[1] >= 0 { 200 } else { -200 }),
        axis(n[2], z as i32 - 100),
    ]
}

/// CShower::Touch loses 90% of speed on the ground, 40% in flight.
#[cfg_attr(target_arch = "mips", optimize(size))]
#[inline(never)]
pub fn shower_touch(v: [i32; 3], n: [i32; 3]) -> [i32; 3] {
    let dot = (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]) >> 12;
    let keep = if n[1] > 2867 { 1 } else { 6 };
    let axis = |i: usize| (v[i] - ((dot * n[i]) >> 11)) * keep / 10;
    [axis(0), axis(1), axis(2)]
}

/// CEnvExplosion and CGrenade send TE_EXPLOSION at 15 Hz. Both sprites have 15 frames.
/// Sample the native cadence at the 20 Hz simulation boundary.
pub const FIREBALL_TICKS: u8 = 20;

/// Billboard frame and vertical rise (TE_EXPLOSION, eight units per second).
pub const fn fireball_pose(age: u8) -> (u8, i32) {
    ((age as u16 * 3 / 4) as u8, age as i32 * 8 / 20)
}

/// Screen rectangle (left, right, top, bottom) of a camera-facing sprite whose
/// centre projects to (`sx`, `sy`) with half extents `hw` by `hh`, or `None`
/// when none of it is on the 320 by 240 screen. The centre may be off screen:
/// GoldSrc clips a sprite as a polygon, so a wide fireball stays in view until
/// its last edge has left.
pub const fn billboard_rect(sx: i32, sy: i32, hw: i32, hh: i32) -> Option<[i16; 4]> {
    let (l, r, t, b) = (sx - hw, sx + hw, sy - hh, sy + hh);
    if r < 0 || l > 320 || b < 0 || t > 240 {
        return None;
    }
    Some([gp0_coord(l), gp0_coord(r), gp0_coord(t), gp0_coord(b)])
}

/// A GP0 vertex coordinate is 11 bits, signed.
const fn gp0_coord(v: i32) -> i16 {
    if v < -1023 {
        -1023
    } else if v > 1023 {
        1023
    } else {
        v as i16
    }
}

/// CEnvExplosion::Spawn sends tenths of the native sprite size, as a byte.
/// Use the source width, not the PS1 atlas width. Damage is independent.
pub const fn fireball_half(magnitude: u16, width: u16) -> i16 {
    let tenths = magnitude.saturating_sub(50) as u32 * 3 / 5;
    let scale = if tenths < 10 { 10 } else { tenths as u8 };
    (width as u32 * scale as u32 / 20) as i16
}

/// CEnvExplosion schedules Smoke after 0.3 s, even with NOSMOKE. A second
/// Use before then restarts the delay. REPEATABLE keeps the entity alive.
pub const EXPLOSION_SMOKE_TICKS: u8 = 6;

/// Store the deadline in the entity's saved state byte. The simulation
/// checks it every tick, so eight phases cover the six-tick delay even
/// across clock wrap. 8..15 are distinct from idle, waiting and removed.
#[inline(always)]
const fn smoke_phase(now: u16) -> u8 {
    8 | (now as u8 & 7)
}

#[inline(always)]
pub const fn explosion_after_use(flags: u16, now: u16) -> u8 {
    const REPEATABLE: u16 = 2;
    if flags & REPEATABLE != 0 {
        0
    } else {
        smoke_phase(now.wrapping_add(EXPLOSION_SMOKE_TICKS as u16))
    }
}

#[inline(always)]
pub const fn explosion_expired(state: u8, now: u16) -> bool {
    state == smoke_phase(now)
}

// ----------------------------------------------------------------- env_shake

/// Keep sub-unit strength until the final displacement is rounded. The
/// elevator's amplitude of two otherwise loses its entire second half.
#[inline]
pub fn shake_strength_q4(peak_q4: u16, remaining: u16, duration: u16) -> u16 {
    (u32::from(peak_q4) * u32::from(remaining) / u32::from(duration.max(1))) as u16
}

/// CL_ParseScreenShake replaces the duration and frequency but does not
/// overwrite a stronger ongoing shake with a weaker one.
#[inline]
pub fn shake_restart_q4(active_q4: u16, incoming: u16) -> u16 {
    active_q4.max(incoming.saturating_mul(16))
}

/// V_ApplyShake translates all three axes and banks the view. Yaw and
/// pitch stay on the target. The roll limit is a quarter degree per unit
/// of shake, or 4096 / (360 * 4 * 16) Q12 turns per Q4 unit.
#[inline]
pub fn shake_offsets(amp_q4: u16, mut signed: impl FnMut(i16) -> i16) -> ([i32; 3], i32) {
    let mut axis = || {
        let value = i32::from(signed(amp_q4 as i16));
        (value + 8 + (value >> 31)) >> 4
    };
    let xyz = [axis(), axis(), axis()];
    let roll = (u32::from(amp_q4) * 8 + 22) / 45;
    (xyz, i32::from(signed(roll as i16)))
}

/// V_CalcNormalRefdef follows the full shake at the eye and 90% at the
/// weapon. Subtract the residual displacement in view space *before* the
/// perspective divide. VM_SCALE=5, so 1/10 of a Q5 unit is 1/64 model
/// units. Keep the local vertex precision scale until the final rounding.
pub fn weapon_displacement(view_q5: i16, precision: i32) -> i32 {
    let n = -(view_q5 as i32) * precision;
    (n + 32 + (n >> 31)) >> 6
}

/// Relative bank in 4096ths of a turn, rounded symmetrically.
pub fn weapon_bank(roll: i32) -> i16 {
    ((roll + 5 + ((roll >> 31) & -10)) / 10) as i16
}

/// V_CalcNormalRefdef advances the weapon by 0.4 times the walking bob
/// and lowers its roll by one degree per unit. Convert the former into
/// the same residual Q5 shake coordinates prior to projection. The sign
/// is inverted because the camera displacement is subtracted.
pub fn weapon_bob(mut residual: [i16; 4], bob_q4: i32) -> [i16; 4] {
    residual[2] -= (bob_q4 * 8) as i16;
    let angle = bob_q4 * 32;
    residual[3] += ((angle + 22 + ((angle >> 31) & -44)) / 45) as i16;
    residual
}

/// Screen offset of the held weapon, in pixels (V_CalcNormalRefdef). The gun
/// takes the view angles without either punch, so a kick that lifts the camera
/// leaves the gun below the new aim for as long as the punch lasts. The walk
/// bob (V_CalcBob, Q4 units, zero at rest) adds `yaw -= bob * 0.5` and
/// `pitch -= bob * 0.3` degrees; the bob's lift itself moves eye and gun
/// together. At the 160 px projection a degree is 2.79 px and a Q12 view unit
/// 0.245 px. The roll and forward shift apply to the model and the
/// muzzle before projection in weapon_bob.
pub fn viewmodel_offset(bob_q4: i32, punch_pitch: i32, punch_yaw: i32) -> [i16; 2] {
    let x = bob_q4 * 1396 / 16000 - punch_yaw * 245 / 1000;
    let y = bob_q4 * 838 / 16000 + punch_pitch * 245 / 1000;
    [x as i16, y as i16]
}

/// Index noise by simulation time. A slow shake keeps the same direction
/// between samples. Fast shakes skip samples when the display falls behind.
/// Recover the camera's VBlank within the tick before multiplying. Q12
/// truncation would otherwise put a 60 Hz sample just behind its boundary.
pub const fn shake_sample(elapsed: u16, frequency_q8: u16, phase_q12: u16) -> u32 {
    let sub_tick = (phase_q12 as u32 * 3 + 2048) >> 12;
    let hz = frequency_q8 as u32;
    // At phase 4096 the numerator is at most 65536 * 65535.
    (elapsed as u32 * hz + sub_tick * hz / 3) / (20 * 256)
}

/// UTIL_ScreenShake: a shake reaches only a player standing on the ground, and
/// when the volume has a radius only one inside it; radius zero means anyone.
/// `distance_sq` and `radius` share a unit.
pub const fn shake_reaches(on_ground: bool, radius: i32, distance_sq: i32) -> bool {
    // The square saturates at u32::MAX, which every non-negative i32 is below.
    on_ground
        && (radius <= 0
            || distance_sq < 0
            || (distance_sq as u32) < radius.unsigned_abs().saturating_mul(radius.unsigned_abs()))
}

// ---------------------------------------------------------------- env_spark

pub const SF_BUTTON_SPARK_IF_OFF: u16 = 64;

/// CBaseButton schedules ButtonSpark half a second after Spawn and ButtonBackHome.
/// CRotButton skips the spawn think. A negative delay stays dormant until home.
/// Zero leaves unflagged buttons out even when the spark hotlist overflows.
pub const fn button_spark_delay(flags: u16, rotating: bool) -> i16 {
    if flags & SF_BUTTON_SPARK_IF_OFF == 0 {
        0
    } else if rotating {
        -10
    } else {
        10
    }
}

pub const SF_SPARK_TOGGLE: u16 = 32;
pub const SF_SPARK_START_ON: u16 = 64;
/// `MaxDelay` default: 1.5 s.
pub const SPARK_DEFAULT_MAX_DELAY_TICKS: u16 = 30;

/// The three extra recordings form a complete group. Retain the old
/// three-way draw on maps where only the monitor sounds fit.
#[inline(always)]
pub fn spark_sample(first: u8, middle: [u8; 3], fifth: u8, sixth: u8, roll: u16) -> u8 {
    let variant = if middle[0] != u8::MAX {
        match (roll as u32 * 6) >> 16 {
            1 => middle[0],
            2 => middle[1],
            3 => middle[2],
            4 => fifth,
            5 => sixth,
            _ => first,
        }
    } else {
        match (roll as u32 * 3) >> 16 {
            1 => fifth,
            2 => sixth,
            _ => first,
        }
    };
    if variant == u8::MAX {
        first
    } else {
        variant
    }
}

/// A spark sparks from the start unless it is a toggled one that spawns off.
pub const fn spark_starts_running(spawnflags: u16) -> bool {
    spawnflags & SF_SPARK_TOGGLE == 0 || spawnflags & SF_SPARK_START_ON != 0
}

/// What a Use does to a spark: a toggled one flips between running and
/// stopped (whatever the use type); an untoggled one ignores Use.
pub const fn spark_after_use(spawnflags: u16, running: bool) -> bool {
    if spawnflags & SF_SPARK_TOGGLE == 0 {
        running
    } else {
        !running
    }
}

/// Ticks to the next spark: 0.1 s plus a uniform draw from zero to `MaxDelay`
/// (`roll` is a uniform draw below `max_delay_ticks + 1`).
pub const fn spark_gap_ticks(roll: u16) -> u16 {
    2 + roll
}

// ------------------------------------------------------------- trigger_push

/// The second auxiliary record gives the signed components' fractional
/// precision. Integer fields and the original room format have zero bits.
#[inline(always)]
pub fn push_q6(velocity: [i32; 3], bits: u16) -> [i32; 3] {
    if bits == 6 {
        velocity
    } else {
        velocity.map(|v| v << 6)
    }
}

/// The STEP actor integrator takes whole units. Round signed half steps
/// away from zero, as the cooker did before preserving fractional fields.
#[inline(always)]
pub fn walking_push(word: u16, bits: u16) -> i32 {
    let n = word as i16 as i32;
    if bits == 6 {
        (n + 32 - i32::from(n < 0)) >> 6
    } else {
        n
    }
}

/// CTriggerPush::Touch adds a one-shot push directly to velocity. Return
/// true when the caller must retire this trigger. Ordinary pushes remain
/// base velocity, applied by the movement code for the next tick.
#[inline(always)]
pub fn push_once(
    spawnflags: u16,
    velocity: &mut [i32; 3],
    grounded: &mut bool,
    impulse: [i32; 3],
) -> bool {
    const SF_TRIG_PUSH_ONCE: u16 = 1;
    if spawnflags & SF_TRIG_PUSH_ONCE == 0 {
        return false;
    }
    for axis in 0..3 {
        velocity[axis] += impulse[axis];
    }
    if velocity[1] > 0 {
        *grounded = false;
    }
    true
}

/// CTriggerPush::Touch of a push field (and the engine's conveyor under the feet): the push
/// joins whatever base velocity another field already gave the toucher this tick
/// (FL_BASEVELOCITY set: `vecPush + basevelocity`), so two fields that overlap add.
#[inline(always)]
pub fn push_field(base: &mut [i32; 3], impulse: [i32; 3]) {
    for axis in 0..3 {
        base[axis] += impulse[axis];
    }
}

/// CFuncTrain::Blocked: the train hurts what blocks it at once, then not again for half a
/// second (`m_flActivateFinished`, ten ticks). `last` is the tick of the last hurt.
#[inline(always)]
pub fn train_block_hurts(now: u16, last: &mut u16) -> bool {
    if now.wrapping_sub(*last) < 10 {
        return false;
    }
    *last = now;
    true
}

// ------------------------------------------------------------- trigger_hurt

pub const SF_HURT_TARGET_ONCE: u16 = 1;
pub const SF_HURT_START_OFF: u16 = 2;
pub const SF_HURT_NO_CLIENTS: u16 = 8;
pub const SF_HURT_CLIENT_ONLY_FIRE: u16 = 16;
pub const SF_HURT_CLIENT_ONLY_TOUCH: u16 = 32;

/// A hurt volume damages anything that can take damage that touches it, with
/// two flags: `NO_CLIENTS` spares the player, `CLIENT_ONLY_TOUCH` spares
/// everything else.
pub const fn hurt_touches(spawnflags: u16, is_player: bool) -> bool {
    if is_player {
        spawnflags & SF_HURT_NO_CLIENTS == 0
    } else {
        spawnflags & SF_HURT_CLIENT_ONLY_TOUCH == 0
    }
}

/// The volume's target fires for each toucher it hurts, except that
/// `CLIENT_ONLY_FIRE` keeps it for the player.
pub const fn hurt_fires_target(spawnflags: u16, is_player: bool) -> bool {
    is_player || spawnflags & SF_HURT_CLIENT_ONLY_FIRE == 0
}

/// A hurt pulse is the volume's per-second damage for half a second.
pub const HURT_REPEAT_TICKS: u16 = 10;

/// HurtTouch's only possible future deadline is at most half a second
/// from this tick. A stale timestamp cannot postpone a hit by half a
/// 16-bit clock cycle when a player stays in the same map for a while.
#[inline]
pub const fn hurt_remaining(now: u16, deadline: u16) -> u8 {
    let left = deadline.wrapping_sub(now);
    if left <= HURT_REPEAT_TICKS {
        left as u8
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_explosions_launch_along_the_impact_plane() {
        assert_eq!(explosion_lift(2), -13); // c1a2b
        assert_eq!(explosion_lift(30), 3); // c1a2a
        assert_eq!(explosion_lift(100), 45);
        assert_eq!(shower_launch([0; 3], 0, 0, 200), [-80, 160, 80]);
        assert_eq!(shower_launch([0, 4096, 0], 100, 100, 100), [0, 400, 0]);
        assert_eq!(shower_launch([0, -4096, 0], 0, 100, 100), [0, -320, 0]);
        assert_eq!(shower_launch([4096, 0, 0], 50, 100, 100), [200, 160, 0]);
        assert_eq!(shower_touch([100, -200, 0], [0, 4096, 0]), [10, 20, 0]);
        assert_eq!(shower_touch([100, -200, 0], [-4096, 0, 0]), [-60, -120, 0]);
    }

    #[test]
    fn followers_retry_a_locked_door_but_wait_for_travel_or_a_return() {
        assert!(!wait_at_closed_door(0, 20, false, false));
        assert!(wait_at_closed_door(0, 20, true, false));
        assert!(wait_at_closed_door(0, -1, false, true));
        assert!(wait_at_closed_door(SF_DOOR_START_OPEN, 20, false, false));
        assert!(!wait_at_closed_door(SF_DOOR_START_OPEN, -1, false, false));
        let toggle = SF_DOOR_START_OPEN | SF_DOOR_TOGGLE;
        assert!(!wait_at_closed_door(toggle, 20, false, false));
        assert!(!door_auto_returns(SF_DOOR_START_OPEN, 20, false));
        assert!(door_auto_returns(0, 20, false));
    }

    #[test]
    fn the_longest_shipped_chain_fits_with_room_to_spare() {
        // c3a1: trigger_once -> breakable -> breakable -> breakable -> monstermaker
        let snark_nest_hops = 4;
        assert!(MAX_FIRE_DEPTH / 2 >= 2 * snark_nest_hops);
    }

    #[test]
    fn a_changelevel_outside_its_volume_fires_nothing() {
        assert!(changelevel_goes_ahead(false, false, false));
        assert!(changelevel_goes_ahead(false, true, true));
        assert!(!changelevel_goes_ahead(false, true, false));
        assert!(!changelevel_goes_ahead(true, false, false));
    }

    #[test]
    fn the_camera_closes_two_percent_of_the_error_per_tick() {
        let per_second = 0.4_f32;
        let dt = 0.05_f32;
        assert_eq!(
            CAMERA_TURN_DIVISOR,
            (1.0 / (per_second * dt)).round() as i32
        );
    }

    #[test]
    fn use_types_only_act_when_they_change_something() {
        assert!(should_toggle(3, true) && should_toggle(3, false));
        assert!(!should_toggle(USE_ON, true) && should_toggle(USE_ON, false));
        assert!(!should_toggle(USE_OFF, false) && should_toggle(USE_OFF, true));
        // USE_SET (2) always acts
        assert!(should_toggle(2, true) && should_toggle(2, false));
    }

    #[test]
    fn belts_reverse_and_fields_switch_off() {
        assert_eq!(push_sign(true, false), Some(1));
        assert_eq!(push_sign(true, true), Some(-1));
        assert_eq!(push_sign(false, false), Some(1));
        assert_eq!(push_sign(false, true), None);
    }

    #[test]
    fn a_locked_button_sounds_its_noise_then_only_an_authored_locked_sound() {
        use ButtonAction::*;
        // c1a0e *26: noise 9 and locked sound 2 while the motor cover is shut.
        for action in [Press, Latch, Wait] {
            let cue = button_cue(action, false, false);
            assert!(cue.noise && cue.locked && !cue.unlocked);
            let cue = button_cue(action, true, false);
            assert!(cue.noise && !cue.locked && cue.unlocked);
        }
        // ButtonUse at the top returns with the noise alone, master or not.
        for action in [Return, Release] {
            for master in [false, true] {
                let cue = button_cue(action, master, false);
                assert!(cue.noise && !cue.locked && !cue.unlocked);
            }
        }
        // ButtonTouch checks the master before any noise.
        let cue = button_cue(Press, false, true);
        assert!(!cue.noise && cue.locked);
    }

    #[test]
    fn a_named_door_is_never_opened_by_touch() {
        assert!(door_touch_opens(false, true));
        assert!(!door_touch_opens(false, false));
        // c1a0 *42 nevergonnaopen, c1a0d *50/*53 stall doors.
        assert!(!door_touch_opens(true, true));
        assert!(!door_touch_opens(true, false));
    }

    #[test]
    fn a_platform_has_no_locked_sound() {
        assert_eq!(door_locked_cue(0, true), u8::MAX);
        assert_eq!(door_locked_cue(7, true), u8::MAX);
        assert_eq!(door_locked_cue(0, false), 0);
        assert_eq!(door_locked_cue(7, false), 7);
        assert_eq!(door_locked_cue(u8::MAX, false), u8::MAX);
    }

    #[test]
    fn a_lock_sound_waits_past_its_own_deadline() {
        for wait in [DOOR_LOCK_CUE_TICKS, BUTTON_LOCK_CUE_TICKS] {
            let mut clock = u8::MAX;
            assert!(lock_cue_due(&mut clock, wait));
            for _ in 0..wait {
                lock_cue_tick(&mut clock);
                assert!(!lock_cue_due(&mut clock, wait));
            }
            lock_cue_tick(&mut clock);
            lock_cue_tick(&mut clock);
            assert!(lock_cue_due(&mut clock, wait));
        }
    }

    #[test]
    fn visiting_the_other_stall_does_not_rearm_the_first() {
        // c1a1a *32 and *35, contact times measured on the cooked room.
        let mut clocks = [u8::MAX; 2];
        for tick in 0..=67 {
            clocks.iter_mut().for_each(lock_cue_tick);
            let (door, expected) = match tick {
                6 | 67 => (0, true),
                27 => (1, true),
                47 => (0, false),
                _ => continue,
            };
            assert_eq!(
                lock_cue_due(&mut clocks[door], DOOR_LOCK_CUE_TICKS),
                expected
            );
        }
    }

    #[test]
    fn stay_pushed_prevents_a_second_airlock_or_platform_command() {
        use ButtonAction::*;
        // c1a1b *2 starts the airamm loop. c1a1f *92 fires switch_sparks.
        for flags in [1, 33, 65] {
            assert_eq!(button_action(false, flags, -1), Some(Latch));
            assert_eq!(button_action(true, flags, -1), None);
        }
        // c1a1c *94 moves to the top before targeting the pl door and train.
        assert_eq!(button_action(false, 98, -1), Some(Press));
        assert_eq!(button_action(true, 98, -1), None);
        assert_eq!(button_action(true, 98, 60), Some(Return));
        assert_eq!(button_action(false, 1, 60), Some(Wait));
        assert_eq!(button_action(true, 0, 60), None);
    }

    #[test]
    fn stationary_toggles_fire_on_press_and_release_without_a_timer() {
        use ButtonAction::*;
        // c1a2 *52 and c2a4e *55 also spark. The latter's zero wait cooks
        // to one second. The light switches and car lifts use flags 33.
        for (flags, wait) in [(97, 60), (97, 20), (33, 60), (33, 20)] {
            assert_eq!(button_action(false, flags, wait), Some(Latch));
            assert_eq!(button_action(true, flags, wait), Some(Release));
        }
        assert_eq!(button_action(true, 33, -1), None);
        assert_eq!(button_action(false, 1, 60), Some(Wait));
        assert_eq!(button_action(true, 32, 60), Some(Return));
    }

    #[test]
    fn moving_buttons_fire_at_home_or_release_only_their_multisource() {
        use ButtonHome::*;
        // Lift gates, conveyors and the two shootable track switches.
        for flags in [32, 96, 98, 160, 162] {
            assert_eq!(button_action(true, flags, 40), Some(ButtonAction::Return));
            assert_eq!(button_home(flags, 40), Some(FireTargets));
        }
        // c3a2b *22 and *23 automatically release ms2 and ms1.
        assert_eq!(button_home(128, 60), Some(ReleaseMultisource));
        assert_eq!(button_home(33, 60), None);
        assert_eq!(button_home(98, -1), None);
    }

    #[test]
    fn global_glass_obeys_fresh_start_save_and_rollback() {
        // Installed c1a1f *98 and c1a1b *122 share c1a1f_airlock_glass_a.
        let glass = saved_breakable_id(0x12de);
        assert_eq!(glass, 0x92de);
        assert_eq!(saved_breakable_id(0x9475), 0x9475);
        assert_eq!(saved_breakable_id(0x8000), 0x8001);
        assert_eq!(saved_breakable_id(0xffff), 0xfffe);
        let mut dead = DeadGlobals::<32>::new();
        dead.kill(saved_breakable_id(0));
        assert_eq!(dead.saved.count, 0);
        let entry = dead.saved;
        assert!(dead.kill(glass));
        assert!(!dead.kill(glass));
        assert_eq!(dead.saved.count, 1);
        assert!(dead.contains(glass));
        let checkpoint = dead.saved;
        dead.kill(0x9097);
        dead.restore(checkpoint);
        assert!(dead.contains(glass));
        assert!(!dead.contains(0x9097));
        dead.restore(entry);
        assert!(!dead.contains(glass));
        dead.kill(glass);
        dead.restore(SavedDeaths::EMPTY);
        assert!(!dead.contains(glass));
    }

    #[test]
    fn restarting_a_map_keeps_the_entire_entry_history() {
        for prior in [17, 32, 48] {
            let mut dead = DeadGlobals::<32>::new();
            for id in 1..=prior {
                assert!(dead.kill(id));
            }
            let entry = dead.note_entry();
            for _ in 0..2 {
                for id in prior + 1..=prior + 3 {
                    assert!(dead.kill(id));
                }
                dead.rollback_to_entry(entry);
                assert!((1..=prior).all(|id| dead.contains(id)));
                assert!((prior + 1..=prior + 3).all(|id| !dead.contains(id)));
            }
        }
    }

    #[test]
    fn loading_a_card_invalidates_the_previous_entry() {
        let mut dead = DeadGlobals::<32>::new();
        for id in 1..=20 {
            dead.kill(id);
        }
        let old_entry = dead.note_entry();
        let mut card = DeadGlobals::<32>::new();
        card.kill(99);
        dead.restore(card.saved);
        dead.rollback_to_entry(old_entry);
        assert!(dead.contains(99));
        assert!((1..=20).all(|id| !dead.contains(id)));
        let new_entry = dead.note_entry();
        dead.kill(100);
        dead.rollback_to_entry(new_entry);
        assert!(dead.contains(99));
        assert!(!dead.contains(100));
        assert!((1..=20).all(|id| !dead.contains(id)));
    }

    #[test]
    fn only_recent_deaths_cross_the_card_boundary() {
        let mut dead = DeadGlobals::<32>::new();
        for id in 1..=48 {
            dead.kill(id);
        }
        assert!((1..=48).all(|id| dead.contains(id)));
        assert_eq!(dead.saved.count, 16);
        dead.restore(dead.saved);
        assert!(!dead.contains(1));
        assert!((33..=48).all(|id| dead.contains(id)));
        dead.kill(49);
        assert!(!dead.contains(33));
        assert!(dead.contains(49));
    }

    #[test]
    fn a_cd_target_starts_inside_its_radius_only() {
        assert!(cdaudio_in_range(256, 256 * 256));
        assert!(!cdaudio_in_range(256, 256 * 256 + 1));
        assert!(!cdaudio_in_range(0, 0));
    }

    #[test]
    fn a_multiple_with_a_negative_wait_fires_once() {
        assert_eq!(multiple_after_fire(-20), None);
        assert_eq!(multiple_after_fire(4), Some(4));
        assert_eq!(multiple_after_fire(0), Some(0));
    }

    #[test]
    fn control_room_fireball_runs_through_the_last_third_of_the_sprite() {
        let mut visible = [0; 15];
        for age in 0..FIREBALL_TICKS {
            let (frame, up) = fireball_pose(age);
            let original = u16::from(age) * 15 / 20;
            assert_eq!(u16::from(frame), original);
            assert_eq!(up, (f32::from(age) * 0.4) as i32);
            visible[frame as usize] += 1;
        }
        assert_eq!(visible, [2, 1, 1].repeat(5).as_slice());
        assert_eq!(fireball_pose(FIREBALL_TICKS), (15, 8));
    }

    /// c1a0c, the tipping computer's blast (entity 349, half size 192) on the
    /// chain route: the player strafes past it, so its centre is right of the
    /// screen for the first frames while a third of the fireball is in view.
    /// GoldSrc clips a sprite as a polygon; the centre being off screen hides
    /// nothing.
    #[test]
    fn a_fireball_is_drawn_while_any_of_it_is_on_screen() {
        // Player (894, 82) facing +x, blast (1059, 376): 165 ahead, 294 to the
        // side, focal length 160 at 90 degrees.
        let (ahead, side, h) = (165, 294, 160);
        let (sx, hw) = (160 + side * h / ahead, 192 * h / ahead);
        assert!(
            sx > 336 && sx - hw < 320,
            "centre off screen, left edge on it"
        );
        let rect =
            billboard_rect(sx, 120, hw, hw.min(255)).expect("part of the fireball is in view");
        assert_eq!(rect[0] as i32, sx - hw);
        // Mirrored to the left and above, the same.
        assert!(billboard_rect(320 - sx, 120, hw, hw.min(255)).is_some());
        assert!(billboard_rect(160, -100, 150, 150).is_some());
        // Wholly off screen on each side: not drawn.
        assert!(billboard_rect(330, 120, 9, 9).is_none());
        assert!(billboard_rect(-10, 120, 9, 9).is_none());
        assert!(billboard_rect(160, 250, 9, 9).is_none());
        assert!(billboard_rect(160, -10, 9, 9).is_none());
        // On screen: the plain rectangle, held inside the GPU's vertex range.
        assert_eq!(billboard_rect(160, 120, 40, 30), Some([120, 200, 90, 150]));
        assert_eq!(billboard_rect(730, 120, 400, 255), None);
        assert_eq!(
            billboard_rect(640, 120, 400, 255),
            Some([240, 1023, -135, 375])
        );
        assert_eq!(
            billboard_rect(300, 120, 400, 255),
            Some([-100, 700, -135, 375])
        );
    }

    #[test]
    fn grenade_fireballs_follow_the_full_15_hz_sequence() {
        assert_eq!(FIREBALL_TICKS, 20);
        assert_eq!(fireball_pose(10), (7, 4));
        assert_eq!(fireball_pose(19), (14, 7));
        assert_eq!(fireball_half(100, 64), 96);
        assert_eq!(fireball_half(150, 64), 192);
    }

    #[test]
    fn control_room_fireballs_follow_the_native_sprite_scale() {
        // zerogxplode.spr measures 64x64 before the 32x32 atlas cook.
        assert_eq!(fireball_half(100, 64), 96); // each beam
        assert_eq!(fireball_half(70, 64), 38); // door
        assert_eq!(fireball_half(150, 64), 192);
        assert_eq!(fireball_half(5, 64), 32); // minimum scale
        assert_eq!(fireball_half(350, 64), 576); // full magnitude
    }

    #[test]
    fn control_room_reuses_the_target_but_not_the_blast() {
        // c1a0c's three beam managers fire the same target at 0 and 1 s.
        // The trigger_hurt still toggles twice. Its namesake explosion
        // carries NODAMAGE only, so it has gone by the second output.
        for (flags, expected) in [(1, 1), (1 | 8, 1), (1 | 2, 2)] {
            let mut state = 0;
            let mut blasts = 0;
            for tick in 0..=20 {
                if explosion_expired(state, tick) {
                    break;
                }
                if tick == 0 || tick == 20 {
                    blasts += 1;
                    state = explosion_after_use(flags, tick);
                }
            }
            assert_eq!(blasts, expected);
        }
    }

    #[test]
    fn explosion_can_be_used_again_before_its_smoke_think() {
        for start in (0..8).chain(65528..=u16::MAX) {
            let state = explosion_after_use(0, start);
            for dt in 0..6 {
                assert!(!explosion_expired(state, start.wrapping_add(dt)));
            }
            let old_due = start.wrapping_add(6);
            assert!(explosion_expired(state, old_due));
            let renewed = explosion_after_use(0, start.wrapping_add(5));
            assert!(!explosion_expired(renewed, old_due));
            assert!(explosion_expired(renewed, start.wrapping_add(11)));
        }
    }

    #[test]
    fn shake_translates_three_axes_and_rolls_without_losing_the_elevator_tail() {
        let amp = shake_strength_q4(2 << 4, 8, 20);
        assert_eq!(amp, 12);
        assert_eq!(shake_offsets(amp, |x| x), ([1, 1, 1], 2));
        assert_eq!(shake_offsets(amp, |x| -x), ([-1, -1, -1], -2));
        for scale in 0..=64 {
            let (xyz, angle) = shake_offsets(scale << 4, |x| x);
            assert_eq!(xyz, [i32::from(scale); 3]);
            assert_eq!(angle, (f32::from(scale) * 4096.0 / 1440.0).round() as i32);
        }
        let mut values = [56, -56, -55, 7].into_iter();
        assert_eq!(
            shake_offsets(64, |_| values.next().unwrap()),
            ([4, -4, -3], 7)
        );
        assert!(values.next().is_none());
    }

    #[test]
    fn hand_follows_nine_tenths_of_camera_shake() {
        for precision in [1, 2, 4, 8, 16, 32, 64] {
            for delta in -1024i16..=1024 {
                let reference = -f64::from(delta) / 32.0 * 0.1 * 5.0 * f64::from(precision);
                assert_eq!(
                    weapon_displacement(delta, precision),
                    reference.round() as i32
                );
            }
        }
        for roll in -1024..=1024 {
            assert_eq!(weapon_bank(roll), (f64::from(roll) / 10.0).round() as i16);
        }
    }

    #[test]
    fn walking_bob_lifts_the_muzzle_forward_and_banks_with_shake() {
        for bob in -7 * 16..=4 * 16 {
            let [x, y, forward, bank] = weapon_bob([12, -8, 0, 4], bob);
            assert_eq!((x, y), (12, -8));
            assert_eq!(weapon_displacement(forward, 8), bob);
            let theta = bob as f64 / 16.0 * 4096.0 / 360.0;
            assert_eq!(bank, 4 + theta.round() as i16);
        }
    }

    #[test]
    fn punch_moves_the_weapon_opposite_the_camera_on_both_axes() {
        // A zombie swipe kicks the view down eight degrees and sideways.
        assert_eq!(viewmodel_offset(0, -91, 91), [-22, -22]);
        assert_eq!(viewmodel_offset(0, -91, -91), [22, -22]);
        assert_eq!(viewmodel_offset(0, 23, 0), [0, 5]);
        assert_eq!(viewmodel_offset(0, 0, 0), [0, 0]);
    }

    #[test]
    fn shake_overlap_respects_remaining_strength_and_expiry() {
        let active = shake_strength_q4(8 << 4, 17, 20);
        assert_eq!(shake_restart_q4(active, 2), active);
        assert_eq!(shake_restart_q4(active, 10), 10 << 4);
        let done = shake_strength_q4(8 << 4, 0, 20);
        assert_eq!(shake_restart_q4(done, 2), 2 << 4);
    }

    #[test]
    fn shake_samples_follow_simulation_time() {
        assert_eq!(shake_sample(19, 256, 0), 0);
        assert_eq!(shake_sample(20, 256, 0), 1);
        assert_eq!(shake_sample(7, 640, 0), 0);
        assert_eq!(shake_sample(8, 640, 0), 1);
        assert_eq!(shake_sample(3, 5 * 256, 0), 0);
        assert_eq!(shake_sample(4, 5 * 256, 0), 1);
        assert_eq!(shake_sample(3, 40 * 256, 0), 6);
        assert_eq!(shake_sample(3, 50 * 256, 0), 7);
        assert_eq!(shake_sample(3, 100 * 256, 0), 15);
        for (phase, sample) in [(0, 0), (1365, 1), (2730, 2), (4096, 3)] {
            assert_eq!(shake_sample(0, 60 * 256, phase), sample);
        }
        assert_eq!(
            shake_sample(u16::MAX, u16::MAX, 4096),
            65536u32 * 65535 / 5120
        );
    }

    #[test]
    fn spark_sample_draws_only_from_present_map_slots() {
        let mut counts = [0u32; 3];
        let mut all = [0u32; 6];
        for roll in 0..=u16::MAX {
            let v = spark_sample(0, [1, 2, 3], 4, 5, roll);
            all[v as usize] += 1;
            let s = spark_sample(11, [255; 3], 57, 58, roll);
            counts[match s {
                11 => 0,
                57 => 1,
                58 => 2,
                _ => unreachable!(),
            }] += 1;
            assert_eq!(spark_sample(3, [255; 3], 255, 255, roll), 3);
            assert!(matches!(spark_sample(5, [255; 3], 255, 70, roll), 5 | 70));
            assert_eq!(spark_sample(255, [255; 3], 255, 255, roll), 255);
        }
        assert_eq!(counts, [21846, 21845, 21845]);
        assert!(all.iter().all(|&n| n == 10922 || n == 10923));
    }

    #[test]
    fn shakes_reach_grounded_players_inside_the_radius() {
        assert!(shake_reaches(true, 0, 9_999_999));
        assert!(!shake_reaches(false, 0, 0));
        assert!(shake_reaches(true, 500, 499 * 499));
        assert!(!shake_reaches(true, 500, 500 * 500));
        assert!(!shake_reaches(false, 500, 1));
    }

    #[test]
    fn sparks_start_and_toggle_by_their_flags() {
        // plain sparks run from the start and ignore Use
        assert!(spark_starts_running(0));
        assert!(spark_after_use(0, true));
        // toggled and not START_ON: silent until used
        assert!(!spark_starts_running(SF_SPARK_TOGGLE));
        assert!(spark_after_use(SF_SPARK_TOGGLE, false));
        assert!(!spark_after_use(SF_SPARK_TOGGLE, true));
        // toggled and START_ON: running, and the first Use stops it
        assert!(spark_starts_running(SF_SPARK_TOGGLE | SF_SPARK_START_ON));
        assert!(!spark_after_use(SF_SPARK_TOGGLE | SF_SPARK_START_ON, true));
    }

    #[test]
    fn button_sparks_wait_for_spawn_or_the_first_rotating_return() {
        for rotating in [false, true] {
            assert_eq!(button_spark_delay(1, rotating), 0);
            let delay = button_spark_delay(SF_BUTTON_SPARK_IF_OFF | 32, rotating);
            assert_eq!(delay > 0, !rotating);
            assert_eq!(delay.abs(), 10);
            assert_eq!(65530u16.wrapping_add(delay.unsigned_abs()), 4);
        }
    }

    #[test]
    fn sparks_gap_is_a_tenth_of_a_second_plus_up_to_the_max_delay() {
        assert_eq!(spark_gap_ticks(0), 2);
        assert_eq!(spark_gap_ticks(SPARK_DEFAULT_MAX_DELAY_TICKS), 32);
        // mean over a uniform roll is 0.85 s for the default 1.5 s
        let sum: u32 = (0..=SPARK_DEFAULT_MAX_DELAY_TICKS)
            .map(|r| spark_gap_ticks(r) as u32)
            .sum();
        let mean_ticks = sum as f32 / (SPARK_DEFAULT_MAX_DELAY_TICKS as f32 + 1.0);
        assert!((mean_ticks - 17.0).abs() < 0.01, "{mean_ticks}");
    }

    #[test]
    fn push_fields_keep_swimmer_precision_and_walker_units_separate() {
        for sign in [-1, 1] {
            for n in [0, 1, 13, 29, 31, 32, 63, 64, 95, 96, 160, 693, 20800] {
                let v = n * sign;
                assert_eq!(walking_push(v as u16, 6), sign * ((n + 32) >> 6));
                assert_eq!(walking_push(v as u16, 0), v);
                assert_eq!(push_q6([v; 3], 6), [v; 3]);
                assert_eq!(push_q6([v; 3], 0), [v * 64; 3]);
            }
        }
    }

    #[test]
    fn push_once_adds_velocity_and_retires_only_instant_fields() {
        let mut v = [2, -4, 5];
        let mut grounded = true;
        // An enabled START_OFF field still carries its original flags.
        assert!(!push_once(2, &mut v, &mut grounded, [9, 40, -1]));
        assert_eq!(v, [2, -4, 5]);
        assert!(grounded);
        assert!(push_once(3, &mut v, &mut grounded, [9, 4, -1]));
        assert_eq!(v, [11, 0, 4]);
        assert!(grounded);
        assert!(push_once(7, &mut v, &mut grounded, [0, 40, 0]));
        assert_eq!(v, [11, 40, 4]);
        assert!(!grounded);
        assert!(push_once(1, &mut v, &mut grounded, [0, -50, 0]));
        assert_eq!(v, [11, -10, 4]);
        assert!(!grounded);
    }

    #[test]
    fn push_fields_touched_in_one_tick_add() {
        let mut base = [0; 3];
        push_field(&mut base, [100, 0, -30]);
        assert_eq!(base, [100, 0, -30]);
        push_field(&mut base, [-40, 200, 30]);
        assert_eq!(base, [60, 200, 0]);
    }

    #[test]
    fn a_blocked_train_hurts_at_once_then_every_half_second() {
        let mut last = 0;
        let hurt: Vec<u16> = (1003..1030)
            .filter(|&now| train_block_hurts(now, &mut last))
            .collect();
        assert_eq!(hurt, [1003, 1013, 1023]);
        // Blocked again much later: at once again, whatever the clock reads.
        assert!(train_block_hurts(1500, &mut last));
        assert!(!train_block_hurts(1509, &mut last));
        assert!(train_block_hurts(1510, &mut last));
        // The tick counter wraps.
        let mut last = 65530;
        assert!(!train_block_hurts(3, &mut last));
        assert!(train_block_hurts(4, &mut last));
        assert_eq!(last, 4);
    }

    #[test]
    fn hurt_clock_crosses_wrap_but_not_a_long_idle_gap() {
        assert_eq!(hurt_remaining(32769, 0), 0);
        assert_eq!(hurt_remaining(65532, 6), 10);
        assert_eq!(hurt_remaining(5, 6), 1);
        assert_eq!(hurt_remaining(6, 6), 0);
        assert_eq!(hurt_remaining(7, 6), 0);
    }

    #[test]
    fn plain_hurt_volumes_touch_the_player_and_monsters() {
        assert!(hurt_touches(0, true));
        assert!(hurt_touches(0, false));
        assert!(hurt_touches(SF_HURT_TARGET_ONCE | SF_HURT_START_OFF, false));
    }

    #[test]
    fn no_clients_spares_only_the_player() {
        assert!(!hurt_touches(SF_HURT_NO_CLIENTS, true));
        assert!(hurt_touches(SF_HURT_NO_CLIENTS, false));
    }

    #[test]
    fn client_only_touch_spares_monsters() {
        assert!(hurt_touches(SF_HURT_CLIENT_ONLY_TOUCH, true));
        assert!(!hurt_touches(SF_HURT_CLIENT_ONLY_TOUCH, false));
    }

    #[test]
    fn client_only_fire_keeps_the_target_for_the_player() {
        assert!(hurt_fires_target(SF_HURT_CLIENT_ONLY_FIRE, true));
        assert!(!hurt_fires_target(SF_HURT_CLIENT_ONLY_FIRE, false));
        assert!(hurt_fires_target(0, false));
    }
}

/// A plain scan. The library's `contains` on a `u16` slice is a 744 byte chunked search,
/// and these lists hold at most a few dozen IDs looked up at a map load or a death.
#[inline(never)]
fn listed(ids: &[u16], id: u16) -> bool {
    let mut i = 0;
    while i < ids.len() {
        if ids[i] == id {
            return true;
        }
        i += 1;
    }
    false
}
