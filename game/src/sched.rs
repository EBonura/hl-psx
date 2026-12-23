//! The shared monster schedule engine's runtime (CBaseMonster::RunAI and MaintainSchedule).
//!
//! One think per monster: the species' senses keep or find the enemy, the conditions are
//! gathered (the shared senses, then the species' attack checks), the current schedule is
//! dropped when it is done, failed or interrupted by a condition in its mask, and the next one
//! is chosen through GetIdealState, GetSchedule and the species' GetScheduleOfType. Tasks that
//! finish at once chain within the think (at most ten, as MaintainSchedule allows); the task
//! left running then runs. Shared tasks run here; the species' attacks run in its hook.
//! Tables and choices: `sched_core`.

use crate::sched_core::*;
use crate::*;
use hl_format::setpiece_audio as SP;
use hl_format::voice_window::talk as lines;

/// The table each actor runs (`S_*`).
static mut SCHED: [u8; LIVE_PROPS] = [S_IDLE_STAND; LIVE_PROPS];
/// Bits 0-4 the task index, 5-6 its status (`TS_*`).
static mut TASK: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
/// Bits 0-1 the monster state, 2-3 the ideal state, 4-5 memory (`MEM_*` << 4), 6 the move
/// goal is the enemy, 7 the move is a run.
static mut MIND: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
/// The schedule type a failure runs (SET_FAIL_SCHEDULE), `SCHED_NONE` for SCHED_FAIL.
static mut FAIL: [u8; LIVE_PROPS] = [SCHED_NONE; LIVE_PROPS];
/// The tick a WAIT task ends. A grunt runs no tasks: its grenade clock (`hecu_grenades`),
/// with its weapons.
pub(crate) static mut WAIT_UNTIL: [u16; LIVE_PROPS] = [0; LIVE_PROPS];
/// m_vecLastPosition (STORE_LASTPOSITION), the zero vector when clear.
static mut LAST_POS: [[i16; 3]; LIVE_PROPS] = [[0; 3]; LIVE_PROPS];
/// Non-enemy movement destination, including the current follow route endpoint.
static mut MOVE_GOAL: [[i16; 3]; LIVE_PROPS] = [[0; 3]; LIVE_PROPS];
/// m_bitsSaid of a talk monster: bits 0-2 the follower's remarks on the player's wounds
/// (half, a quarter and an eighth of full health), then its own two wound lines.
static mut SAID: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
const SAID_WOUND: u8 = 1 << 3;
const SAID_MORTAL: u8 = 1 << 4;
use crate::talk_lines::SAID_SMELL;
/// m_nSpeak of a talk monster: the questions and remarks it has made.
static mut SPOKE: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
/// The hits since the last think: monster_damage's conditions (the last hit's group, light,
/// heavy) plus `HURT_BY_PLAYER` and `HURT_GAVE_ENEMY`. A think takes them and clears them
/// (RunAI drops the damage conditions after MaintainSchedule).
static mut HURT: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
const HURT_BY_PLAYER: u8 = 1 << 5;
/// The hit made the player its enemy (main's squad alert) while it had none: TakeDamage
/// itself gives no enemy, only the damage conditions.
const HURT_GAVE_ENEMY: u8 = 1 << 6;
// CBullsquid::TakeDamage records every attacker except an adult headcrab.
const HURT_NONCRAB: u8 = 1 << 7;
/// CZombie's m_flNextFlinch, as the thinks left in which damage does not break its claw bout.
static mut FLINCH_GUARD: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
/// ZOMBIE_FLINCH_DELAY, 2 s.
const ZOMBIE_FLINCH_GUARD: u8 = 40;
/// Bits 0-6 the clip a task plays (HOPTURN, PLAY_SEQUENCE), `NO_CLIP` for none; bit 7 the
/// bullsquid's headcrab dance is done (m_fCanThreatDisplay cleared).
static mut SHOW: [u8; LIVE_PROPS] = [NO_CLIP; LIVE_PROPS];
const NO_CLIP: u8 = 0x7f;
const SHOW_DANCED: u8 = 0x80;
/// The talk monsters' state: `TF_*` bits.
static mut TALK: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
/// m_fGunDrawn (Barney).
const TF_GUN: u8 = 1 << 0;
/// IsFollowing as the last think saw it (StartFollowing and StopFollowing clear the schedule).
const TF_LED: u8 = 1 << 1;
/// The line to the player's eye was clear at the last look.
const TF_CLIENT_LOS: u8 = 1 << 2;
/// IsTalking: a line of its own runs until `TALK_UNTIL`.
const TF_TALKING: u8 = 1 << 3;
/// The scientist is down in its crouch: the crouch idle shows until the crouchstand.
const TF_CROUCHED: u8 = 1 << 4;
/// The running line is a scripted_sentence's.
const TF_LINE: u8 = 1 << 7;
/// `FEAR_TIME` holds a time (m_fearTime has been set).
const TF_FEARED: u8 = 1 << 5;
/// Failed local move pending a fresh route. Only talk monsters use this bit.
const TF_ROUTE_FAILED: u8 = 1 << 6;
/// m_fAsleep (a houndeye, in `TALK`).
const HF_ASLEEP: u8 = 1 << 6;
/// m_fDontBlink with the eye shut (TASK_HOUND_CLOSE_EYE, a houndeye, in `TALK`).
const HF_EYE_SHUT: u8 = 1 << 7;
/// m_hSquadLeader: the leader's actor index (the leader holds its own), `SQUAD_NONE` for no
/// squad, `SQUAD_UNFORMED` before its first think (CSquadMonster::StartMonster recruits then).
/// A squad holds while its leader lives (SquadRemove of the leader frees the others).
static mut SQUAD: [u8; LIVE_PROPS] = [SQUAD_UNFORMED; LIVE_PROPS];
const SQUAD_NONE: u8 = 0xff;
const SQUAD_UNFORMED: u8 = 0xfe;
/// m_iMySlot: the squad slot it holds (bits_SLOT_HOUND_ATTACK1..3 as bits 0-2,
/// `SLOT_SPLIT` for bits_SLOT_SQUAD_SPLIT). The leader's m_afSquadSlots is the members' own.
static mut SLOT: [u8; LIVE_PROPS] = [0; LIVE_PROPS];
const SLOT_HOUND_ATTACK: u8 = 7;
const SLOT_SPLIT: u8 = 1 << 3;
/// m_fearTime: the tick the scientist last saw its enemy or cowered.
static mut FEAR_TIME: [u16; LIVE_PROPS] = [0; LIVE_PROPS];
/// m_hTalkTarget: who a talker looks at while it talks (`PROP_TARGET_PLAYER`, an actor
/// index, `PROP_TARGET_NONE`).
static mut TALK_TARGET: [u8; LIVE_PROPS] = [PROP_TARGET_NONE; LIVE_PROPS];
/// IdleHeadTurn's head controller: the yaw of the head off the body (q12, 4096 a turn)
/// the talker's task asks for, and the yaw drawn, which follows it.
static mut HEAD_WANT: [i16; LIVE_PROPS] = [0; LIVE_PROPS];
static mut HEAD_YAW: [i16; LIVE_PROPS] = [0; LIVE_PROPS];
/// The body turns toward what the head looks at: the target left the head's range, and
/// the body turns until the head is near its middle again.
static mut HEAD_BODY: [bool; LIVE_PROPS] = [false; LIVE_PROPS];
/// This think aimed the head (a task called `look_at`).
static mut HEAD_AIMED: bool = false;
/// The drawn head's turn per think (q12): its 60 degrees in a fifth of a second.
const HEAD_STEP: i32 = 160;
/// m_checkAttackTime: the tick the line of fire is traced again (`shot_line_reaches`), and
/// m_lastAttackCheck, what the last trace found.
static mut SHOT_AT: [u16; LIVE_PROPS] = [0; LIVE_PROPS];
static mut SHOT_OK: [bool; LIVE_PROPS] = [false; LIVE_PROPS];
/// The map's index for the port's talk ids (tick_props sets it every tick).
static mut MAP_INDEX: u16 = 0;

pub(crate) unsafe fn set_map(map_index: u16) {
    MAP_INDEX = map_index;
}

/// The c1a2 scientist is the only model with the captive activity slots.
pub(crate) unsafe fn in_first_office() -> bool {
    MAP_INDEX == 18
}

/// m_flStopTalkTime for a line that has no cooked voice.
static mut TALK_UNTIL: [u16; LIVE_PROPS] = [0; LIVE_PROPS];

/// The fields an own-think kind keeps its state in (`own_think`).
#[inline(always)]
pub(crate) unsafe fn own_fields(pi: usize) -> own_think::Fields<'static> {
    own_think::Fields {
        wait: &mut *core::ptr::addr_of_mut!(WAIT_UNTIL[pi]),
        goal: &mut *core::ptr::addr_of_mut!(MOVE_GOAL[pi]),
        last: &mut *core::ptr::addr_of_mut!(LAST_POS[pi]),
        fear: &mut *core::ptr::addr_of_mut!(FEAR_TIME[pi]),
        talk: &mut *core::ptr::addr_of_mut!(TALK_UNTIL[pi]),
    }
}

/// The clip an engine task plays on actor `pi`, if any.
#[inline(always)]
pub(crate) unsafe fn shown_clip(pi: usize) -> Option<usize> {
    match SHOW[pi] & NO_CLIP {
        NO_CLIP if TALK[pi] & TF_CROUCHED != 0 => Some(if PROP_KIND[pi] == PROP_TYPE_HOUNDEYE {
            HOUND_CLIP_SLEEP as usize
        } else {
            SCI_CLIP_CROUCH_IDLE
        }),
        NO_CLIP => None,
        c => Some(c as usize),
    }
}

const MIND_STATE: u8 = 3;
const MIND_IDEAL_SHIFT: u8 = 2;
const MIND_MEM_SHIFT: u8 = 4;
const MIND_GOAL_ENEMY: u8 = 1 << 6;
const MIND_RUN: u8 = 1 << 7;
const TASK_INDEX: u8 = 31;
const TASK_STATUS_SHIFT: u8 = 5;

/// A fresh actor: idle, no schedule (the first think chooses one).
pub(crate) unsafe fn reset(pi: usize) {
    SCHED[pi] = S_IDLE_STAND;
    TASK[pi] = 0;
    MIND[pi] = 0;
    FAIL[pi] = SCHED_NONE;
    LAST_POS[pi] = [0; 3];
    HURT[pi] = 0;
    FLINCH_GUARD[pi] = 0;
    SHOW[pi] = NO_CLIP;
    // A script's start leaves m_flStopTalkTime, m_useTime and m_hTalkTarget alone.
    TALK[pi] &= if crate::prop_is_human(PROP_KIND[pi]) {
        TF_TALKING | TF_LINE
    } else {
        0
    };
    SQUAD[pi] = SQUAD_UNFORMED;
    HEAD_WANT[pi] = 0;
    HEAD_YAW[pi] = 0;
    HEAD_BODY[pi] = false;
    SLOT[pi] = 0;
    SHOT_AT[pi] = SIM_NOW;
    SHOT_OK[pi] = false;
}

/// A new actor in this slot (map load, a monstermaker, a carried actor): `reset`, and
/// its talk memory is forgotten (a script's start keeps it, as m_bitsSaid does).
#[optimize(size)]
pub(crate) unsafe fn spawned(pi: usize) {
    PROP_HUNTER[pi] = logic_state::HunterMemory::FRESH;
    reset(pi);
    TALK[pi] = 0;
    TALK_TARGET[pi] = PROP_TARGET_NONE;
    scientist_logic::set_heal_remaining(&mut PROP_NEAR_ENTS[pi], AI_TICK, 0);
    FEAR_TIME[pi] = 0;
    SAID[pi] = 0;
    MON_PAIN_COOLDOWN[pi] = 0;
    SPOKE[pi] = 0;
}

/// SetAnswerQuestion: talker `pi` was asked a question; outside a script it stops and
/// listens, then answers (slIdleResponse).
#[optimize(size)]
pub(crate) unsafe fn answer_question(pi: usize) {
    if pi < LIVE_PROPS && PROP_SCRIPT_MODE[pi] == 0 && runs(PROP_KIND[pi]) {
        change(pi, S_IDLE_RESPONSE);
    }
}

/// m_hTalkTarget of talker `pi` (`PROP_TARGET_PLAYER`, an actor, `PROP_TARGET_NONE`).
pub(crate) unsafe fn set_talk_target(pi: usize, target: u8) {
    if pi < LIVE_PROPS {
        TALK_TARGET[pi] = target;
    }
}

#[inline(always)]
pub(crate) unsafe fn answering(pi: usize, speaker: u8) -> bool {
    pi < LIVE_PROPS && (speaker as usize) < LIVE_PROPS && TALK_TARGET[pi] == speaker
}

/// CTalkMonster::TakeDamage: the player hurt talk monster `vi`; its nearest friend
/// (FindNearestFriend(FALSE): a living talk monster not in a script, within 500 units
/// between the tops of their hulls and in clear sight) asks him to stop shooting.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn friend_shot(m: &Map, sight: &[phys::Mover], nprops: usize, vi: usize) {
    let best = nearest_friend(m, sight, nprops, vi);
    if best != usize::MAX && runs(PROP_KIND[best]) {
        change(best, S_IDLE_STOP_SHOOTING);
    }
}

/// FindNearestFriend(FALSE) from actor `vi`: the nearest living talk monster outside
/// a script or barnacle's grip, within 500 units between hull tops and in clear sight
/// (`usize::MAX` for none).
#[inline(never)]
#[optimize(size)]
unsafe fn nearest_friend(m: &Map, sight: &[phys::Mover], nprops: usize, vi: usize) -> usize {
    let from = scientist_logic::talker_hull_top(PROP_POS[vi]);
    let mut best = usize::MAX;
    let mut best_d2 = scientist_logic::TALK_RANGE_MIN * scientist_logic::TALK_RANGE_MIN;
    let mut fi = 0usize;
    while fi < nprops {
        if fi != vi
            && PROP_ACTIVE[fi] != 0
            && PROP_HEALTH[fi] != 0
            && prop_is_talker(fi)
            && !prop_script_busy(fi)
            && PROP_STATE[fi] != barnacle::HELD
        {
            let to = scientist_logic::talker_hull_top(PROP_POS[fi]);
            let d2 = dist2_3(from, to);
            if d2 < best_d2 && actor_line_clear(m, sight, from, to) {
                best = fi;
                best_d2 = d2;
            }
        }
        fi += 1;
    }
    best
}

/// ClearSchedule: the next think chooses a new schedule.
#[inline(always)]
unsafe fn clear_schedule(pi: usize) {
    let last = SCHEDULES[SCHED[pi] as usize].tasks.len() as u8 - 1;
    TASK[pi] = last | TS_COMPLETE << TASK_STATUS_SHIFT;
}

// One long scripted speaker in the shipped maps. Keep the normal
// per-actor clocks at 16 bits. Renew the current interval before
// expiry, including when the speaker is outside the player's PVS.
// Another speaker can independently replace the room-wide lock.
pub(crate) static mut LONG_SPEECH: (u8, u8) = (0, 0);

#[inline(always)]
pub(crate) unsafe fn advance_speech_clock() {
    let (owner, extra) = LONG_SPEECH;
    if extra != 0 {
        let pi = owner as usize;
        let until = TALK_UNTIL[pi];
        if until.wrapping_sub(SIM_NOW) <= 1 {
            LONG_SPEECH.1 -= 1;
            let next = until.wrapping_add(25_000);
            TALK_UNTIL[pi] = next;
            if TALKING_PROP == owner && TALKING_UNTIL == until {
                TALKING_UNTIL = next;
            }
        }
    }
}

/// IsTalking: the last line's authored time still runs (m_flStopTalkTime).
// The AI, scripted speech and idle gaze share this expiry check.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn talking(pi: usize) -> bool {
    if pi < LIVE_PROPS && TALK[pi] & TF_TALKING != 0 {
        if !time_reached(SIM_NOW, TALK_UNTIL[pi]) {
            return true;
        }
        TALK[pi] &= !TF_TALKING;
    }
    false
}

/// m_useTime: a scripted_sentence's line runs, and +use is ignored (FollowerUse).
pub(crate) unsafe fn in_scripted_line(pi: usize) -> bool {
    talking(pi) && TALK[pi] & TF_LINE != 0
}

// Both landmark carry and snapshot capture need the same speech clock.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn saved_remarks(pi: usize, tick: u16) -> u16 {
    let heal = if prop_is_scientist(PROP_KIND[pi]) {
        scientist_logic::heal_remaining(&PROP_NEAR_ENTS[pi], AI_TICK)
    } else {
        0
    };
    talk_lines::save_remarks(SAID[pi], FEAR_TIME[pi], tick, heal)
}

#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn restore_remarks(pi: usize, tick: u16, saved: u16) {
    let guard = PROP_KIND[pi] == PROP_TYPE_BARNEY;
    let (said, stamp, heal) = talk_lines::load_remarks(saved, tick, guard);
    SAID[pi] = said;
    if guard {
        FEAR_TIME[pi] = stamp;
    } else if heal != 0 && heal <= scientist_logic::HEAL_COOLDOWN_TICKS {
        scientist_logic::set_heal_remaining(&mut PROP_NEAR_ENTS[pi], AI_TICK, heal);
    }
}

#[inline(always)]
pub(crate) unsafe fn carry_speech(pi: usize, row: &mut [u16; 8]) {
    scientist_logic::carry_speech(row, saved_remarks(pi, SIM_NOW), SPOKE[pi]);
}

#[inline(always)]
pub(crate) unsafe fn arrive_speech(pi: usize, row: &[u16; 8], tick: u16) {
    let (saved, spoke) = scientist_logic::carried_speech(row);
    restore_remarks(pi, tick, saved);
    SPOKE[pi] = spoke;
}

/// The live part of a placed human's speech deadline. The high bit
/// distinguishes a scripted line (FollowerUse blocked) from idle speech.
/// Use the capture clock, not SIM_NOW, which belongs to the old map at load.
pub(crate) unsafe fn saved_talk(pi: usize, tick: u16, ext: &mut u8) -> u16 {
    let left = TALK_UNTIL[pi].wrapping_sub(tick);
    let wait = if TALK[pi] & TF_TALKING == 0 || left == 0 || left >= 0x8000 {
        0
    } else {
        left | if TALK[pi] & TF_LINE != 0 { 0x8000 } else { 0 }
    };
    // The extended one-shot belongs to a gagged actor without banter.
    if LONG_SPEECH.0 as usize == pi && LONG_SPEECH.1 != 0 && wait != 0 {
        *ext |= LONG_SPEECH.1 << 4;
        return wait;
    }
    talk_lines::pack_banter(ext, wait, SPOKE[pi])
}

pub(crate) unsafe fn restore_talk(pi: usize, tick: u16, saved: u16, ext: u8) {
    let (saved, count) = talk_lines::unpack_banter(ext, saved);
    SPOKE[pi] = count;
    let left = saved & 0x7fff;
    if left != 0 {
        if (16..128).contains(&ext) {
            LONG_SPEECH = (pi as u8, ext >> 4);
        }
        TALK[pi] = TALK[pi] & !TF_LINE | TF_TALKING | if saved & 0x8000 != 0 { TF_LINE } else { 0 };
        TALK_UNTIL[pi] = tick.wrapping_add(left);
    }
}

/// StopTalking.
pub(crate) unsafe fn stop_talking(pi: usize) {
    if pi < LIVE_PROPS && crate::prop_is_human(PROP_KIND[pi]) {
        TALK[pi] &= !TF_TALKING;
    }
}

/// CBaseMonster::TakeDamage's conditions for a monster on the engine: `cond` is
/// monster_damage's record of the hit. Hits during a flinch are dropped, as the flinch's own
/// thinks (which interrupt nothing) would drop them.
pub(crate) unsafe fn hurt(pi: usize, cond: u8, by_player: bool) {
    if PROP_HEALTH[pi] == 0 || PROP_HIT_FLASH[pi] & crate::monster_damage::FLINCH != 0 {
        return;
    }
    let mut c = (HURT[pi] & !crate::monster_damage::GROUP) | cond | HURT_NONCRAB;
    if by_player {
        c |= HURT_BY_PLAYER;
        if PROP_AI_TARGET[pi] == PROP_TARGET_NONE {
            c |= HURT_GAVE_ENEMY;
        }
    }
    HURT[pi] = c;
}

/// What a task did this tick.
#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Step {
    Running,
    Done,
    Failed,
    /// The task changed the schedule (SET_SCHEDULE).
    Changed,
}

/// One think's view of the monster and its enemy.
pub(crate) struct Ctx<'a> {
    pub m: &'a Map,
    pub movers: &'a [phys::Mover],
    pub sight: &'a [phys::Mover],
    pub pi: usize,
    pub player_pos: [i32; 3],
    pub nprops: usize,
    pub in_pvs: bool,
    pub health: &'a mut u16,
    pub armor: &'a mut u16,
    /// The enemy, `PROP_TARGET_NONE` for none.
    pub target: u8,
    pub visible: bool,
    pub aim: [i32; 3],
    pub pos: [i32; 3],
    pub d2: i32,
    /// The heading before the senses turned it to the enemy.
    pub yaw_before: u16,
    /// This think's `HURT`.
    pub hurt: u8,
    /// The enemy before this think's senses (`PROP_TARGET_NONE` for none).
    pub before: u8,
}

/// CBaseMonster::CheckAttacks' flDot: the cosine (q12) between the monster's facing and the
/// flat line to its enemy.
#[inline(never)]
#[optimize(size)]
unsafe fn enemy_dot(cx: &Ctx) -> i32 {
    let yaw = prop_yaw_value(PROP_YAW[cx.pi]);
    let (dx, dz) = (cx.aim[0] - cx.pos[0], cx.aim[2] - cx.pos[2]);
    let flat = isqrt_i32(dx * dx + dz * dz).max(1);
    (sincos::sin_q12(yaw) * dx + sincos::sin_q12((yaw + 1024) & 0x0fff) * dz) / flat
}

/// FL_ONGROUND of the enemy (CBaseMonster::CheckMeleeAttack1's test).
unsafe fn enemy_on_ground(target: u8) -> bool {
    if target == PROP_TARGET_PLAYER {
        PLAYER_ON_GROUND
    } else {
        (target as usize) < LIVE_PROPS && PROP_DORMANT[target as usize] & PROP_RUNTIME_AIRBORNE == 0
    }
}

/// CBaseMonster::CheckMeleeAttack1: within 64 units, facing within cosine 0.7, the enemy on the
/// ground.
#[link_section = ".text.kit.zombie.base_melee1"]
unsafe fn base_melee1(cx: &Ctx) -> bool {
    cx.d2 <= 64 * 64 && enemy_dot(cx) >= 2867 && enemy_on_ground(cx.target)
}

/// The line of fire from `from` to the enemy, as UTIL_TraceLine with dont_ignore_monsters
/// sees it: true when it meets nothing, or the enemy first. The world, the brush entities
/// (glass included), the player and every living actor's box stop it. Traced again at most
/// every 1.5 s, the answer kept between (CBarney::CheckRangeAttack1's m_checkAttackTime).
#[inline(never)]
#[optimize(size)]
unsafe fn shot_line_reaches(cx: &Ctx, from: [i32; 3]) -> bool {
    let pi = cx.pi;
    if !time_reached(SIM_NOW, SHOT_AT[pi]) {
        return SHOT_OK[pi];
    }
    SHOT_AT[pi] = SIM_NOW.wrapping_add(30);
    let to = cx.aim;
    let mut clear = phys::trace_line(cx.m, cx.movers, from, to).is_none();
    if clear && cx.target != PROP_TARGET_PLAYER && LOGIC_PLAYER_HEALTH != 0 {
        let (p, half) = (cx.player_pos, LOGIC_PLAYER_HALF_HEIGHT);
        clear = segment_box_frac(
            from,
            to,
            [p[0] - 16, p[1] - half, p[2] - 16],
            [p[0] + 16, p[1] + half, p[2] + 16],
        )
        .is_none();
    }
    let mut q = 0usize;
    while clear && q < cx.nprops.min(LIVE_PROPS) {
        if q != pi
            && q != cx.target as usize
            && PROP_ACTIVE[q] != 0
            && PROP_HEALTH[q] != 0
            && prop_start_health(PROP_KIND[q]) != 0
        {
            let (r, hh) = prop_hit_extent(PROP_KIND[q]);
            let o = PROP_POS[q];
            clear = segment_box_frac(
                from,
                to,
                [o[0] - r, o[1], o[2] - r],
                [o[0] + r, o[1] + 2 * hh, o[2] + r],
            )
            .is_none();
        }
        q += 1;
    }
    SHOT_OK[pi] = clear;
    clear
}

/// A species on the engine: its tables, senses, attack checks and attack tasks.
struct Hooks {
    sp: &'static Species,
    /// Runs before anything else; true takes the whole think (a leap in the air).
    pre: unsafe fn(&mut Ctx) -> bool,
    sense: unsafe fn(&mut Ctx) -> Option<(u8, bool, [i32; 3])>,
    /// CheckAttacks: the CAN_* conditions while the enemy is seen.
    attacks: unsafe fn(&mut Ctx) -> u32,
    /// The `T_SPECIES` tasks; `started` is false on the call that starts it.
    task: unsafe fn(&mut Ctx, u8, u8, bool) -> Step,
    /// Run speed (units per tick, as `prop_move_towards_point` takes it); 0 reads the
    /// model row's.
    speed: u8,
    /// A chase holds still while this says so: the headcrab inside its stop range.
    hold: unsafe fn(&Ctx) -> bool,
    /// The hold stands idle (else it keeps the run pose).
    hold_idle: bool,
    /// Damage does not break the attack for 2 s after a flinch (CZombie::IgnoreConditions).
    flinch_guard: bool,
    /// The species' GetSchedule (state, conditions, memory, facing the attacker).
    schedule: unsafe fn(&mut Ctx, u8, u32, u8, bool) -> u8,
    /// After the senses: true when the think is the species' own (a bullsquid's meal).
    busy: unsafe fn(&mut Ctx) -> bool,
    /// The clip a PLAY_SEQUENCE activity or HOPTURN plays, `NO_CLIP` for none.
    clip: fn(u8) -> u8,
    /// ISoundMask.
    sound_mask: u8,
    /// The species' GetScheduleOfType: the table for a schedule type (`base_of_type` takes
    /// the fixed overrides of `sp`).
    of_type: unsafe fn(&mut Ctx, u8, u32) -> u8,
    /// Conditions of the species' own (the talk monsters' player conditions).
    extra: unsafe fn(&mut Ctx) -> u32,
    /// The species' GetIdealState (state, ideal, interrupting conditions, has an enemy,
    /// the best sound's kind).
    ideal: unsafe fn(&mut Ctx, u8, u8, u32, bool, u8) -> u8,
}

#[optimize(size)]
unsafe fn base_of_type(cx: &mut Ctx, ty: u8, conds: u32) -> u8 {
    let sp = hooks(PROP_KIND[cx.pi]).map_or(&ZOMBIE, |h| h.sp);
    schedule_of_type(sp, ty, (hash(cx.pi) % 15) as u8, conds)
}

unsafe fn no_extra(_: &mut Ctx) -> u32 {
    0
}

unsafe fn base_ideal(_: &mut Ctx, st: u8, ideal: u8, conds: u32, has_enemy: bool, sound: u8) -> u8 {
    get_ideal_state(st, ideal, conds, has_enemy, sound)
}

/// CBaseMonster::ISoundMask.
const BASE_SOUNDS: u8 = senses::SND_WORLD | senses::SND_COMBAT | senses::SND_PLAYER;

#[optimize(size)]
unsafe fn base_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    get_schedule(
        hooks(PROP_KIND[cx.pi]).map_or(&ZOMBIE, |h| h.sp),
        st,
        conds,
        mem,
        ahead,
    )
}

unsafe fn never_busy(_: &mut Ctx) -> bool {
    false
}

unsafe fn never_hold(_: &Ctx) -> bool {
    false
}

#[link_section = ".text.kit.crab.crab_hold"]
unsafe fn crab_hold(cx: &Ctx) -> bool {
    cx.d2 <= HEADCRAB_STOP_RANGE * HEADCRAB_STOP_RANGE
}

fn no_clip(_: u8) -> u8 {
    NO_CLIP
}

static ZOMBIE_HOOKS: Hooks = Hooks {
    sp: &ZOMBIE,
    pre: no_pre,
    sense: zombie_sense,
    attacks: zombie_attacks,
    task: zombie_task,
    speed: 4,
    hold: never_hold,
    hold_idle: false,
    flinch_guard: true,
    schedule: base_schedule,
    busy: never_busy,
    clip: no_clip,
    sound_mask: BASE_SOUNDS,
    of_type: base_of_type,
    extra: no_extra,
    ideal: base_ideal,
};

static HEADCRAB_HOOKS: Hooks = Hooks {
    sp: &HEADCRAB,
    pre: crab_pre,
    sense: crab_sense,
    attacks: crab_attacks,
    task: crab_task,
    speed: 0,
    hold: crab_hold,
    hold_idle: false,
    flinch_guard: false,
    schedule: base_schedule,
    busy: never_busy,
    clip: no_clip,
    sound_mask: BASE_SOUNDS,
    of_type: base_of_type,
    extra: no_extra,
    ideal: base_ideal,
};

static SLAVE_HOOKS: Hooks = Hooks {
    sp: &SLAVE,
    pre: squad_pre,
    sense: slave_sense,
    attacks: slave_attacks,
    task: slave_task,
    speed: 9,
    hold: never_hold,
    hold_idle: false,
    flinch_guard: false,
    schedule: slave_get_schedule,
    busy: never_busy,
    clip: no_clip,
    // CISlave::ISoundMask.
    sound_mask: BASE_SOUNDS | senses::SND_DANGER,
    of_type: base_of_type,
    extra: no_extra,
    // CISlave is a CSquadMonster: in a squad, a new enemy is the squad's.
    ideal: squad_ideal,
};

static SQUID_HOOKS: Hooks = Hooks {
    sp: &BULLSQUID,
    pre: no_pre,
    sense: squid_sense,
    attacks: squid_attacks,
    task: squid_task,
    speed: 15,
    hold: never_hold,
    hold_idle: false,
    flinch_guard: false,
    schedule: squid_get_schedule,
    busy: squid_busy,
    clip: squid_clip,
    // CBullsquid::ISoundMask (the scents are not kept in the table: squid_meal).
    sound_mask: BASE_SOUNDS | senses::SND_CARCASS | senses::SND_MEAT | senses::SND_GARBAGE,
    of_type: base_of_type,
    extra: no_extra,
    ideal: base_ideal,
};

static BABYCRAB_HOOKS: Hooks = Hooks {
    sp: &BABYCRAB,
    ..HEADCRAB_HOOKS
};

/// The kinds the engine runs; every other kind keeps its own think.
pub(crate) fn runs(kind: u8) -> bool {
    hooks(kind).is_some()
}

/// The class search has a lower interrupt level than an explicit name.
/// Species without a schedule still use their own enemy slot as before.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn script_may_take(pi: usize, flags: u16, by_name: bool) -> bool {
    let ty = PROP_KIND[pi];
    let force = flags & SF_SCRIPT_OVERRIDESTATE != 0;
    if !runs(ty) {
        return force || PROP_AI_TARGET[pi] == PROP_TARGET_NONE;
    }
    let prone = PROP_STATE[pi] == barnacle::HELD && prop_is_human(ty);
    can_play_sequence(state(pi), ideal(pi), prone, force, by_name)
}

fn hooks(kind: u8) -> Option<&'static Hooks> {
    match kind {
        5 | 55 => Some(&ZOMBIE_HOOKS),
        PROP_TYPE_HEADCRAB => Some(&HEADCRAB_HOOKS),
        59 => Some(&BABYCRAB_HOOKS),
        PROP_TYPE_BULLSQUID => Some(&SQUID_HOOKS),
        9 => Some(&SLAVE_HOOKS),
        PROP_TYPE_BARNEY => Some(&BARNEY_HOOKS),
        PROP_TYPE_SCIENTIST | PROP_TYPE_SCRIPTED_SITTING_SCI => Some(&SCIENTIST_HOOKS),
        PROP_TYPE_HOUNDEYE => Some(&HOUND_HOOKS),
        _ => None,
    }
}

#[inline(always)]
unsafe fn state(pi: usize) -> u8 {
    MIND[pi] & MIND_STATE
}

#[inline(always)]
unsafe fn ideal(pi: usize) -> u8 {
    (MIND[pi] >> MIND_IDEAL_SHIFT) & MIND_STATE
}

#[inline(always)]
unsafe fn set_ideal(pi: usize, st: u8) {
    MIND[pi] = (MIND[pi] & !(MIND_STATE << MIND_IDEAL_SHIFT)) | st << MIND_IDEAL_SHIFT;
}

#[inline(always)]
unsafe fn memory(pi: usize) -> u8 {
    (MIND[pi] >> MIND_MEM_SHIFT) & 3
}

/// ChangeSchedule: the table `s` from its first task, no failure schedule.
#[inline(always)]
unsafe fn change(pi: usize, s: u8) {
    SCHED[pi] = s;
    if s == S_ALERT_FACE && PROP_KIND[pi] == 9 {
        // This schedule has no WAIT. Reuse its task word for the ideal
        // yaw, clearing it even when entered from a flinch.
        WAIT_UNTIL[pi] = u16::MAX;
    }
    TASK[pi] = 0;
    FAIL[pi] = SCHED_NONE;
    SHOW[pi] |= NO_CLIP;
    // It clears every condition: a talk monster's push is consumed.
    prop_client_push_set(pi, false);
}

/// The engine's think for a kind `runs` accepts.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn think(
    m: &Map,
    movers: &[phys::Mover],
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    in_pvs: bool,
    health: &mut u16,
    armor: &mut u16,
    nprops: usize,
) {
    let Some(h) = hooks(PROP_KIND[pi]) else {
        return;
    };
    let mut cx = Ctx {
        m,
        movers,
        sight,
        pi,
        player_pos,
        nprops,
        in_pvs,
        health,
        armor,
        target: PROP_TARGET_NONE,
        visible: false,
        aim: PROP_POS[pi],
        pos: PROP_POS[pi],
        d2: 0,
        yaw_before: PROP_YAW[pi],
        hurt: HURT[pi],
        before: PROP_AI_TARGET[pi],
    };
    HURT[pi] = 0;
    if FLINCH_GUARD[pi] != 0 {
        FLINCH_GUARD[pi] -= 1;
    }
    // A running flinch ends when its clip has played (main holds the think until then).
    let t = TASK[pi];
    if t >> TASK_STATUS_SHIFT == TS_RUNNING
        && SCHEDULES[SCHED[pi] as usize].tasks[(t & TASK_INDEX) as usize][0] == T_SMALL_FLINCH
    {
        if PROP_HIT_FLASH[pi] & crate::monster_damage::FLINCH != 0 {
            return;
        }
        TASK[pi] = (t & TASK_INDEX) | TS_COMPLETE << TASK_STATUS_SHIFT;
    }
    if (h.pre)(&mut cx) {
        return;
    }
    let before = PROP_AI_TARGET[pi];
    let st = state(pi);
    // Senses and conditions (Look, CheckEnemy, CheckAttacks). RunAI looks only while the
    // player's PVS holds the monster or it fights: an idle one outside with no enemy keeps
    // its conditions and runs its schedule.
    let blind = !in_pvs && st != ST_COMBAT && PROP_AI_TARGET[pi] == PROP_TARGET_NONE;
    let sensed = if blind { None } else { (h.sense)(&mut cx) };
    let mut conds = match sensed {
        Some((target, visible, aim)) => {
            cx.target = target;
            cx.visible = visible;
            cx.aim = aim;
            cx.pos = PROP_POS[pi];
            cx.d2 = dist2_xz(cx.pos, aim);
            // An enemy it has not been fighting: a new one, or one it was given (the
            // attacker that hurt it) while it stood idle.
            let mut c = sensed_enemy_condition(
                st,
                before,
                target,
                prop_is_scientist(PROP_KIND[pi]) && prop_scientist_flag(pi, PROP_SCI_FOLLOWING),
            );
            if visible {
                c |= C_SEE_ENEMY | (h.attacks)(&mut cx);
            } else {
                c |= C_ENEMY_OCCLUDED;
            }
            c
        }
        None if st == ST_COMBAT => C_ENEMY_DEAD,
        None => 0,
    };
    if (h.busy)(&mut cx) {
        return;
    }
    conds |= (h.extra)(&mut cx);
    let hurt = cx.hurt;
    if hurt & crate::monster_damage::LIGHT != 0 {
        conds |= C_LIGHT_DAMAGE;
    }
    if hurt & crate::monster_damage::HEAVY != 0 {
        conds |= C_HEAVY_DAMAGE;
    }
    if h.flinch_guard && PROP_STATE[pi] == PROP_STATE_ATTACK && FLINCH_GUARD[pi] != 0 {
        conds &= !(C_LIGHT_DAMAGE | C_HEAVY_DAMAGE);
    }
    if hurt & HURT_GAVE_ENEMY != 0 && st != ST_COMBAT && cx.target == PROP_TARGET_PLAYER {
        // The enemy came from the hit, not from Look: unless it is in the view cone and in
        // sight, this think knows only the damage (it turns no further and fights from the
        // next think).
        let yaw = prop_yaw_value(cx.yaw_before);
        let (dx, dz) = (cx.aim[0] - cx.pos[0], cx.aim[2] - cx.pos[2]);
        let (fx, fz) = (sincos::sin_q12(yaw), sincos::sin_q12((yaw + 1024) & 0x0fff));
        if !(cx.visible && senses::in_view_cone(PROP_KIND[pi], fx, fz, dx, dz)) {
            PROP_YAW[pi] = cx.yaw_before;
            conds &= !(C_NEW_ENEMY | C_SEE_ENEMY | C_ENEMY_OCCLUDED | C_CAN_ATTACK);
        }
    }
    // Listen, while the player's PVS holds it or in combat (RunAI): the kinds the monster
    // listens for (ISoundMask) that its schedule hears (iSoundMask). The player's own sound
    // slot stays the tentacle's.
    let mut sound = 0;
    let mut source = [0; 3];
    if in_pvs || st == ST_COMBAT {
        let mask = h.sound_mask & SCHEDULES[SCHED[pi] as usize].sounds;
        if mask != 0 {
            if let Some((at, kind)) = noise_heard_kind(PROP_POS[pi], mask) {
                source = at;
                conds |= C_HEAR_SOUND;
                sound = kind;
            }
        }
    }
    let has_enemy = cx.target != PROP_TARGET_NONE;
    // MaintainSchedule.
    let mut fresh = false;
    let mut i = 0;
    while i < 10 {
        i += 1;
        let mut t = TASK[pi];
        if t >> TASK_STATUS_SHIFT == TS_COMPLETE {
            // NextScheduledTask.
            t = (t & TASK_INDEX).wrapping_add(1) & TASK_INDEX;
            TASK[pi] = t;
            if t as usize >= SCHEDULES[SCHED[pi] as usize].tasks.len() {
                conds |= C_SCHEDULE_DONE;
            }
        }
        let sched = &SCHEDULES[SCHED[pi] as usize];
        let breaks = conds & (sched.interrupts | C_SCHEDULE_DONE | C_TASK_FAILED);
        // A combat monster with no enemy chooses again (MaintainSchedule's own case).
        let lost = state(pi) == ST_COMBAT && !has_enemy;
        if breaks != 0 || lost || state(pi) != ideal(pi) {
            // ScheduleChange: a squad member gives its slot back before it chooses again.
            SLOT[pi] = 0;
            let flags = conds & sched.interrupts;
            if (flags != 0 && conds & C_SCHEDULE_DONE == 0) || lost {
                let next = (h.ideal)(&mut cx, state(pi), ideal(pi), flags, has_enemy, sound);
                set_ideal(pi, next);
            }
            let ty = if conds & C_TASK_FAILED != 0 && state(pi) == ideal(pi) {
                if FAIL[pi] != SCHED_NONE {
                    FAIL[pi]
                } else {
                    SCHED_FAIL
                }
            } else {
                // SetState.
                MIND[pi] = (MIND[pi] & !MIND_STATE) | ideal(pi);
                // Facing the attacker already: cover rather than a flinch.
                let ahead = conds & (C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) != 0
                    && hurt & HURT_BY_PLAYER != 0
                    && prop_faces_player_for_flinch(pi);
                (h.schedule)(&mut cx, state(pi), conds, memory(pi), ahead)
            };
            let table = (h.of_type)(&mut cx, ty, conds);
            change(pi, table);
            if PROP_KIND[pi] == 9 && table == S_ALERT_FACE {
                if let Some(goal) =
                    slave_alert_goal(table, has_enemy, flags, sound, PROP_POS[pi], source)
                {
                    WAIT_UNTIL[pi] = goal;
                }
            }
            conds &= C_STANDING;
        }
        let t = TASK[pi];
        if t >> TASK_STATUS_SHIFT != TS_NEW {
            break;
        }
        let task = SCHEDULES[SCHED[pi] as usize].tasks[(t & TASK_INDEX) as usize];
        match start_task(&mut cx, h, task) {
            Step::Done => TASK[pi] = t | TS_COMPLETE << TASK_STATUS_SHIFT,
            Step::Running => {
                TASK[pi] = t | TS_RUNNING << TASK_STATUS_SHIFT;
                // A species' attack runs from the next think (its measured ticks count from
                // the one that started it); a shared task also runs on this one.
                fresh = task[0] >= T_SPECIES;
                break;
            }
            Step::Failed => {
                TASK[pi] = t | TS_COMPLETE << TASK_STATUS_SHIFT;
                conds |= C_TASK_FAILED;
            }
            // SET_SCHEDULE: the new table's first task starts on the next pass.
            Step::Changed => {}
        }
    }
    let t = TASK[pi];
    if t >> TASK_STATUS_SHIFT == TS_RUNNING && !fresh {
        let task = SCHEDULES[SCHED[pi] as usize].tasks[(t & TASK_INDEX) as usize];
        match run_task(&mut cx, h, task) {
            Step::Done => TASK[pi] = (t & TASK_INDEX) | TS_COMPLETE << TASK_STATUS_SHIFT,
            Step::Failed => fail_now(&mut cx, h),
            Step::Running | Step::Changed => {}
        }
    }
}

/// A task failed while running: the next think runs the failure schedule.
#[inline(never)]
#[optimize(size)]
unsafe fn fail_now(cx: &mut Ctx, h: &Hooks) {
    let pi = cx.pi;
    let ty = if FAIL[pi] != SCHED_NONE {
        FAIL[pi]
    } else {
        SCHED_FAIL
    };
    let enemy = if PROP_AI_TARGET[pi] != PROP_TARGET_NONE {
        C_SEE_ENEMY
    } else {
        0
    };
    SLOT[pi] = 0;
    let table = (h.of_type)(cx, ty, enemy);
    change(pi, table);
}

/// A per-tick, per-actor random number that leaves the shared streams as they were.
#[inline(always)]
unsafe fn hash(pi: usize) -> u32 {
    actor_draw(pi, 0) >> 1
}

/// Shared duration for 2.8 to 3.2 second talker remarks.
#[inline(never)]
unsafe fn short_line_ticks(pi: usize) -> u16 {
    56 + (hash(pi) % 9) as u16
}

/// StartTask: the shared tasks, else the species' start.
#[inline(never)]
#[optimize(size)]
unsafe fn start_task(cx: &mut Ctx, h: &Hooks, task: Task) -> Step {
    let pi = cx.pi;
    let [op, arg] = task;
    match op {
        T_STOP_MOVING => {
            if PROP_STATE[pi] == PROP_STATE_MOVE {
                PROP_STATE[pi] = PROP_STATE_IDLE;
            }
            Step::Done
        }
        T_SET_ACTIVITY => {
            PROP_STATE[pi] = PROP_STATE_IDLE;
            if arg == ACT_CROUCHIDLE && (h.clip)(arg) != NO_CLIP {
                // The crouch idle loops on until the crouch is left (`crouched`).
                TALK[pi] |= TF_CROUCHED;
            }
            Step::Done
        }
        T_WAIT | T_WAIT_RANDOM | T_WAIT_FACE_ENEMY => {
            let mut ticks = tenths_to_ticks(arg);
            if op == T_WAIT_RANDOM {
                ticks = (hash(pi) % (ticks as u32 + 1)) as u16;
            }
            if ticks == 0 {
                return Step::Done;
            }
            WAIT_UNTIL[pi] = SIM_NOW.wrapping_add(ticks);
            Step::Running
        }
        T_WAIT_INDEFINITE | T_WAIT_PVS => Step::Running,
        T_FACE_IDEAL
            if SCHED[pi] == S_ALERT_FACE && PROP_KIND[pi] == 9 && WAIT_UNTIL[pi] != u16::MAX =>
        {
            Step::Running
        }
        // Enemy facing is already handled by the senses.
        T_FACE_IDEAL | T_FACE_ENEMY | T_FACE_HINTNODE => Step::Done,
        // The cry itself is monster_voice's, on the same think.
        T_SOUND_WAKE => {
            // CBarney::AlertSound (BA_ATTACK3 is BA_IDLE's recording).
            if PROP_KIND[pi] == PROP_TYPE_BARNEY && ok_to_speak(cx) {
                say(pi, SP::BA_IDLE, short_line_ticks(pi));
            }
            Step::Done
        }
        T_SET_SCHEDULE => {
            let table = (h.of_type)(cx, arg, 0);
            change(pi, table);
            Step::Changed
        }
        T_SET_FAIL_SCHEDULE => {
            FAIL[pi] = arg;
            Step::Done
        }
        T_SUGGEST_STATE => {
            set_ideal(pi, arg);
            Step::Done
        }
        T_REMEMBER => {
            MIND[pi] |= (arg & 3) << MIND_MEM_SHIFT;
            Step::Done
        }
        T_STORE_LASTPOSITION => {
            let p = PROP_POS[pi];
            LAST_POS[pi] = [p[0] as i16, p[1] as i16, p[2] as i16];
            Step::Done
        }
        T_CLEAR_LASTPOSITION => {
            LAST_POS[pi] = [0; 3];
            Step::Done
        }
        T_GET_PATH_TO_LASTPOSITION => {
            MOVE_GOAL[pi] = LAST_POS[pi];
            MIND[pi] &= !MIND_GOAL_ENEMY;
            Step::Done
        }
        // FindHintNode: the cook keeps no hint types, so no node carries one.
        T_FIND_HINTNODE | T_GET_PATH_TO_HINTNODE => Step::Failed,
        T_CLEAR_HINTNODE | T_PLAY_ACTIVE_IDLE => Step::Done,
        T_FIND_COVER_FROM_ORIGIN | T_FIND_COVER_FROM_BEST_SOUND | T_FIND_COVER_FROM_ENEMY => {
            // FindCover from the threat's eye: its own origin, the best sound the species
            // listens for, or the enemy.
            let eye = match op {
                T_FIND_COVER_FROM_ORIGIN => {
                    let p = PROP_POS[pi];
                    [p[0], p[1] + model_def(PROP_KIND[pi]).target_h, p[2]]
                }
                T_FIND_COVER_FROM_BEST_SOUND => {
                    match noise_heard_kind(PROP_POS[pi], h.sound_mask) {
                        Some((p, _)) => p,
                        None => return Step::Failed,
                    }
                }
                _ => {
                    if cx.target == PROP_TARGET_NONE {
                        return Step::Failed;
                    }
                    [cx.aim[0], cx.aim[1] + VIEW_HEIGHT, cx.aim[2]]
                }
            };
            match nav_cover_goal(cx.m, cx.sight, pi, eye) {
                Some(c) => {
                    MOVE_GOAL[pi] = [c[0] as i16, c[1] as i16, c[2] as i16];
                    MIND[pi] &= !MIND_GOAL_ENEMY;
                    Step::Done
                }
                None => Step::Failed,
            }
        }
        T_GET_PATH_TO_ENEMY => {
            if cx.target == PROP_TARGET_NONE {
                return Step::Failed;
            }
            MIND[pi] |= MIND_GOAL_ENEMY;
            Step::Done
        }
        T_RUN_PATH | T_WALK_PATH => {
            if op == T_RUN_PATH {
                MIND[pi] |= MIND_RUN;
            } else {
                MIND[pi] &= !MIND_RUN;
            }
            PROP_STATE[pi] = PROP_STATE_MOVE;
            Step::Done
        }
        T_WAIT_FOR_MOVEMENT => {
            PROP_STATE[pi] = PROP_STATE_MOVE;
            Step::Running
        }
        T_TURN_LEFT => {
            let yaw = prop_yaw_value(PROP_YAW[pi]) as u32;
            let turned = (yaw + arg as u32 * 4096 / 360) & 0x0fff;
            PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], turned as u16);
            Step::Done
        }
        // GetSmallFlinchActivity: the hit limb's pain pose; main holds the think while the
        // hit flash plays it, and the next think ends the task.
        T_SMALL_FLINCH => {
            PROP_STATE[pi] = PROP_STATE_IDLE;
            if !prop_can_flinch(pi) {
                return Step::Done;
            }
            let n = prop_flinch_clip(pi, cx.hurt & crate::monster_damage::GROUP);
            if n <= 1 {
                return Step::Done;
            }
            // The flash counts from this tick, as the hit's own flash would have.
            PROP_HIT_FLASH[pi] = crate::monster_damage::FLINCH | (n - 1).min(127);
            if h.flinch_guard {
                FLINCH_GUARD[pi] = (ZOMBIE_FLINCH_GUARD + 1).saturating_sub(n);
            }
            Step::Running
        }
        // The activity's clip, played once (a species without it goes on at once).
        T_PLAY_SEQUENCE | T_SQUID_HOPTURN | T_PLAY_SEQUENCE_FACE_ENEMY => {
            let clip = (h.clip)(if op == T_SQUID_HOPTURN { op } else { arg });
            if TALK[pi] & TF_CROUCHED != 0 && (arg == ACT_CROUCH || arg == ACT_CROUCHIDLE) {
                // Already down: the crouch idle goes on.
                return Step::Done;
            }
            if arg == ACT_STAND {
                TALK[pi] &= !TF_CROUCHED;
            }
            let ticks = if clip == NO_CLIP {
                0
            } else {
                actor_clip_ticks(pi, clip as usize)
            };
            if ticks == 0 {
                played(pi, op, arg);
                return Step::Done;
            }
            PROP_STATE[pi] = PROP_STATE_IDLE;
            SHOW[pi] = (SHOW[pi] & SHOW_DANCED) | clip;
            WAIT_UNTIL[pi] = SIM_NOW.wrapping_add(ticks);
            Step::Running
        }
        // ---- the talk monsters' tasks (CTalkMonster::StartTask) ----
        T_TLK_HEADRESET => {
            // The head returns ahead (no task aims it) and the talk target goes.
            TALK_TARGET[pi] = PROP_TARGET_NONE;
            Step::Done
        }
        T_TLK_STOPSHOOTING => {
            // PlaySentence(TLK_NOSHOOT, 2.8 to 3.2 s), whether or not it may speak.
            remark(
                pi,
                lines::SCARED,
                1,
                line(pi, SP::BA_SCARED, SP::SC_PLFEAR),
                short_line_ticks(pi),
            );
            Step::Done
        }
        T_TLK_STARE => {
            // FIdleStare: while it may speak, the stare line and its 5 to 7.5 s, then the
            // player as the talk target when he is in talk range.
            if ok_to_speak(cx) {
                remark(
                    pi,
                    lines::STARE,
                    1,
                    line(pi, SP::BA_STARE, NO_LINE),
                    100 + (hash(pi) % 51) as u16,
                );
                TALK_TARGET[pi] = if player_in_talk_range(cx) {
                    PROP_TARGET_PLAYER
                } else {
                    PROP_TARGET_NONE
                };
            }
            Step::Done
        }
        T_TLK_HELLO => {
            idle_hello(cx);
            Step::Done
        }
        T_TLK_SPEAK => {
            idle_speak(cx);
            Step::Done
        }
        T_TLK_LOOK_AT_CLIENT | T_TLK_CLIENT_STARE | T_FACE_PLAYER => {
            if op == T_FACE_PLAYER && PROP_STATE[pi] != PROP_STATE_MOVE_AWAY_FACE {
                // The move away's face (a move away that failed has not begun it).
                PROP_STATE[pi] = PROP_STATE_MOVE_AWAY_FACE;
                PROP_MOVE_COOLDOWN[pi] = MOVE_AWAY_FACE_TICKS;
            }
            WAIT_UNTIL[pi] = SIM_NOW.wrapping_add(tenths_to_ticks(arg));
            Step::Running
        }
        T_TLK_EYECONTACT | T_WALK_PATH_FOR_UNITS | T_TLK_RESPOND => Step::Running,
        T_TLK_IDEALYAW => {
            // Turn to within 45 degrees of the talk target, at once: the port's actors reach
            // their ideal yaw in the same think. No talk target, no turn.
            let Some(at) = talk_target_pos(cx) else {
                return Step::Done;
            };
            let pos = PROP_POS[pi];
            let to = yaw_from_vec(at[0] - pos[0], at[2] - pos[2]) as i32;
            let yaw = prop_yaw_value(PROP_YAW[pi]) as i32;
            let mut d = (to - yaw) & 0x0fff;
            if d >= 2048 {
                d -= 4096;
            }
            let turn = if d < 0 {
                (d + 512).min(0)
            } else {
                (d - 512).max(0)
            };
            PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], ((yaw + turn) & 0x0fff) as u16);
            Step::Done
        }
        // MoveToTarget starts at ACT_WALK (or ACT_WALK_SCARED). Shared
        // tasks run again below on this think, so only RunTask may move.
        T_MOVE_TO_TARGET_RANGE | T_MOVE_TO_TARGET_RANGE_SCARED => {
            TALK[pi] &= !TF_ROUTE_FAILED;
            MOVE_GOAL[pi] = cx.player_pos.map(|v| v as i16);
            prop_nav_cache_invalidate(pi);
            MIND[pi] &= !MIND_RUN;
            Step::Running
        }
        T_FACE_TARGET => {
            let p = cx.player_pos;
            prop_face_point(pi, [p[0], p[1] + VIEW_HEIGHT, p[2]]);
            Step::Done
        }
        T_MOVE_AWAY_PATH => {
            talk_move_away_begin(pi);
            Step::Done
        }
        T_CANT_FOLLOW => {
            // StopFollowing(FALSE) and PlaySentence(TLK_STOP, 2 to 2.5 s).
            prop_scientist_set_flag(pi, PROP_SCI_FOLLOWING, false);
            TALK_TARGET[pi] = PROP_TARGET_PLAYER;
            remark(
                pi,
                lines::STOP,
                1,
                line(pi, SP::BA_STOP, SP::SC_STOP),
                40 + (hash(pi) % 11) as u16,
            );
            Step::Done
        }
        T_PLAY_SEQUENCE_FACE_TARGET | T_HEAL => {
            if op == T_PLAY_SEQUENCE_FACE_TARGET && arg == ACT_ARM {
                prop_attack_cooldown_set(pi, scientist_logic::HEAL_TOTAL_TICKS);
            }
            PROP_STATE[pi] = PROP_STATE_IDLE;
            Step::Running
        }
        T_SAY_HEAL => {
            // Talk(2), the leader as the talk target and PlaySentence(SC_HEAL, 2 s), whether
            // or not it may speak.
            TALK_TARGET[pi] = PROP_TARGET_PLAYER;
            remark(pi, lines::HEAL, 1, SP::SC_HEAL, 40);
            Step::Done
        }
        T_SCREAM => {
            scream(cx);
            Step::Done
        }
        T_RANDOM_SCREAM => {
            if (hash(pi) % 10) < arg as u32 {
                scream(cx);
            }
            Step::Done
        }
        T_SAY_FEAR => {
            // While it may speak, the enemy as the talk target and PlaySentence(SC_PLFEAR at
            // the player, else SC_FEAR, 5 s). The task is held for the port's measured fear
            // (slFear's stop, turn and line before the run, FEAR_TICKS) where the SDK's
            // FACE_ENEMY turns at the yaw speed.
            if ok_to_speak(cx) {
                TALK_TARGET[pi] = cx.target;
                if cx.target == PROP_TARGET_PLAYER {
                    remark(pi, lines::SCARED, 1, SP::SC_PLFEAR, 100);
                } else {
                    say(pi, SP::SCI_FEAR, 100);
                }
            }
            WAIT_UNTIL[pi] = SIM_NOW.wrapping_add(scientist_logic::FEAR_TICKS);
            PROP_STATE[pi] = PROP_STATE_IDLE;
            Step::Running
        }
        T_RUN_PATH_SCARED => {
            let g = MOVE_GOAL[pi];
            if dist2_xz(PROP_POS[pi], [g[0] as i32, g[1] as i32, g[2] as i32]) <= 16 * 16 {
                // Already in cover: a crouch stays a crouch.
                return Step::Done;
            }
            MIND[pi] |= MIND_RUN;
            TALK[pi] &= !TF_CROUCHED;
            SHOW[pi] = (SHOW[pi] & SHOW_DANCED) | (h.clip)(T_RUN_PATH_SCARED);
            Step::Running
        }
        T_SPECIES.. => (h.task)(cx, op, arg, false),
        _ => Step::Done,
    }
}

/// RunTask: the shared tasks still running, else the species' attack.
#[inline(never)]
#[optimize(size)]
unsafe fn run_task(cx: &mut Ctx, h: &Hooks, task: Task) -> Step {
    let pi = cx.pi;
    let [op, arg] = task;
    match op {
        T_FACE_IDEAL => {
            let goal = WAIT_UNTIL[pi];
            let yaw = slave_alert_turn(prop_yaw_value(PROP_YAW[pi]), goal);
            PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], yaw);
            if yaw == goal {
                Step::Done
            } else {
                Step::Running
            }
        }
        T_WAIT | T_WAIT_RANDOM | T_WAIT_FACE_ENEMY => {
            if time_reached(SIM_NOW, WAIT_UNTIL[pi]) {
                Step::Done
            } else {
                Step::Running
            }
        }
        T_PLAY_SEQUENCE | T_SQUID_HOPTURN | T_PLAY_SEQUENCE_FACE_ENEMY => {
            if time_reached(SIM_NOW, WAIT_UNTIL[pi]) {
                SHOW[pi] |= NO_CLIP;
                played(pi, op, arg);
                Step::Done
            } else {
                Step::Running
            }
        }
        // ---- CTalkMonster::RunTask ----
        T_TLK_LOOK_AT_CLIENT | T_TLK_CLIENT_STARE => {
            // Only an idle monster that stands and is silent watches.
            if state(pi) != ST_IDLE || PROP_STATE[pi] == PROP_STATE_MOVE || talking(pi) {
                return Step::Failed;
            }
            let p = cx.player_pos;
            // IdleHeadTurn: the head follows him; the body turns once he leaves its range.
            look_at(pi, [p[0], p[1] + VIEW_HEIGHT, p[2]], true);
            if op == T_TLK_CLIENT_STARE
                && (dist2_xz(p, PROP_POS[pi]) > TLK_STARE_DIST * TLK_STARE_DIST
                    || !player_looks_at(pi))
            {
                return Step::Failed;
            }
            if time_reached(SIM_NOW, WAIT_UNTIL[pi]) {
                Step::Done
            } else {
                Step::Running
            }
        }
        T_TLK_RESPOND => {
            // IdleRespond. Before the disaster the scientist's answer comes from `sci_talk` at the tick the
            // question set (its measured gap); the task ends once it is said or dropped.
            if crate::prop_awaits_answer(pi) && cx.in_pvs {
                return Step::Running;
            }
            if !prop_scientist_flag(pi, PROP_SCI_PREDISASTER) {
                remark(
                    pi,
                    lines::ANSWER,
                    lines::ANSWERS,
                    NO_LINE,
                    short_line_ticks(pi),
                );
            }
            Step::Done
        }
        T_TLK_EYECONTACT => {
            // While it stands and talks, it looks at its talk target (IdleHeadTurn; the body
            // turns once the target leaves the head's range).
            match talk_target_pos(cx) {
                Some(at) if PROP_STATE[pi] != PROP_STATE_MOVE && talking(pi) => {
                    look_at(pi, at, true);
                    Step::Running
                }
                _ => Step::Done,
            }
        }
        T_MOVE_TO_TARGET_RANGE | T_MOVE_TO_TARGET_RANGE_SCARED => {
            follow_step(cx, arg, op == T_MOVE_TO_TARGET_RANGE_SCARED)
        }
        T_WALK_PATH_FOR_UNITS => {
            // The port's move away walks its 100 units; it ends facing the player.
            if PROP_STATE[pi] == PROP_STATE_MOVE_AWAY {
                tick_talk_move_away(cx.m, cx.movers, pi, cx.player_pos);
                Step::Running
            } else {
                Step::Done
            }
        }
        T_FACE_PLAYER => {
            if tick_talk_move_away(cx.m, cx.movers, pi, cx.player_pos) {
                Step::Running
            } else {
                Step::Done
            }
        }
        T_WAIT_PVS => {
            if cx.in_pvs {
                Step::Done
            } else {
                Step::Running
            }
        }
        T_WAIT_FOR_MOVEMENT => {
            // CTalkMonster::RunTask checks for a greeting and conversation
            // while walking. An active listener keeps the actor's attention.
            // head_tick handles that gaze and sci_talk handles scientist hellos.
            if prop_is_human(PROP_KIND[pi])
                && SIM_NOW & 1 == 0
                && !(talking(pi) && TALK_TARGET[pi] != PROP_TARGET_NONE)
            {
                idle_hello(cx);
                if talk_lines::banter_due(SPOKE[pi], true, actor_draw(pi, 17)) {
                    idle_speak(cx);
                }
            }
            let speed = if h.speed != 0 {
                h.speed as i32
            } else {
                let s = model_def(PROP_KIND[pi]).speed as i32;
                if s > 0 {
                    s
                } else {
                    HEADCRAB_SPEED
                }
            };
            if MIND[pi] & MIND_GOAL_ENEMY != 0 {
                if cx.target == PROP_TARGET_NONE {
                    return Step::Failed;
                }
                PROP_STATE[pi] = PROP_STATE_MOVE;
                if !(h.hold)(cx) {
                    let paused = PROP_MOVE_COOLDOWN[pi] != 0;
                    if !prop_move_towards_point(cx.m, cx.movers, pi, cx.aim, speed)
                        && !paused
                        && PROP_MOVE_COOLDOWN[pi] != 0
                    {
                        // MoveExecute: neither the straight walk nor a node route goes on
                        // (a wall, an edge it will not walk off), so the route cannot be
                        // refreshed and the task fails: the schedule's failure runs (the
                        // bullsquid spits from where it stands).
                        PROP_STATE[pi] = PROP_STATE_IDLE;
                        return Step::Failed;
                    }
                } else if h.hold_idle {
                    PROP_STATE[pi] = PROP_STATE_IDLE;
                }
                // The chase goes on until a condition interrupts it.
                return Step::Running;
            }
            goal_step(cx, speed)
        }
        T_RUN_PATH_SCARED => {
            // CScientist::RunTask: a scream 8 times in 32 thinks (10 Hz), half that a tick.
            if hash(pi) % 32 < 4 {
                scream(cx);
            }
            let s = goal_step(cx, h.speed as i32);
            if s == Step::Done {
                SHOW[pi] |= NO_CLIP;
            }
            s
        }
        T_SAY_FEAR => {
            if time_reached(SIM_NOW, WAIT_UNTIL[pi]) {
                Step::Done
            } else {
                Step::Running
            }
        }
        T_PLAY_SEQUENCE_FACE_TARGET | T_HEAL => {
            // slHeal's needle: the port's measured shot (scientist_heal_tick) over the three
            // tasks, its ticks left on the attack cooldown byte (it counts down by itself).
            let left = prop_attack_cooldown(pi);
            let floor = match (op, arg) {
                (T_HEAL, _) => scientist_logic::HEAL_RETURN_TICKS,
                (_, ACT_ARM) => {
                    scientist_logic::HEAL_SHOT_TICKS + scientist_logic::HEAL_RETURN_TICKS
                }
                _ => 0,
            };
            if left <= floor {
                return Step::Done;
            }
            scientist_heal_tick(pi, left, cx.player_pos, cx.health);
            Step::Running
        }
        T_SPECIES.. => (h.task)(cx, op, arg, true),
        _ => Step::Running,
    }
}

unsafe fn no_pre(_: &mut Ctx) -> bool {
    false
}

/// Walk or run to `MOVE_GOAL` at `speed`; done within 16 units.
#[optimize(size)]
unsafe fn goal_step(cx: &mut Ctx, speed: i32) -> Step {
    let pi = cx.pi;
    let g = MOVE_GOAL[pi];
    let goal = [g[0] as i32, g[1] as i32, g[2] as i32];
    if dist2_xz(PROP_POS[pi], goal) <= 16 * 16 {
        PROP_STATE[pi] = PROP_STATE_IDLE;
        return Step::Done;
    }
    PROP_STATE[pi] = PROP_STATE_MOVE;
    prop_move_towards_point(cx.m, cx.movers, pi, goal, speed);
    Step::Running
}

/// A played sequence's effect: Barney's draw leaves the gun drawn (BARNEY_AE_DRAW).
#[optimize(size)]
unsafe fn played(pi: usize, op: u8, arg: u8) {
    if op == T_PLAY_SEQUENCE_FACE_ENEMY && arg == ACT_ARM {
        TALK[pi] |= TF_GUN;
    }
    if (arg == ACT_CROUCH || arg == ACT_CROUCHIDLE) && op != T_SQUID_HOPTURN {
        // The scientist is down: the crouch idle holds until the crouchstand.
        if let Some(h) = hooks(PROP_KIND[pi]) {
            if (h.clip)(ACT_CROUCHIDLE) != NO_CLIP {
                TALK[pi] |= TF_CROUCHED;
            }
        }
    }
}

// ---- the talk monsters (CTalkMonster) ----

/// TLK_STARE_DIST: closer than this and looking at it, the player is staring.
const TLK_STARE_DIST: i32 = 128;

/// A sentence group the map bank does not hold: the line is silent, its timing holds.
const NO_LINE: u8 = u8::MAX;

/// The talker's line for a CTalkMonster group: Barney's slot or the scientist's.
unsafe fn line(pi: usize, barney: u8, scientist: u8) -> u8 {
    if PROP_KIND[pi] == PROP_TYPE_BARNEY {
        barney
    } else {
        scientist
    }
}

/// CTalkMonster::PlaySentence: Talk(`ticks`), the talk lock for the line plus two seconds,
/// the group's first line from the map bank (`slot`, silent when the bank lacks it or for
/// `NO_LINE`) and bit_saidHelloPlayer.
#[inline(never)]
#[optimize(size)]
unsafe fn say(pi: usize, slot: u8, ticks: u16) {
    if slot != NO_LINE {
        let id = setpiece_sfx::id(slot);
        if id != u8::MAX {
            let _ = crate::talker_say(id, pi);
        }
    }
    crate::talker_line(
        pi,
        crate::TALKING_VOICE_CUE | crate::TALKING_VOICE_AUTONOMOUS,
        ticks,
    );
}

/// CBarney::TakeDamage by the player, 4 s whoever else talks: BA_MAD once he is provoked,
/// else BA_SHOT.
#[cold]
pub(crate) unsafe fn barney_shot(pi: usize, mad: bool) {
    remark(
        pi,
        if mad { lines::MAD } else { lines::SHOT },
        1,
        NO_LINE,
        80,
    );
}

/// PlaySentence of one of `n` lines from `at` in the room's post-disaster talk
/// (`hl_format::voice_window::talk`), or the bank's `slot` on a map without them.
#[inline(never)]
#[optimize(size)]
unsafe fn remark(pi: usize, at: u8, n: u8, slot: u8, ticks: u16) {
    let id = lines::FIRST + line(pi, lines::SPEAKER, 0) + at + (hash(pi) >> 3) as u8 % n;
    if !sfx::has_line(id) {
        return say(pi, slot, ticks);
    }
    let _ = crate::talker_say(id, pi);
    crate::talker_line(
        pi,
        crate::TALKING_VOICE_CUE | crate::TALKING_VOICE_AUTONOMOUS,
        ticks,
    );
}

/// Where talker `cx.pi` looks while it talks: the player's eye, its talk target's head, or
/// nowhere (no target, or one that is gone).
unsafe fn talk_target_pos(cx: &Ctx) -> Option<[i32; 3]> {
    talk_target_at(cx.pi, cx.player_pos)
}

#[optimize(size)]
unsafe fn talk_target_at(pi: usize, player_pos: [i32; 3]) -> Option<[i32; 3]> {
    match TALK_TARGET[pi] {
        PROP_TARGET_PLAYER => {
            let p = player_pos;
            Some([p[0], p[1] + VIEW_HEIGHT, p[2]])
        }
        t if (t as usize) < LIVE_PROPS && PROP_ACTIVE[t as usize] != 0 => {
            let p = PROP_POS[t as usize];
            Some([p[0], p[1] + 64, p[2]])
        }
        _ => None,
    }
}

/// The signed q12 turn from yaw `from` to yaw `to`, the short way.
#[inline(always)]
fn yaw_delta(to: u16, from: u16) -> i32 {
    let d = (to.wrapping_sub(from) & 0x0fff) as i32;
    if d > 2048 {
        d - 4096
    } else {
        d
    }
}

/// IdleHeadTurn toward `at`: the head turns within its controller's range. With `body`,
/// a target past that range turns the body as well, until the head is near its middle.
/// A talker with no head controller turns its body.
#[optimize(size)]
unsafe fn look_at(pi: usize, at: [i32; 3], body: bool) {
    HEAD_AIMED = true;
    let Some((lo, hi)) = head_range_q12(PROP_KIND[pi]) else {
        if body {
            prop_face_point(pi, at);
        }
        return;
    };
    let pos = PROP_POS[pi];
    let (dx, dz) = (at[0] - pos[0], at[2] - pos[2]);
    if dx == 0 && dz == 0 {
        return;
    }
    let want = yaw_from_vec(dx, dz);
    let mut d = yaw_delta(want, prop_yaw_value(PROP_YAW[pi]));
    if body {
        if d < lo || d > hi {
            HEAD_BODY[pi] = true;
        }
        if HEAD_BODY[pi] {
            prop_face_point(pi, at);
            d = yaw_delta(want, prop_yaw_value(PROP_YAW[pi]));
            HEAD_BODY[pi] = d.abs() > hi.min(-lo) / 4;
        }
    }
    HEAD_WANT[pi] = d.clamp(lo, hi) as i16;
}

/// SetBoneController(0, `degrees`) of a seated scientist (SittingThink): the head turns
/// there at once, in the controller's sense (the port's yaw turns the other way).
pub(crate) unsafe fn seat_head(pi: usize, degrees: i32) {
    if pi < LIVE_PROPS {
        let q = (-degrees * 4096 / 360) as i16;
        HEAD_WANT[pi] = q;
        HEAD_YAW[pi] = q;
    }
}

/// The default aim is a live listener. Only a waiting G-Man in idle01
/// watches the player otherwise. Preserve any explicit aim set by the AI.
#[inline(never)]
#[optimize(size)]
unsafe fn idle_head(pi: usize, player: [i32; 3], watch_player: bool) {
    HEAD_WANT[pi] = 0;
    HEAD_BODY[pi] = false;
    let listener = if talking(pi) {
        talk_target_at(pi, player)
    } else {
        None
    };
    if let Some(at) = scientist_logic::idle_gaze(watch_player, player, listener) {
        let aimed = HEAD_AIMED;
        look_at(pi, at, false);
        HEAD_AIMED = aimed;
    }
}

/// After talker `pi`'s think: a task that did not aim the head leaves it on the talk target
/// while it talks (CTalkMonster::RunTask's default), else straight ahead; the drawn head
/// then turns toward that.
#[optimize(size)]
pub(crate) unsafe fn head_tick(pi: usize, player_pos: [i32; 3]) {
    if pi >= LIVE_PROPS {
        return;
    }
    if !HEAD_AIMED {
        // Talk monsters do not default to watching Gordon.
        idle_head(pi, player_pos, false);
    }
    HEAD_AIMED = false;
    let (now, want) = (HEAD_YAW[pi] as i32, HEAD_WANT[pi] as i32);
    HEAD_YAW[pi] = (now + (want - now).clamp(-HEAD_STEP, HEAD_STEP)) as i16;
}

/// The head turn to draw on actor `pi` (q12 off the body). A dead actor holds its head
/// straight.
#[optimize(size)]
pub(crate) unsafe fn head_yaw(pi: usize, clip: usize, player: &[i32; 3]) -> i16 {
    if pi >= LIVE_PROPS {
        return 0;
    }
    if PROP_HEALTH[pi] == 0 {
        HEAD_YAW[pi] = 0;
        HEAD_WANT[pi] = 0;
    } else if PROP_KIND[pi] == gman_damage::PROP_KIND {
        // Free waits only. A scripted idle, gesture or walk owns its pose.
        HEAD_YAW[pi] = 0;
        if PROP_STATE[pi] == PROP_STATE_IDLE && !prop_script_busy(pi) {
            idle_head(pi, *player, clip == 0);
            HEAD_YAW[pi] = HEAD_WANT[pi];
        }
    }
    HEAD_YAW[pi]
}

/// FindNearestFriend(TRUE): the player alive, within 500 units between the tops of the
/// hulls and in clear sight.
#[optimize(size)]
unsafe fn player_in_talk_range(cx: &Ctx) -> bool {
    let (pos, p) = (PROP_POS[cx.pi], cx.player_pos);
    let (top, player_top) = ([pos[0], pos[1] + 72, pos[2]], [p[0], p[1] + 36, p[2]]);
    LOGIC_PLAYER_HEALTH != 0
        && scientist_logic::friend_in_talk_range(top, player_top)
        && actor_sight_clear(cx.m, cx.sight, top, player_top)
}

/// FIdleHello for Barney (the scientist's greeting is `sci_talk`'s): while he may speak
/// and has not greeted, the player in talk range, in his view cone and in sight is greeted
/// (BA_HELLO, 3 to 3.5 s). A pre-disaster Barney has no greeting group (TLK_PHELLO is
/// NULL): he stays silent but counts as having greeted.
#[optimize(size)]
unsafe fn idle_hello(cx: &mut Ctx) {
    let pi = cx.pi;
    if PROP_KIND[pi] != PROP_TYPE_BARNEY
        || !ok_to_speak(cx)
        || prop_scientist_flag(pi, PROP_SCI_HELLO_SAID)
        || !player_in_talk_range(cx)
    {
        return;
    }
    let (pos, p) = (PROP_POS[pi], cx.player_pos);
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    if !senses::in_view_cone(
        PROP_KIND[pi],
        sincos::sin_q12(yaw),
        sincos::sin_q12((yaw + 1024) & 0x0fff),
        p[0] - pos[0],
        p[2] - pos[2],
    ) {
        return;
    }
    TALK_TARGET[pi] = PROP_TARGET_PLAYER;
    if !prop_scientist_flag(pi, PROP_SCI_PREDISASTER) {
        remark(
            pi,
            lines::HELLO,
            1,
            SP::BA_HELLO,
            60 + (hash(pi) % 11) as u16,
        );
    }
    prop_scientist_set_flag(pi, PROP_SCI_HELLO_SAID, true);
}

/// FIdleSpeak (TASK_TLK_SPEAK): while it may speak, a follower remarks on the player's
/// wounds, once each at half, a quarter and an eighth of full health (worst first); else a
/// question to a friend near and standing (three times in four), who listens and answers;
/// else one time in two a remark to the player in talk range; else it says nothing, keeps
/// quiet for 3 s and opens the talk lock. The lines take 2.8 to 3.2 s (4.8 to 5.2 s before
/// the disaster, when Barney has none and the scientist's are `sci_talk`'s).
#[inline(never)]
#[optimize(size)]
unsafe fn idle_speak(cx: &mut Ctx) {
    let pi = cx.pi;
    let pre = prop_scientist_flag(pi, PROP_SCI_PREDISASTER);
    if (pre && PROP_KIND[pi] != PROP_TYPE_BARNEY) || !ok_to_speak(cx) {
        return;
    }
    let r = hash(pi);
    let ticks = (if pre { 96 } else { 56 }) + ((r >> 4) % 9) as u16;
    if prop_scientist_flag(pi, PROP_SCI_FOLLOWING) {
        let k = scientist_logic::player_hurt_remark(*cx.health, SAID[pi]);
        if k < 3 {
            SAID[pi] |= 1 << k;
            TALK_TARGET[pi] = PROP_TARGET_PLAYER;
            return remark(pi, lines::PLAYER_HURT + k, 1, NO_LINE, ticks);
        }
    }
    let friend = nearest_friend(cx.m, cx.sight, cx.nprops, pi);
    if friend != usize::MAX && PROP_STATE[friend] != PROP_STATE_MOVE && r % 100 < 75 {
        TALK_TARGET[pi] = friend as u8;
        if pre {
            say(pi, NO_LINE, ticks);
        } else {
            remark(pi, lines::QUESTION, lines::QUESTIONS, NO_LINE, ticks);
            answer_question(friend);
        }
        // SetAnswerQuestion: the friend looks at the asker and waits as long.
        TALK_TARGET[friend] = pi as u8;
        talk_for(friend, ticks, false);
    } else if (r >> 8) & 1 != 0 && player_in_talk_range(cx) {
        TALK_TARGET[pi] = PROP_TARGET_PLAYER;
        if !pre {
            remark(
                pi,
                lines::IDLE,
                lines::IDLES,
                line(pi, SP::BA_IDLE, NO_LINE),
                ticks,
            );
        }
    } else {
        talk_for(pi, 60, false);
        return crate::talker_lock_clear();
    }
    SPOKE[pi] = SPOKE[pi].saturating_add(1);
}

/// FOkToSpeak: not gagged, nobody else talking, the player alive and in its PVS, no enemy in sight.
#[optimize(size)]
unsafe fn ok_to_speak(cx: &Ctx) -> bool {
    talk_wait_ready(SIM_NOW)
        && !crate::prop_talk_gag(cx.m, cx.pi)
        && cx.in_pvs
        && LOGIC_PLAYER_HEALTH != 0
        && !(cx.target != PROP_TARGET_NONE && cx.visible)
}

/// UTIL_DotPoints from the player's view to actor `pi` against the actor's own field of view
/// (the test CTalkMonster uses for "looking at me").
#[optimize(size)]
unsafe fn player_looks_at(pi: usize) -> bool {
    let yaw = LOGIC_PLAYER_YAW;
    let (p, q) = (LOGIC_PLAYER_POS, PROP_POS[pi]);
    senses::in_view_cone(
        PROP_KIND[pi],
        sincos::sin_q12(yaw),
        sincos::sin_q12((yaw + 1024) & 0x0fff),
        q[0] - p[0],
        q[2] - p[2],
    )
}

/// The renderer reads the same gait the last movement tick selected.
#[inline(always)]
pub(crate) unsafe fn running(pi: usize) -> bool {
    MIND[pi] & MIND_RUN != 0
}

/// TASK_MOVE_TO_TARGET_RANGE and its scared variant share the same
/// walk/run band. Only the scared run has its own speed and clip.
#[optimize(size)]
unsafe fn follow_step(cx: &mut Ctx, range: u8, scared: bool) -> Step {
    let pi = cx.pi;
    let (pos, p) = (PROP_POS[pi], cx.player_pos);
    if scared {
        if hash(pi) % 64 < 4 {
            scream(cx);
        }
        if cx.target == PROP_TARGET_NONE {
            return Step::Failed;
        }
    } else {
        let eye = [p[0], p[1] + VIEW_HEIGHT, p[2]];
        prop_face_point(
            pi,
            if TALK[pi] & TF_CLIENT_LOS != 0 {
                eye
            } else {
                p
            },
        );
    }
    let r = range as i32;
    let mut goal = MOVE_GOAL[pi].map(i32::from);
    let mut d2 = dist2_xz(pos, goal);
    if scientist_logic::refresh_follow_goal(d2, dist2_3(goal, p), r) {
        // Invalidate even on the actor's off tick. Otherwise the next
        // movement can still take a waypoint toward the old destination.
        if goal != p {
            goal = p;
            TALK[pi] &= !TF_ROUTE_FAILED;
            MOVE_GOAL[pi] = p.map(|v| v as i16);
            prop_nav_cache_invalidate(pi);
        }
        d2 = if scared {
            dist2_xz(pos, p)
        } else {
            follower_distance2(pos, p)
        };
    }
    if d2 < r * r {
        // RouteClear: the next departure must not resume the previous
        // waypoint or wait out a failed step from the route just completed.
        if prop_nav_cache_get(pi, PROP_NAV_SRC_SLOT) != NAV_NODE_NONE {
            prop_nav_cache_invalidate(pi);
        }
        PROP_MOVE_COOLDOWN[pi] = 0;
        MIND[pi] &= !MIND_RUN;
        PROP_STATE[pi] = PROP_STATE_IDLE;
        if scared {
            SHOW[pi] |= NO_CLIP;
        }
        return Step::Done;
    }
    PROP_STATE[pi] = PROP_STATE_MOVE;
    let run = scientist_logic::follow_runs(d2, running(pi));
    MIND[pi] = (MIND[pi] & !MIND_RUN) | if run { MIND_RUN } else { 0 };
    if scared {
        TALK[pi] &= !TF_CROUCHED;
        SHOW[pi] = (SHOW[pi] & SHOW_DANCED)
            | if run {
                SCI_CLIP_RUN_SCARED as u8
            } else {
                NO_CLIP
            };
    }
    let speed = if scared && run {
        scientist_logic::COVER_SPEED
    } else {
        scientist_logic::script_move_speed(
            if run { 2 } else { 1 },
            MOVE_TICK,
            PROP_KIND[pi] == PROP_TYPE_BARNEY,
        ) as i32
    };
    match prop_move_towards_goal(cx.m, cx.movers, pi, goal, speed, true) {
        MoveAttempt::Moved => TALK[pi] &= !TF_ROUTE_FAILED,
        MoveAttempt::Waiting | MoveAttempt::OffTick => {}
        MoveAttempt::Blocked => {
            // Give the graph one refresh from the actual position. Only
            // another failed probe can dispatch the task's fail schedule.
            prop_nav_cache_invalidate(pi);
            if TALK[pi] & TF_ROUTE_FAILED != 0 {
                PROP_MOVE_COOLDOWN[pi] = 0;
                PROP_STATE[pi] = PROP_STATE_IDLE;
                MIND[pi] &= !MIND_RUN;
                return Step::Failed;
            }
            TALK[pi] |= TF_ROUTE_FAILED;
        }
    }
    Step::Running
}

/// The talk monsters' player conditions: SEE_CLIENT (in the view cone, in sight at the last
/// look, within the look distance) or CLIENT_UNSEEN (PrescheduleThink), and CLIENT_PUSH
/// from the push, taken on the 10 Hz think as the port's move away did.
#[optimize(size)]
unsafe fn talk_conds(cx: &mut Ctx) -> u32 {
    let pi = cx.pi;
    let (pos, p) = (PROP_POS[pi], cx.player_pos);
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let seen = TALK[pi] & TF_CLIENT_LOS != 0
        && dist2_xz(pos, p) <= senses::LOOK_DISTANCE * senses::LOOK_DISTANCE
        && senses::in_view_cone(
            PROP_KIND[pi],
            sincos::sin_q12(yaw),
            sincos::sin_q12((yaw + 1024) & 0x0fff),
            p[0] - pos[0],
            p[2] - pos[2],
        );
    let mut c = if seen { C_SEE_CLIENT } else { C_CLIENT_UNSEEN };
    if prop_client_push(pi) && MOVE_TICK & 1 == 0 {
        c |= C_CLIENT_PUSH;
    }
    c
}

/// The look at the player, on the actor's staggered look ticks.
#[optimize(size)]
unsafe fn look_at_client(cx: &Ctx) {
    let pi = cx.pi;
    let p = cx.player_pos;
    let from = prop_target(PROP_KIND[pi], PROP_POS[pi]);
    if actor_sight_clear(cx.m, cx.sight, from, [p[0], p[1] + VIEW_HEIGHT, p[2]])
        && player_seen_by_waiter(pi, p)
    {
        TALK[pi] |= TF_CLIENT_LOS;
    } else {
        TALK[pi] &= !TF_CLIENT_LOS;
    }
}

// ---- monster_barney ----

static BARNEY_HOOKS: Hooks = Hooks {
    sp: &BARNEY,
    pre: talk_pre,
    sense: barney_sense,
    attacks: barney_attacks,
    task: barney_task,
    speed: BARNEY_RUN_SPEED as u8,
    hold: never_hold,
    hold_idle: false,
    flinch_guard: false,
    schedule: barney_get_schedule,
    busy: never_busy,
    clip: barney_clip,
    // CBarney::ISoundMask.
    sound_mask: BASE_SOUNDS
        | senses::SND_CARCASS
        | senses::SND_MEAT
        | senses::SND_GARBAGE
        | senses::SND_DANGER,
    of_type: barney_of_type,
    extra: barney_conds,
    ideal: base_ideal,
};

#[inline]
unsafe fn smell_line() -> u8 {
    let id = setpiece_sfx::id(SP::BA_SMELL);
    if id == u8::MAX {
        lines::BA_SMELL
    } else {
        id
    }
}

/// Listen treats scents separately from audible noises. Only the guard has
/// meat and carcass in ISoundMask, even though both classes call TrySmellTalk.
/// Ignore scents while the cooldown or talk lock would forbid the reaction.
#[optimize(size)]
unsafe fn barney_conds(cx: &mut Ctx) -> u32 {
    let c = talk_conds(cx);
    let pi = cx.pi;
    if SCHEDULES[SCHED[pi] as usize].sounds & (senses::SND_MEAT | senses::SND_CARCASS) == 0
        || !talk_lines::smell_ready(FEAR_TIME[pi], SIM_NOW, SAID[pi] & SAID_SMELL != 0)
        || !ok_to_speak(cx)
    {
        return c;
    }
    SAID[pi] &= !SAID_SMELL;
    if !setpiece_sfx::has(SP::BA_SMELL) && !sfx::has_line(lines::BA_SMELL) {
        return c;
    }
    let [x, y, z] = PROP_POS[pi];
    for q in 0..MAX_DEBRIS + cx.nprops.min(LIVE_PROPS) {
        let Some(source) = food_source(cx.m, q) else {
            continue;
        };
        if dist2_3([x, y + 50, z], source) <= squid_meal::SMELL_RANGE * squid_meal::SMELL_RANGE {
            return c | C_SMELL;
        }
    }
    c
}

/// StartFollowing and StopFollowing clear the schedule: a +use (or a provocation) is acted
/// on at once.
#[optimize(size)]
unsafe fn talk_pre(cx: &mut Ctx) -> bool {
    let pi = cx.pi;
    if SCHED[pi] == S_IDLE_STAND {
        // A fresh actor (reset: map load, a script's end) has no schedule yet: the first think
        // chooses one (a talk monster never runs the plain slIdleStand, whose mask lacks the
        // push).
        clear_schedule(pi);
    }
    let led = prop_scientist_flag(pi, PROP_SCI_FOLLOWING);
    if led != (TALK[pi] & TF_LED != 0) {
        TALK[pi] ^= TF_LED;
        clear_schedule(pi);
    }
    false
}

/// Barney's look, on his staggered look ticks: the nearest hostile in clear sight within
/// 2,048 units (or the player once provoked). A provoked Barney keeps the player as an
/// unseen enemy within 2,048 units, so he closes in (the port's measured provoked range).
#[optimize(size)]
unsafe fn barney_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    let pi = cx.pi;
    let (target, visible) = if ai_reacquire(pi) {
        look_at_client(cx);
        let mut t = find_barney_target(cx.m, cx.sight, pi, cx.player_pos, cx.nprops);
        let v = t != PROP_TARGET_NONE;
        if !v
            && prop_scientist_flag(pi, PROP_SCI_PROVOKED)
            && dist2_xz(PROP_POS[pi], cx.player_pos) < BARNEY_ATTACK_RANGE2 * 4
        {
            t = PROP_TARGET_PLAYER;
        }
        prop_ai_set_target_visible(pi, v);
        (t, v)
    } else {
        (PROP_AI_TARGET[pi], prop_ai_target_visible(pi))
    };
    let aim = if target == PROP_TARGET_NONE {
        None
    } else {
        target_aim_point(target, cx.player_pos, cx.nprops)
    };
    let Some(aim) = aim else {
        PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
        return None;
    };
    PROP_AI_TARGET[pi] = target;
    if visible {
        prop_face_point(pi, aim);
    }
    Some((target, visible, aim))
}

/// CBarney::CheckRangeAttack1: an enemy in sight within 1,024 units, facing it within cosine
/// 0.5, and the line from his gun (55 up) reaching it past everyone else.
#[optimize(size)]
unsafe fn barney_attacks(cx: &mut Ctx) -> u32 {
    let p = cx.pos;
    if cx.d2 <= BARNEY_ATTACK_RANGE2
        && enemy_dot(cx) >= 2048
        && shot_line_reaches(cx, [p[0], p[1] + 55, p[2]])
    {
        C_CAN_RANGE_ATTACK1
    } else {
        0
    }
}

#[optimize(size)]
unsafe fn barney_get_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    let pi = cx.pi;
    let v = BarneyView {
        danger: conds & C_HEAR_SOUND != 0
            && noise_heard_kind(PROP_POS[pi], senses::SND_DANGER).is_some(),
        gun_drawn: TALK[pi] & TF_GUN != 0,
        following: prop_scientist_flag(pi, PROP_SCI_FOLLOWING),
        has_enemy: cx.target != PROP_TARGET_NONE,
    };
    // CBarney::GetSchedule: an enemy he was fighting has died and he may speak (4 s).
    let b = cx.before as usize;
    if conds & C_ENEMY_DEAD != 0 && b < LIVE_PROPS && PROP_HEALTH[b] == 0 && ok_to_speak(cx) {
        remark(pi, lines::KILL, 1, SP::BA_KILL, 80);
    }
    let ty = barney_schedule(st, conds, mem, ahead, v);
    if conds & C_SMELL != 0
        && matches!(ty, SCHED_IDLE_STAND | SCHED_ALERT_STAND | SCHED_ALERT_FACE)
        && ok_to_speak(cx)
        && talker_say(smell_line(), pi) != 0
    {
        // CBarney has no fear schedule, so his fear clock can hold
        // m_flLastSaidSmelled without touching his line-of-fire timer.
        FEAR_TIME[pi] = SIM_NOW;
        SAID[pi] |= SAID_SMELL;
        talker_line(
            pi,
            TALKING_VOICE_CUE | TALKING_VOICE_AUTONOMOUS,
            short_line_ticks(pi),
        );
    }
    ty
}

/// CTalkMonster::GetScheduleOfType's idle stand once the player is greeted: the wound lines
/// once each at three quarters and half health, the idle remark while it may speak one time
/// in 2 m_nSpeak + 1, then the watch, stare and eye contact, else the species' `stand`.
/// Before the disaster a scientist's lines are `sci_talk`'s.
#[inline(never)]
#[optimize(size)]
unsafe fn idle_stand(cx: &mut Ctx, conds: u32, stand: u8) -> u8 {
    let pi = cx.pi;
    let r = hash(pi);
    if prop_scientist_flag(pi, PROP_SCI_HELLO_SAID)
        && (stand == S_IDLE_BA_STAND || !prop_scientist_flag(pi, PROP_SCI_PREDISASTER))
    {
        let (hp, max) = (
            PROP_HEALTH[pi] as u32,
            model_def(PROP_KIND[pi]).health as u32,
        );
        let (bit, slot) = if SAID[pi] & SAID_WOUND == 0 && hp * 4 <= max * 3 {
            (SAID_WOUND, SP::BA_WOUND)
        } else if SAID[pi] & SAID_MORTAL == 0 && hp * 2 <= max {
            (SAID_MORTAL, SP::BA_MORTAL)
        } else {
            (0, 0)
        };
        if bit != 0 {
            SAID[pi] |= bit;
            let at = lines::WOUND + (bit == SAID_MORTAL) as u8;
            remark(
                pi,
                at,
                1,
                line(pi, slot, NO_LINE),
                56 + ((r >> 2) % 9) as u16,
            );
            return stand;
        }
        if ok_to_speak(cx) && talk_lines::banter_due(SPOKE[pi], false, r >> 6) {
            return S_IDLE_SPEAK;
        }
    }
    let stared = dist2_xz(cx.player_pos, PROP_POS[pi]) < TLK_STARE_DIST * TLK_STARE_DIST
        && player_looks_at(pi);
    talk_idle_stand(
        talking(pi),
        conds & C_SEE_CLIENT != 0,
        ((r >> 4) % 7) as u8,
        stared,
        stand,
    )
}

/// CBarney::GetScheduleOfType: the greeting until he has greeted, then the talk monster's
/// idle stand, and the leader's face; else the fixed tables.
#[optimize(size)]
unsafe fn barney_of_type(cx: &mut Ctx, ty: u8, conds: u32) -> u8 {
    let pi = cx.pi;
    let r = hash(pi);
    match ty {
        SCHED_IDLE_STAND => {
            if !prop_scientist_flag(pi, PROP_SCI_HELLO_SAID) {
                return S_IDLE_HELLO;
            }
            idle_stand(cx, conds, S_IDLE_BA_STAND)
        }
        SCHED_TARGET_FACE => barney_target_face(((r >> 2) % 100) as u8),
        _ => schedule_of_type(&BARNEY, ty, (r % 15) as u8, conds),
    }
}

/// The draw (ACT_ARM) is the clip after his five.
fn barney_clip(what: u8) -> u8 {
    match what {
        ACT_ARM => PROP_CLIP_ALT as u8,
        _ => NO_CLIP,
    }
}

/// TASK_RANGE_ATTACK1: one shot as the task starts (the muzzle flash, the 9 mm round, the
/// pistol sound), then the rest of the shoot sequence: a shot every 14 ticks while it goes on,
/// as retail Barney fires.
#[optimize(size)]
unsafe fn barney_task(cx: &mut Ctx, _op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    if started {
        PROP_STATE[pi] = PROP_STATE_ATTACK;
        let t = PROP_AI_TIMER[pi].saturating_sub(1);
        PROP_AI_TIMER[pi] = t;
        return if t <= 1 {
            PROP_AI_TIMER[pi] = 0;
            Step::Done
        } else {
            Step::Running
        };
    }
    let target = cx.target;
    if target == PROP_TARGET_NONE {
        return Step::Failed;
    }
    PROP_STATE[pi] = PROP_STATE_ATTACK;
    PROP_AI_TIMER[pi] = BARNEY_ATTACK_TICKS;
    barney_fire(
        cx.m,
        cx.sight,
        pi,
        cx.aim,
        cx.player_pos,
        cx.health,
        cx.armor,
    );
    Step::Running
}

/// Talk(`ticks`): it talks that long (IsTalking; 3 s for no length), for a
/// scripted_sentence or on its own.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn talk_for(pi: usize, ticks: u16, scripted: bool) {
    if pi < LIVE_PROPS {
        if LONG_SPEECH.0 as usize == pi {
            LONG_SPEECH.1 = 0;
        }
        TALK[pi] = TALK[pi] & !TF_LINE | TF_TALKING | if scripted { TF_LINE } else { 0 };
        TALK_UNTIL[pi] = SIM_NOW.wrapping_add(if ticks == 0 { 60 } else { ticks });
    }
}

/// CScientist::Scream: while it may speak, the enemy as the talk target and
/// PlaySentence(SC_SCREAM, 3 to 6 s) (its Talk(10) is overwritten by the line's).
#[optimize(size)]
unsafe fn scream(cx: &Ctx) {
    let pi = cx.pi;
    if ok_to_speak(cx) {
        TALK_TARGET[pi] = cx.target;
        say(pi, SP::SCI_SCREAM, 60 + (hash(pi) % 61) as u16);
    }
}

// ---- monster_scientist ----

static SCIENTIST_HOOKS: Hooks = Hooks {
    sp: &SCIENTIST,
    pre: talk_pre,
    sense: sci_sense,
    attacks: no_attacks,
    task: no_task,
    speed: scientist_logic::COVER_SPEED as u8,
    hold: never_hold,
    hold_idle: false,
    flinch_guard: false,
    schedule: sci_get_schedule,
    busy: sci_talk,
    clip: sci_clip,
    // CScientist::ISoundMask.
    sound_mask: BASE_SOUNDS | senses::SND_DANGER,
    of_type: sci_of_type,
    extra: talk_conds,
    ideal: sci_ideal,
};

unsafe fn no_attacks(_: &mut Ctx) -> u32 {
    0
}

unsafe fn no_task(_: &mut Ctx, _: u8, _: u8, _: bool) -> Step {
    Step::Done
}

/// DisregardEnemy: fifteen seconds without seeing it.
const SCI_FORGET: u16 = 300;
/// "Only cower every 3 seconds or so."
const SCI_COWER_EVERY: u16 = 60;

/// Ticks since m_fearTime (`u16::MAX` when it was never set).
unsafe fn fear_age(pi: usize) -> u16 {
    if TALK[pi] & TF_FEARED == 0 {
        return u16::MAX;
    }
    let age = SIM_NOW.wrapping_sub(FEAR_TIME[pi]);
    if age >= 0x8000 {
        0
    } else {
        age
    }
}

unsafe fn feared_now(pi: usize) {
    FEAR_TIME[pi] = SIM_NOW;
    TALK[pi] |= TF_FEARED;
}

pub(super) unsafe fn healing_ticks(pi: usize) -> u8 {
    if pi < LIVE_PROPS && SCHED[pi] == S_SCI_HEAL {
        let left = prop_attack_cooldown(pi);
        if left <= scientist_logic::HEAL_TOTAL_TICKS {
            return left;
        }
    }
    0
}

/// The scientist's look, on its staggered look ticks: the nearest hostile in clear sight
/// within 2,048 units, else the enemy it remembers (the player who hurt it: in sight while the
/// line to his eye is clear). Seeing it renews m_fearTime; fifteen seconds unseen and the
/// enemy is disregarded. It turns to an enemy in sight while it stands.
#[optimize(size)]
unsafe fn sci_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    let pi = cx.pi;
    if PROP_AI_TIMER[pi] != 0
        && PROP_AI_TARGET[pi] == PROP_TARGET_PLAYER
        && !matches!(
            PROP_STATE[pi],
            PROP_STATE_MOVE_AWAY | PROP_STATE_MOVE_AWAY_FACE
        )
    {
        // A hit (or a shot) gave it the player just now (the timer is the move away's
        // otherwise).
        PROP_AI_TIMER[pi] = 0;
        feared_now(pi);
    }
    let (target, visible) = if ai_reacquire(pi) {
        look_at_client(cx);
        let found = find_scientist_threat(cx.m, cx.sight, pi, cx.nprops);
        let (t, v) = if found != PROP_TARGET_NONE {
            (found, true)
        } else if PROP_AI_TARGET[pi] == PROP_TARGET_PLAYER {
            let p = PROP_POS[pi];
            let eye = [p[0], p[1] + 64, p[2]];
            let pp = cx.player_pos;
            (
                PROP_TARGET_PLAYER,
                actor_sight_clear(cx.m, cx.sight, eye, [pp[0], pp[1] + VIEW_HEIGHT, pp[2]]),
            )
        } else {
            (PROP_AI_TARGET[pi], false)
        };
        if v {
            feared_now(pi);
        }
        prop_ai_set_target_visible(pi, v);
        (t, v)
    } else {
        (PROP_AI_TARGET[pi], prop_ai_target_visible(pi))
    };
    let aim = if target == PROP_TARGET_NONE || fear_age(pi) > SCI_FORGET {
        None
    } else {
        target_aim_point(target, cx.player_pos, cx.nprops)
    };
    let Some(aim) = aim else {
        PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
        return None;
    };
    PROP_AI_TARGET[pi] = target;
    if visible && PROP_STATE[pi] != PROP_STATE_MOVE {
        prop_face_point(pi, aim);
    }
    Some((target, visible, aim))
}

#[optimize(size)]
unsafe fn sci_get_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    let pi = cx.pi;
    let pos = PROP_POS[pi];
    let heard = conds & C_HEAR_SOUND != 0;
    let t = cx.target;
    let hated = t != PROP_TARGET_NONE && {
        let r = if t == PROP_TARGET_PLAYER {
            if prop_scientist_flag(pi, PROP_SCI_PROVOKED) {
                senses::R_HT
            } else {
                senses::R_AL
            }
        } else if (t as usize) < LIVE_PROPS {
            senses::relation(PROP_KIND[pi], PROP_KIND[t as usize])
        } else {
            senses::R_NO
        };
        r == senses::R_DL || r == senses::R_HT
    };
    // Only a calm follower uses the range or its heal deadline.
    let following = prop_scientist_flag(pi, PROP_SCI_FOLLOWING);
    let range = scientist_logic::HEAL_OFFER_RANGE;
    let near = following && !hated && dist2_3(pos, cx.player_pos) <= range * range;
    let v = ScientistView {
        danger: heard && noise_heard_kind(pos, senses::SND_DANGER).is_some(),
        scary: heard && noise_heard_kind(pos, senses::SND_DANGER | senses::SND_COMBAT).is_some(),
        may_cower: fear_age(pi) > SCI_COWER_EVERY,
        following,
        hated,
        near,
        can_heal: near
            && scientist_logic::heal_wanted(*cx.health)
            && scientist_logic::heal_remaining(&PROP_NEAR_ENTS[pi], AI_TICK) == 0,
    };
    let ty = scientist_schedule(st, conds, mem, ahead, v);
    if ty == SCHED_STARTLE {
        feared_now(pi);
    }
    ty
}

/// CScientist::GetIdealState (a hurt follower stops following).
#[optimize(size)]
unsafe fn sci_ideal(cx: &mut Ctx, st: u8, ideal: u8, conds: u32, has_enemy: bool, sound: u8) -> u8 {
    let pi = cx.pi;
    let led = prop_scientist_flag(pi, PROP_SCI_FOLLOWING);
    let (next, drop) = scientist_ideal_state(st, ideal, conds, has_enemy, sound, led);
    if drop {
        prop_scientist_set_flag(pi, PROP_SCI_FOLLOWING, false);
        TALK[pi] &= !TF_LED;
    }
    next
}

/// CScientist::GetScheduleOfType: the talk monster's idle stand (the hello, question and
/// answer lines are the port's measured attempts in `sci_talk`) and the leader's face; a
/// scientist down in its crouch first stands (crouchstand) unless it stays down.
#[optimize(size)]
unsafe fn sci_of_type(cx: &mut Ctx, ty: u8, conds: u32) -> u8 {
    let pi = cx.pi;
    let r = hash(pi);
    let table = match ty {
        SCHED_IDLE_STAND => idle_stand(cx, conds, S_IDLE_SCI_STAND),
        SCHED_TARGET_FACE => {
            if (r >> 2) % 100 < 2 {
                S_IDLE_SPEAK_WAIT
            } else {
                S_SCI_FACE_TARGET
            }
        }
        _ => schedule_of_type(&SCIENTIST, ty, (r % 15) as u8, conds),
    };
    if TALK[pi] & TF_CROUCHED != 0
        && !matches!(
            table,
            S_SCI_HIDE
                | S_SCI_STARTLE
                | S_SCI_FACE_TARGET_SCARED
                | S_SCI_FOLLOW_SCARED
                | S_SCI_COVER
        )
    {
        return S_SCI_STAND;
    }
    table
}

/// The crouch, its idle and the crouchstand, and the scared run, after the five clips; the
/// panic (ACT_EXCITED, slSciPanic) is the cooked attack slot.
fn sci_clip(what: u8) -> u8 {
    (match what {
        ACT_EXCITED => PROP_CLIP_ATTACK,
        ACT_CROUCH => SCI_CLIP_CROUCH,
        ACT_CROUCHIDLE => SCI_CLIP_CROUCH_IDLE,
        ACT_STAND => SCI_CLIP_STAND,
        T_RUN_PATH_SCARED => SCI_CLIP_RUN_SCARED,
        _ => NO_CLIP as usize,
    }) as u8
}

/// The port's measured talk (kept: retail's reference trace times): while calm, alone with no
/// enemy and not busy with the needle or a move away, the answer to a question, the hello and
/// the idle line or question are tried every think as tick_scientist did.
#[optimize(size)]
unsafe fn sci_talk(cx: &mut Ctx) -> bool {
    let pi = cx.pi;
    if cx.target != PROP_TARGET_NONE
        || state(pi) == ST_COMBAT
        || prop_attack_cooldown(pi) != 0
        || matches!(
            PROP_STATE[pi],
            PROP_STATE_MOVE_AWAY | PROP_STATE_MOVE_AWAY_FACE
        )
        || TALK[pi] & TF_CROUCHED != 0
    {
        return false;
    }
    let (m, map) = (cx.m, MAP_INDEX);
    let _ = scientist_try_response(pi, map, cx.in_pvs, m.n_props)
        || scientist_try_hello(m, cx.sight, pi, cx.player_pos, map, cx.in_pvs, false)
        || scientist_try_idle_speak(m, cx.sight, pi, cx.player_pos, map, cx.in_pvs, false);
    false
}

// ---- monster_zombie ----

#[link_section = ".text.kit.zombie.zombie_sense"]
unsafe fn zombie_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    species::acquire(
        cx.m,
        cx.sight,
        cx.pi,
        cx.player_pos,
        cx.nprops,
        senses::LOOK_DISTANCE,
    )
}

/// CZombie keeps CBaseMonster::CheckMeleeAttack1.
#[link_section = ".text.kit.zombie.zombie_attacks"]
unsafe fn zombie_attacks(cx: &mut Ctx) -> u32 {
    if base_melee1(cx) {
        C_CAN_MELEE_ATTACK1
    } else {
        0
    }
}

/// TASK_MELEE_ATTACK1, the claw bout: 80% two 20-damage hits at +15 and +27 ticks of a 52-tick
/// bout (attack1), else one 40 at +11 of a 40-tick bout (attack2) (Medium). The claw ticks are
/// the reference runtime's (one-claw swing at +15 and +27 ticks after the attack state shows,
/// both-arms swing at +11) and the bouts are its attack-to-attack spacing of 40 to 60 ticks.
/// `done` counts the ticks after the one that set the bout, so a claw at +N is `done == N - 1`.
#[optimize(size)]
#[link_section = ".text.kit.zombie.zombie_task"]
unsafe fn zombie_task(cx: &mut Ctx, _op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    if !started {
        if PROP_STATE[pi] == PROP_STATE_ATTACK && PROP_AI_TIMER[pi] & 63 > 1 {
            // A bout broken by damage and chosen again: the activity is unchanged, so its
            // sequence plays on (SetActivity does not restart it), this think included.
            return zombie_task(cx, _op, _arg, true);
        }
        PROP_STATE[pi] = PROP_STATE_ATTACK;
        // ACT_MELEE_ATTACK1 picks attack1 or (one time in five) attack2.
        let heavy = impact_rng().below(5) == 0;
        PROP_AI_TIMER[pi] = if heavy { 64 | 40 } else { 52 };
        return Step::Running;
    }
    PROP_STATE[pi] = PROP_STATE_ATTACK;
    if cx.target == PROP_TARGET_NONE {
        return Step::Failed;
    }
    // TASK_MELEE_ATTACK1 never turns the zombie: the bout keeps the heading it started with.
    PROP_YAW[pi] = cx.yaw_before;
    let t = PROP_AI_TIMER[pi]; // low 6 bits: bout ticks left, bit 6: the single heavy swing
    let left = t & 63;
    PROP_AI_TIMER[pi] = t - 1;
    let done = if t & 64 != 0 { 40 - left } else { 52 - left };
    // The claws land on attack1's events (1 right, 2 left) `done` ticks into it; the lone
    // heavy swing (ZOMBIE_AE_BOTH_ATTACK, 3) keeps its measured +11.
    let ev = if t & 64 != 0 {
        (done == 10) as u8 * 3
    } else {
        anim_event(PROP_KIND[pi], hl_format::anim_event::ZOMBIE_ATTACK, done)
    };
    if ev != 0 {
        zombie_strike(cx.m, cx.sight, pi, ev, cx.health, cx.armor);
    }
    if left == 1 {
        Step::Done
    } else {
        Step::Running
    }
}

/// Scripted attacks dispatch Studio events while the ordinary scheduler is
/// suspended. Use the authored play clock, never an idle or travel timer.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.zombie.script_zombie"]
pub(crate) unsafe fn script_zombie(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    health: &mut u16,
    armor: &mut u16,
) {
    use hl_format::anim_event::{ZOMBIE_ATTACK, ZOMBIE_BOTH};
    let slot = PROP_SCRIPT_PLAY_CLIP[pi];
    if !matches!(slot, ZOMBIE_ATTACK | ZOMBIE_BOTH) {
        return;
    }
    let duration = script_play_hold_ticks(m, pi);
    let start = PROP_SCRIPT_PLAY_UNTIL[pi].wrapping_sub(duration);
    let elapsed = SIM_NOW.wrapping_sub(start);
    if elapsed < duration && elapsed <= u8::MAX as u16 {
        let ev = anim_event(5, slot, elapsed as u8);
        if matches!(ev, 1..=3) {
            zombie_strike(m, movers, pi, ev, health, armor);
        }
    }
}

/// CZombie::HandleAnimEvent traces on each swing. The selected enemy starts
/// the bout, but an intervening actor or door can take the next claw.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.zombie.zombie_strike"]
unsafe fn zombie_strike(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    ev: u8,
    health: &mut u16,
    armor: &mut u16,
) {
    let pos = PROP_POS[pi];
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let (s, c) = (sincos::sin_q12(yaw), sincos::sin_q12((yaw + 1024) & 0x0fff));
    let (target, obstacle) = species::melee_contact(m, movers, pi, [s, 0, c], *health != 0, 36);
    let hit = target != PROP_TARGET_NONE || obstacle.is_some();
    let swing = skill_hit(if ev == 3 {
        Sk::ZombieBothSlash
    } else {
        Sk::ZombieSlash
    });
    if let Some(ei) = obstacle {
        if ei >= 0 {
            damage_brush_ent(
                m,
                m.n_logic.min(MAX_LOGIC),
                m.n_ents.min(MAX_ENTS),
                ei as usize,
                swing,
                logic_state::BrushStrike::Generic,
                SIM_NOW,
            );
        }
    } else if hit {
        let before = *armor;
        damage_target(target, swing, pos, health, armor);
        if target == PROP_TARGET_PLAYER {
            // One point of suit power absorbs two damage. Even a fatal hit
            // uses the full post-armour damage for DamageForce.
            let damage = if settings::debug_on(settings::DEBUG_GOD) {
                0
            } else {
                (swing as u16).saturating_sub((before - *armor) * 2)
            };
            species::add_knock(ground_logic::zombie_knock(
                pos,
                LOGIC_PLAYER_POS,
                LOGIC_PLAYER_HALF_HEIGHT == PLAYER_DUCK_HALF_HEIGHT,
                [s, c],
                ev,
                damage,
            ));
            set_view_punch(
                Some(5),
                None,
                match ev {
                    1 => Some(-18),
                    2 => Some(18),
                    _ => None,
                },
            );
        } else {
            // FL_MONSTER receives the same 100 units/s claw impulse.
            // The player's separate suit and view punch never apply here.
            let [x, z] = ground_logic::zombie_shove_axis([s, c], ev);
            species::melee_shove(m, target, ground_logic::shove_q6(x, z, 5, 0));
        }
    }
    let claw = setpiece_sfx::id(if hit { SP::ZO_CLAW } else { SP::ZO_MISS });
    let pitch = |channel| pan::zombie_pitch(pan::zombie_draw(pi, SIM_NOW as u32, channel), true);
    sfx::play_monster_voice(sfx::VoiceSample::Map(claw), pos, pitch(4), 100);
    if hash(pi) & 1 == 0 || (hit && claw == u8::MAX) {
        sfx::play_monster_voice(sfx::VoiceSample::Core(sfx::ZO_ATTACK), pos, pitch(5), 100);
    }
}

// ---- monster_headcrab, monster_babycrab ----

#[link_section = ".text.kit.crab.crab_sense"]
unsafe fn crab_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    species::acquire_crab(cx.m, cx.sight, cx.pi, cx.player_pos, cx.nprops)
}

/// CHeadCrab::CheckRangeAttack1: within 256 units (a baby crab 180) of the seen enemy and
/// facing it within cosine 0.65. The cooldown test only matters for a crab another path set one
/// on; a leap sets none.
#[link_section = ".text.kit.crab.crab_attacks"]
unsafe fn crab_attacks(cx: &mut Ctx) -> u32 {
    let pi = cx.pi;
    let reach2 = if PROP_KIND[pi] == 59 {
        180 * 180
    } else {
        HEADCRAB_LEAP_RANGE2
    };
    let on_ground = !monsterjump::airborne(PROP_KIND[pi], PROP_DORMANT[pi]);
    let (y, half_height) = if cx.target == PROP_TARGET_PLAYER {
        (cx.player_pos[1], LOGIC_PLAYER_HALF_HEIGHT)
    } else {
        let ti = cx.target as usize;
        (PROP_POS[ti][1], prop_hit_extent(PROP_KIND[ti]).1)
    };
    let d2 = attack_distance2(cx.d2, y - cx.pos[1], half_height);
    if monsterjump::crab_may_leap(on_ground, d2, reach2, enemy_dot(cx))
        && prop_attack_cooldown(pi) == 0
    {
        C_CAN_RANGE_ATTACK1
    } else {
        0
    }
}

/// TASK_RANGE_ATTACK1's start (CHeadCrab::StartTask): the attack cry and, the jump clips'
/// event being on their first frame, the leap at the enemy's eyes. `prop_air_tick` flies it
/// and `crab_flight` bites.
#[optimize(size)]
#[link_section = ".text.kit.crab.crab_task"]
unsafe fn crab_task(cx: &mut Ctx, _op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    if started {
        // The sequence ended in `crab_pre`.
        return Step::Done;
    }
    if cx.target == PROP_TARGET_NONE {
        return Step::Failed;
    }
    PROP_STATE[pi] = PROP_STATE_ATTACK;
    PROP_AI_TIMER[pi] = HEADCRAB_ATTACK_TICKS;
    SAID[pi] = 0;
    prop_face_point(pi, cx.aim);
    // HandleAnimEvent lifts the crab one unit before measuring the jump.
    prop_take_off(cx.m, pi);
    // Keep the relative coordinates in registers. A generic array loop here
    // spilled X and scheduled its reload in the branch slot before X squared.
    let [x, y, z] = PROP_POS[pi];
    let mut eye = [cx.aim[0] - x, cx.aim[1] - y, cx.aim[2] - z];
    if cx.target == PROP_TARGET_PLAYER && LOGIC_PLAYER_HALF_HEIGHT != PLAYER_HULL_HALF_HEIGHT {
        eye[1] -= VIEW_HEIGHT - CROUCH_VIEW_HEIGHT;
    }
    PROP_JUMP[pi].start();
    PROP_JUMP[pi].launch(monsterjump::leap(eye), true);
    // No cooldown: the next leap waits for the jump clip, the schedule's turn and its random
    // wait (slHCRangeAttack1), as CHeadCrab::CheckRangeAttack1 has none.
    sfx::play_world(sfx::HC_ATTACK, cx.pos);
    Step::Running
}

/// The rest of the jump clip once the crab is down again; then RANGE_ATTACK1 is complete.
#[optimize(size)]
#[link_section = ".text.kit.crab.crab_pre"]
unsafe fn crab_pre(cx: &mut Ctx) -> bool {
    let pi = cx.pi;
    if PROP_STATE[pi] != PROP_STATE_ATTACK || PROP_AI_TIMER[pi] == 0 {
        return false;
    }
    PROP_AI_TIMER[pi] -= 1;
    if PROP_AI_TIMER[pi] == 0 {
        PROP_STATE[pi] = PROP_STATE_IDLE;
        let t = TASK[pi];
        if t >> TASK_STATUS_SHIFT == TS_RUNNING {
            TASK[pi] = (t & TASK_INDEX) | TS_COMPLETE << TASK_STATUS_SHIFT;
        }
    }
    true
}

/// Crabs are solid to each other (SOLID_SLIDEBOX): a leap from `pos` to `cand` stops on the side
/// where it meets another one, so a pack cannot bite from one spot.
/// Resident: the crab kit's slot is full.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn crab_crowd(
    pi: usize,
    pos: [i32; 3],
    cand: &mut [i32; 3],
    momentum: &mut [i16; 3],
) {
    for q in 0..PROP_COUNT.min(CARRY_MAILBOX_FIRST) {
        if q == pi
            || !matches!(PROP_KIND[q], PROP_TYPE_HEADCRAB | 59)
            || PROP_ACTIVE[q] == 0
            || PROP_HEALTH[q] == 0
        {
            continue;
        }
        if let Some(axis) = monsterjump::crab_meets_crab(pos, *cand, PROP_POS[q]) {
            cand[axis] = pos[axis];
            momentum[axis] = 0;
        }
    }
}

/// A tick of crab `pi` in the air, flown from `before`: the jump clip plays on, and the
/// first time it meets a damageable body it bites (CHeadCrab::LeapTouch, one bite a leap, sk_headcrab
/// _dmg_bite) and drops where it was.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.crab.crab_flight"]
pub(crate) unsafe fn crab_flight(
    m: &Map,
    pi: usize,
    before: [i32; 3],
    player_pos: [i32; 3],
    nprops: usize,
    health: &mut u16,
    armor: &mut u16,
) {
    if PROP_STATE[pi] != PROP_STATE_ATTACK {
        return;
    }
    if !monsterjump::advance_leap(&mut PROP_AI_TIMER[pi]) {
        return;
    }
    if SAID[pi] != 0 {
        return;
    }
    let target = crab_leap_contact(pi, player_pos, nprops, *health != 0);
    if !monsterjump::leap_bites(true, false, target != PROP_TARGET_NONE) {
        return;
    }
    SAID[pi] = 1;
    let kind = PROP_KIND[pi];
    let pos = PROP_POS[pi];
    PROP_JUMP[pi].velocity[0] = 0;
    PROP_JUMP[pi].velocity[2] = 0;
    prop_set_pos_exact(m, pi, [before[0], pos[1], before[2]]);
    let damage = skill_damage(kind).unwrap_or(HEADCRAB_ATTACK_DAMAGE as u8);
    #[cfg(feature = "interaction-probe")]
    reference_trace::probe(
        SIM_NOW as u32,
        "melee",
        "",
        damage as i32 * 1000 + pi as i32,
    );
    setpiece_sfx::play(SP::HC_BITE, pos);
    // LeapTouch's TakeDamage names the crab as the inflictor, so the bite also pushes
    // the player away from the middle of its 24 unit hull.
    // LeapTouch is the adult crab's only damage source. A simultaneous
    // hit from another attacker must still count in either order.
    let ti = target as usize;
    let crab_bite = kind == PROP_TYPE_HEADCRAB && ti < LIVE_PROPS && HURT[ti] & HURT_NONCRAB == 0;
    hev::leap_touch(target == PROP_TARGET_PLAYER);
    species::actor_hit(target, damage, pos, 12, health, armor);
    if crab_bite {
        HURT[ti] &= !HURT_NONCRAB;
    }
}

// Only Barney checks the line of fire. A squid uses those fields for the
// headcrab exclusion window, which keeps ticking even in mid-hop.
#[inline(always)]
pub(crate) unsafe fn squid_cooldown(pi: usize) -> bool {
    SHOT_OK[pi]
}

// ---- monster_bullchicken ----

/// Look for an enemy (m_flDistLook); with none, the meal (squid_meal) goes on, and an enemy
/// breaks it.
#[link_section = ".text.kit.squid.squid_sense"]
#[optimize(size)]
unsafe fn squid_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    let pi = cx.pi;
    if cx.hurt & HURT_NONCRAB != 0 {
        SHOT_AT[pi] = SIM_NOW;
        SHOT_OK[pi] = true;
    } else if SIM_NOW.wrapping_sub(SHOT_AT[pi]) >= senses::SQUID_CRAB_TICKS {
        SHOT_OK[pi] = false;
    }
    let victim = cx.before as usize;
    if cx.hurt != 0 && victim < LIVE_PROPS && PROP_KIND[victim] == PROP_TYPE_HEADCRAB {
        PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
    }
    let seen = species::acquire(
        cx.m,
        cx.sight,
        pi,
        cx.player_pos,
        cx.nprops,
        senses::LOOK_DISTANCE,
    );
    if seen.is_none() && cx.hurt == 0 {
        PROP_AI_TIMER[pi] = 0;
    }
    seen
}

/// A meal in progress takes the think (its walk, sniff and eat run in squid_meal).
#[link_section = ".text.kit.squid.squid_busy"]
#[optimize(size)]
unsafe fn squid_busy(cx: &mut Ctx) -> bool {
    let pi = cx.pi;
    if squid_hop_due(SHOW[pi] & NO_CLIP, WAIT_UNTIL[pi].wrapping_sub(SIM_NOW)) {
        species::melee_shove(cx.m, pi as u8, SQUID_HOP);
    }
    if cx.target != PROP_TARGET_NONE || cx.hurt != 0 {
        let suppress = cx.hurt & HURT_NONCRAB != 0;
        own_think::interrupt_meal(own_fields(pi), SIM_NOW, suppress);
        return false;
    }
    // RunAI gates Listen by visibility or combat, but MaintainSchedule
    // continues an existing walk or meal after the player leaves.
    let phase = own_think::meal(&own_fields(pi), [0; 3]).phase;
    squid_meal::can_forage(phase, cx.in_pvs, state(pi) == ST_COMBAT)
        && species::squid_forage(cx.m, cx.movers, cx.sight, pi, cx.nprops)
}

/// The hop (suprisedhop) and the dance (seecrab) follow the meal clips in the roster.
#[link_section = ".text.kit.squid.squid_clip"]
fn squid_clip(what: u8) -> u8 {
    match what {
        T_SQUID_HOPTURN => SQUID_HOP_CLIP,
        ACT_EXCITED => 12,
        _ => NO_CLIP,
    }
}

#[link_section = ".text.kit.squid.squid_get_schedule"]
#[optimize(size)]
unsafe fn squid_get_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    let pi = cx.pi;
    // MaintainSchedule has abandoned the old task. A chase can't drain
    // its bout timer, so leaving ticks here blocks every later attack.
    // m_flNextSpitTime lives separately in prop_attack_cooldown.
    PROP_AI_TIMER[pi] = 0;
    let t = cx.target;
    // squid_schedule already limits the display to a new enemy.
    let sees_crab = SHOW[pi] & SHOW_DANCED == 0
        && (t as usize) < LIVE_PROPS
        && senses::squid_threat_display(PROP_KIND[t as usize]);
    let ty = squid_schedule(st, conds, mem, ahead, sees_crab);
    if ty == SCHED_SQUID_SEECRAB {
        // Only the first headcrab of its life.
        SHOW[pi] |= SHOW_DANCED;
    }
    ty
}

/// CBullsquid::CheckRangeAttack1 starts the spit cooldown on eligibility,
/// even if a different schedule wins this think.
#[link_section = ".text.kit.squid.squid_attacks"]
unsafe fn squid_attacks(cx: &mut Ctx) -> u32 {
    let pi = cx.pi;
    let t = PROP_AI_TIMER[pi];
    if t & 0x9f != 0 {
        return 0;
    }
    let (origin, half_height, victim) = if cx.target == PROP_TARGET_PLAYER {
        (cx.player_pos, LOGIC_PLAYER_HALF_HEIGHT, *cx.health)
    } else {
        let ti = cx.target as usize;
        (
            PROP_POS[ti],
            prop_hit_extent(PROP_KIND[ti]).1,
            PROP_HEALTH[ti] as u16,
        )
    };
    let running = PROP_STATE[pi] == PROP_STATE_MOVE;
    let flags = squid_attack_conditions(
        cx.d2,
        origin[1] - cx.pos[1],
        half_height,
        enemy_dot(cx),
        running,
        prop_attack_cooldown(pi) == 0,
        victim <= skill_hit(Sk::SquidWhip) as u16,
    );
    if flags & C_CAN_RANGE_ATTACK1 != 0 {
        prop_attack_cooldown_set(pi, if running { 100 } else { 10 });
    }
    flags
}

/// The spit (RANGE_ATTACK1, 30 ticks), the whip (MELEE_ATTACK1) and the bite
/// (MELEE_ATTACK2, both with the attack growl), run by species::squid_bout_tick.
#[optimize(size)]
#[link_section = ".text.kit.squid.squid_task"]
unsafe fn squid_task(cx: &mut Ctx, op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    if !started {
        if cx.target == PROP_TARGET_NONE {
            return Step::Failed;
        }
        PROP_STATE[pi] = PROP_STATE_ATTACK;
        let w = species::SQUID_WHIP_TICKS;
        PROP_AI_TIMER[pi] = match op {
            T_RANGE_ATTACK1 => 30,
            T_MELEE_ATTACK1 => 32 | 64 | (w & 31) | ((w & 32) << 2),
            _ => 32 | species::SQUID_BITE_TICKS,
        };
        if op != T_RANGE_ATTACK1 {
            species::cue(SP::BC_GROWL, cx.pos);
        }
        return Step::Running;
    }
    if cx.target == PROP_TARGET_NONE {
        return Step::Failed;
    }
    let ran = species::squid_bout_tick(cx.m, cx.sight, pi, cx.aim, cx.health, cx.armor);
    let t = PROP_AI_TIMER[pi];
    if !ran || (t & 31) | ((t >> 2) & 32) == 0 {
        Step::Done
    } else {
        Step::Running
    }
}

/// CHeadCrab::LeapTouch tests the body it meets even if its selected
/// enemy has moved or died. Both headcrab types share CLASS_ALIEN_PREY.
/// Keep the contact check resident to fit the fixed crab overlay.
#[inline(never)]
#[optimize(size)]
unsafe fn crab_leap_contact(pi: usize, player_pos: [i32; 3], nprops: usize, alive: bool) -> u8 {
    let pos = PROP_POS[pi];
    if alive && monsterjump::crab_meets_player(pos, player_pos, LOGIC_PLAYER_HALF_HEIGHT) {
        return PROP_TARGET_PLAYER;
    }
    for q in 0..nprops.min(CARRY_MAILBOX_FIRST) {
        if PROP_ACTIVE[q] == 0 || PROP_HEALTH[q] == 0 {
            continue;
        }
        let kind = PROP_KIND[q];
        let other = PROP_POS[q];
        if monsterjump::crab_candidate(kind, pos, other)
            && prop_start_health(kind) != 0
            && monsterjump::crab_meets_actor(pos, actor_collision_bounds(kind, other))
        {
            return q as u8;
        }
    }
    PROP_TARGET_NONE
}

// ---- monster_alien_slave ----

unsafe fn slave_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    species::acquire(
        cx.m,
        cx.sight,
        cx.pi,
        cx.player_pos,
        cx.nprops,
        senses::LOOK_DISTANCE,
    )
}

/// slSlaveAttack1 explicitly accepts a melee interrupt during the charge.
/// The 70-unit head hull is swept only when the claw actually strikes.
#[optimize(size)]
unsafe fn slave_attacks(cx: &mut Ctx) -> u32 {
    let pi = cx.pi;
    let (y, half_height) = if cx.target == PROP_TARGET_PLAYER {
        (cx.player_pos[1], LOGIC_PLAYER_HALF_HEIGHT)
    } else {
        let ti = cx.target as usize;
        if ti >= cx.nprops {
            return 0;
        }
        (PROP_POS[ti][1], prop_hit_extent(PROP_KIND[ti]).1)
    };
    let t = TASK[pi];
    let zapping = t >> TASK_STATUS_SHIFT == TS_RUNNING
        && SCHEDULES[SCHED[pi] as usize].tasks[(t & TASK_INDEX) as usize][0] == T_RANGE_ATTACK1;
    slave_attack_conditions(
        cx.aim[0] - cx.pos[0],
        cx.aim[2] - cx.pos[2],
        y - cx.pos[1],
        half_height,
        prop_yaw_value(cx.yaw_before),
        enemy_on_ground(cx.target),
        !zapping && prop_attack_cooldown(pi) == 0,
    )
}

#[optimize(size)]
unsafe fn slave_get_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    let pi = cx.pi;
    let danger =
        conds & C_HEAR_SOUND != 0 && noise_heard_kind(PROP_POS[pi], senses::SND_DANGER).is_some();
    // ENEMY_FACING_ME: the enemy's own view cone (the player's fov 0.5) holds it.
    let faced = cx.target == PROP_TARGET_PLAYER && {
        let yaw = LOGIC_PLAYER_YAW;
        senses::within_cone(
            2048,
            sincos::sin_q12(yaw),
            sincos::sin_q12((yaw + 1024) & 0x0fff),
            cx.pos[0] - cx.aim[0],
            cx.pos[2] - cx.aim[2],
        )
    };
    slave_schedule(st, conds, mem, ahead, danger, PROP_HEALTH[pi] < 20, faced)
}

/// The two sequences have independent durations. Only the shot starts
/// m_flNextAttack. A melee interrupt can cancel a charge, while an earlier
/// shot's recovery continues to count down during attack1.
#[optimize(size)]
unsafe fn slave_task(cx: &mut Ctx, op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    let (aim, target, visible) = (cx.aim, cx.target, cx.visible);
    if target == PROP_TARGET_NONE {
        return Step::Failed;
    }
    let d2 = cx.d2;
    if op == T_RANGE_ATTACK1 {
        let zap = slave_zap(settings::skill() == 2);
        if !started {
            PROP_STATE[pi] = PROP_STATE_ATTACK;
            PROP_AI_TIMER[pi] = zap.duration;
            return Step::Running;
        }
        let casting = PROP_AI_TIMER[pi];
        if casting == 0 {
            return Step::Done;
        }
        PROP_STATE[pi] = PROP_STATE_ATTACK;
        PROP_AI_TIMER[pi] = casting - 1;
        if casting == 1 {
            // The sequence is over: no claw pose on the tick before the next decision.
            PROP_STATE[pi] = PROP_STATE_MOVE;
        }
        let tick = zap.duration.saturating_sub(casting) + 1;
        if tick == zap.shoot {
            // ISLAVE_AE_ZAP_SHOOT: m_flNextAttack = RANDOM_FLOAT(0.5, 4.0) s on (10 to 80 ticks).
            prop_attack_cooldown_set(pi, 10 + (hash(pi) % 71) as u8);
        }
        species::slave_zap_tick(
            cx.m, cx.movers, pi, zap, tick, target, visible, aim, d2, cx.health, cx.armor,
        );
        return if casting == 1 {
            Step::Done
        } else {
            Step::Running
        };
    }
    // TASK_MELEE_ATTACK1 runs to sequence completion unless interrupted
    // by the schedule. Moving out of reach can evade a strike mid-bout.
    // MaintainSchedule can immediately reselect the same activity after
    // damage. Without a change of pose its event clock continues.
    let clawing = PROP_STATE[pi] == PROP_STATE_ATTACK && PROP_AI_TIMER[pi] & SLAVE_MELEE != 0;
    PROP_STATE[pi] = PROP_STATE_ATTACK;
    if !started && !clawing {
        PROP_AI_TIMER[pi] = SLAVE_MELEE | SLAVE_CLAW_TICKS;
        return Step::Running;
    }
    let left = PROP_AI_TIMER[pi] & !SLAVE_MELEE;
    if left <= 1 {
        PROP_AI_TIMER[pi] = 0;
        PROP_STATE[pi] = PROP_STATE_MOVE;
        return Step::Done;
    }
    PROP_AI_TIMER[pi] -= 1;
    species::slave_claw_tick(
        cx.m,
        cx.sight,
        pi,
        SLAVE_CLAW_TICKS - left,
        cx.health,
        cx.armor,
    );
    Step::Running
}

// ---- monster_houndeye ----

/// The houndeye's sleep clips after its jumpwindow (host/hl-content/model-roster.txt):
/// gotosleep, sleep, sleeptostand, wakefast.
const HOUND_CLIP_GOTOSLEEP: u8 = 12;
const HOUND_CLIP_SLEEP: u8 = 13;
const HOUND_CLIP_STAND: u8 = 14;
const HOUND_CLIP_WAKEFAST: u8 = 15;
/// The hop back's AI timer runs from `HOUND_HOP_END + HOUND_HOP_TICKS` down to
/// `HOUND_HOP_END`; the slide's stays at 30 and under.
const HOUND_HOP_END: u8 = 100;
const HOUND_HOP_TICKS: u8 = 19;
/// The slide back: 30 ticks at 5 units a tick, then a 54-tick rest (the port's measure).
const HOUND_SLIDE_TICKS: u8 = 30;
/// HOUNDEYE_SOUND_STARTLE_VOLUME.
const HOUND_STARTLE_VOLUME: i32 = 128;
/// The actor's state before this think (the hunting cry counts the run from it).
static mut HOUND_WAS: u8 = 0;

/// Its functions are in the houndeye code kit (crate::kit): `hooks` picks them only for a
/// houndeye, and a map with one loads the kit.
static HOUND_HOOKS: Hooks = Hooks {
    sp: &HOUNDEYE,
    pre: hound_pre,
    sense: hound_sense,
    attacks: hound_attacks,
    task: hound_task,
    speed: 17,
    hold: hound_hold,
    hold_idle: true,
    flinch_guard: false,
    schedule: hound_get_schedule,
    busy: never_busy,
    clip: hound_clip,
    sound_mask: BASE_SOUNDS,
    of_type: hound_of_type,
    extra: no_extra,
    ideal: squad_ideal,
};

/// CSquadMonster::GetIdealState: idle or alert with a new enemy, the squad takes it
/// (SquadMakeEnemy), then the base rules.
#[optimize(size)]
unsafe fn squad_ideal(
    cx: &mut Ctx,
    st: u8,
    ideal: u8,
    conds: u32,
    has_enemy: bool,
    sound: u8,
) -> u8 {
    if (st == ST_IDLE || st == ST_ALERT) && conds & C_NEW_ENEMY != 0 && in_squad(cx.pi) {
        squad_make_enemy(cx);
    }
    base_ideal(cx, st, ideal, conds, has_enemy, sound)
}

/// CSquadMonster::SquadMakeEnemy: every member that is not fighting this enemy and does not
/// see its own takes it (a NEW_ENEMY on its next think). The member's old enemy is not kept
/// (no PushEnemy memory).
#[inline(never)]
#[optimize(size)]
unsafe fn squad_make_enemy(cx: &Ctx) {
    let (pi, enemy) = (cx.pi, cx.target);
    if enemy == PROP_TARGET_NONE {
        return;
    }
    let mut q = 0usize;
    while q < cx.nprops.min(LIVE_PROPS) {
        if q != pi
            && squad_mate(pi, q)
            && PROP_AI_TARGET[q] != enemy
            && !(PROP_AI_TARGET[q] != PROP_TARGET_NONE && prop_ai_target_visible(q))
        {
            PROP_AI_TARGET[q] = enemy;
            prop_ai_set_target_visible(q, false);
        }
        q += 1;
    }
}

/// The houndeye's eye is shut in its sleep (the skin `blink_skin` draws).
pub(crate) unsafe fn hound_eye_shut(pi: usize) -> bool {
    PROP_KIND[pi] == PROP_TYPE_HOUNDEYE && TALK[pi] & HF_EYE_SHUT != 0
}

/// InSquad: its leader holds the squad and lives.
unsafe fn in_squad(pi: usize) -> bool {
    let l = SQUAD[pi] as usize;
    l < LIVE_PROPS && SQUAD[l] as usize == l && PROP_ACTIVE[l] != 0 && PROP_HEALTH[l] != 0
}

/// Whether `q` is a living member of the squad `pi` is in (`pi` itself included).
unsafe fn squad_mate(pi: usize, q: usize) -> bool {
    SQUAD[q] == SQUAD[pi] && PROP_ACTIVE[q] != 0 && PROP_HEALTH[q] != 0
}

/// SonicAttack reads SquadCount. The recruitment radius only matters when
/// forming the squad. Nearby independent actors confer no blast bonus.
#[link_section = ".text.kit.hound.hound_pack"]
unsafe fn hound_pack(cx: &Ctx) -> i32 {
    if !in_squad(cx.pi) {
        return 1;
    }
    let mut n = 0;
    let mut q = 0usize;
    while q < cx.nprops.min(LIVE_PROPS) {
        if PROP_KIND[q] == PROP_TYPE_HOUNDEYE && squad_mate(cx.pi, q) {
            n += 1;
        }
        q += 1;
    }
    n.clamp(1, 5)
}

/// CSquadMonster::StartMonster, on a squad monster's first think: one that can lead
/// (bits_CAP_SQUAD) and is in no squad yet recruits one; the others wait to be recruited.
#[optimize(size)]
unsafe fn squad_start(cx: &Ctx) {
    let pi = cx.pi;
    if SQUAD[pi] != SQUAD_UNFORMED {
        return;
    }
    SQUAD[pi] = SQUAD_NONE;
    if senses::squad_leads(PROP_KIND[pi]) {
        squad_recruit(cx);
    }
}

/// The squad monsters' first-think hook: `squad_start` and nothing else.
unsafe fn squad_pre(cx: &mut Ctx) -> bool {
    squad_start(cx);
    false
}

/// SquadRecruit traces from the leader's view offset at both ends.
fn squad_eye(kind: u8) -> i32 {
    senses::sight_height(kind, model_def(kind).target_h)
}

/// SquadRecruit(1024, 4): every squad monster `senses::squad_recruits` accepts within 1,024
/// units, alive, out of a script and of any squad, that a line from the leader's eye to the
/// same height over it reaches past the world, up to four more; a squad of one is none.
#[inline(never)]
#[optimize(size)]
unsafe fn squad_recruit(cx: &Ctx) {
    let pi = cx.pi;
    let kind = PROP_KIND[pi];
    let h = squad_eye(kind);
    let p = PROP_POS[pi];
    let eye = [p[0], p[1] + h, p[2]];
    let mut n = 1;
    let mut q = 0usize;
    while q < cx.nprops.min(LIVE_PROPS) && n < 5 {
        let r = PROP_POS[q];
        if q != pi
            && senses::squad_recruits(kind, PROP_KIND[q])
            && PROP_ACTIVE[q] != 0
            && PROP_HEALTH[q] != 0
            && PROP_SCRIPT_MODE[q] == 0
            && !in_squad(q)
            && dist2_3(r, p) <= 1024 * 1024
            && blast_line_clear(cx.m, eye, [r[0], r[1] + h, r[2]])
        {
            SQUAD[q] = pi as u8;
            n += 1;
        }
        q += 1;
    }
    if n > 1 {
        SQUAD[pi] = pi as u8;
    }
}

/// OccupySlot(bits_SLOTS_HOUND_ATTACK): out of a squad, or with the squad split over its
/// enemies, always; else a free one of the three attack slots.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.hound.hound_occupy_slot"]
unsafe fn hound_occupy_slot(cx: &Ctx) -> bool {
    let pi = cx.pi;
    if !in_squad(pi) {
        return true;
    }
    let lead = PROP_AI_TARGET[SQUAD[pi] as usize];
    let mut taken = 0u8;
    let mut q = 0usize;
    while q < cx.nprops.min(LIVE_PROPS) {
        if squad_mate(pi, q) {
            let e = PROP_AI_TARGET[q];
            if e != PROP_TARGET_NONE && e != lead {
                // SquadEnemySplit: slots are off.
                SLOT[pi] = SLOT_SPLIT;
                return true;
            }
            if q != pi {
                taken |= SLOT[q];
            }
        }
        q += 1;
    }
    let free = SLOT_HOUND_ATTACK & !taken;
    if free == 0 {
        return false;
    }
    SLOT[pi] = free & free.wrapping_neg();
    true
}

/// CHoundeye::PrescheduleThink's part the engine keeps: the first think forms the squad
/// (StartMonster); a threat display ends when its rest is over.
#[link_section = ".text.kit.hound.hound_pre"]
unsafe fn hound_pre(cx: &mut Ctx) -> bool {
    let pi = cx.pi;
    HOUND_WAS = PROP_STATE[pi];
    squad_start(cx);
    let t = TASK[pi];
    if t >> TASK_STATUS_SHIFT == TS_RUNNING
        && SCHEDULES[SCHED[pi] as usize].tasks[(t & TASK_INDEX) as usize][0]
            == T_HOUND_THREAT_DISPLAY
        && prop_attack_cooldown(pi) == 0
    {
        TASK[pi] = (t & TASK_INDEX) | TS_COMPLETE << TASK_STATUS_SHIFT;
    }
    false
}

/// Look (m_flDistLook); the alert cry at first sight.
#[link_section = ".text.kit.hound.hound_sense"]
unsafe fn hound_sense(cx: &mut Ctx) -> Option<(u8, bool, [i32; 3])> {
    let pi = cx.pi;
    let had = PROP_AI_TARGET[pi] != PROP_TARGET_NONE;
    let seen = species::acquire(
        cx.m,
        cx.sight,
        pi,
        cx.player_pos,
        cx.nprops,
        senses::LOOK_DISTANCE,
    );
    match seen {
        Some(_) if !had => species::cue(SP::HE_ALERT, PROP_POS[pi]),
        None => PROP_AI_TIMER[pi] = 0,
        _ => {}
    }
    seen
}

/// CheckAttacks precedes the turn toward the target. The sensing hook
/// already advanced PROP_YAW, so use the heading saved at think entry.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.hound.hound_in_reach"]
unsafe fn hound_in_reach(cx: &Ctx) -> bool {
    let (y, half_height) = if cx.target == PROP_TARGET_PLAYER {
        (cx.player_pos[1], LOGIC_PLAYER_HALF_HEIGHT)
    } else {
        let ti = cx.target as usize;
        if ti >= cx.nprops {
            return false;
        }
        (PROP_POS[ti][1], prop_hit_extent(PROP_KIND[ti]).1)
    };
    hound_can_blast(
        cx.aim[0] - cx.pos[0],
        cx.aim[2] - cx.pos[2],
        y - cx.pos[1],
        half_height,
        prop_yaw_value(cx.yaw_before),
    )
}

/// The blast against a seen enemy once its rest is over.
#[link_section = ".text.kit.hound.hound_attacks"]
unsafe fn hound_attacks(cx: &mut Ctx) -> u32 {
    if prop_attack_cooldown(cx.pi) == 0 && hound_in_reach(cx) {
        C_CAN_RANGE_ATTACK1
    } else {
        0
    }
}

/// The chase: within reach of an enemy it sees (its rest running) it stands in madidle2 and
/// growls at the clip's sound events (7, 17 and 34 of 46 frames at 37 fps, counted in the AI
/// timer); on the run, the hunting cry at random (CHoundeye::PrescheduleThink's WarnSound: one
/// 10 Hz think in five while it runs in combat, one 20 Hz tick in ten here).
#[link_section = ".text.kit.hound.hound_hold"]
unsafe fn hound_hold(cx: &Ctx) -> bool {
    let pi = cx.pi;
    if cx.visible && hound_in_reach(cx) {
        if prop_attack_cooldown(pi) != 0 {
            let age = PROP_AI_TIMER[pi].wrapping_add(1);
            PROP_AI_TIMER[pi] = age;
            hound_growl(pi, age);
        } else {
            PROP_AI_TIMER[pi] = 0;
        }
        return true;
    }
    let run = if HOUND_WAS == PROP_STATE_MOVE {
        PROP_AI_TIMER[pi].saturating_add(1)
    } else {
        1
    };
    PROP_AI_TIMER[pi] = run;
    if HOUND_WAS == PROP_STATE_MOVE && state(pi) == ST_COMBAT && hash(pi) % 10 == 0 {
        species::cue(SP::HE_HUNT, PROP_POS[pi]);
    }
    false
}

#[link_section = ".text.kit.hound.hound_growl"]
unsafe fn hound_growl(pi: usize, age: u8) {
    match age % 25 {
        2 | 8 => species::cue(SP::HE_GROWL, PROP_POS[pi]),
        18 => species::cue(SP::HE_GROWL2, PROP_POS[pi]),
        _ => {}
    }
}

#[link_section = ".text.kit.hound.hound_clip"]
fn hound_clip(what: u8) -> u8 {
    match what {
        ACT_CROUCH => HOUND_CLIP_GOTOSLEEP,
        ACT_CROUCHIDLE => HOUND_CLIP_SLEEP,
        ACT_STAND => HOUND_CLIP_STAND,
        ACT_HOP => HOUND_CLIP_WAKEFAST,
        _ => NO_CLIP,
    }
}

/// CHoundeye::GetSchedule. The hop's roll and its look behind (a line 128 units straight back
/// at mid height for the hull trace) and the slot are taken only where the SDK takes them.
#[link_section = ".text.kit.hound.hound_get_schedule"]
unsafe fn hound_get_schedule(cx: &mut Ctx, st: u8, conds: u32, mem: u8, ahead: bool) -> u8 {
    let live = st == ST_COMBAT && conds & C_ENEMY_DEAD == 0;
    let hurt = conds & (C_LIGHT_DAMAGE | C_HEAVY_DAMAGE) != 0;
    let hop = live && hurt && impact_rng().below(10) < 4 && {
        let pi = cx.pi;
        let from = prop_target(PROP_KIND[pi], PROP_POS[pi]);
        let back = hound_back(pi, cx.aim);
        blast_line_clear(
            cx.m,
            from,
            [from[0] + (back[0] >> 5), from[1], from[2] + (back[2] >> 5)],
        )
    };
    let slot = live && !hurt && conds & C_CAN_RANGE_ATTACK1 != 0 && hound_occupy_slot(cx);
    hound_schedule(st, conds, mem, ahead, hop, slot)
}

/// CHoundeye::GetScheduleOfType: a sleeper wakes toward the sound that woke it.
#[link_section = ".text.kit.hound.hound_of_type"]
unsafe fn hound_of_type(cx: &mut Ctx, ty: u8, conds: u32) -> u8 {
    let pi = cx.pi;
    let asleep = TALK[pi] & HF_ASLEEP != 0;
    let mut loud = false;
    if asleep && conds & C_HEAR_SOUND != 0 {
        let mask = BASE_SOUNDS & SCHEDULES[SCHED[pi] as usize].sounds;
        if let Some((p, vol)) = noise_heard_volume(PROP_POS[pi], mask) {
            prop_face_point(pi, p);
            loud = vol >= HOUND_STARTLE_VOLUME;
        }
    }
    let h = hash(pi);
    let v = HoundView {
        asleep,
        loud,
        may_sleep: ty == SCHED_IDLE_STAND
            && in_squad(pi)
            && SQUAD[pi] as usize != pi
            && (h >> 4) % 30 == 0,
        combat: state(pi) == ST_COMBAT,
        client_in_pvs: cx.in_pvs,
    };
    hound_schedule_of_type(ty, v, (h % 15) as u8, conds)
}

/// The level direction straight away from `aim`, in Q12.
#[link_section = ".text.kit.hound.hound_back"]
unsafe fn hound_back(pi: usize, aim: [i32; 3]) -> [i32; 3] {
    let pos = PROP_POS[pi];
    dir_q12([aim[0], pos[1], aim[2]], pos)
}

/// The houndeye's tasks. The blast (RANGE_ATTACK1) keeps the port's measured charge: the
/// attack sequence for 49 ticks, a warm-up cry at +2 and SonicAttack at +45 (15 x
/// (1 - distance / 384), 1.1 more for each squad member past the first), then a rest of 24 to
/// 31 ticks that the threat display plays out. The hop back is jumpback (29 frames at 30 fps,
/// 19 ticks) with HOUND_AE_HOPBACK at frame 6 (200 u/s back, 0.3 g up); its airborne ticks are
/// spent in prop_air_tick. The cover is the port's slide.
#[optimize(size)]
#[link_section = ".text.kit.hound.hound_task"]
unsafe fn hound_task(cx: &mut Ctx, op: u8, _arg: u8, started: bool) -> Step {
    let pi = cx.pi;
    match op {
        T_HOUND_CLOSE_EYE => {
            TALK[pi] |= HF_EYE_SHUT;
            Step::Running
        }
        T_HOUND_OPEN_EYE => {
            TALK[pi] &= !HF_EYE_SHUT;
            Step::Done
        }
        T_HOUND_FALL_ASLEEP => {
            TALK[pi] |= HF_ASLEEP;
            Step::Done
        }
        T_HOUND_WAKE_UP => {
            TALK[pi] &= !(HF_ASLEEP | TF_CROUCHED);
            Step::Done
        }
        T_HOUND_THREAT_DISPLAY => {
            PROP_STATE[pi] = PROP_STATE_IDLE;
            if !started && prop_attack_cooldown(pi) == 0 {
                // No rest running (a failure, no free slot): madidle2 once through.
                let ticks = actor_clip_ticks(pi, PROP_CLIP_ALT).clamp(1, 255) as u8;
                prop_attack_cooldown_set(pi, ticks);
            }
            if started && prop_attack_cooldown(pi) == 0 {
                return Step::Done;
            }
            let age = PROP_AI_TIMER[pi].wrapping_add(1);
            PROP_AI_TIMER[pi] = age;
            hound_growl(pi, age);
            Step::Running
        }
        T_HOUND_HOP_BACK => {
            if !started {
                PROP_STATE[pi] = PROP_STATE_MOVE_AWAY;
                PROP_AI_TIMER[pi] = HOUND_HOP_END + HOUND_HOP_TICKS;
                return Step::Running;
            }
            let left = PROP_AI_TIMER[pi];
            if left <= HOUND_HOP_END {
                return Step::Done;
            }
            PROP_STATE[pi] = PROP_STATE_MOVE_AWAY;
            PROP_AI_TIMER[pi] = left - 1;
            if left == HOUND_HOP_END + HOUND_HOP_TICKS - 4 {
                let back = hound_back(pi, cx.aim);
                PROP_JUMP[pi].start();
                PROP_JUMP[pi].launch(
                    [
                        (back[0] * 160 >> 12) as i16,
                        192,
                        (back[2] * 160 >> 12) as i16,
                    ],
                    true,
                );
                prop_take_off(cx.m, pi);
                // The AI sleeps through the 12 airborne ticks; 3 are left after the landing.
                PROP_AI_TIMER[pi] = HOUND_HOP_END + 3;
            } else if left == HOUND_HOP_END + 1 {
                // On into the slide (SET_SCHEDULE, SCHED_TAKE_COVER_FROM_ENEMY).
                PROP_AI_TIMER[pi] = HOUND_SLIDE_TICKS;
                return Step::Done;
            }
            Step::Running
        }
        T_HOUND_SLIDE => {
            if !started {
                let after_hop = PROP_STATE[pi] == PROP_STATE_MOVE_AWAY
                    && PROP_AI_TIMER[pi] == HOUND_SLIDE_TICKS;
                PROP_STATE[pi] = PROP_STATE_MOVE_AWAY;
                if !after_hop {
                    // A hit: the slide starts on the next think.
                    PROP_AI_TIMER[pi] = HOUND_SLIDE_TICKS;
                    return Step::Running;
                }
            }
            let left = PROP_AI_TIMER[pi];
            if left == 0 || PROP_STATE[pi] != PROP_STATE_MOVE_AWAY {
                return Step::Done;
            }
            PROP_AI_TIMER[pi] = left - 1;
            let pos = PROP_POS[pi];
            prop_try_step(
                cx.m,
                cx.movers,
                pi,
                pos[0] - cx.aim[0],
                pos[2] - cx.aim[2],
                5,
                true,
            );
            if left == 1 {
                PROP_STATE[pi] = PROP_STATE_IDLE;
                prop_attack_cooldown_set(pi, 54);
                return Step::Done;
            }
            Step::Running
        }
        // RANGE_ATTACK1, the blast.
        _ => {
            if cx.target == PROP_TARGET_NONE {
                return Step::Failed;
            }
            if !started {
                PROP_STATE[pi] = PROP_STATE_ATTACK;
                PROP_AI_TIMER[pi] = 48;
                return Step::Running;
            }
            let left = PROP_AI_TIMER[pi];
            if left == 0 {
                return Step::Done;
            }
            PROP_STATE[pi] = PROP_STATE_ATTACK;
            PROP_AI_TIMER[pi] = left - 1;
            let pos = PROP_POS[pi];
            if left == 47 {
                // One of its two warm-up cries, picked per animal and charge.
                let pick = (pos[0] ^ pos[2] ^ SIM_NOW as i32) & 1;
                species::cue(
                    if pick == 0 {
                        SP::HE_WARM1
                    } else {
                        SP::HE_WARM3
                    },
                    pos,
                );
            } else if left == 4 {
                let pack = hound_pack(cx);
                houndeye_blast(cx, skill_hit(Sk::HoundeyeBlast), pack);
                sfx::play_world(sfx::HE_BLAST, pos);
            } else if left == 1 {
                // The rest: madidle2 while the cooldown runs (the threat display that follows).
                PROP_STATE[pi] = PROP_STATE_IDLE;
                prop_attack_cooldown_set(pi, 24 + impact_rng().below(8) as u8);
                return Step::Done;
            }
            Step::Running
        }
    }
}

/// The houndeye is in its hop back: `prop_clip` shows jumpback.
pub(crate) unsafe fn houndeye_hopping(pi: usize, state: u8) -> bool {
    state == PROP_STATE_MOVE_AWAY && PROP_AI_TIMER[pi] > HOUND_HOP_END
}
