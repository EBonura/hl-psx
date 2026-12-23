//! monster_barnacle: the ceiling ambusher. Prey that stays in the tongue column
//! is hooked, hauled up at 80 units per second (barnacle.cpp BarnacleThink:
//! BARNACLE_PULL_SPEED, 8 units per 0.1 s think) until it reaches the
//! barnacle's mouth. Armor can buy a player time to escape. The
//! hooked player cannot walk away; shooting the barnacle drops him.

use crate::*;

/// Longest tongue (units below the barnacle origin).
const REACH: i32 = 700;
/// The tongue starts growing 14 ticks after the level starts, 4 units per tick.
const TONGUE_DELAY: i32 = 14;
const TONGUE_RATE: i32 = 4;
/// Sim tick the level's first barnacle was seen on (a gap means a new level).
pub(super) static mut BORN: u16 = 0;
pub(super) static mut LAST_SEEN: u16 = 0;
/// Lift per tick: BARNACLE_PULL_SPEED (8) per 0.1 s think is 80 u/s, 4 a 20 Hz tick.
const LIFT: i32 = 4;
/// A captured talker. Its timer byte names the captor until release.
/// Values 4–5 are talker yields and 6–7 are monster attack variants.
pub(crate) const HELD: u8 = 8;
/// First 0.1 s think strictly after m_flKillVictimTime (10 seconds).
pub(super) const HOLD_TICKS: u8 = 202;
/// The mouth hangs this far below the barnacle's origin, where the tongue starts.
const MOUTH: i32 = 28;

/// Where the player should stand next tick while hooked (consumed by play()).
pub(super) static mut PULL: Option<[i32; 3]> = None;

/// The tongue overrides other movement while it has the player.
#[inline(always)]
pub(crate) unsafe fn pulling_player() -> bool {
    (*core::ptr::addr_of!(PULL)).is_some()
}

/// Consume the hook position only at the movement handoff.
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
            && PROP_STATE[ti] != HELD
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

/// CBasePlayer::BarnacleVictimBitten includes suit charge. BarnacleThink
/// uses health alone past the deadline. Both are ordinary armored slashes.
#[inline(never)]
#[optimize(size)]
unsafe fn bite_player(health: &mut u16, armor: &mut u16, deadline: bool) {
    let dmg = player_rules::barnacle_bite_damage(*health, *armor, deadline);
    hev::set_kind(hev::Kind::Slash);
    damage_player(health, armor, dmg);
}

/// One simulation tick of a barnacle: wait, hook, haul, chew.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tick(
    m: &Map,
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) {
    let b = PROP_POS[pi];
    if SIM_NOW.wrapping_sub(LAST_SEEN) > 1 {
        BORN = SIM_NOW;
    }
    LAST_SEEN = SIM_NOW;
    match PROP_STATE[pi] {
        PROP_STATE_MOVE => {
            let victim = PROP_AI_TARGET[pi];
            let (pos, yaw, eye) = if victim == PROP_TARGET_PLAYER {
                if *health == 0 {
                    release(pi);
                    return;
                }
                (player_pos, LOGIC_PLAYER_YAW, LOGIC_PLAYER_VIEW_HEIGHT)
            } else if captive(pi, victim as usize) {
                let v = victim as usize;
                (PROP_POS[v], prop_yaw_value(PROP_YAW[v]), captive_eye(v))
            } else {
                release(pi);
                return;
            };
            // Interpolate the lift at 20 Hz but evaluate the bite at
            // BarnacleThink's 10 Hz, relative to this particular grab.
            let next = player_rules::barnacle_neck_position(b, pos[1] + LIFT, yaw);
            PROP_AI_TIMER[pi] ^= 1;
            let bite =
                PROP_AI_TIMER[pi] == 0 && player_rules::barnacle_bite_due(b[1], next[1], eye);
            if victim != PROP_TARGET_PLAYER {
                prop_set_pos_exact(m, victim as usize, next);
            } else if !bite {
                *core::ptr::addr_of_mut!(PULL) = Some(next);
            }
            if !bite {
                return;
            }
            PROP_STATE[pi] = PROP_STATE_ATTACK;
            PROP_AI_TIMER[pi] = HOLD_TICKS;
            if victim == PROP_TARGET_PLAYER {
                bite_player(health, armor, false);
                if *health != 0 {
                    *core::ptr::addr_of_mut!(PULL) = Some(next);
                }
            } else {
                restart_victim(victim as usize);
            }
            setpiece_sfx::play(hl_format::setpiece_audio::BCL_BITE, b);
        }
        PROP_STATE_ATTACK => {
            PROP_AI_TIMER[pi] -= 1;
            let victim = PROP_AI_TARGET[pi] as usize;
            if victim == PROP_TARGET_PLAYER as usize {
                let timer = PROP_AI_TIMER[pi];
                if *health == 0 {
                    if timer & 1 == 0 {
                        release(pi);
                    }
                    return;
                }
                if timer == 0 {
                    bite_player(health, armor, true);
                    // A surviving player remains past the deadline. Retry
                    // health-only damage next think, with no random chew.
                    if *health != 0 {
                        PROP_AI_TIMER[pi] = 2;
                    }
                } else if timer & 1 == 0 && actor_rand(pi, 55, 50) == 0 {
                    setpiece_sfx::play(hl_format::setpiece_audio::BCL_CHEW, b);
                    bite_player(health, armor, false);
                }
                if *health != 0 {
                    *core::ptr::addr_of_mut!(PULL) = Some(player_pos);
                }
            } else if victim < LIVE_PROPS {
                if !captive(pi, victim) {
                    release(pi);
                    return;
                }
                if PROP_AI_TIMER[pi] == 0 {
                    damage_prop(victim, u8::MAX, false);
                    // The kill loads it with three pieces (m_cGibs). An idle barnacle's
                    // timer is free, so they are counted there until the next catch.
                    release(pi);
                    PROP_AI_TIMER[pi] = player_rules::BARNACLE_GIBS;
                    return;
                } else if PROP_AI_TIMER[pi] & 1 == 0 && actor_rand(pi, 55, 50) == 0 {
                    // BarnacleVictimBitten restarts CHOMP, never the kill timer.
                    restart_victim(victim);
                    setpiece_sfx::play(hl_format::setpiece_audio::BCL_CHEW, b);
                }
            }
            if PROP_AI_TIMER[pi] == 0 {
                release(pi);
            }
        }
        _ => {
            if player_rules::barnacle_coughs(PROP_AI_TIMER[pi], SIM_NOW, actor_rand(pi, 56, 100)) {
                PROP_AI_TIMER[pi] -= 1;
                barnacle_cough([b[0], b[1] - MOUTH, b[2]]);
                setpiece_sfx::play(hl_format::setpiece_audio::BCL_CHEW, b);
            }
            let prey = find_prey(m, pi, player_pos);
            if prey != PROP_TARGET_NONE {
                // The tongue takes hold: bcl_alert2, and attack1 plays while it hauls.
                PROP_AI_TARGET[pi] = prey;
                PROP_STATE[pi] = PROP_STATE_MOVE;
                PROP_AI_TIMER[pi] = 0;
                if prey == PROP_TARGET_PLAYER {
                    *core::ptr::addr_of_mut!(PULL) = Some([b[0], player_pos[1], b[2]]);
                } else {
                    let v = prey as usize;
                    PROP_STATE[v] = HELD;
                    restart_victim(v);
                    PROP_AI_TIMER[v] = pi as u8;
                    PROP_DORMANT[v] &= !PROP_RUNTIME_AIRBORNE;
                    PROP_JUMP[v] = monsterjump::State::EMPTY;
                    prop_set_pos_exact(m, v, [b[0], PROP_POS[v][1], b[2]]);
                }
                setpiece_sfx::play(hl_format::setpiece_audio::BCL_ALERT, b);
            }
        }
    }
}

// MonsterInit reads the studio eye offset after Spawn. Use the same
// height both to draw the captive and to decide when to bite.
#[inline]
unsafe fn captive_eye(v: usize) -> i32 {
    if PROP_KIND[v] == PROP_TYPE_BARNEY {
        63
    } else {
        60
    }
}

/// Bone controller 0 follows the lifted victim. Only an idle barnacle
/// traces to the floor. A chewing or dead one has its tongue drawn in.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tongue_drop(m: &Map, pi: usize) -> i32 {
    let b = PROP_POS[pi];
    if PROP_HEALTH[pi] == 0 || PROP_STATE[pi] == PROP_STATE_ATTACK {
        return 0;
    }
    if PROP_STATE[pi] == PROP_STATE_MOVE {
        let victim = PROP_AI_TARGET[pi];
        let v = victim as usize;
        let (y, eye) = if victim == PROP_TARGET_PLAYER {
            (LOGIC_PLAYER_POS[1], LOGIC_PLAYER_VIEW_HEIGHT)
        } else if captive(pi, v) {
            (PROP_POS[v][1], captive_eye(v))
        } else {
            return 0;
        };
        return player_rules::barnacle_lift_drop(b[1], y, eye);
    }
    let grown = TONGUE_RATE * (SIM_NOW.wrapping_sub(BORN) as i32 - TONGUE_DELAY);
    if grown <= 0 {
        return 0;
    }
    // World geometry only. The c1a2 hatch must not shorten the tongue.
    let from = [b[0], b[1] - MOUTH, b[2]];
    let floor = crate::tripmine::beam_end(m, &[], from, [0, -4096, 0]);
    (MOUTH + grown).min(b[1] - floor[1]).max(0)
}

#[inline]
pub(super) unsafe fn captive(pi: usize, v: usize) -> bool {
    v < LIVE_PROPS
        && PROP_ACTIVE[v] != 0
        && PROP_HEALTH[v] != 0
        && PROP_STATE[v] == HELD
        && PROP_AI_TIMER[v] as usize == pi
}

// Hold the animation clock even off camera. The first pose after this
// simulation update is drawn at SIM_NOW + 1. On release the normal
// animation recorder sees a new clip and starts it from the beginning.
#[inline(never)]
#[optimize(size)]
unsafe fn restart_victim(v: usize) {
    if sched::in_first_office() && PROP_KIND[v] == PROP_TYPE_SCIENTIST {
        PROP_ANIM_START[v] = SIM_NOW.wrapping_add(1);
        PROP_ANIM_CLIP[v] = PROP_ANIM_CLIP_NONE;
    }
}

/// defaultai.cpp: HIT then PULL on grab, CHOMP then CHEW in the mouth.
/// The MDL timings in 20 Hz steps include odd durations which cannot be
/// represented in the HMD8 two-tick hold field. Keep these source timings
/// for both rendering and studio hit traces. No state changes on reads.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn victim_pose(v: usize, md: &Model, now: u16) -> Option<(usize, usize, u32)> {
    if !sched::in_first_office()
        || PROP_KIND[v] != PROP_TYPE_SCIENTIST
        || PROP_HEALTH[v] == 0
        || md.clip_count() != 26
        || !has_captor(v)
    {
        return None;
    }
    let (slot, duration, period) = if PROP_STATE[PROP_AI_TIMER[v] as usize] == PROP_STATE_MOVE {
        (22, 9, 29)
    } else {
        (24, 39, 47)
    };
    // A shot in the same update as the grab can still query the prior tick.
    let elapsed = now.wrapping_sub(PROP_ANIM_START[v]);
    let t = if elapsed == u16::MAX {
        0
    } else {
        elapsed as usize
    };
    Some(if t < duration {
        md.one_shot_clip_phase(slot, duration, t)
    } else {
        md.looped_clip_phase(slot + 1, period, t - duration)
    })
}

#[inline(never)]
#[optimize(size)]
unsafe fn has_captor(v: usize) -> bool {
    let pi = PROP_AI_TIMER[v] as usize;
    pi < PROP_COUNT.min(LIVE_PROPS)
        && PROP_KIND[pi] == PROP_TYPE_BARNACLE
        && PROP_ACTIVE[pi] != 0
        && PROP_HEALTH[pi] != 0
        && PROP_AI_TARGET[pi] as usize == v
        && matches!(PROP_STATE[pi], PROP_STATE_MOVE | PROP_STATE_ATTACK)
}

/// A captive skips its normal ground movement and schedule. Check both
/// sides of the hold before suppressing AI, even if the captor disappeared
/// or its slot now belongs to another actor.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn still_held(v: usize) -> bool {
    if has_captor(v) {
        return true;
    }
    // BarnacleVictimReleased returns to gravity with zero velocity.
    PROP_STATE[v] = PROP_STATE_IDLE;
    PROP_AI_TIMER[v] = 0;
    PROP_DORMANT[v] |= PROP_RUNTIME_AIRBORNE;
    PROP_JUMP[v].start();
    false
}

#[inline(always)]
unsafe fn release(pi: usize) {
    PROP_STATE[pi] = PROP_STATE_IDLE;
    PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
    PROP_AI_TIMER[pi] = 0;
}
