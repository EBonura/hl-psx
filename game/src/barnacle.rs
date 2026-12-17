//! monster_barnacle: the ceiling ambusher. Prey that stays in the tongue column
//! is hooked, hauled up at 80 units per second (barnacle.cpp BarnacleThink:
//! BARNACLE_PULL_SPEED, 8 units per 0.1 s think) until it reaches the
//! barnacle's mouth, killed there, and chewed for two seconds. The
//! hooked player cannot walk away; shooting the barnacle drops him.

use crate::*;

/// Longest tongue (units below the barnacle origin).
const REACH: i32 = 700;
/// The tongue starts growing 14 ticks after the level starts, 4 units per tick.
const TONGUE_DELAY: i32 = 14;
const TONGUE_RATE: i32 = 4;
/// Sim tick the level's first barnacle was seen on (a gap means a new level).
static mut BORN: u16 = 0;
static mut LAST_SEEN: u16 = 0;
/// Lift per tick: BARNACLE_PULL_SPEED (8) per 0.1 s think is 80 u/s, 4 a 20 Hz tick.
const LIFT: i32 = 4;
/// Horizontal pull for NPC prey per tick.
const PULL_XZ: i32 = 1;
/// Where a human actor's origin stops, below the barnacle origin.
const HUMAN_TOP: i32 = 92;
const CHEW_TICKS: u8 = 40;
/// m_flKillVictimTime: a monster hangs in the jaws for 10 s before the killing bite.
const HOLD_TICKS: u8 = 200;
/// The mouth hangs this far below the barnacle's origin, where the tongue starts.
const MOUTH: i32 = 28;

/// Where the player should stand next tick while hooked (consumed by play()).
static mut PULL: Option<[i32; 3]> = None;

/// The hook position for the player this tick, if a barnacle holds him.
#[inline(always)]
pub(crate) unsafe fn take_pull() -> Option<[i32; 3]> {
    (*core::ptr::addr_of_mut!(PULL)).take()
}

#[inline(always)]
fn in_column(b: [i32; 3], p: [i32; 3]) -> bool {
    let dx = p[0] - b[0];
    let dz = p[2] - b[2];
    player_rules::barnacle_column_overlaps(dx, dz) && p[1] < b[1] - 40 && b[1] - p[1] < REACH
}

/// The prey the tongue touches: the player first, then a human actor.
#[inline(never)]
#[optimize(size)]
unsafe fn find_prey(m: &Map, pi: usize, player_pos: [i32; 3]) -> u8 {
    let b = PROP_POS[pi];
    let tongue_len = TONGUE_RATE * (SIM_NOW.wrapping_sub(BORN) as i32 - TONGUE_DELAY);
    let tongue = [b[0], b[1] - 8, b[2]];
    if LOGIC_PLAYER_HEALTH > 0
        && !settings::debug_on(settings::DEBUG_FLY)
        && in_column(b, player_pos)
        && b[1] - player_pos[1] + PLAYER_HULL_HALF_HEIGHT <= tongue_len
        && phys::line_clear_world(
            m,
            tongue,
            [
                player_pos[0],
                player_pos[1] + PLAYER_HULL_HALF_HEIGHT,
                player_pos[2],
            ],
        )
    {
        return PROP_TARGET_PLAYER;
    }
    let nprops = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
    let mut ti = 0usize;
    while ti < nprops {
        if ti != pi
            && PROP_ACTIVE[ti] != 0
            && PROP_HEALTH[ti] > 0
            && PROP_SCRIPT_MODE[ti] == 0
            && prop_is_human(PROP_KIND[ti])
            && in_column(b, PROP_POS[ti])
            && b[1] - PROP_POS[ti][1] <= tongue_len
            && phys::line_clear_world(m, tongue, prop_target(PROP_KIND[ti], PROP_POS[ti]))
        {
            return ti as u8;
        }
        ti += 1;
    }
    PROP_TARGET_NONE
}

/// One simulation tick of a barnacle: wait, hook, haul, chew.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tick(m: &Map, pi: usize, player_pos: [i32; 3], health: &mut u16) {
    let b = PROP_POS[pi];
    if SIM_NOW.wrapping_sub(LAST_SEEN) > 1 {
        BORN = SIM_NOW;
    }
    LAST_SEEN = SIM_NOW;
    match PROP_STATE[pi] {
        PROP_STATE_MOVE => {
            let victim = PROP_AI_TARGET[pi];
            if victim == PROP_TARGET_PLAYER {
                if *health == 0 {
                    release(pi);
                    return;
                }
                // Interpolate the lift at 20 Hz but evaluate the bite at
                // BarnacleThink's 10 Hz, relative to this particular grab.
                let height = player_pos[1] + LIFT;
                PROP_AI_TIMER[pi] ^= 1;
                if PROP_AI_TIMER[pi] != 0
                    || !player_rules::barnacle_bite_due(b[1], height, LOGIC_PLAYER_VIEW_HEIGHT)
                {
                    *core::ptr::addr_of_mut!(PULL) = Some(player_rules::barnacle_neck_position(
                        b, height, LOGIC_PLAYER_YAW,
                    ));
                    return;
                }
            } else if (victim as usize) < LIVE_PROPS
                && PROP_ACTIVE[victim as usize] != 0
                && PROP_HEALTH[victim as usize] > 0
            {
                let pos = PROP_POS[victim as usize];
                if pos[1] + LIFT < b[1] - HUMAN_TOP {
                    let step = |from: i32, to: i32| (to - from).clamp(-PULL_XZ, PULL_XZ);
                    let next = [
                        pos[0] + step(pos[0], b[0]),
                        pos[1] + LIFT,
                        pos[2] + step(pos[2], b[2]),
                    ];
                    hold(m, victim as usize, next);
                    return;
                }
            } else {
                release(pi);
                return;
            }
            // At the mouth. The bite kills the player (CBasePlayer::BarnacleVictimBitten);
            // a monster is chewed first. ACT_EAT: chewcycle, with its crunch.
            PROP_STATE[pi] = PROP_STATE_ATTACK;
            PROP_AI_TIMER[pi] = if victim == PROP_TARGET_PLAYER {
                *health = 0;
                CHEW_TICKS
            } else {
                HOLD_TICKS
            };
            setpiece_sfx::play(hl_format::setpiece_audio::BCL_BITE, b);
            setpiece_sfx::play(hl_format::setpiece_audio::BCL_CHEW, b);
        }
        PROP_STATE_ATTACK => {
            PROP_AI_TIMER[pi] -= 1;
            let victim = PROP_AI_TARGET[pi] as usize;
            if victim < LIVE_PROPS {
                if PROP_ACTIVE[victim] == 0 || PROP_HEALTH[victim] == 0 {
                    release(pi);
                    return;
                }
                hold(m, victim, PROP_POS[victim]);
                if actor_rand(pi, 55, 100) == 0 {
                    setpiece_sfx::play(hl_format::setpiece_audio::BCL_CHEW, b);
                }
                if PROP_AI_TIMER[pi] == 0 {
                    damage_prop(victim, u8::MAX, false);
                }
            }
            if PROP_AI_TIMER[pi] == 0 {
                release(pi);
            }
        }
        _ => {
            let prey = find_prey(m, pi, player_pos);
            if prey != PROP_TARGET_NONE {
                // The tongue takes hold: bcl_alert2, and attack1 plays while it hauls.
                PROP_AI_TARGET[pi] = prey;
                PROP_STATE[pi] = PROP_STATE_MOVE;
                PROP_AI_TIMER[pi] = 0;
                if prey == PROP_TARGET_PLAYER {
                    *core::ptr::addr_of_mut!(PULL) = Some([b[0], player_pos[1], b[2]]);
                }
                setpiece_sfx::play(hl_format::setpiece_audio::BCL_ALERT, b);
            }
        }
    }
}

/// The visible tongue of barnacle `pi` as (start, tip): it grows from the mouth at the
/// speed that grabs measured above until it reaches the floor, follows a hooked player's
/// head on the way up, and is drawn in (nothing) while the barnacle chews.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tongue(m: &Map, pi: usize) -> Option<([i32; 3], [i32; 3])> {
    let b = PROP_POS[pi];
    let grown = TONGUE_RATE * (SIM_NOW.wrapping_sub(BORN) as i32 - TONGUE_DELAY);
    if grown <= 0 || PROP_STATE[pi] == PROP_STATE_ATTACK {
        return None;
    }
    let from = [b[0], b[1] - MOUTH, b[2]];
    if PROP_STATE[pi] == PROP_STATE_MOVE && PROP_AI_TARGET[pi] == PROP_TARGET_PLAYER {
        let p = LOGIC_PLAYER_POS;
        return Some((from, [p[0], p[1] + PLAYER_HULL_HALF_HEIGHT, p[2]]));
    }
    // World geometry only: a brush entity (the c1a2 hatch) must not shorten the tongue.
    let floor = crate::tripmine::beam_end(m, &[], from, [0, -4096, 0]);
    Some((
        from,
        [from[0], from[1] - grown.min(from[1] - floor[1]), from[2]],
    ))
}

/// How far the tongue tip of barnacle `pi` hangs below its origin, in world units, for
/// the model's tongue (CBarnacle's SetBoneController on the tongue bone). Zero leaves the
/// tongue at its rest length: before it grows, while chewing, and once the barnacle is dead.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tongue_drop(m: &Map, pi: usize) -> i32 {
    if PROP_HEALTH[pi] == 0 {
        return 0;
    }
    match tongue(m, pi) {
        Some((_, tip)) => (PROP_POS[pi][1] - tip[1]).max(0),
        None => 0,
    }
}

/// Victim `v` hangs at `at` (MOVETYPE_FLY): it neither falls nor acts.
#[inline(never)]
#[optimize(size)]
unsafe fn hold(m: &Map, v: usize, at: [i32; 3]) {
    PROP_DORMANT[v] &= !PROP_RUNTIME_AIRBORNE;
    PROP_JUMP[v] = monsterjump::State::EMPTY;
    prop_set_pos_exact(m, v, at);
    PROP_STATE[v] = PROP_STATE_IDLE;
}

#[inline(always)]
unsafe fn release(pi: usize) {
    PROP_STATE[pi] = PROP_STATE_IDLE;
    PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
    PROP_AI_TIMER[pi] = 0;
}
