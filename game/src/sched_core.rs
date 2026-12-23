//! The schedule engine's tables and choices, free of game state (host-tested).
//!
//! CBaseMonster's machine in table form. Each think gathers a set of conditions; a schedule
//! is a run of tasks with an interrupt mask; when it ends, fails or is interrupted,
//! `get_ideal_state` and `get_schedule` (CBaseMonster::GetIdealState and GetSchedule, the same
//! if-chains) pick the next schedule type, and the species' `GetScheduleOfType` maps the type
//! to one of the tables below. A task is an opcode and one argument byte; the runtime
//! (`sched.rs`) runs them, a species adding its own attack tasks and conditions.
//!
//! The tables are the SDK's (defaultai.cpp's slFail, slIdleStand, slActiveIdle, slWakeAngry,
//! slAlertFace, slAlertSmallFlinch, slAlertStand, slCombatFace, slChaseEnemy, slSmallFlinch,
//! the four attack schedules, slTakeCoverFromOrigin and slVictoryDance; headcrab.cpp's
//! slHCRangeAttack1 and slHCRangeAttack1Fast) with times in tenths of a second.

use crate::senses::{
    SND_CARCASS, SND_COMBAT, SND_DANGER, SND_GARBAGE, SND_MEAT, SND_PLAYER, SND_WORLD,
};

// ---- Conditions (bits_COND_*), gathered every think ----
pub const C_NO_AMMO_LOADED: u32 = 1 << 0;
pub const C_SEE_FEAR: u32 = 1 << 1;
pub const C_LIGHT_DAMAGE: u32 = 1 << 2;
pub const C_HEAVY_DAMAGE: u32 = 1 << 3;
pub const C_HEAR_SOUND: u32 = 1 << 4;
pub const C_SMELL: u32 = 1 << 5;
pub const C_SMELL_FOOD: u32 = 1 << 6;
pub const C_PROVOKED: u32 = 1 << 7;
pub const C_NEW_ENEMY: u32 = 1 << 8;
pub const C_SEE_ENEMY: u32 = 1 << 9;
pub const C_ENEMY_OCCLUDED: u32 = 1 << 10;
pub const C_ENEMY_DEAD: u32 = 1 << 11;
pub const C_ENEMY_TOOFAR: u32 = 1 << 12;
pub const C_CAN_RANGE_ATTACK1: u32 = 1 << 13;
pub const C_CAN_RANGE_ATTACK2: u32 = 1 << 14;
pub const C_CAN_MELEE_ATTACK1: u32 = 1 << 15;
pub const C_CAN_MELEE_ATTACK2: u32 = 1 << 16;
pub const C_TASK_FAILED: u32 = 1 << 17;
pub const C_SCHEDULE_DONE: u32 = 1 << 18;
/// The player is in view (bits_COND_SEE_CLIENT).
pub const C_SEE_CLIENT: u32 = 1 << 19;
/// The player pushes a talk monster (bits_COND_CLIENT_PUSH).
pub const C_CLIENT_PUSH: u32 = 1 << 20;
/// CTalkMonster::PrescheduleThink: the player is not in view (bits_COND_CLIENT_UNSEEN).
pub const C_CLIENT_UNSEEN: u32 = 1 << 21;
pub const C_CAN_ATTACK: u32 =
    C_CAN_RANGE_ATTACK1 | C_CAN_RANGE_ATTACK2 | C_CAN_MELEE_ATTACK1 | C_CAN_MELEE_ATTACK2;
/// Conditions that describe this tick's view of the world. A schedule change keeps them for
/// the rest of the think: the port gathers its senses every tick, where ChangeSchedule's
/// clearing would make the next selection in the same think blind.
pub const C_STANDING: u32 =
    C_SEE_ENEMY | C_ENEMY_OCCLUDED | C_ENEMY_TOOFAR | C_CAN_ATTACK | C_SEE_CLIENT | C_CLIENT_UNSEEN;

// ---- Monster states (MONSTERSTATE_*) the engine runs; dead and scripted stay outside ----
pub const ST_IDLE: u8 = 0;
pub const ST_ALERT: u8 = 1;
pub const ST_COMBAT: u8 = 2;

/// CBaseMonster::CanPlaySequence after the active, alive and busy checks.
/// The schedule engine folds NONE into IDLE for a newly spawned actor.
#[inline]
pub fn can_play_sequence(state: u8, ideal: u8, prone: bool, force: bool, by_name: bool) -> bool {
    !prone && (force || state == ST_IDLE || ideal == ST_IDLE || (by_name && state == ST_ALERT))
}

// ---- Memory bits (bits_MEMORY_*) ----
pub const MEM_FLINCHED: u8 = 1 << 0;
pub const MEM_INCOVER: u8 = 1 << 1;

// ---- Activities a task argument names ----
pub const ACT_IDLE: u8 = 0;
pub const ACT_VICTORY_DANCE: u8 = 1;
pub const ACT_EXCITED: u8 = 2;
/// Barney's gun draw.
pub const ACT_ARM: u8 = 3;
/// The talk gesture (no cooked clip: the idle pose).
pub const ACT_SIGNAL3: u8 = 4;
pub const ACT_CROUCH: u8 = 5;
pub const ACT_CROUCHIDLE: u8 = 6;
/// The scientist's crouchstand, played as the transition out of the crouch.
pub const ACT_STAND: u8 = 7;
/// The scientist puts the needle away.
pub const ACT_DISARM: u8 = 8;
/// The houndeye's quick rise from its sleep (wakefast).
pub const ACT_HOP: u8 = 9;

// ---- Task opcodes (TASK_*) ----
pub const T_STOP_MOVING: u8 = 1;
pub const T_SET_ACTIVITY: u8 = 2;
/// Wait `arg` tenths of a second.
pub const T_WAIT: u8 = 3;
/// Wait a random time up to `arg` tenths.
pub const T_WAIT_RANDOM: u8 = 4;
pub const T_WAIT_INDEFINITE: u8 = 5;
pub const T_WAIT_PVS: u8 = 6;
pub const T_FACE_IDEAL: u8 = 7;
pub const T_FACE_ENEMY: u8 = 8;
pub const T_SOUND_WAKE: u8 = 9;
/// Change to the schedule of type `arg`.
pub const T_SET_SCHEDULE: u8 = 10;
/// A failure from here on runs the schedule of type `arg`.
pub const T_SET_FAIL_SCHEDULE: u8 = 11;
/// The ideal monster state becomes `arg`.
pub const T_SUGGEST_STATE: u8 = 12;
/// Set memory bits `arg`.
pub const T_REMEMBER: u8 = 13;
pub const T_STORE_LASTPOSITION: u8 = 14;
pub const T_CLEAR_LASTPOSITION: u8 = 15;
pub const T_GET_PATH_TO_LASTPOSITION: u8 = 16;
pub const T_FIND_HINTNODE: u8 = 17;
pub const T_CLEAR_HINTNODE: u8 = 18;
pub const T_GET_PATH_TO_HINTNODE: u8 = 19;
pub const T_FACE_HINTNODE: u8 = 20;
pub const T_PLAY_ACTIVE_IDLE: u8 = 21;
pub const T_FIND_COVER_FROM_ORIGIN: u8 = 22;
pub const T_GET_PATH_TO_ENEMY: u8 = 23;
pub const T_RUN_PATH: u8 = 24;
pub const T_WALK_PATH: u8 = 25;
pub const T_WAIT_FOR_MOVEMENT: u8 = 26;
/// Turn `arg` degrees to the left.
pub const T_TURN_LEFT: u8 = 27;
pub const T_SMALL_FLINCH: u8 = 28;
/// Play the activity `arg` once.
pub const T_PLAY_SEQUENCE: u8 = 29;
pub const T_FIND_COVER_FROM_BEST_SOUND: u8 = 30;
pub const T_FIND_COVER_FROM_ENEMY: u8 = 31;
// ---- CTalkMonster's tasks ----
/// Forget the talk target (the head looks ahead again).
pub const T_TLK_HEADRESET: u8 = 32;
/// FIdleStare: the "you're staring" line when it may speak.
pub const T_TLK_STARE: u8 = 33;
/// Watch the player `arg` tenths, failing when he walks off or looks away.
pub const T_TLK_CLIENT_STARE: u8 = 34;
/// Look at the talk target while talking.
pub const T_TLK_EYECONTACT: u8 = 35;
/// The "stop shooting" line.
pub const T_TLK_STOPSHOOTING: u8 = 36;
/// Watch the player `arg` tenths.
pub const T_TLK_LOOK_AT_CLIENT: u8 = 37;
/// Turn to within 45 degrees of the talk target.
pub const T_TLK_IDEALYAW: u8 = 38;
/// FIdleSpeak.
pub const T_TLK_SPEAK: u8 = 39;
/// Walk (or run when far) to within `arg` units of the target entity (the leader).
pub const T_MOVE_TO_TARGET_RANGE: u8 = 40;
pub const T_FACE_TARGET: u8 = 41;
/// Play the activity `arg` once, facing the enemy.
pub const T_PLAY_SEQUENCE_FACE_ENEMY: u8 = 42;
/// A goal `arg` units behind the facing (the push's way).
pub const T_MOVE_AWAY_PATH: u8 = 43;
/// Walk toward the move-away goal until `arg` units from the stored position.
pub const T_WALK_PATH_FOR_UNITS: u8 = 44;
/// Face the player for at least `arg` tenths.
pub const T_FACE_PLAYER: u8 = 45;
/// StopFollowing and the "can't follow" line.
pub const T_CANT_FOLLOW: u8 = 46;
/// Play the activity `arg` once, facing the target entity (the leader).
pub const T_PLAY_SEQUENCE_FACE_TARGET: u8 = 47;
// ---- CScientist's tasks ----
/// Talk(2) and the heal line.
pub const T_SAY_HEAL: u8 = 48;
/// The needle in the player (ACT_MELEE_ATTACK1).
pub const T_HEAL: u8 = 49;
/// Scream (when it may speak).
pub const T_SCREAM: u8 = 50;
/// Scream `arg` tenths of the time.
pub const T_RANDOM_SCREAM: u8 = 51;
/// The fear line at the enemy.
pub const T_SAY_FEAR: u8 = 52;
/// Run the cover path with the scared run, screaming now and then.
pub const T_RUN_PATH_SCARED: u8 = 53;
/// Follow the leader to within `arg` units, scared (walk or run by distance, screaming).
pub const T_MOVE_TO_TARGET_RANGE_SCARED: u8 = 54;
/// Wait `arg` tenths of a second facing the enemy.
pub const T_WAIT_FACE_ENEMY: u8 = 55;
/// FIdleHello: greet the player the first time he is in view and in sight.
pub const T_TLK_HELLO: u8 = 56;
/// TASK_TLK_RESPOND: wait for the question to end, then answer it (IdleRespond).
pub const T_TLK_RESPOND: u8 = 57;
/// Opcodes from here on are the species' attacks, run by its task hook.
pub const T_SPECIES: u8 = 0x40;
pub const T_RANGE_ATTACK1: u8 = 0x40;
pub const T_RANGE_ATTACK2: u8 = 0x41;
pub const T_MELEE_ATTACK1: u8 = 0x42;
pub const T_MELEE_ATTACK2: u8 = 0x43;
/// The bullsquid's hop and turn toward the enemy (ACT_HOP).
pub const T_SQUID_HOPTURN: u8 = 0x44;

pub const SQUID_HOP_CLIP: u8 = 11;
// BSQUID_AE_HOP adds (0.625 * sv_gravity) * 0.5 units/s. Combat impulses
// use 64ths per tick at 20 Hz, positive up.
pub const SQUID_HOP: [i32; 3] = [0, 250 * 64 / 20, 0];

#[inline(always)]
pub fn squid_hop_due(clip: u8, ticks_left: u16) -> bool {
    // bullsquid.mdl "suprisedhop" has event 5 on frame 11 at 42 fps.
    // The first 10 Hz animation think to cross it is at 300 ms, six
    // ticks into the 20-tick activity. The deadline wraps with SIM_NOW.
    clip == SQUID_HOP_CLIP && ticks_left == 20 - 6
}
// ---- CHoundeye's tasks ----
/// The eye shuts and stays shut (blinking off); never completes.
pub const T_HOUND_CLOSE_EYE: u8 = 0x45;
/// Blinking back on (the eye opens).
pub const T_HOUND_OPEN_EYE: u8 = 0x46;
/// ACT_IDLE_ANGRY (madidle2) played through, turning to the enemy.
pub const T_HOUND_THREAT_DISPLAY: u8 = 0x47;
/// m_fAsleep set: it lies down and must stand before anything else.
pub const T_HOUND_FALL_ASLEEP: u8 = 0x48;
/// m_fAsleep cleared.
pub const T_HOUND_WAKE_UP: u8 = 0x49;
/// The jump back (ACT_LEAP, jumpback).
pub const T_HOUND_HOP_BACK: u8 = 0x4a;
/// The port's measured slide straight back from the enemy and its rest (the houndeye's
/// cover: OPEN.md).
pub const T_HOUND_SLIDE: u8 = 0x4b;

// ---- Schedule types (SCHED_*), the argument of SET_SCHEDULE and SET_FAIL_SCHEDULE ----
pub const SCHED_NONE: u8 = 0xff;
pub const SCHED_IDLE_STAND: u8 = 0;
pub const SCHED_WAKE_ANGRY: u8 = 1;
pub const SCHED_ALERT_FACE: u8 = 2;
pub const SCHED_ALERT_SMALL_FLINCH: u8 = 3;
pub const SCHED_ALERT_STAND: u8 = 4;
pub const SCHED_COMBAT_FACE: u8 = 5;
pub const SCHED_CHASE_ENEMY: u8 = 6;
pub const SCHED_CHASE_ENEMY_FAILED: u8 = 7;
pub const SCHED_SMALL_FLINCH: u8 = 8;
pub const SCHED_RANGE_ATTACK1: u8 = 9;
pub const SCHED_RANGE_ATTACK2: u8 = 10;
pub const SCHED_MELEE_ATTACK1: u8 = 11;
pub const SCHED_MELEE_ATTACK2: u8 = 12;
pub const SCHED_TAKE_COVER_FROM_ORIGIN: u8 = 13;
pub const SCHED_VICTORY_DANCE: u8 = 14;
pub const SCHED_FAIL: u8 = 15;
/// The pick GetSchedule makes when nothing fits ("No suitable combat schedule").
pub const SCHED_ERROR: u8 = 16;
pub const SCHED_SQUID_HURTHOP: u8 = 17;
pub const SCHED_SQUID_SEECRAB: u8 = 18;
pub const SCHED_TAKE_COVER_FROM_BEST_SOUND: u8 = 19;
pub const SCHED_TAKE_COVER_FROM_ENEMY: u8 = 20;
pub const SCHED_ARM_WEAPON: u8 = 21;
pub const SCHED_TARGET_FACE: u8 = 22;
pub const SCHED_TARGET_CHASE: u8 = 23;
pub const SCHED_MOVE_AWAY: u8 = 24;
pub const SCHED_MOVE_AWAY_FOLLOW: u8 = 25;
pub const SCHED_MOVE_AWAY_FAIL: u8 = 26;
pub const SCHED_CANT_FOLLOW: u8 = 27;
pub const SCHED_PANIC: u8 = 28;
pub const SCHED_TARGET_CHASE_SCARED: u8 = 29;
pub const SCHED_TARGET_FACE_SCARED: u8 = 30;
pub const SCHED_HIDE: u8 = 31;
pub const SCHED_STARTLE: u8 = 32;
pub const SCHED_FEAR: u8 = 33;
/// CScientist::GetSchedule's direct picks (slHeal, slScientistCover).
pub const SCHED_SCI_HEAL: u8 = 34;
pub const SCHED_SCI_COVER: u8 = 35;
pub const SCHED_HOUND_AGITATED: u8 = 36;
pub const SCHED_HOUND_HOP_RETREAT: u8 = 37;

pub type Task = [u8; 2];

#[derive(Clone, Copy)]
pub struct Schedule {
    pub tasks: &'static [Task],
    pub interrupts: u32,
    /// The sound kinds (senses::SND_*) Listen hears while it runs (iSoundMask).
    pub sounds: u8,
}

// ---- The tables (index = the `S_*` constant) ----
pub const S_FAIL: u8 = 0;
pub const S_IDLE_STAND: u8 = 1;
pub const S_ACTIVE_IDLE: u8 = 2;
pub const S_WAKE_ANGRY: u8 = 3;
pub const S_ALERT_FACE: u8 = 4;
pub const S_ALERT_SMALL_FLINCH: u8 = 5;
pub const S_ALERT_STAND: u8 = 6;
pub const S_COMBAT_FACE: u8 = 7;
pub const S_CHASE_ENEMY: u8 = 8;
pub const S_SMALL_FLINCH: u8 = 9;
pub const S_RANGE_ATTACK1: u8 = 10;
pub const S_RANGE_ATTACK2: u8 = 11;
pub const S_MELEE_ATTACK1: u8 = 12;
pub const S_MELEE_ATTACK2: u8 = 13;
pub const S_TAKE_COVER_FROM_ORIGIN: u8 = 14;
pub const S_VICTORY_DANCE: u8 = 15;
pub const S_ERROR: u8 = 16;
pub const S_HC_RANGE_ATTACK1: u8 = 17;
pub const S_HC_RANGE_ATTACK1_FAST: u8 = 18;
pub const S_SQUID_RANGE_ATTACK1: u8 = 19;
pub const S_SQUID_CHASE_ENEMY: u8 = 20;
pub const S_SQUID_HURTHOP: u8 = 21;
pub const S_SQUID_SEECRAB: u8 = 22;
pub const S_SLAVE_ATTACK1: u8 = 23;
pub const S_TAKE_COVER_FROM_BEST_SOUND: u8 = 24;
pub const S_TAKE_COVER_FROM_ENEMY: u8 = 25;
pub const S_CHASE_ENEMY_FAILED: u8 = 26;
pub const S_BA_FOLLOW: u8 = 27;
pub const S_BA_ENEMY_DRAW: u8 = 28;
pub const S_BA_FACE_TARGET: u8 = 29;
pub const S_IDLE_BA_STAND: u8 = 30;
pub const S_IDLE_STOP_SHOOTING: u8 = 31;
pub const S_MOVE_AWAY: u8 = 32;
pub const S_MOVE_AWAY_FAIL: u8 = 33;
pub const S_MOVE_AWAY_FOLLOW: u8 = 34;
pub const S_TLK_WATCH_CLIENT: u8 = 35;
pub const S_TLK_WATCH_CLIENT_STARE: u8 = 36;
pub const S_TLK_EYECONTACT: u8 = 37;
pub const S_IDLE_SPEAK_WAIT: u8 = 38;
pub const S_SCI_FOLLOW: u8 = 39;
pub const S_SCI_FOLLOW_SCARED: u8 = 40;
pub const S_SCI_FACE_TARGET_SCARED: u8 = 41;
pub const S_SCI_STOP_FOLLOWING: u8 = 42;
pub const S_SCI_HEAL: u8 = 43;
pub const S_SCI_FACE_TARGET: u8 = 44;
pub const S_SCI_PANIC: u8 = 45;
pub const S_IDLE_SCI_STAND: u8 = 46;
pub const S_SCI_COVER: u8 = 47;
pub const S_SCI_HIDE: u8 = 48;
pub const S_SCI_STARTLE: u8 = 49;
pub const S_SCI_FEAR: u8 = 50;
/// The crouchstand transition out of a crouch (no SDK table: the studio transition).
pub const S_SCI_STAND: u8 = 51;
pub const S_HOUND_RANGE_ATTACK: u8 = 52;
pub const S_HOUND_SLEEP: u8 = 53;
pub const S_HOUND_WAKE_LAZY: u8 = 54;
pub const S_HOUND_WAKE_URGENT: u8 = 55;
pub const S_HOUND_AGITATED: u8 = 56;
pub const S_HOUND_HOP_RETREAT: u8 = 57;
pub const S_HOUND_COMBAT_FAIL_PVS: u8 = 58;
pub const S_HOUND_COMBAT_FAIL_NO_PVS: u8 = 59;
/// The houndeye's cover (the port's slide: OPEN.md), no SDK table.
pub const S_HOUND_COVER: u8 = 60;
/// slIdleHello: four tries at the greeting, each with eye contact and half a second.
pub const S_IDLE_HELLO: u8 = 61;
/// slIdleSpeak: a question or remark, then eye contact.
pub const S_IDLE_SPEAK: u8 = 62;
/// slIdleResponse: stop, listen to the question with eye contact, answer, and face the asker.
pub const S_IDLE_RESPONSE: u8 = 63;

const IDLE_BREAK: u32 = C_NEW_ENEMY
    | C_SEE_FEAR
    | C_LIGHT_DAMAGE
    | C_HEAVY_DAMAGE
    | C_HEAR_SOUND
    | C_SMELL_FOOD
    | C_SMELL
    | C_PROVOKED;
const ATTACK_BREAK: u32 =
    C_NEW_ENEMY | C_ENEMY_DEAD | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_ENEMY_OCCLUDED;
/// The talk monsters' idle watch schedules' mask.
const WATCH_BREAK: u32 = C_NEW_ENEMY
    | C_LIGHT_DAMAGE
    | C_HEAVY_DAMAGE
    | C_HEAR_SOUND
    | C_SMELL
    | C_CLIENT_PUSH
    | C_CLIENT_UNSEEN
    | C_PROVOKED;
/// The sounds a talk monster's idle schedules hear ("change these, and you'll break the
/// talking code").
const TALK_SOUNDS: u8 = SND_COMBAT | SND_DANGER | SND_MEAT | SND_CARCASS | SND_GARBAGE;
const TALK_BREAK: u32 = C_NEW_ENEMY | C_CLIENT_PUSH | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE;

pub static SCHEDULES: [Schedule; 64] = [
    // slFail
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT, 20],
            [T_WAIT_PVS, 0],
        ],
        interrupts: C_CAN_ATTACK,
        sounds: 0,
    },
    // slIdleStand: repicked every five seconds.
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_SET_ACTIVITY, ACT_IDLE], [T_WAIT, 50]],
        interrupts: IDLE_BREAK,
        sounds: SND_COMBAT
            | SND_WORLD
            | SND_PLAYER
            | SND_DANGER
            | SND_MEAT
            | SND_CARCASS
            | SND_GARBAGE,
    },
    // slActiveIdle
    Schedule {
        tasks: &[
            [T_FIND_HINTNODE, 0],
            [T_GET_PATH_TO_HINTNODE, 0],
            [T_STORE_LASTPOSITION, 0],
            [T_WALK_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_FACE_HINTNODE, 0],
            [T_PLAY_ACTIVE_IDLE, 0],
            [T_GET_PATH_TO_LASTPOSITION, 0],
            [T_WALK_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_CLEAR_LASTPOSITION, 0],
            [T_CLEAR_HINTNODE, 0],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_PROVOKED | C_HEAR_SOUND,
        sounds: SND_COMBAT | SND_WORLD | SND_PLAYER | SND_DANGER,
    },
    // slWakeAngry
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_SOUND_WAKE, 0],
            [T_FACE_IDEAL, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slAlertFace
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_FACE_IDEAL, 0],
        ],
        interrupts: C_NEW_ENEMY | C_SEE_FEAR | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_PROVOKED,
        sounds: 0,
    },
    // slAlertSmallFlinch
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_REMEMBER, MEM_FLINCHED],
            [T_SMALL_FLINCH, 0],
            [T_SET_SCHEDULE, SCHED_ALERT_FACE],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slAlertStand
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT, 200],
            [T_SUGGEST_STATE, ST_IDLE],
        ],
        interrupts: IDLE_BREAK | C_SEE_ENEMY,
        sounds: SND_COMBAT
            | SND_WORLD
            | SND_PLAYER
            | SND_DANGER
            | SND_MEAT
            | SND_CARCASS
            | SND_GARBAGE,
    },
    // slCombatFace
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_FACE_ENEMY, 0],
        ],
        interrupts: C_CAN_ATTACK | C_NEW_ENEMY | C_ENEMY_DEAD,
        sounds: 0,
    },
    // slChaseEnemy
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_CHASE_ENEMY_FAILED],
            [T_GET_PATH_TO_ENEMY, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
        ],
        interrupts: C_NEW_ENEMY | C_CAN_ATTACK | C_TASK_FAILED | C_HEAR_SOUND,
        sounds: SND_DANGER,
    },
    // slSmallFlinch
    Schedule {
        tasks: &[
            [T_REMEMBER, MEM_FLINCHED],
            [T_STOP_MOVING, 0],
            [T_SMALL_FLINCH, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slRangeAttack1
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_ENEMY, 0], [T_RANGE_ATTACK1, 0]],
        interrupts: ATTACK_BREAK | C_NO_AMMO_LOADED | C_HEAR_SOUND,
        sounds: SND_DANGER,
    },
    // slRangeAttack2
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_ENEMY, 0], [T_RANGE_ATTACK2, 0]],
        interrupts: ATTACK_BREAK | C_HEAR_SOUND,
        sounds: SND_DANGER,
    },
    // slPrimaryMeleeAttack
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_ENEMY, 0], [T_MELEE_ATTACK1, 0]],
        interrupts: ATTACK_BREAK,
        sounds: 0,
    },
    // slSecondaryMeleeAttack
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_ENEMY, 0], [T_MELEE_ATTACK2, 0]],
        interrupts: ATTACK_BREAK,
        sounds: 0,
    },
    // slTakeCoverFromOrigin
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FIND_COVER_FROM_ORIGIN, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_REMEMBER, MEM_INCOVER],
            [T_TURN_LEFT, 179],
        ],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // slVictoryDance
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_PLAY_SEQUENCE, ACT_VICTORY_DANCE],
            [T_WAIT, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slError
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_WAIT_INDEFINITE, 0]],
        interrupts: 0,
        sounds: 0,
    },
    // slHCRangeAttack1: the leap, then a moment facing the enemy and up to 0.5 s of waiting.
    // This wait is all that spaces a headcrab's leaps: CHeadCrab::CheckRangeAttack1 has no
    // cooldown (the m_flNextAttack its jump event sets is never read for a crab).
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_IDEAL, 0],
            [T_RANGE_ATTACK1, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_FACE_IDEAL, 0],
            [T_WAIT_RANDOM, 5],
        ],
        interrupts: C_ENEMY_OCCLUDED | C_NO_AMMO_LOADED,
        sounds: 0,
    },
    // slHCRangeAttack1Fast
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_IDEAL, 0],
            [T_RANGE_ATTACK1, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
        ],
        interrupts: C_ENEMY_OCCLUDED | C_NO_AMMO_LOADED,
        sounds: 0,
    },
    // slSquidRangeAttack1: the spit.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_IDEAL, 0],
            [T_RANGE_ATTACK1, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
        ],
        interrupts: C_NEW_ENEMY
            | C_ENEMY_DEAD
            | C_HEAVY_DAMAGE
            | C_ENEMY_OCCLUDED
            | C_NO_AMMO_LOADED,
        sounds: 0,
    },
    // slSquidChaseEnemy: a failed chase spits instead (its fail schedule).
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_RANGE_ATTACK1],
            [T_GET_PATH_TO_ENEMY, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
        ],
        interrupts: C_NEW_ENEMY
            | C_ENEMY_DEAD
            | C_SMELL_FOOD
            | C_CAN_RANGE_ATTACK1
            | C_CAN_MELEE_ATTACK1
            | C_CAN_MELEE_ATTACK2
            | C_TASK_FAILED
            | C_HEAR_SOUND,
        sounds: SND_DANGER | SND_MEAT,
    },
    // slSquidHurtHop
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SOUND_WAKE, 0],
            [T_SQUID_HOPTURN, 0],
            [T_FACE_ENEMY, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slSquidSeeCrab: the once-a-life dance at the sight of a headcrab.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SOUND_WAKE, 0],
            [T_PLAY_SEQUENCE, ACT_EXCITED],
            [T_FACE_ENEMY, 0],
        ],
        interrupts: C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
    // slSlaveAttack1: the zap.
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_IDEAL, 0], [T_RANGE_ATTACK1, 0]],
        interrupts: C_CAN_MELEE_ATTACK1 | C_HEAR_SOUND | C_HEAVY_DAMAGE,
        sounds: SND_DANGER,
    },
    // slTakeCoverFromBestSound
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FIND_COVER_FROM_BEST_SOUND, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_REMEMBER, MEM_INCOVER],
            [T_TURN_LEFT, 179],
        ],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // slTakeCoverFromEnemy
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_WAIT, 2],
            [T_FIND_COVER_FROM_ENEMY, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_REMEMBER, MEM_INCOVER],
            [T_FACE_ENEMY, 0],
            [T_WAIT, 10],
        ],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // slChaseEnemyFailed (CSquadMonster's chase failure)
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_WAIT, 2],
            [T_FIND_COVER_FROM_ENEMY, 0],
            [T_RUN_PATH, 0],
            [T_WAIT_FOR_MOVEMENT, 0],
            [T_REMEMBER, MEM_INCOVER],
            [T_FACE_ENEMY, 0],
            [T_WAIT, 10],
        ],
        interrupts: C_NEW_ENEMY | C_CAN_ATTACK | C_HEAR_SOUND,
        sounds: SND_DANGER,
    },
    // slBaFollow: close to 128 units of the leader, then face him.
    Schedule {
        tasks: &[
            [T_MOVE_TO_TARGET_RANGE, 128],
            [T_SET_SCHEDULE, SCHED_TARGET_FACE],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_HEAR_SOUND | C_PROVOKED,
        sounds: SND_DANGER,
    },
    // slBarneyEnemyDraw
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_ENEMY, 0],
            [T_PLAY_SEQUENCE_FACE_ENEMY, ACT_ARM],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slBaFaceTarget: face the leader, then follow him.
    Schedule {
        tasks: &[
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_FACE_TARGET, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_SET_SCHEDULE, SCHED_TARGET_CHASE],
        ],
        interrupts: C_CLIENT_PUSH
            | C_NEW_ENEMY
            | C_LIGHT_DAMAGE
            | C_HEAVY_DAMAGE
            | C_HEAR_SOUND
            | C_PROVOKED,
        sounds: SND_DANGER,
    },
    // slIdleBaStand: repicked every two seconds.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT, 20],
            [T_TLK_HEADRESET, 0],
        ],
        interrupts: C_NEW_ENEMY
            | C_LIGHT_DAMAGE
            | C_HEAVY_DAMAGE
            | C_HEAR_SOUND
            | C_SMELL
            | C_PROVOKED,
        sounds: TALK_SOUNDS,
    },
    // slIdleStopShooting: a friend the player hurt asks him to stop.
    Schedule {
        tasks: &[[T_TLK_STOPSHOOTING, 0]],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_HEAR_SOUND,
        sounds: 0,
    },
    // slMoveAway
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_MOVE_AWAY_FAIL],
            [T_STORE_LASTPOSITION, 0],
            [T_MOVE_AWAY_PATH, 100],
            [T_WALK_PATH_FOR_UNITS, 100],
            [T_STOP_MOVING, 0],
            [T_FACE_PLAYER, 5],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slMoveAwayFail
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_PLAYER, 5]],
        interrupts: 0,
        sounds: 0,
    },
    // slMoveAwayFollow
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_TARGET_FACE],
            [T_STORE_LASTPOSITION, 0],
            [T_MOVE_AWAY_PATH, 100],
            [T_WALK_PATH_FOR_UNITS, 100],
            [T_STOP_MOVING, 0],
            [T_SET_SCHEDULE, SCHED_TARGET_FACE],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slTlkIdleWatchClient
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_TLK_LOOK_AT_CLIENT, 60],
        ],
        interrupts: WATCH_BREAK,
        sounds: TALK_SOUNDS,
    },
    // slTlkIdleWatchClient's stare: the player close and looking back.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_TLK_CLIENT_STARE, 60],
            [T_TLK_STARE, 0],
            [T_TLK_IDEALYAW, 0],
            [T_FACE_IDEAL, 0],
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_EYECONTACT, 0],
        ],
        interrupts: WATCH_BREAK,
        sounds: TALK_SOUNDS,
    },
    // slTlkIdleEyecontact
    Schedule {
        tasks: &[
            [T_TLK_IDEALYAW, 0],
            [T_FACE_IDEAL, 0],
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_EYECONTACT, 0],
        ],
        interrupts: TALK_BREAK,
        sounds: 0,
    },
    // slIdleSpeakWait
    Schedule {
        tasks: &[
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_SPEAK, 0],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT, 20],
        ],
        interrupts: TALK_BREAK,
        sounds: 0,
    },
    // slFollow (scientist): a failed follow gives up following.
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_CANT_FOLLOW],
            [T_MOVE_TO_TARGET_RANGE, 128],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_HEAR_SOUND,
        sounds: SND_COMBAT | SND_DANGER,
    },
    // slFollowScared
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_TARGET_CHASE],
            [T_MOVE_TO_TARGET_RANGE_SCARED, 128],
        ],
        interrupts: C_NEW_ENEMY | C_HEAR_SOUND | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: SND_DANGER,
    },
    // slFaceTargetScared
    Schedule {
        tasks: &[
            [T_FACE_TARGET, 0],
            [T_SET_ACTIVITY, ACT_CROUCHIDLE],
            [T_SET_SCHEDULE, SCHED_TARGET_CHASE_SCARED],
        ],
        interrupts: C_HEAR_SOUND | C_NEW_ENEMY,
        sounds: SND_DANGER,
    },
    // slStopFollowing
    Schedule {
        tasks: &[[T_CANT_FOLLOW, 0]],
        interrupts: 0,
        sounds: 0,
    },
    // slHeal: uninterruptible ("or he'll end up running around with a needle").
    Schedule {
        tasks: &[
            [T_MOVE_TO_TARGET_RANGE, 50],
            [T_SET_FAIL_SCHEDULE, SCHED_TARGET_CHASE],
            [T_FACE_IDEAL, 0],
            [T_SAY_HEAL, 0],
            [T_PLAY_SEQUENCE_FACE_TARGET, ACT_ARM],
            [T_HEAL, 0],
            [T_PLAY_SEQUENCE_FACE_TARGET, ACT_DISARM],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slFaceTarget (scientist)
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_TARGET, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_SET_SCHEDULE, SCHED_TARGET_CHASE],
        ],
        interrupts: C_CLIENT_PUSH | C_NEW_ENEMY | C_HEAR_SOUND,
        sounds: SND_COMBAT | SND_DANGER,
    },
    // slSciPanic
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_ENEMY, 0],
            [T_SCREAM, 0],
            [T_PLAY_SEQUENCE_FACE_ENEMY, ACT_EXCITED],
            [T_SET_ACTIVITY, ACT_IDLE],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slIdleSciStand
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT, 20],
            [T_TLK_HEADRESET, 0],
        ],
        interrupts: C_NEW_ENEMY
            | C_LIGHT_DAMAGE
            | C_HEAVY_DAMAGE
            | C_HEAR_SOUND
            | C_SMELL
            | C_CLIENT_PUSH
            | C_PROVOKED,
        sounds: TALK_SOUNDS,
    },
    // slScientistCover: a failed cover search panics.
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_PANIC],
            [T_STOP_MOVING, 0],
            [T_FIND_COVER_FROM_ENEMY, 0],
            [T_RUN_PATH_SCARED, 0],
            [T_TURN_LEFT, 179],
            [T_SET_SCHEDULE, SCHED_HIDE],
        ],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // slScientistHide
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_PANIC],
            [T_STOP_MOVING, 0],
            [T_PLAY_SEQUENCE, ACT_CROUCH],
            [T_SET_ACTIVITY, ACT_CROUCHIDLE],
            [T_WAIT_RANDOM, 100],
        ],
        interrupts: C_NEW_ENEMY | C_HEAR_SOUND | C_SEE_ENEMY,
        sounds: SND_DANGER,
    },
    // slScientistStartle
    Schedule {
        tasks: &[
            [T_SET_FAIL_SCHEDULE, SCHED_PANIC],
            [T_RANDOM_SCREAM, 3],
            [T_STOP_MOVING, 0],
            [T_PLAY_SEQUENCE_FACE_ENEMY, ACT_CROUCH],
            [T_RANDOM_SCREAM, 1],
            [T_PLAY_SEQUENCE_FACE_ENEMY, ACT_CROUCHIDLE],
            [T_WAIT_RANDOM, 10],
        ],
        interrupts: C_NEW_ENEMY | C_SEE_ENEMY,
        sounds: 0,
    },
    // slFear
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_FACE_ENEMY, 0], [T_SAY_FEAR, 0]],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // The crouchstand on the way out of a crouch.
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_PLAY_SEQUENCE, ACT_STAND]],
        interrupts: 0,
        sounds: 0,
    },
    // slHoundRangeAttack (the first: the blast, then the threat display)
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_FACE_IDEAL, 0],
            [T_RANGE_ATTACK1, 0],
            [T_SET_SCHEDULE, SCHED_HOUND_AGITATED],
        ],
        interrupts: C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
    // slHoundSleep: lie down, shut the eye after up to 2.5 s.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT_RANDOM, 50],
            [T_PLAY_SEQUENCE, ACT_CROUCH],
            [T_SET_ACTIVITY, ACT_CROUCHIDLE],
            [T_HOUND_FALL_ASLEEP, 0],
            [T_WAIT_RANDOM, 25],
            [T_HOUND_CLOSE_EYE, 0],
        ],
        interrupts: C_HEAR_SOUND | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE | C_NEW_ENEMY,
        sounds: SND_COMBAT | SND_PLAYER | SND_WORLD,
    },
    // slHoundWakeLazy
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_HOUND_OPEN_EYE, 0],
            [T_WAIT_RANDOM, 25],
            [T_PLAY_SEQUENCE, ACT_STAND],
            [T_HOUND_WAKE_UP, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slHoundWakeUrgent
    Schedule {
        tasks: &[
            [T_HOUND_OPEN_EYE, 0],
            [T_PLAY_SEQUENCE, ACT_HOP],
            [T_FACE_IDEAL, 0],
            [T_HOUND_WAKE_UP, 0],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slHoundAgitated
    Schedule {
        tasks: &[[T_STOP_MOVING, 0], [T_HOUND_THREAT_DISPLAY, 0]],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
    // slHoundHopRetreat
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_HOUND_HOP_BACK, 0],
            [T_SET_SCHEDULE, SCHED_TAKE_COVER_FROM_ENEMY],
        ],
        interrupts: 0,
        sounds: 0,
    },
    // slHoundCombatFailPVS
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_HOUND_THREAT_DISPLAY, 0],
            [T_WAIT_FACE_ENEMY, 10],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
    // slHoundCombatFailNoPVS
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_HOUND_THREAT_DISPLAY, 0],
            [T_WAIT_FACE_ENEMY, 20],
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT_PVS, 0],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
    // The houndeye's cover: the port's slide back and rest, with slTakeCoverFromEnemy's mask.
    Schedule {
        tasks: &[
            [T_STOP_MOVING, 0],
            [T_HOUND_SLIDE, 0],
            [T_REMEMBER, MEM_INCOVER],
        ],
        interrupts: C_NEW_ENEMY,
        sounds: 0,
    },
    // slIdleHello
    Schedule {
        tasks: &[
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_HELLO, 0],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT, 5],
            [T_TLK_HELLO, 0],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT, 5],
            [T_TLK_HELLO, 0],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT, 5],
            [T_TLK_HELLO, 0],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT, 5],
        ],
        interrupts: C_NEW_ENEMY
            | C_CLIENT_PUSH
            | C_LIGHT_DAMAGE
            | C_HEAVY_DAMAGE
            | C_HEAR_SOUND
            | C_PROVOKED,
        sounds: SND_COMBAT,
    },
    // slIdleSpeak
    Schedule {
        tasks: &[
            [T_TLK_SPEAK, 0],
            [T_TLK_IDEALYAW, 0],
            [T_FACE_IDEAL, 0],
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_EYECONTACT, 0],
            [T_WAIT_RANDOM, 5],
        ],
        interrupts: TALK_BREAK,
        sounds: 0,
    },
    // slIdleResponse
    Schedule {
        tasks: &[
            [T_SET_ACTIVITY, ACT_IDLE],
            [T_WAIT, 5],
            [T_TLK_EYECONTACT, 0],
            [T_TLK_RESPOND, 0],
            [T_TLK_IDEALYAW, 0],
            [T_FACE_IDEAL, 0],
            [T_SET_ACTIVITY, ACT_SIGNAL3],
            [T_TLK_EYECONTACT, 0],
        ],
        interrupts: C_NEW_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE,
        sounds: 0,
    },
];

/// A species on the engine: what its own GetScheduleOfType changes and what its model has.
pub struct Species {
    /// (schedule type, table) pairs that replace CBaseMonster::GetScheduleOfType's pick.
    pub overrides: &'static [(u8, u8)],
    /// The model has ACT_VICTORY_DANCE.
    pub victory_dance: bool,
    /// FCanActiveIdle (CBaseMonster's says no).
    pub active_idle: bool,
    /// SCHED_FAIL runs the fast leap while it has an enemy (CBabyCrab).
    pub fail_leaps: bool,
    /// SCHED_FAIL claws when it can (CISlave).
    pub fail_melee: bool,
}

/// monster_zombie: CBaseMonster's schedules throughout.
pub static ZOMBIE: Species = Species {
    overrides: &[],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: false,
};

/// monster_headcrab: CHeadCrab::GetScheduleOfType's leap.
pub static HEADCRAB: Species = Species {
    overrides: &[(SCHED_RANGE_ATTACK1, S_HC_RANGE_ATTACK1)],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: false,
};

/// monster_babycrab: CBabyCrab::GetScheduleOfType, the fast leap, also on a failure.
pub static BABYCRAB: Species = Species {
    overrides: &[(SCHED_RANGE_ATTACK1, S_HC_RANGE_ATTACK1_FAST)],
    victory_dance: false,
    active_idle: false,
    fail_leaps: true,
    fail_melee: false,
};

/// monster_bullchicken: CBullsquid::GetScheduleOfType (the meals and the wallow stay in
/// squid_meal: the port keeps no garbage scent, and its meal runs outside the tables).
pub static BULLSQUID: Species = Species {
    overrides: &[
        (SCHED_RANGE_ATTACK1, S_SQUID_RANGE_ATTACK1),
        (SCHED_CHASE_ENEMY, S_SQUID_CHASE_ENEMY),
        (SCHED_SQUID_HURTHOP, S_SQUID_HURTHOP),
        (SCHED_SQUID_SEECRAB, S_SQUID_SEECRAB),
    ],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: false,
};

/// CBaseMonster::CheckEnemy uses the closest of the enemy's origin, head
/// and feet. The facing check in CheckAttacks remains horizontal.
#[inline(always)]
pub fn attack_distance2(flat2: i32, dy: i32, half_height: i32) -> i32 {
    let height = dy.abs();
    let nearest = height.min((height - half_height).abs());
    flat2 + nearest * nearest
}

/// CheckAttacks can set both spit and melee bits in the overlap.
/// GetSchedule prefers a ready spit.
#[inline(always)]
pub fn squid_attack_conditions(
    flat2: i32,
    dy: i32,
    half_height: i32,
    dot: i32,
    running: bool,
    ready: bool,
    lethal_whip: bool,
) -> u32 {
    let height = dy.abs();
    if height > 256 || flat2 > 784 * 784 {
        return 0;
    }
    let d2 = attack_distance2(flat2, dy, half_height);
    let mut flags = 0;
    if ready && dot >= 2048 && d2 > 64 * 64 && d2 <= 784 * 784 && !(running && d2 >= 512 * 512) {
        flags |= C_CAN_RANGE_ATTACK1;
    }
    if dot >= 2868 && d2 <= 85 * 85 {
        flags |= if lethal_whip {
            C_CAN_MELEE_ATTACK1
        } else {
            C_CAN_MELEE_ATTACK2
        };
    }
    flags
}

/// CBullsquid::GetSchedule: a hurt alert squid hops round; in combat a first sight of a
/// headcrab (`sees_crab`: a new hated enemy and the dance not yet done) makes it dance, and
/// it spits, whips, bites or chases, never flinching. Everything else is CBaseMonster's.
#[cfg_attr(target_arch = "mips", link_section = ".text.kit.squid.squid_schedule")]
pub fn squid_schedule(state: u8, conds: u32, mem: u8, ahead: bool, sees_crab: bool) -> u8 {
    let has = |c: u32| conds & c != 0;
    match state {
        ST_ALERT if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) => SCHED_SQUID_HURTHOP,
        ST_COMBAT if !has(C_ENEMY_DEAD) => {
            if has(C_NEW_ENEMY) {
                if sees_crab {
                    SCHED_SQUID_SEECRAB
                } else {
                    SCHED_WAKE_ANGRY
                }
            } else if has(C_CAN_RANGE_ATTACK1) {
                SCHED_RANGE_ATTACK1
            } else if has(C_CAN_MELEE_ATTACK1) {
                SCHED_MELEE_ATTACK1
            } else if has(C_CAN_MELEE_ATTACK2) {
                SCHED_MELEE_ATTACK2
            } else {
                SCHED_CHASE_ENEMY
            }
        }
        _ => get_schedule(&BULLSQUID, state, conds, mem, ahead),
    }
}

/// PROP_AI_TIMER stores the sequence clock, separately from m_flNextAttack.
/// The high bit distinguishes attack1 from zapattack1 while attacking.
pub const SLAVE_MELEE: u8 = 128;
pub const SLAVE_CLAW_TICKS: u8 = 30;

/// Both supplied versions of islave.mdl have zapattack1 at 15 fps,
/// a frame-zero power-up (1.5 rate on Hard), shot at 24 and clear at 29.
/// Match the cooker's event_ticks rounding to 0.1 s thinks. The shot
/// runs on the first task update after its event tick. The last beam
/// pose is the tick before the clear event takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlaveZap {
    pub duration: u8,
    pub shoot: u8,
    pub last_beam: u8,
}

const fn zap_ticks(frame: u16, fps_twice: u16) -> u8 {
    (2 * ((frame * 20 + fps_twice - 1) / fps_twice)) as u8
}

const fn zap_sequence(fps_twice: u16) -> SlaveZap {
    SlaveZap {
        duration: zap_ticks(34, fps_twice),
        shoot: 1 + zap_ticks(24, fps_twice),
        last_beam: zap_ticks(29, fps_twice),
    }
}

#[inline(always)]
pub fn slave_zap(hard: bool) -> SlaveZap {
    const ORDINARY: SlaveZap = zap_sequence(30);
    const HARD: SlaveZap = zap_sequence(45);
    if hard {
        HARD
    } else {
        ORDINARY
    }
}

/// Read the same attack clock in the renderer as the schedule updates.
/// A hit flash can temporarily cover a pose without restarting the clip.
#[inline(always)]
pub fn slave_attack_pose(timer: u8, hard: bool) -> (u8, u8) {
    let total = if timer & SLAVE_MELEE != 0 {
        SLAVE_CLAW_TICKS
    } else {
        slave_zap(hard).duration
    };
    (total, total.saturating_sub(timer & !SLAVE_MELEE))
}

/// CISlave inherits CBaseMonster's first melee and ranged tests. A charge
/// or its recovery prevents another zap, never a claw interruption.
/// CheckEnemy measures the nearest of origin, head and feet. CheckAttacks
/// projects the enemy onto the horizontal plane before the turn.
#[inline(always)]
pub fn slave_attack_conditions(
    dx: i32,
    dz: i32,
    dy: i32,
    half_height: i32,
    yaw: u16,
    grounded: bool,
    zap_ready: bool,
) -> u32 {
    let flat = dx * dx + dz * dz;
    if flat == 0 || flat > 784 * 784 {
        return 0;
    }
    let d2 = attack_distance2(flat, dy, half_height);
    let fx = psx_math::sincos::sin_q12(yaw);
    let fz = psx_math::sincos::sin_q12((yaw + 1024) & 4095);
    let projection = dx * fx + dz * fz;
    // A Q5 root keeps 784 units in range and the facing tests fractional.
    let length = psx_math::int32::isqrt_i32(flat << 10);
    if d2 <= 64 * 64 {
        if grounded && projection * 10 >= length * (7 * 128) {
            return C_CAN_MELEE_ATTACK1;
        }
    } else if zap_ready && d2 <= 784 * 784 && projection >= length * 64 {
        return C_CAN_RANGE_ATTACK1;
    }
    0
}

/// monster_alien_slave: CISlave::GetScheduleOfType (the zap for both range attacks, a failed
/// task claws when it can) over CSquadMonster's chase failure.
pub static SLAVE: Species = Species {
    overrides: &[
        (SCHED_RANGE_ATTACK1, S_SLAVE_ATTACK1),
        (SCHED_RANGE_ATTACK2, S_SLAVE_ATTACK1),
        (SCHED_CHASE_ENEMY_FAILED, S_CHASE_ENEMY_FAILED),
    ],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: true,
};

/// Rotate `cur` toward `target` by at most `rate` (12-bit units), the short way.
pub(crate) fn turn_toward(cur: u16, target: u16, rate: u16) -> u16 {
    let diff = (target.wrapping_sub(cur) & 0xFFF) as i32;
    let signed = if diff > 2048 { diff - 4096 } else { diff };
    let step = signed.clamp(-(rate as i32), rate as i32);
    ((cur as i32 + step) & 0xFFF) as u16
}

/// CBaseMonster::GetIdealState keeps the best sound's origin as an ideal
/// yaw. A higher priority interrupt must not redirect a turn to the player.
pub fn slave_alert_goal(
    table: u8,
    has_enemy: bool,
    flags: u32,
    kind: u8,
    pos: [i32; 3],
    source: [i32; 3],
) -> Option<u16> {
    if table != S_ALERT_FACE
        || has_enemy
        || flags & C_HEAR_SOUND == 0
        || kind != SND_PLAYER
        || flags & (C_NEW_ENEMY | C_SEE_ENEMY | C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) != 0
    {
        return None;
    }
    let dx = source[0] - pos[0];
    let dz = source[2] - pos[2];
    if dx == 0 && dz == 0 {
        None
    } else {
        Some(psx_math::atan2_q12(dx, dz))
    }
}

/// CISlave::SetYawSpeed at ACT_IDLE is 50. ChangeYaw doubles it at
/// 20 ticks per second, giving 5 degrees per tick (57 of 4096).
pub fn slave_alert_turn(yaw: u16, goal: u16) -> u16 {
    turn_toward(yaw, goal, 57)
}

/// CISlave::GetSchedule: a danger sound sends it to cover from the sound in any state; in
/// combat, under 20 health (`weak`) and out of claw reach, a hit or an enemy that sees it
/// facing it (`faced`) sends it to cover from the enemy. Else CBaseMonster's.
pub fn slave_schedule(
    state: u8,
    conds: u32,
    mem: u8,
    ahead: bool,
    danger: bool,
    weak: bool,
    faced: bool,
) -> u8 {
    let has = |c: u32| conds & c != 0;
    if has(C_HEAR_SOUND) && danger {
        return SCHED_TAKE_COVER_FROM_BEST_SOUND;
    }
    if state == ST_COMBAT && !has(C_ENEMY_DEAD) && weak && !has(C_CAN_MELEE_ATTACK1) {
        if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) || (has(C_SEE_ENEMY) && faced) {
            return SCHED_TAKE_COVER_FROM_ENEMY;
        }
    }
    get_schedule(&SLAVE, state, conds, mem, ahead)
}

pub const HOUND_RADIUS: i32 = 384;

/// CHoundeye::CheckRangeAttack1 checks the closest of origin, head
/// and feet at half the blast radius. Only the facing dot is planar.
#[inline(always)]
pub fn hound_can_blast(dx: i32, dz: i32, dy: i32, half_height: i32, yaw: u16) -> bool {
    const REACH: i32 = HOUND_RADIUS / 2;
    let flat = dx * dx + dz * dz;
    if flat == 0 || attack_distance2(flat, dy, half_height) > REACH * REACH {
        return false;
    }
    let fx = psx_math::sincos::sin_q12(yaw);
    let fz = psx_math::sincos::sin_q12((yaw + 1024) & 4095);
    let length_q6 = psx_math::int32::isqrt_i32(flat << 12);
    // Forward projection >= 0.3 times the horizontal distance.
    (dx * fx + dz * fz) * 10 >= length_q6 * (3 * 64)
}

/// Keep the 1.1 bonus per other member through distance falloff. The
/// truncated Q6 root can overestimate damage by at most one point even
/// at the largest packed skill. Check its exact squared cutoff.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".text.kit.hound.hound_damage")]
pub fn hound_damage(base: u8, pack: i32, distance2: i32) -> u8 {
    if distance2 < 0 || distance2 >= HOUND_RADIUS * HOUND_RADIUS {
        return 0;
    }
    let tenths = base as i32 * (10 + 11 * (pack - 1));
    let remaining = HOUND_RADIUS * 64 - psx_math::int32::isqrt_i32(distance2 << 12);
    let whole = tenths * remaining / (10 * HOUND_RADIUS * 64);
    let cutoff = (HOUND_RADIUS * (tenths - whole * 10)) as u32;
    let over = psx_math::WideU::mul(distance2 as u32, (tenths * tenths) as u32)
        > psx_math::WideU::mul(cutoff, cutoff);
    (whole - over as i32).min(255) as u8
}

/// A leader may have four members, but the original only specifies
/// distinct colours for sizes 2–4 and uses the solo colour otherwise.
#[inline(always)]
pub const fn hound_colour(pack: i32) -> u8 {
    match pack {
        2..=4 => (pack - 1) as u8,
        _ => 0,
    }
}

/// monster_houndeye: CHoundeye::GetScheduleOfType's fixed picks over CSquadMonster's chase
/// failure (the sleep, the wakes and the failures in combat: `hound_schedule_of_type`). Its
/// FCanActiveIdle says yes (no squad member holds a hint node: none ever does).
pub static HOUNDEYE: Species = Species {
    overrides: &[
        (SCHED_RANGE_ATTACK1, S_HOUND_RANGE_ATTACK),
        (SCHED_HOUND_AGITATED, S_HOUND_AGITATED),
        (SCHED_HOUND_HOP_RETREAT, S_HOUND_HOP_RETREAT),
        (SCHED_TAKE_COVER_FROM_ENEMY, S_HOUND_COVER),
        (SCHED_CHASE_ENEMY_FAILED, S_CHASE_ENEMY_FAILED),
    ],
    victory_dance: false,
    active_idle: true,
    fail_leaps: false,
    fail_melee: false,
};

/// CHoundeye::GetSchedule: in combat a hit sends it hopping back (`hop`: 40% of the time
/// with 128 units clear behind it) or to cover; a blast it can make takes an attack slot of
/// its squad (`slot`: OccupySlot(bits_SLOTS_HOUND_ATTACK)), else it grows agitated. Else
/// CSquadMonster's (CBaseMonster's).
#[cfg_attr(target_arch = "mips", link_section = ".text.kit.hound.hound_schedule")]
pub fn hound_schedule(state: u8, conds: u32, mem: u8, ahead: bool, hop: bool, slot: bool) -> u8 {
    let has = |c: u32| conds & c != 0;
    if state == ST_COMBAT && !has(C_ENEMY_DEAD) {
        if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) {
            return if hop {
                SCHED_HOUND_HOP_RETREAT
            } else {
                SCHED_TAKE_COVER_FROM_ENEMY
            };
        }
        if has(C_CAN_RANGE_ATTACK1) {
            return if slot {
                SCHED_RANGE_ATTACK1
            } else {
                SCHED_HOUND_AGITATED
            };
        }
    }
    get_schedule(&HOUNDEYE, state, conds, mem, ahead)
}

/// What CHoundeye::GetScheduleOfType knows beyond the type and the conditions.
#[derive(Clone, Copy)]
pub struct HoundView {
    /// m_fAsleep.
    pub asleep: bool,
    /// The best sound heard is at least HOUNDEYE_SOUND_STARTLE_VOLUME loud where it lies.
    pub loud: bool,
    /// In a squad, not its leader, and the 1 in 30 roll came up.
    pub may_sleep: bool,
    pub combat: bool,
    /// A player in its PVS (FIND_CLIENT_IN_PVS).
    pub client_in_pvs: bool,
}

/// CHoundeye::GetScheduleOfType: a sleeping houndeye wakes first (in a hurry at a loud
/// sound or a new enemy); an idle stand may become a sleep; a failure in combat is a threat
/// display (waiting for the player's PVS when he has gone). Else the fixed picks.
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.kit.hound.hound_schedule_of_type"
)]
pub fn hound_schedule_of_type(ty: u8, v: HoundView, roll15: u8, conds: u32) -> u8 {
    if v.asleep {
        let urgent = if conds & C_HEAR_SOUND != 0 {
            v.loud
        } else {
            conds & C_NEW_ENEMY != 0
        };
        return if urgent {
            S_HOUND_WAKE_URGENT
        } else {
            S_HOUND_WAKE_LAZY
        };
    }
    match ty {
        SCHED_IDLE_STAND if v.may_sleep => S_HOUND_SLEEP,
        SCHED_FAIL if v.combat => {
            if v.client_in_pvs {
                S_HOUND_COMBAT_FAIL_PVS
            } else {
                S_HOUND_COMBAT_FAIL_NO_PVS
            }
        }
        _ => schedule_of_type(&HOUNDEYE, ty, roll15, conds),
    }
}

/// monster_barney: CBarney::GetScheduleOfType's fixed picks (the idle stand and the leader
/// face depend on the talk state: `talk_idle_stand`, `barney_target_face`).
pub static BARNEY: Species = Species {
    overrides: &[
        (SCHED_ARM_WEAPON, S_BA_ENEMY_DRAW),
        (SCHED_TARGET_CHASE, S_BA_FOLLOW),
        (SCHED_MOVE_AWAY, S_MOVE_AWAY),
        (SCHED_MOVE_AWAY_FOLLOW, S_MOVE_AWAY_FOLLOW),
        (SCHED_MOVE_AWAY_FAIL, S_MOVE_AWAY_FAIL),
    ],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: false,
};

/// What CBarney::GetSchedule knows beyond the conditions.
#[derive(Clone, Copy)]
pub struct BarneyView {
    /// The best sound heard is a danger sound.
    pub danger: bool,
    /// m_fGunDrawn.
    pub gun_drawn: bool,
    /// IsFollowing.
    pub following: bool,
    pub has_enemy: bool,
}

/// CBarney::GetSchedule: cover from a danger sound; in combat, a flinch at a new enemy that
/// hurt him, the draw before anything else, cover from a heavy hit; idle or alert, a flinch
/// when hurt, the leader's schedules, the push's move away. Else CBaseMonster's.
pub fn barney_schedule(state: u8, conds: u32, mem: u8, ahead: bool, v: BarneyView) -> u8 {
    let has = |c: u32| conds & c != 0;
    if has(C_HEAR_SOUND) && v.danger {
        return SCHED_TAKE_COVER_FROM_BEST_SOUND;
    }
    match state {
        ST_COMBAT if !has(C_ENEMY_DEAD) => {
            if has(C_NEW_ENEMY) && has(C_LIGHT_DAMAGE) {
                return SCHED_SMALL_FLINCH;
            }
            if !v.gun_drawn {
                return SCHED_ARM_WEAPON;
            }
            if has(C_HEAVY_DAMAGE) {
                return SCHED_TAKE_COVER_FROM_ENEMY;
            }
        }
        ST_ALERT | ST_IDLE => {
            if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) {
                return SCHED_SMALL_FLINCH;
            }
            if !v.has_enemy && v.following {
                return if has(C_CLIENT_PUSH) {
                    SCHED_MOVE_AWAY_FOLLOW
                } else {
                    SCHED_TARGET_FACE
                };
            }
            if has(C_CLIENT_PUSH) {
                return SCHED_MOVE_AWAY;
            }
        }
        _ => {}
    }
    get_schedule(&BARNEY, state, conds, mem, ahead)
}

/// CTalkMonster::GetScheduleOfType(SCHED_IDLE_STAND) once the hello and wound lines are
/// past: while not talking and with the player in view, one time in seven (`roll7` 0) it
/// watches him, staring back when he is close and looking at it (`stared`); talking, it keeps
/// eye contact; else the species' plain stand (`stand`).
pub fn talk_idle_stand(talking: bool, see_client: bool, roll7: u8, stared: bool, stand: u8) -> u8 {
    if !talking && see_client && roll7 == 0 {
        if stared {
            S_TLK_WATCH_CLIENT_STARE
        } else {
            S_TLK_WATCH_CLIENT
        }
    } else if talking {
        S_TLK_EYECONTACT
    } else {
        stand
    }
}

/// CBarney::GetScheduleOfType(SCHED_TARGET_FACE): two times in a hundred (`roll100`) the
/// talk monster's pause to speak, else Barney's face-then-follow loop.
pub fn barney_target_face(roll100: u8) -> u8 {
    if roll100 < 2 {
        S_IDLE_SPEAK_WAIT
    } else {
        S_BA_FACE_TARGET
    }
}

/// monster_scientist: CScientist::GetScheduleOfType's fixed picks (the idle stand and the
/// leader's face depend on the talk state).
pub static SCIENTIST: Species = Species {
    overrides: &[
        (SCHED_TARGET_CHASE, S_SCI_FOLLOW),
        (SCHED_CANT_FOLLOW, S_SCI_STOP_FOLLOWING),
        (SCHED_PANIC, S_SCI_PANIC),
        (SCHED_TARGET_CHASE_SCARED, S_SCI_FOLLOW_SCARED),
        (SCHED_TARGET_FACE_SCARED, S_SCI_FACE_TARGET_SCARED),
        (SCHED_HIDE, S_SCI_HIDE),
        (SCHED_STARTLE, S_SCI_STARTLE),
        (SCHED_FEAR, S_SCI_FEAR),
        (SCHED_SCI_HEAL, S_SCI_HEAL),
        (SCHED_SCI_COVER, S_SCI_COVER),
        (SCHED_MOVE_AWAY, S_MOVE_AWAY),
        (SCHED_MOVE_AWAY_FOLLOW, S_MOVE_AWAY_FOLLOW),
        (SCHED_MOVE_AWAY_FAIL, S_MOVE_AWAY_FAIL),
    ],
    victory_dance: false,
    active_idle: false,
    fail_leaps: false,
    fail_melee: false,
};

/// What CScientist::GetSchedule knows beyond the conditions.
#[derive(Clone, Copy)]
pub struct ScientistView {
    /// The best sound heard: a danger sound, a combat or danger sound.
    pub danger: bool,
    pub scary: bool,
    /// More than three seconds since it last saw its enemy or cowered (m_fearTime).
    pub may_cower: bool,
    pub following: bool,
    /// Its enemy is one it dislikes or hates (IRelationship R_DL or R_HT).
    pub hated: bool,
    /// The leader within 128 units (TargetDistance).
    pub near: bool,
    /// CanHeal.
    pub can_heal: bool,
}

/// GetEnemy reports a changed target. A led scientist stays ALERT on purpose
/// (CScientist::GetIdealState), so the same target must let slFear finish.
/// Other idle/alert actors retain their response to an assigned attacker.
#[inline(always)]
pub const fn sensed_enemy_condition(
    state: u8,
    previous: u8,
    target: u8,
    led_scientist: bool,
) -> u32 {
    if target != previous || (state != ST_COMBAT && !(state == ST_ALERT && led_scientist)) {
        C_NEW_ENEMY
    } else {
        0
    }
}

/// CScientist::GetSchedule: cover from a danger sound; idle or alert, a flinch when hurt, a
/// startle at a fight's noise at most every 3 s, the leader's schedules (heal, move away,
/// face and follow; scared when its enemy is hated), the push's move away; in combat the fear
/// at a new enemy, cover when it sees it, cover from a heard sound, else cover. Else
/// CBaseMonster's.
#[optimize(size)]
pub fn scientist_schedule(state: u8, conds: u32, mem: u8, ahead: bool, v: ScientistView) -> u8 {
    let has = |c: u32| conds & c != 0;
    if has(C_HEAR_SOUND) && v.danger {
        return SCHED_TAKE_COVER_FROM_BEST_SOUND;
    }
    match state {
        ST_ALERT | ST_IDLE => {
            if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) {
                return SCHED_SMALL_FLINCH;
            }
            if has(C_HEAR_SOUND) && v.scary && v.may_cower {
                return SCHED_STARTLE;
            }
            if v.following {
                if !v.hated {
                    if v.near {
                        if v.can_heal {
                            return SCHED_SCI_HEAL;
                        }
                        if has(C_CLIENT_PUSH) {
                            return SCHED_MOVE_AWAY_FOLLOW;
                        }
                    }
                    return SCHED_TARGET_FACE;
                }
                return if has(C_NEW_ENEMY) {
                    SCHED_FEAR
                } else {
                    SCHED_TARGET_FACE_SCARED
                };
            }
            if has(C_CLIENT_PUSH) {
                return SCHED_MOVE_AWAY;
            }
        }
        ST_COMBAT => {
            return if has(C_NEW_ENEMY) {
                SCHED_FEAR
            } else if has(C_SEE_ENEMY) {
                SCHED_SCI_COVER
            } else if has(C_HEAR_SOUND) {
                SCHED_TAKE_COVER_FROM_BEST_SOUND
            } else {
                SCHED_SCI_COVER
            };
        }
        _ => {}
    }
    get_schedule(&SCIENTIST, state, conds, mem, ahead)
}

/// CScientist::GetIdealState: a follower that sees a new enemy stays alert (and keeps
/// following); one that is hurt stops following (`drop_leader`); in combat a follower falls
/// back to alert. The disregarded enemy (15 s unseen) is dropped by the senses. Else
/// CBaseMonster's.
#[optimize(size)]
pub fn scientist_ideal_state(
    state: u8,
    ideal: u8,
    conds: u32,
    has_enemy: bool,
    sound: u8,
    following: bool,
) -> (u8, bool) {
    match state {
        ST_IDLE | ST_ALERT if following => {
            if conds & C_NEW_ENEMY != 0 {
                return (ST_ALERT, false);
            }
            if conds & (C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) != 0 {
                return (get_ideal_state(state, ideal, conds, has_enemy, sound), true);
            }
        }
        ST_COMBAT if has_enemy && following => return (ST_ALERT, false),
        _ => {}
    }
    (
        get_ideal_state(state, ideal, conds, has_enemy, sound),
        false,
    )
}

/// CBaseMonster::GetScheduleOfType with the species' changes. `roll15` is RANDOM_LONG(0, 14)
/// (the active idle's chance), `conds` the current conditions.
#[optimize(size)]
pub fn schedule_of_type(sp: &Species, ty: u8, roll15: u8, conds: u32) -> u8 {
    if ty == SCHED_FAIL && sp.fail_leaps && conds & (C_SEE_ENEMY | C_ENEMY_OCCLUDED) != 0 {
        return S_HC_RANGE_ATTACK1_FAST;
    }
    if ty == SCHED_FAIL && sp.fail_melee && conds & C_CAN_MELEE_ATTACK1 != 0 {
        return S_MELEE_ATTACK1;
    }
    let mut i = 0;
    while i < sp.overrides.len() {
        if sp.overrides[i].0 == ty {
            return sp.overrides[i].1;
        }
        i += 1;
    }
    match ty {
        SCHED_IDLE_STAND => {
            if roll15 == 0 && sp.active_idle {
                S_ACTIVE_IDLE
            } else {
                S_IDLE_STAND
            }
        }
        SCHED_WAKE_ANGRY => S_WAKE_ANGRY,
        SCHED_ALERT_FACE => S_ALERT_FACE,
        SCHED_ALERT_SMALL_FLINCH => S_ALERT_SMALL_FLINCH,
        SCHED_ALERT_STAND => S_ALERT_STAND,
        SCHED_COMBAT_FACE => S_COMBAT_FACE,
        SCHED_CHASE_ENEMY => S_CHASE_ENEMY,
        // CBaseMonster's chase failure is slFail.
        SCHED_CHASE_ENEMY_FAILED | SCHED_FAIL => S_FAIL,
        SCHED_SMALL_FLINCH => S_SMALL_FLINCH,
        SCHED_RANGE_ATTACK1 => S_RANGE_ATTACK1,
        SCHED_RANGE_ATTACK2 => S_RANGE_ATTACK2,
        SCHED_MELEE_ATTACK1 => S_MELEE_ATTACK1,
        SCHED_MELEE_ATTACK2 => S_MELEE_ATTACK2,
        SCHED_TAKE_COVER_FROM_ORIGIN => S_TAKE_COVER_FROM_ORIGIN,
        SCHED_VICTORY_DANCE => S_VICTORY_DANCE,
        SCHED_ERROR => S_ERROR,
        SCHED_TAKE_COVER_FROM_BEST_SOUND => S_TAKE_COVER_FROM_BEST_SOUND,
        SCHED_TAKE_COVER_FROM_ENEMY => S_TAKE_COVER_FROM_ENEMY,
        _ => S_IDLE_STAND,
    }
}

/// CBaseMonster::GetIdealState over the interrupting conditions `conds` (IScheduleFlags).
/// `sound` is the kind of the best sound heard (PBestSound).
#[optimize(size)]
pub fn get_ideal_state(state: u8, ideal: u8, conds: u32, has_enemy: bool, sound: u8) -> u8 {
    match state {
        ST_IDLE => {
            if conds & C_NEW_ENEMY != 0 {
                ST_COMBAT
            } else if conds & (C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) != 0 {
                ST_ALERT
            } else if conds & C_HEAR_SOUND != 0 {
                // Only a combat or danger sound alerts.
                if sound & (SND_COMBAT | SND_DANGER) != 0 {
                    ST_ALERT
                } else {
                    ideal
                }
            } else if conds & (C_SMELL | C_SMELL_FOOD) != 0 {
                ST_ALERT
            } else {
                ideal
            }
        }
        ST_ALERT => {
            if conds & (C_NEW_ENEMY | C_SEE_ENEMY) != 0 {
                ST_COMBAT
            } else if conds & C_HEAR_SOUND != 0 {
                ST_ALERT
            } else {
                ideal
            }
        }
        _ => {
            if has_enemy {
                ideal
            } else {
                ST_ALERT
            }
        }
    }
}

/// CBaseMonster::GetSchedule for the idle, alert and combat states: the schedule type the
/// conditions pick. `facing` is FacingIdeal. A combat monster whose enemy died is moved to
/// alert by the caller first (it finds no other enemy: the senses already looked).
#[optimize(size)]
pub fn get_schedule(sp: &Species, state: u8, conds: u32, mem: u8, flinch_ahead: bool) -> u8 {
    let has = |c: u32| conds & c != 0;
    match state {
        ST_IDLE => {
            if has(C_HEAR_SOUND) {
                SCHED_ALERT_FACE
            } else {
                // FRouteClear: an idle actor of the port keeps no route.
                SCHED_IDLE_STAND
            }
        }
        ST_ALERT => {
            if has(C_ENEMY_DEAD) && sp.victory_dance {
                SCHED_VICTORY_DANCE
            } else if has(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) {
                // Roughly facing where the hit came from: move off; else flinch and turn.
                if flinch_ahead {
                    SCHED_TAKE_COVER_FROM_ORIGIN
                } else {
                    SCHED_ALERT_SMALL_FLINCH
                }
            } else if has(C_HEAR_SOUND) {
                SCHED_ALERT_FACE
            } else {
                SCHED_ALERT_STAND
            }
        }
        _ => {
            if has(C_NEW_ENEMY) {
                SCHED_WAKE_ANGRY
            } else if has(C_LIGHT_DAMAGE) && mem & MEM_FLINCHED == 0 {
                SCHED_SMALL_FLINCH
            } else if !has(C_SEE_ENEMY) {
                if !has(C_ENEMY_OCCLUDED) {
                    SCHED_COMBAT_FACE
                } else {
                    SCHED_CHASE_ENEMY
                }
            } else if has(C_CAN_RANGE_ATTACK1) {
                SCHED_RANGE_ATTACK1
            } else if has(C_CAN_RANGE_ATTACK2) {
                SCHED_RANGE_ATTACK2
            } else if has(C_CAN_MELEE_ATTACK1) {
                SCHED_MELEE_ATTACK1
            } else if has(C_CAN_MELEE_ATTACK2) {
                SCHED_MELEE_ATTACK2
            } else {
                // Seen but out of reach of either attack: close in.
                SCHED_CHASE_ENEMY
            }
        }
    }
}

/// Task status (TASKSTATUS_*), kept with the task index.
pub const TS_NEW: u8 = 0;
pub const TS_RUNNING: u8 = 1;
pub const TS_COMPLETE: u8 = 2;

/// A WAIT argument (tenths of a second) in 20 Hz ticks.
pub const fn tenths_to_ticks(arg: u8) -> u16 {
    arg as u16 * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanners_require_idle_unless_forced_and_never_take_a_captive() {
        assert!(can_play_sequence(ST_IDLE, ST_ALERT, false, false, false));
        assert!(can_play_sequence(ST_COMBAT, ST_IDLE, false, false, false));
        assert!(!can_play_sequence(ST_ALERT, ST_ALERT, false, false, false));
        assert!(can_play_sequence(ST_ALERT, ST_ALERT, false, false, true));
        assert!(!can_play_sequence(ST_COMBAT, ST_COMBAT, false, false, true));
        assert!(can_play_sequence(ST_COMBAT, ST_COMBAT, false, true, false));
        assert!(!can_play_sequence(ST_IDLE, ST_IDLE, true, true, true));
    }

    #[optimize(size)]
    fn pick(sp: &Species, state: u8, conds: u32) -> u8 {
        schedule_of_type(sp, get_schedule(sp, state, conds, 0, false), 1, conds)
    }

    #[test]
    fn the_zombie_chases_and_claws() {
        assert_eq!(pick(&ZOMBIE, ST_COMBAT, C_SEE_ENEMY), S_CHASE_ENEMY);
        assert_eq!(
            pick(&ZOMBIE, ST_COMBAT, C_SEE_ENEMY | C_CAN_MELEE_ATTACK1),
            S_MELEE_ATTACK1
        );
        assert_eq!(pick(&ZOMBIE, ST_COMBAT, C_ENEMY_OCCLUDED), S_CHASE_ENEMY);
        assert_eq!(
            pick(&ZOMBIE, ST_COMBAT, C_NEW_ENEMY | C_SEE_ENEMY),
            S_WAKE_ANGRY
        );
        assert_eq!(pick(&ZOMBIE, ST_COMBAT, 0), S_COMBAT_FACE);
        assert_eq!(pick(&ZOMBIE, ST_IDLE, 0), S_IDLE_STAND);
        assert_eq!(pick(&ZOMBIE, ST_ALERT, 0), S_ALERT_STAND);
    }

    #[test]
    fn c1a1f_headcrab_cannot_start_a_leap_at_the_top_of_gordons_jump() {
        // At [-696, -204, 427] the player is in range of the crab on
        // [-444, -240, 408]. Jumping in place changes the vertical gap.
        let flat = 252 * 252 + 19 * 19;
        assert_eq!(attack_distance2(flat, 36, 36), 63865);
        assert!(attack_distance2(flat, 78, 36) > 256 * 256);
        assert_eq!(attack_distance2(flat, -78, 36), 65629);
        assert_eq!(attack_distance2(flat, 9, 36), flat + 81);
        assert_eq!(attack_distance2(flat, 18, 18), flat);
    }

    #[test]
    fn the_headcrab_leaps_on_its_own_schedule() {
        let c = C_SEE_ENEMY | C_CAN_RANGE_ATTACK1;
        assert_eq!(pick(&HEADCRAB, ST_COMBAT, c), S_HC_RANGE_ATTACK1);
        assert_eq!(pick(&BABYCRAB, ST_COMBAT, c), S_HC_RANGE_ATTACK1_FAST);
        assert_eq!(
            schedule_of_type(&BABYCRAB, SCHED_FAIL, 1, c),
            S_HC_RANGE_ATTACK1_FAST
        );
        assert_eq!(schedule_of_type(&BABYCRAB, SCHED_FAIL, 1, 0), S_FAIL);
        assert_eq!(schedule_of_type(&HEADCRAB, SCHED_FAIL, 1, c), S_FAIL);
    }

    /// tlHCRangeAttack1 as in headcrab.cpp: its TASK_WAIT_RANDOM 0.5 is what spaces the leaps.
    #[test]
    fn the_headcrab_leap_schedule_keeps_its_random_half_second() {
        assert_eq!(
            SCHEDULES[S_HC_RANGE_ATTACK1 as usize].tasks,
            &[
                [T_STOP_MOVING, 0],
                [T_FACE_IDEAL, 0],
                [T_RANGE_ATTACK1, 0],
                [T_SET_ACTIVITY, ACT_IDLE],
                [T_FACE_IDEAL, 0],
                [T_WAIT_RANDOM, 5],
            ]
        );
        assert_eq!(
            SCHEDULES[S_HC_RANGE_ATTACK1_FAST as usize].tasks,
            &[
                [T_STOP_MOVING, 0],
                [T_FACE_IDEAL, 0],
                [T_RANGE_ATTACK1, 0],
                [T_SET_ACTIVITY, ACT_IDLE],
            ]
        );
    }

    #[test]
    fn states_follow_get_ideal_state() {
        assert_eq!(
            get_ideal_state(ST_IDLE, ST_IDLE, C_NEW_ENEMY, true, 0),
            ST_COMBAT
        );
        assert_eq!(
            get_ideal_state(ST_IDLE, ST_IDLE, C_LIGHT_DAMAGE, false, 0),
            ST_ALERT
        );
        assert_eq!(
            get_ideal_state(ST_ALERT, ST_ALERT, C_SEE_ENEMY, true, 0),
            ST_COMBAT
        );
        assert_eq!(get_ideal_state(ST_COMBAT, ST_COMBAT, 0, false, 0), ST_ALERT);
        assert_eq!(get_ideal_state(ST_COMBAT, ST_COMBAT, 0, true, 0), ST_COMBAT);
    }

    #[test]
    fn only_combat_and_danger_sounds_alert_an_idle_monster() {
        use crate::senses::SND_WORLD as W;
        assert_eq!(
            get_ideal_state(ST_IDLE, ST_IDLE, C_HEAR_SOUND, false, W),
            ST_IDLE
        );
        assert_eq!(
            get_ideal_state(ST_IDLE, ST_IDLE, C_HEAR_SOUND, false, SND_DANGER),
            ST_ALERT
        );
        assert_eq!(SCHEDULES[S_CHASE_ENEMY as usize].sounds, SND_DANGER);
        assert_eq!(SCHEDULES[S_MELEE_ATTACK1 as usize].sounds, 0);
    }

    #[test]
    fn the_alert_flinch_and_cover_split() {
        let sp = &ZOMBIE;
        assert_eq!(
            get_schedule(sp, ST_ALERT, C_LIGHT_DAMAGE, 0, true),
            SCHED_TAKE_COVER_FROM_ORIGIN
        );
        assert_eq!(
            get_schedule(sp, ST_ALERT, C_LIGHT_DAMAGE, 0, false),
            SCHED_ALERT_SMALL_FLINCH
        );
        assert_eq!(
            get_schedule(sp, ST_COMBAT, C_SEE_ENEMY | C_LIGHT_DAMAGE, 0, false),
            SCHED_SMALL_FLINCH
        );
        let flinched = get_schedule(
            sp,
            ST_COMBAT,
            C_SEE_ENEMY | C_LIGHT_DAMAGE,
            MEM_FLINCHED,
            false,
        );
        assert_eq!(flinched, SCHED_CHASE_ENEMY);
    }

    #[test]
    fn the_active_idle_needs_the_species_and_the_roll() {
        assert_eq!(
            schedule_of_type(&ZOMBIE, SCHED_IDLE_STAND, 0, 0),
            S_IDLE_STAND
        );
        let s = Species {
            overrides: &[],
            victory_dance: false,
            active_idle: true,
            fail_leaps: false,
            fail_melee: false,
        };
        assert_eq!(schedule_of_type(&s, SCHED_IDLE_STAND, 0, 0), S_ACTIVE_IDLE);
        assert_eq!(schedule_of_type(&s, SCHED_IDLE_STAND, 3, 0), S_IDLE_STAND);
    }

    #[test]
    fn canal_bullsquid_can_bite_during_spit_cooldown_but_must_face_the_target() {
        let pick = |d, dot, ready| squid_attack_conditions(d * d, 36, 36, dot, false, ready, false);
        assert_eq!(pick(64, 2868, true), C_CAN_MELEE_ATTACK2);
        assert_eq!(
            pick(65, 2868, true),
            C_CAN_MELEE_ATTACK2 | C_CAN_RANGE_ATTACK1
        );
        assert_eq!(pick(85, 2868, false), C_CAN_MELEE_ATTACK2);
        assert_eq!(pick(86, 2868, false), 0);
        assert_eq!(pick(64, 2867, true), 0);
        assert_eq!(pick(65, 2048, true), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(65, 2047, true), 0);
        // The ledge, relative to c1a1c's placed squid (-750, 854, -2988).
        assert_eq!(
            squid_attack_conditions(79 * 79 + 25 * 25, -16, 36, 3733, false, false, false),
            C_CAN_MELEE_ATTACK2
        );
        assert_eq!(
            squid_attack_conditions(35 * 35 + 51 * 51, -16, 36, 2803, false, false, false),
            0
        );
    }

    #[test]
    fn bullsquid_checks_the_nearest_hull_point_and_raw_origin_height_for_spit() {
        let pick =
            |d, dy, half, run| squid_attack_conditions(d * d, dy, half, 4096, run, true, true);
        let both = C_CAN_RANGE_ATTACK1 | C_CAN_MELEE_ATTACK1;
        // Headcrab, standing and crouched player at the edge of whip range.
        assert_eq!(pick(85, -12, 12, false), both);
        assert_eq!(pick(85, 36, 36, false), both);
        assert_eq!(pick(85, 36, 18, false), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(85, 0, 36, false), both);
        assert_eq!(pick(60, 100, 36, false), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(511, 36, 36, true), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(512, 36, 36, true), 0);
        assert_eq!(pick(511, 80, 36, true), 0);
        assert_eq!(pick(784, 36, 36, false), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(784, 37, 36, false), 0);
        assert_eq!(pick(100, -256, 36, false), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(100, 257, 36, false), 0);
    }

    #[test]
    fn squid_hurt_hop_launches_once_on_the_model_event_even_across_clock_wrap() {
        use crate::monsterjump::{walker, State};
        assert!(walker(7));
        assert!(SCHEDULES[S_SQUID_HURTHOP as usize]
            .tasks
            .contains(&[T_SQUID_HOPTURN, 0]));
        for start in [0u16, u16::MAX - 3] {
            let end = start.wrapping_add(20);
            let mut jump = State::EMPTY;
            for tick in 0..=20 {
                let left = end.wrapping_sub(start.wrapping_add(tick));
                assert!(!squid_hop_due(12, left)); // seecrab dance
                assert!(!squid_hop_due(127, left)); // no clip
                if squid_hop_due(SQUID_HOP_CLIP, left) {
                    jump.shove(SQUID_HOP, None);
                }
                assert_eq!(jump.active, tick >= 6);
                assert_eq!(jump.velocity, [0, if tick >= 6 { -200 } else { 0 }, 0]);
            }
        }
    }

    #[test]
    fn the_bullsquid_chases_rather_than_waits_and_never_flinches_in_combat() {
        let pick =
            |st, c, crab| schedule_of_type(&BULLSQUID, squid_schedule(st, c, 0, false, crab), 1, c);
        assert_eq!(pick(ST_COMBAT, C_SEE_ENEMY, false), S_SQUID_CHASE_ENEMY);
        assert_eq!(
            pick(ST_COMBAT, C_SEE_ENEMY | C_LIGHT_DAMAGE, false),
            S_SQUID_CHASE_ENEMY
        );
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_CAN_RANGE_ATTACK1 | C_CAN_MELEE_ATTACK2,
                false
            ),
            S_SQUID_RANGE_ATTACK1
        );
        assert_eq!(
            pick(ST_COMBAT, C_SEE_ENEMY | C_CAN_MELEE_ATTACK2, false),
            S_MELEE_ATTACK2
        );
        assert_eq!(
            pick(ST_COMBAT, C_NEW_ENEMY | C_SEE_ENEMY, true),
            S_SQUID_SEECRAB
        );
        assert_eq!(
            pick(ST_COMBAT, C_NEW_ENEMY | C_SEE_ENEMY, false),
            S_WAKE_ANGRY
        );
        assert_eq!(pick(ST_ALERT, C_LIGHT_DAMAGE, false), S_SQUID_HURTHOP);
        assert_eq!(pick(ST_ALERT, 0, false), S_ALERT_STAND);
        // A failed chase spits.
        assert_eq!(
            SCHEDULES[S_SQUID_CHASE_ENEMY as usize].tasks[0],
            [T_SET_FAIL_SCHEDULE, SCHED_RANGE_ATTACK1]
        );
    }

    #[test]
    fn c1a1b_idle_vortigaunt_faces_the_jump_without_acquiring_an_enemy() {
        let pos = [1541, -248, -416];
        let at = [1451, -208, -440];
        let mut sounds = crate::senses::Sounds::EMPTY;
        sounds.landing(at, 10 * 64, true);
        let idle = &SCHEDULES[S_IDLE_STAND as usize];
        let (source, kind) = sounds.heard_kind(pos, idle.sounds).unwrap();
        let flags = idle.interrupts & C_HEAR_SOUND;
        assert_eq!(
            get_ideal_state(ST_IDLE, ST_IDLE, flags, false, kind),
            ST_IDLE
        );
        let ty = slave_schedule(ST_IDLE, flags, 0, false, false, false, false);
        let table = schedule_of_type(&SLAVE, ty, 0, flags);
        assert_eq!(table, S_ALERT_FACE);
        let goal = slave_alert_goal(table, false, flags, kind, pos, source).unwrap();
        assert_eq!(goal, 2936);
        let mut yaw = 3072;
        for next in [3015, 2958, 2936] {
            yaw = slave_alert_turn(yaw, goal);
            assert_eq!(yaw, next);
        }
        assert_eq!(slave_alert_turn(10, 4090), 4090);
        assert_ne!(SCHEDULES[table as usize].interrupts & C_NEW_ENEMY, 0);
        let interrupt = SCHEDULES[table as usize].interrupts & C_NEW_ENEMY;
        let reacting = get_ideal_state(ST_IDLE, ST_IDLE, interrupt, true, 0);
        assert_eq!(reacting, ST_COMBAT);
        assert_eq!(
            slave_schedule(reacting, interrupt, 0, false, false, false, false),
            SCHED_WAKE_ANGRY
        );
        assert_eq!(
            slave_alert_goal(table, false, flags | C_LIGHT_DAMAGE, kind, pos, source),
            None
        );
        assert_eq!(
            slave_alert_goal(table, true, flags, kind, pos, source),
            None
        );
        assert_eq!(
            slave_alert_goal(S_WAKE_ANGRY, false, flags, kind, pos, source),
            None
        );
        assert_eq!(
            slave_alert_goal(table, false, C_NEW_ENEMY | flags, kind, pos, source),
            None
        );
        assert_eq!(slave_alert_goal(table, false, 0, kind, pos, source), None);
        assert_eq!(
            slave_alert_goal(table, false, flags, SND_DANGER, pos, source),
            None
        );
        assert_eq!(slave_alert_goal(table, false, flags, kind, pos, pos), None);
    }

    #[test]
    fn c1a1b_zap_difficulty_changes_the_whole_sequence_but_never_the_claw() {
        assert_eq!(
            slave_zap(false),
            SlaveZap {
                duration: 46,
                shoot: 33,
                last_beam: 40
            }
        );
        assert_eq!(
            slave_zap(true),
            SlaveZap {
                duration: 32,
                shoot: 23,
                last_beam: 26
            }
        );
        for hard in [false, true] {
            let zap = slave_zap(hard);
            for elapsed in 0..zap.duration {
                assert_eq!(
                    slave_attack_pose(zap.duration - elapsed, hard),
                    (zap.duration, elapsed)
                );
            }
            for elapsed in 0..30 {
                assert_eq!(
                    slave_attack_pose(SLAVE_MELEE | (30 - elapsed), hard),
                    (30, elapsed)
                );
            }
        }
    }

    #[test]
    fn c1a1b_rushing_the_charge_requires_a_grounded_enemy_in_front() {
        // georgeclinton on the far side of blocking_wall after finalbust.
        let rush =
            |dx, y, ground, ready| slave_attack_conditions(dx, 6, y, 36, 3072, ground, ready);
        assert_eq!(rush(-98, 39, true, true), C_CAN_RANGE_ATTACK1);
        assert_eq!(rush(-60, 39, false, true), 0);
        assert_eq!(rush(-60, 39, false, false), 0);
        let interrupt = rush(-44, 37, true, false);
        assert_eq!(interrupt, C_CAN_MELEE_ATTACK1);
        assert_ne!(
            SCHEDULES[S_SLAVE_ATTACK1 as usize].interrupts & interrupt,
            0
        );
        let ty = slave_schedule(
            ST_COMBAT,
            C_SEE_ENEMY | interrupt,
            0,
            false,
            false,
            false,
            false,
        );
        assert_eq!(schedule_of_type(&SLAVE, ty, 1, interrupt), S_MELEE_ATTACK1);

        let pick = |x, z, y, half| slave_attack_conditions(x, z, y, half, 0, true, true);
        assert_eq!(pick(0, 64, 36, 36), C_CAN_MELEE_ATTACK1);
        assert_eq!(pick(0, 64, 36, 18), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(0, 65, 36, 36), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(0, 784, 36, 36), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(0, 785, 36, 36), 0);
        assert_eq!(pick(0, -50, 36, 36), 0);
        assert_eq!(pick(43, 42, 36, 36), 0);
        assert_eq!(pick(42, 43, 36, 36), C_CAN_MELEE_ATTACK1);
        assert_eq!(pick(125, 72, 36, 36), 0);
        assert_eq!(pick(124, 72, 36, 36), C_CAN_RANGE_ATTACK1);
        assert_eq!(pick(0, 0, 36, 36), 0);
    }

    #[test]
    fn the_vortigaunt_zaps_hides_from_danger_and_from_its_enemy_when_weak() {
        let pick = |st, c, d, w, f| {
            schedule_of_type(&SLAVE, slave_schedule(st, c, 0, false, d, w, f), 1, c)
        };
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_CAN_RANGE_ATTACK1,
                false,
                false,
                false
            ),
            S_SLAVE_ATTACK1
        );
        assert_eq!(
            pick(ST_IDLE, C_HEAR_SOUND, true, false, false),
            S_TAKE_COVER_FROM_BEST_SOUND
        );
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_HEAR_SOUND | C_CAN_RANGE_ATTACK1,
                true,
                false,
                false
            ),
            S_TAKE_COVER_FROM_BEST_SOUND
        );
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_LIGHT_DAMAGE | C_CAN_RANGE_ATTACK1,
                false,
                true,
                false
            ),
            S_TAKE_COVER_FROM_ENEMY
        );
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_CAN_RANGE_ATTACK1,
                false,
                true,
                true
            ),
            S_TAKE_COVER_FROM_ENEMY
        );
        assert_eq!(
            pick(
                ST_COMBAT,
                C_SEE_ENEMY | C_CAN_MELEE_ATTACK1,
                false,
                true,
                true
            ),
            S_MELEE_ATTACK1
        );
        assert_eq!(
            schedule_of_type(&SLAVE, SCHED_FAIL, 1, C_CAN_MELEE_ATTACK1),
            S_MELEE_ATTACK1
        );
        assert_eq!(
            schedule_of_type(&SLAVE, SCHED_CHASE_ENEMY_FAILED, 1, 0),
            S_CHASE_ENEMY_FAILED
        );
    }

    #[test]
    fn barney_draws_once_then_shoots_and_follows_his_leader() {
        let v = BarneyView {
            danger: false,
            gun_drawn: false,
            following: false,
            has_enemy: true,
        };
        let drawn = BarneyView {
            gun_drawn: true,
            ..v
        };
        let pick = |st, c, v| schedule_of_type(&BARNEY, barney_schedule(st, c, 0, false, v), 1, c);
        let shoot = C_SEE_ENEMY | C_CAN_RANGE_ATTACK1;
        assert_eq!(pick(ST_COMBAT, shoot | C_NEW_ENEMY, v), S_BA_ENEMY_DRAW);
        assert_eq!(
            pick(ST_COMBAT, shoot | C_NEW_ENEMY | C_LIGHT_DAMAGE, v),
            S_SMALL_FLINCH
        );
        assert_eq!(pick(ST_COMBAT, shoot, drawn), S_RANGE_ATTACK1);
        assert_eq!(
            pick(ST_COMBAT, shoot | C_HEAVY_DAMAGE, drawn),
            S_TAKE_COVER_FROM_ENEMY
        );
        assert_eq!(pick(ST_COMBAT, shoot | C_NEW_ENEMY, drawn), S_WAKE_ANGRY);
        let idle = BarneyView {
            has_enemy: false,
            ..drawn
        };
        let led = BarneyView {
            following: true,
            ..idle
        };
        assert_eq!(
            barney_schedule(ST_IDLE, 0, 0, false, led),
            SCHED_TARGET_FACE
        );
        assert_eq!(
            barney_schedule(ST_IDLE, C_CLIENT_PUSH, 0, false, led),
            SCHED_MOVE_AWAY_FOLLOW
        );
        assert_eq!(pick(ST_IDLE, C_CLIENT_PUSH, idle), S_MOVE_AWAY);
        assert_eq!(pick(ST_ALERT, C_LIGHT_DAMAGE, idle), S_SMALL_FLINCH);
        assert_eq!(
            barney_schedule(ST_IDLE, 0, 0, false, idle),
            SCHED_IDLE_STAND
        );
        let heard = BarneyView {
            danger: true,
            ..led
        };
        assert_eq!(
            pick(ST_IDLE, C_HEAR_SOUND, heard),
            S_TAKE_COVER_FROM_BEST_SOUND
        );
        assert_eq!(pick(ST_IDLE, 0, led), S_IDLE_STAND);
        assert_eq!(
            schedule_of_type(&BARNEY, SCHED_TARGET_CHASE, 1, 0),
            S_BA_FOLLOW
        );
    }

    #[test]
    fn a_talk_monster_watches_stares_back_and_keeps_eye_contact() {
        let s = S_IDLE_BA_STAND;
        assert_eq!(
            talk_idle_stand(false, true, 0, false, s),
            S_TLK_WATCH_CLIENT
        );
        assert_eq!(
            talk_idle_stand(false, true, 0, true, s),
            S_TLK_WATCH_CLIENT_STARE
        );
        assert_eq!(talk_idle_stand(false, true, 3, true, s), s);
        assert_eq!(talk_idle_stand(false, false, 0, true, s), s);
        assert_eq!(talk_idle_stand(true, true, 0, true, s), S_TLK_EYECONTACT);
        assert_eq!(barney_target_face(1), S_IDLE_SPEAK_WAIT);
        assert_eq!(barney_target_face(2), S_BA_FACE_TARGET);
        let stare = &SCHEDULES[S_TLK_WATCH_CLIENT_STARE as usize];
        assert_eq!(stare.tasks[2], [T_TLK_CLIENT_STARE, 60]);
        assert!(stare.interrupts & C_CLIENT_UNSEEN != 0);
        assert_eq!(
            SCHEDULES[S_IDLE_BA_STAND as usize].tasks[3][0],
            T_TLK_HEADRESET
        );
        assert_eq!(
            SCHEDULES[S_IDLE_STOP_SHOOTING as usize].tasks[0][0],
            T_TLK_STOPSHOOTING
        );
    }

    #[test]
    fn a_failed_scared_chase_retries_normally_before_giving_up() {
        let first = |s: u8| SCHEDULES[s as usize].tasks[0];
        let mut table = S_SCI_FOLLOW_SCARED;
        for next in [S_SCI_FOLLOW, S_SCI_STOP_FOLLOWING] {
            let [op, ty] = first(table);
            assert_eq!(op, T_SET_FAIL_SCHEDULE);
            table = schedule_of_type(&SCIENTIST, ty, 1, 0);
            assert_eq!(table, next);
        }
        assert_eq!(first(table), [T_CANT_FOLLOW, 0]);
        // Barney has no scientist-style stop schedule on route failure.
        assert_eq!(first(S_BA_FOLLOW), [T_MOVE_TO_TARGET_RANGE, 128]);
    }

    #[test]
    fn alert_scientist_reacts_once_per_threat_while_following() {
        // c1a1b prop 14 sees prop 20. The follower stays alert through slFear.
        let none = 254;
        let first = sensed_enemy_condition(ST_IDLE, none, 20, true);
        assert_eq!(first, C_NEW_ENEMY);
        let (st, drop) = scientist_ideal_state(ST_IDLE, ST_IDLE, first, true, 0, true);
        assert_eq!((st, drop), (ST_ALERT, false));
        let same = sensed_enemy_condition(st, 20, 20, true);
        for sight in [C_SEE_ENEMY, C_ENEMY_OCCLUDED] {
            let conds = same | sight;
            for table in [S_SCI_FEAR, S_SCI_FACE_TARGET_SCARED, S_SCI_FOLLOW_SCARED] {
                assert_eq!(SCHEDULES[table as usize].interrupts & conds, 0);
            }
        }
        assert_eq!(sensed_enemy_condition(st, 20, 19, true), C_NEW_ENEMY);
        // After the sense hook forgets the enemy, seeing it again is new.
        assert_eq!(sensed_enemy_condition(st, none, 20, true), C_NEW_ENEMY);
        assert_eq!(sensed_enemy_condition(st, 20, 20, false), C_NEW_ENEMY);
        assert_eq!(sensed_enemy_condition(ST_IDLE, 20, 20, true), C_NEW_ENEMY);
        assert_eq!(sensed_enemy_condition(ST_COMBAT, 20, 20, false), 0);
        assert_eq!(
            sensed_enemy_condition(ST_COMBAT, 20, 19, false),
            C_NEW_ENEMY
        );
    }

    #[test]
    fn the_scientist_fears_hides_startles_and_heals() {
        let v = ScientistView {
            danger: false,
            scary: false,
            may_cower: true,
            following: false,
            hated: false,
            near: false,
            can_heal: false,
        };
        let pick =
            |st, c, v| schedule_of_type(&SCIENTIST, scientist_schedule(st, c, 0, false, v), 1, c);
        assert_eq!(pick(ST_COMBAT, C_NEW_ENEMY | C_SEE_ENEMY, v), S_SCI_FEAR);
        assert_eq!(pick(ST_COMBAT, C_SEE_ENEMY, v), S_SCI_COVER);
        assert_eq!(pick(ST_COMBAT, C_ENEMY_OCCLUDED, v), S_SCI_COVER);
        assert_eq!(
            pick(ST_COMBAT, C_HEAR_SOUND, v),
            S_TAKE_COVER_FROM_BEST_SOUND
        );
        let scared = ScientistView { scary: true, ..v };
        assert_eq!(pick(ST_IDLE, C_HEAR_SOUND, scared), S_SCI_STARTLE);
        assert_eq!(
            scientist_schedule(
                ST_IDLE,
                C_HEAR_SOUND,
                0,
                false,
                ScientistView {
                    may_cower: false,
                    ..scared
                }
            ),
            SCHED_ALERT_FACE
        );
        let led = ScientistView {
            following: true,
            near: true,
            can_heal: true,
            ..v
        };
        assert_eq!(pick(ST_IDLE, 0, led), S_SCI_HEAL);
        assert_eq!(
            scientist_schedule(
                ST_IDLE,
                0,
                0,
                false,
                ScientistView {
                    can_heal: false,
                    ..led
                }
            ),
            SCHED_TARGET_FACE
        );
        let afraid = ScientistView { hated: true, ..led };
        assert_eq!(pick(ST_ALERT, C_NEW_ENEMY, afraid), S_SCI_FEAR);
        assert_eq!(pick(ST_ALERT, 0, afraid), S_SCI_FACE_TARGET_SCARED);
        assert_eq!(pick(ST_IDLE, C_LIGHT_DAMAGE, led), S_SMALL_FLINCH);
        assert_eq!(schedule_of_type(&SCIENTIST, SCHED_PANIC, 1, 0), S_SCI_PANIC);
        assert_eq!(
            schedule_of_type(&SCIENTIST, SCHED_CANT_FOLLOW, 1, 0),
            S_SCI_STOP_FOLLOWING
        );
        // A follower that sees a new enemy stays alert; a hurt one lets go of its leader.
        assert_eq!(
            scientist_ideal_state(ST_IDLE, ST_IDLE, C_NEW_ENEMY, true, 0, true),
            (ST_ALERT, false)
        );
        assert_eq!(
            scientist_ideal_state(ST_IDLE, ST_IDLE, C_LIGHT_DAMAGE, false, 0, true),
            (ST_ALERT, true)
        );
        assert_eq!(
            scientist_ideal_state(ST_IDLE, ST_IDLE, C_NEW_ENEMY, true, 0, false),
            (ST_COMBAT, false)
        );
        assert_eq!(
            SCHEDULES[S_SCI_COVER as usize].tasks[0],
            [T_SET_FAIL_SCHEDULE, SCHED_PANIC]
        );
        assert_eq!(SCHEDULES[S_SCI_PANIC as usize].tasks[2][0], T_SCREAM);
    }

    #[test]
    fn hound_checks_vertical_reach_and_facing_before_it_blasts() {
        assert!(hound_can_blast(0, 192, 36, 36, 0));
        assert!(!hound_can_blast(0, 192, 36, 18, 0));
        assert!(!hound_can_blast(0, 193, 36, 36, 0));
        assert!(!hound_can_blast(0, 160, -150, 36, 0));
        assert!(!hound_can_blast(0, 0, 36, 36, 0));
        assert!(!hound_can_blast(60, 18, 36, 36, 0));
        assert!(hound_can_blast(60, 19, 36, 36, 0));
        // Crossing the c1a1b corridor past prop 7's original facing.
        assert!(hound_can_blast(-179, 1, 36, 36, 2685));
        assert!(!hound_can_blast(-47, 51, 36, 36, 2685));
    }

    #[test]
    fn sonic_damage_keeps_the_squad_bonus_through_distance_falloff() {
        for (pack, full, colour) in [(1, 10, 0), (2, 21, 1), (3, 32, 2), (4, 43, 3), (5, 54, 0)] {
            assert_eq!(hound_damage(10, pack, 0), full);
            assert_eq!(hound_colour(pack), colour);
            assert_eq!(hound_damage(10, pack, 384 * 384), 0);
        }
        assert_eq!(hound_damage(15, 2, 6 * 6), 31);
        assert_eq!(hound_damage(15, 5, 0), 81);
        // c1a1b corridor next to prop 7 at the canal entrance.
        assert_eq!(hound_damage(10, 1, 107 * 107 + 27 * 27 + 36 * 36), 6);
        // Prop 1 at 332.80024 units, just past the 332.8 threshold.
        assert_eq!(hound_damage(15, 1, 110756), 1);
        assert_eq!(hound_damage(15, 1, 110755), 2);
    }

    #[test]
    fn the_houndeye_blasts_from_a_slot_sleeps_wakes_and_hops_back() {
        let v = HoundView {
            asleep: false,
            loud: false,
            may_sleep: false,
            combat: true,
            client_in_pvs: true,
        };
        let pick = |st, c, hop, slot, v| {
            hound_schedule_of_type(hound_schedule(st, c, 0, false, hop, slot), v, 1, c)
        };
        let sees = C_SEE_ENEMY | C_CAN_RANGE_ATTACK1;
        assert_eq!(pick(ST_COMBAT, sees, false, true, v), S_HOUND_RANGE_ATTACK);
        // No attack slot left in its squad: the threat display.
        assert_eq!(pick(ST_COMBAT, sees, false, false, v), S_HOUND_AGITATED);
        assert_eq!(
            pick(ST_COMBAT, sees | C_LIGHT_DAMAGE, true, true, v),
            S_HOUND_HOP_RETREAT
        );
        assert_eq!(
            pick(ST_COMBAT, sees | C_LIGHT_DAMAGE, false, true, v),
            S_HOUND_COVER
        );
        assert_eq!(pick(ST_COMBAT, C_SEE_ENEMY, false, true, v), S_CHASE_ENEMY);
        assert_eq!(
            SCHEDULES[S_HOUND_RANGE_ATTACK as usize].tasks[3],
            [T_SET_SCHEDULE, SCHED_HOUND_AGITATED]
        );
        assert_eq!(
            SCHEDULES[S_HOUND_HOP_RETREAT as usize].tasks[2],
            [T_SET_SCHEDULE, SCHED_TAKE_COVER_FROM_ENEMY]
        );
        // Idle: a squad member may lie down; asleep, it wakes before anything else.
        let idle = HoundView { combat: false, ..v };
        assert_eq!(
            pick(
                ST_IDLE,
                0,
                false,
                false,
                HoundView {
                    may_sleep: true,
                    ..idle
                }
            ),
            S_HOUND_SLEEP
        );
        assert_eq!(
            hound_schedule_of_type(SCHED_IDLE_STAND, idle, 1, 0),
            S_IDLE_STAND
        );
        assert_eq!(
            hound_schedule_of_type(SCHED_IDLE_STAND, idle, 0, 0),
            S_ACTIVE_IDLE
        );
        let asleep = HoundView {
            asleep: true,
            ..idle
        };
        assert_eq!(
            hound_schedule_of_type(SCHED_ALERT_FACE, asleep, 1, C_HEAR_SOUND),
            S_HOUND_WAKE_LAZY
        );
        assert_eq!(
            hound_schedule_of_type(
                SCHED_ALERT_FACE,
                HoundView {
                    loud: true,
                    ..asleep
                },
                1,
                C_HEAR_SOUND
            ),
            S_HOUND_WAKE_URGENT
        );
        assert_eq!(
            hound_schedule_of_type(SCHED_WAKE_ANGRY, asleep, 1, C_NEW_ENEMY),
            S_HOUND_WAKE_URGENT
        );
        assert_eq!(
            hound_schedule_of_type(SCHED_ALERT_SMALL_FLINCH, asleep, 1, C_LIGHT_DAMAGE),
            S_HOUND_WAKE_LAZY
        );
        // A failure in combat: the threat display, with or without the player in its PVS.
        assert_eq!(
            hound_schedule_of_type(SCHED_FAIL, v, 1, 0),
            S_HOUND_COMBAT_FAIL_PVS
        );
        assert_eq!(
            hound_schedule_of_type(
                SCHED_FAIL,
                HoundView {
                    client_in_pvs: false,
                    ..v
                },
                1,
                0
            ),
            S_HOUND_COMBAT_FAIL_NO_PVS
        );
        assert_eq!(hound_schedule_of_type(SCHED_FAIL, idle, 1, 0), S_FAIL);
        assert_eq!(
            SCHEDULES[S_HOUND_SLEEP as usize].tasks[7][0],
            T_HOUND_CLOSE_EYE
        );
    }

    #[test]
    fn every_table_fits_the_task_index() {
        for s in SCHEDULES.iter() {
            assert!(!s.tasks.is_empty() && s.tasks.len() <= 31);
        }
        assert_eq!(SCHEDULES[S_ACTIVE_IDLE as usize].tasks.len(), 12);
        assert_eq!(tenths_to_ticks(50), 100);
    }
}
