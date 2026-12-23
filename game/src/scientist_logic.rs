//! Pure scientist-follow and scripted-sequence selection rules.
//!
//! The runtime keeps the actual flags in spare bits of `PROP_OCC_VIS` and the
//! transition mailbox's state byte.  Keeping the decisions here makes the
//! progression-critical rules host-testable without pulling in the PSX runtime.

use psx_math::WideU;

pub const PROP_TYPE_SITTING_SCI: u8 = 25;
pub const PROP_TYPE_SCRIPTED_SITTING_SCI: u8 = 54;
pub const PROP_TYPE_HOLO: u8 = 56;

/// CScriptedSentence::FindEntity first checks the exact targetname. Seated
/// scientists and the G-Man can speak even though they never follow Gordon.
// Checked by the host tests; the game matches named sentences in its own dispatch.
#[allow(dead_code)]
#[inline(always)]
pub fn named_sentence_matches(selector: u16, name: u16, kind: u8, standing_talker: bool) -> bool {
    name == selector && sentence_voiced(kind, standing_talker)
}

/// The kinds the port voices from the actor itself.
#[inline(always)]
pub fn sentence_voiced(kind: u8, standing_talker: bool) -> bool {
    standing_talker
        || matches!(
            kind,
            PROP_TYPE_SITTING_SCI | crate::gman_damage::PROP_KIND | PROP_TYPE_HOLO
        )
}

/// One live prop as `CScriptedSentence::FindEntity` sees it, in entity order.
#[derive(Clone, Copy, Default)]
pub struct SentenceCandidate {
    /// Active, and its targetname is the sentence's `entity` name.
    pub named: bool,
    /// The port voices this kind from the actor itself (standing talkers,
    /// seated scientists, the G-Man and the hologram).
    pub voiced: bool,
    pub alive: bool,
    /// Active, of the selector's class, with its bounds inside the radius.
    pub in_sphere: bool,
    /// `AcceptableSpeaker`.
    pub accepts: bool,
}

/// What a scripted_sentence's speaker search found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SentenceFind {
    /// This prop speaks the line.
    Speaker(u8),
    /// Something may speak, but not as a talking actor: the line plays at the
    /// sentence's own origin.
    Ownerless,
    /// Nobody may speak now: FindThink asks again `refire` plus half a second later.
    Retry,
}

/// FindThink without a speaker thinks again m_flRepeat plus half a second
/// (10 ticks at 20 Hz) later.
#[inline(always)]
pub const fn sentence_retry_at(now: u16, refire_ticks: u16) -> u16 {
    now.wrapping_add(refire_ticks.saturating_add(10))
}

/// CScriptedSentence::FindEntity. The first live, acceptable prop named by
/// the sentence speaks; otherwise the first acceptable prop of the selector
/// class inside the radius, in entity order like UTIL_FindEntityInSphere
/// (never the nearest). With nobody, FindThink does not consume a one-shot or
/// fire the targets: it asks again `refire` plus half a second later, which
/// is also how a refusing or dead named speaker keeps the sentence waiting.
/// An unresolved name never borrows an unrelated human.
#[optimize(size)]
pub fn find_sentence_speaker(
    n: usize,
    mut at: impl FnMut(usize) -> SentenceCandidate,
) -> SentenceFind {
    let mut sphere = SentenceFind::Retry;
    let mut i = 0;
    while i < n {
        let c = at(i);
        if c.alive && c.accepts {
            if c.named {
                return if c.voiced {
                    SentenceFind::Speaker(i as u8)
                } else {
                    SentenceFind::Ownerless
                };
            }
            if c.in_sphere && sphere == SentenceFind::Retry {
                sphere = SentenceFind::Speaker(i as u8);
            }
        }
        i += 1;
    }
    sphere
}

/// CTalkMonster::CanPlaySentence accepts an interrupt for an alive
/// speaker. Ordinary speech instead uses FOkToSpeak, which excludes a
/// barnacle victim before testing the room and global talk lock.
#[inline(always)]
pub fn scripted_talk_ready(interrupt: bool, held: bool, ready: impl FnOnce() -> bool) -> bool {
    interrupt || (!held && ready())
}

/// CGMan::RunTask, TASK_WAIT only. The scripted listener takes priority
/// for the lifetime of a sentence. Sequence zero alone can watch Gordon
/// when there is no listener or the listener has gone away.
#[inline(always)]
pub fn idle_gaze(
    watch_player: bool,
    player: [i32; 3],
    listener: Option<[i32; 3]>,
) -> Option<[i32; 3]> {
    listener.or_else(|| watch_player.then_some(player))
}

/// StartSentence gives the exact "player" spelling a 4096-unit search.
/// UTIL_FindEntityGeneric measures between origins, strictly inside the
/// radius. A point-sized box reuses the overflow-safe sphere test below.
#[inline]
pub fn player_listener_in_range(
    listener: &str,
    radius: i16,
    speaker: [i32; 3],
    player: [i32; 3],
) -> bool {
    let limit = if listener == "player" {
        4096
    } else {
        radius as i32
    };
    aabb_in_search_radius(speaker, player, player, limit)
}

pub const SCRIPT_SELECTOR_NONE: u8 = 0;
pub const SCRIPT_SELECTOR_MASK: u8 = 0x3F;
pub const CARRY_FOLLOW_BIT: u8 = 0x80;
pub const CARRY_PROVOKED_BIT: u8 = 0x40;
pub const CARRY_PREDISASTER_BIT: u8 = 0x20;
pub const CARRY_HELLO_SAID_BIT: u8 = 0x10;
const CARRY_STATE_MASK: u8 = 0x0F;
pub const SCRIPT_MOVE_TIMEOUT_MIN: u16 = 100;
pub const SCRIPT_MOVE_TIMEOUT_MAX: u16 = 1_200;
pub const SCRIPT_PRIMED_BIT: u8 = 0x80;
pub const SCRIPT_ROUTE_BIT: u8 = 0x40;
/// BuildRoute's first local-triangulation waypoint.  The bit lives beside the
/// existing route/primed flags; the waypoint itself reuses PROP_SCRIPT_GOAL,
/// so preserving GoldSrc's detour stage costs no additional actor RAM.
pub const SCRIPT_DETOUR_BIT: u8 = 0x20;
pub const SCRIPT_PRIME_DELAY_TICKS: u16 = 19;
/// GoldSrc `CCineMonster::CineThink` retries an unavailable scripted actor one
/// second later. The fixed simulation runs at 20 Hz.
pub const SCRIPT_RETRY_TICKS: u16 = 20;

#[optimize(size)]
/// A follower that selected an obstacle approach must finish that approach
/// before retrying short steps toward the player. Otherwise those steps can
/// continually undo the retreat needed to reach the first graph node.
pub const fn follow_route_precedes_local_step(
    following: bool,
    script_mode: u8,
    cached_source: usize,
    node_count: usize,
) -> bool {
    following && script_mode == 0 && cached_source < node_count
}

/// Both target-range tasks use horizontal distance to the old goal and
/// three-dimensional displacement of the leader. Both tests are strict.
#[inline(always)]
pub const fn refresh_follow_goal(distance2: i32, displacement2: i32, range: i32) -> bool {
    distance2 < range * range || displacement2 > range * range / 4
}

#[optimize(size)]
pub const fn follow_route_should_replan(
    cached_destination: u8,
    destination: u8,
    blocked: bool,
) -> bool {
    blocked || (cached_destination != u8::MAX && cached_destination != destination)
}

#[cfg(test)]
mod follow_route_tests {
    use super::*;

    #[test]
    fn target_range_refreshes_only_inside_or_beyond_the_thresholds() {
        assert!(!refresh_follow_goal(128 * 128, 64 * 64, 128));
        assert!(refresh_follow_goal(128 * 128 - 1, 0, 128));
        assert!(refresh_follow_goal(128 * 128, 64 * 64 + 1, 128));
        assert!(refresh_follow_goal(500 * 500, i32::MAX, 128));
    }

    #[optimize(size)]
    #[test]
    fn original_console_approach_survives_clear_short_goal_steps() {
        // A bounded policy fixture with the original node coordinates. This
        // models the alcove corner, not the production hull or full physics.
        let nodes = [[128, 56], [132, 240], [464, 248]];
        let goal = [860, 277];
        fn step(pos: [i32; 2], target: [i32; 2]) -> Option<[i32; 2]> {
            let dx = target[0] - pos[0];
            let dz = target[1] - pos[1];
            let divisor = dx.abs().max(dz.abs()).max(1);
            let next = [pos[0] + dx * 14 / divisor, pos[1] + dz * 14 / divisor];
            if next[0] >= 224 && next[1] < 160 {
                None
            } else {
                Some(next)
            }
        }
        fn distance2(a: [i32; 2], b: [i32; 2]) -> i32 {
            (a[0] - b[0]).pow(2) + (a[1] - b[1]).pow(2)
        }
        let mut old = [210, 81];
        for _ in 0..100 {
            old = step(old, goal).or_else(|| step(old, nodes[0])).unwrap();
        }
        assert!(distance2(old, goal) > 500 * 500);
        let mut fixed = [210, 81];
        let mut hop = 0;
        for _ in 0..100 {
            if hop < nodes.len() && distance2(fixed, nodes[hop]) <= 48 * 48 {
                hop += 1;
            }
            let committed = follow_route_precedes_local_step(
                true,
                0,
                if hop < nodes.len() { 9 } else { 255 },
                19,
            );
            let target = if committed { nodes[hop] } else { goal };
            fixed = step(fixed, target).unwrap();
            if distance2(fixed, goal) <= 48 * 48 {
                break;
            }
        }
        assert!(distance2(fixed, goal) <= 48 * 48);
        for (destination, blocked) in [(11, false), (10, true)] {
            let source = if follow_route_should_replan(10, destination, blocked) {
                255
            } else {
                9
            };
            assert!(!follow_route_precedes_local_step(true, 0, source, 19));
        }
        assert!(!follow_route_should_replan(10, 10, false));
        assert!(!follow_route_should_replan(255, 10, false));
        assert!(!follow_route_precedes_local_step(false, 0, 9, 19));
        assert!(!follow_route_precedes_local_step(true, 128, 9, 19));
        // Collision failure/changed destination invalidates the source cache.
        assert!(!follow_route_precedes_local_step(true, 0, 255, 19));
        assert!(!follow_route_precedes_local_step(true, 0, 9, 0));
    }
}
/// Script schedules spend several 10 Hz monster thinks selecting a route and
/// enabling movement before their first step. Reuse the existing failed-move
/// cooldown for five active thinks (about 0.5 seconds), with no new state.
pub const SCRIPT_MOVE_START_ACTIVE_TICKS: u8 = 5;
/// Internal actor mode used after TASK_PLANT_ON_SCRIPT while GoldSrc runs
/// TASK_FACE_SCRIPT/TASK_FACE_IDEAL. It is outside the authored m_fMoveTo
/// range and lives in the existing script-mode byte.
pub const SCRIPT_FACE_MODE: u8 = 6;
/// The three c1a1b scanner walks carry a distinct cooked selector. Retry
/// a failed route only after Gordon no longer occupies the mark
/// even one unit short of the goal (CheckLocalMove's final WALK_MOVE).
#[inline(always)]
pub fn scanner_mark_blocked(
    movement: u16,
    mark: [i32; 3],
    center: [i32; 3],
    half_height: i32,
) -> bool {
    movement == hl_format::logic::SCANNER_SITTER_WALK
        && (center[0] - mark[0]).abs() < 31
        && (center[2] - mark[2]).abs() < 31
        && (center[1] - mark[1] - 36).abs() < half_height + 35
}

pub const SCRIPT_SCANNER_RETRY: u8 = 5;
pub const SCRIPT_SCANNER_RETRY_TICKS: u16 = 40;

/// Planted at a shared script mark, still waiting to start the gesture.
pub const SCRIPT_PAIR_WAIT: u8 = 7;

/// CCineMonster::DelayStart for paired walks and runs. The last actor to
/// arrive releases both on the next tick (+0.05 s), regardless of actor order.
pub fn script_pair_wait(
    name: u16,
    peer_name: u16,
    peer_mode: u8,
    peer_arrival: u16,
    now: u16,
    arriving: bool,
) -> bool {
    if name == 0 || name != peer_name || script_is_primed(peer_mode) {
        return false;
    }
    match script_base_mode(peer_mode) {
        1 | 2 => true,
        SCRIPT_PAIR_WAIT => arriving || peer_arrival == now,
        _ => false,
    }
}

/// ChangeYaw's first fixed-rate update may consume the 0.25 s clamp because
/// m_flLastYawTime is unset. At 120 deg/s with the Xash yaw-speed fix this is
/// 60 degrees, then 24 degrees on each 10 Hz monster think.
pub const SCRIPT_FACE_FIRST_STEP_Q12: u16 = 683;
pub const SCRIPT_FACE_STEP_Q12: u16 = 273;
pub const SCRIPT_FACE_FIRST_PENDING: u8 = 0x80;
/// Two 20 Hz ticks cover TASK_ENABLE_SCRIPT and TASK_WAIT_FOR_SCRIPT after the
/// actor reaches its ideal yaw. The completion itself runs on the next tick.
pub const SCRIPT_FACE_SETTLE_TICKS: u8 = 2;
/// `TASK_PLANT_ON_SCRIPT` is an exact placement task, not an ordinary monster
/// path goal. Keep the tolerance small so a scripted actor does not begin its
/// sequence from the general AI's 32-unit waypoint acceptance radius.
pub const SCRIPT_PLANT_RADIUS: i32 = 8;
/// `CTalkMonster::FindNearestFriend` only returns a friend whose hull-top is
/// strictly closer than `TALKRANGE_MIN` (500 source units).  Keeping this as a
/// pure squared-distance gate avoids a square root in the 10 Hz hello scan.
pub const TALK_RANGE_MIN: i32 = 500;
/// `slIdleHello` advances SET_ACTIVITY/HELLO/EYECONTACT/WAIT at the 10 Hz
/// monster cadence. In the fixed 20 Hz simulation, consecutive hello attempts
/// land 16 ticks apart at this map-local phase (confirmed from the reference
/// task trace). This preserves the source retry delay without per-actor state.
pub const IDLE_HELLO_ATTEMPT_PHASE: u16 = 12;

/// Source `RANDOM_FLOAT(3.0, 3.5)` expressed in 20 Hz gameplay ticks.  A
/// stable map/actor hash keeps differential replays deterministic without
/// coupling dialogue to the particle/combat RNG stream.  It intentionally
/// reproduces the first two c1a0a reference durations (61 and 64 ticks).
#[inline(always)]
pub const fn hello_duration_ticks(map_index: u16, actor_index: usize) -> u16 {
    60 + ((map_index as usize * 5 + actor_index * 3 + 10) % 11) as u16
}

/// Select one of the retail scientist sentence-group members.  GoldSrc uses
/// its process-global RNG here; the port uses a stable actor/map permutation so
/// the same semantic input always produces the same voice.  c1a0a's first two
/// predisaster scientists therefore select SC_PHELLO5 and SC_PHELLO0, exactly
/// as the fixed reference run does.
#[inline(always)]
pub const fn hello_variant(map_index: u16, actor_index: usize, predisaster: bool) -> u8 {
    if predisaster {
        ((map_index as usize * 5 + actor_index * 2 + 5) % 7) as u8
    } else {
        ((map_index as usize * 7 + actor_index * 3 + 3) % 9) as u8
    }
}

/// Deterministic members of the pre-disaster small-talk groups. GoldSrc pulls
/// these from one process-global RNG stream, so unrelated particle/AI calls
/// otherwise make differential replays choose different dialogue. Restricting
/// the actor permutation to five/two slots also caps each map's extra SPU
/// residency at five idle statements, two questions, and two answers.
#[inline(always)]
pub const fn predisaster_idle_variant(map_index: u16, actor_index: usize) -> u8 {
    let actor = actor_index % 5;
    ((actor * actor * 9 + actor * 7 + map_index as usize * 3 + 1) % 11) as u8
}

#[inline(always)]
pub const fn predisaster_question_variant(map_index: u16, actor_index: usize) -> u8 {
    let parity_bias = if actor_index & 1 == 0 { 14 } else { 7 };
    ((map_index as usize * 12 + parity_bias) % 18) as u8
}

#[inline(always)]
pub const fn scientist_answer_variant(map_index: u16, actor_index: usize) -> u8 {
    let parity_bias = if actor_index & 1 == 0 { 2 } else { 13 };
    ((map_index as usize * 3 + parity_bias) % 30) as u8
}

/// Pre-disaster FIdleSpeak uses RANDOM_FLOAT(4.8, 5.2); answers use the
/// ordinary 2.8..3.2 second range. These stable 20 Hz durations reproduce the
/// opening-route reference while remaining independent of combat RNG.
#[inline(always)]
pub const fn predisaster_idle_duration_ticks(map_index: u16, actor_index: usize) -> u16 {
    96 + ((actor_index * actor_index + actor_index + map_index as usize * 5 + 3) % 9) as u16
}

#[inline(always)]
pub const fn predisaster_question_duration_ticks(map_index: u16, actor_index: usize) -> u16 {
    96 + ((map_index as usize * 5 + actor_index + 1) % 9) as u16
}

#[inline(always)]
pub const fn scientist_answer_duration_ticks(map_index: u16, actor_index: usize) -> u16 {
    56 + ((map_index as usize * 5 + actor_index + 6) % 9) as u16
}

/// CSittingScientist::SetAnswerQuestion sets an independent 3–4 second
/// delay. SittingThink tests strictly after that time at a sequence end.
/// Store the first eligible tick for the port's inclusive deadline check.
#[inline(always)]
pub const fn seated_response_at(now: u16, roll: u16) -> u16 {
    now.wrapping_add(61 + roll)
}

/// A seated actor can answer its own asker's idle question before that
/// actor's talk timer ends. Keep other speakers and scripted lines protected.
#[inline(always)]
pub const fn response_slot_open(
    line_finished: bool,
    seated: bool,
    own_asker: bool,
    idle_line: bool,
) -> bool {
    line_finished || (seated && own_asker && idle_line)
}

/// GoldSrc tests `fabs(vx)+fabs(vy) > 50` in source units/second. Runtime
/// planar velocity is source units per 20 Hz tick, so the first qualifying
/// integral magnitude is three.
#[inline(always)]
pub const fn client_push_speed(vx: i32, vz: i32) -> bool {
    vx.saturating_abs().saturating_add(vz.saturating_abs()) >= 3
}

/// Source measures talk range between `absmax.z` points rather than entity
/// origins. Callers supply those already-transformed hull-top positions.
#[inline(always)]
pub const fn friend_in_talk_range(actor_top: [i32; 3], friend_top: [i32; 3]) -> bool {
    let dx = friend_top[0] - actor_top[0];
    let dy = friend_top[1] - actor_top[1];
    let dz = friend_top[2] - actor_top[2];
    // Bound each component first: the surviving products fit comfortably in
    // i32 even for maps authored near the i16 coordinate limits.
    if dx <= -TALK_RANGE_MIN
        || dx >= TALK_RANGE_MIN
        || dy <= -TALK_RANGE_MIN
        || dy >= TALK_RANGE_MIN
        || dz <= -TALK_RANGE_MIN
        || dz >= TALK_RANGE_MIN
    {
        return false;
    }
    dx * dx + dy * dy + dz * dz < TALK_RANGE_MIN * TALK_RANGE_MIN
}

#[inline(always)]
pub const fn idle_hello_attempt(map_tick: u16) -> bool {
    map_tick & 15 == IDLE_HELLO_ATTEMPT_PHASE
}

#[optimize(size)]
/// Higher-accuracy fixed `atan2(dx, dz)` for source `MakeIdealYaw` decisions.
/// The shared renderer/steering atan is deliberately octant-linear (up to
/// several degrees of error); that is fine visually but moves a 100-unit
/// `TASK_MOVE_AWAY_PATH` endpoint noticeably. This one-division correction is
/// used only on the rare player-push contact, so it adds no table/RAM and no
/// per-frame AI cost. The 0.273 bend has <~0.25 degree angular error.
pub fn precise_yaw_from_vec(dx: i32, dz: i32) -> u16 {
    if dx == 0 && dz == 0 {
        return 0;
    }
    let (mut ax, mut ay) = (dz.unsigned_abs(), dx.unsigned_abs());
    while ax >= (1 << 19) || ay >= (1 << 19) {
        ax >>= 4;
        ay >>= 4;
    }
    let (small, large) = if ax < ay { (ax, ay) } else { (ay, ax) };
    let ratio = small * 4096 / large.max(1);
    // atan(r) ~= r * (pi/4 + 0.273 * (1-r)); 178 Q0.12 angle
    // units are 0.273 radians, and 512 units are pi/4.
    let bend = (178 * (4096 - ratio) + 2048) >> 12;
    let acute = (ratio * (512 + bend) + 2048) >> 12;
    let quadrant = if ax >= ay { acute } else { 1024 - acute };
    let angle = match (dz >= 0, dx >= 0) {
        (true, true) => quadrant,
        (false, true) => 2048 - quadrant,
        (false, false) => 2048 + quadrant,
        (true, false) => 4096 - quadrant,
    };
    (angle & 0x0fff) as u16
}

#[optimize(size)]
/// Scientist/Barney use VIEW_FIELD_WIDE (-0.7): everything except the rear
/// 90-degree wedge. `forward_*` are Q1.12 and the comparison remains strict,
/// matching `FInViewCone`'s normalized dot > -0.7 without a square root.
#[inline]
pub fn wide_view_cone(dx: i32, dz: i32, forward_x_q12: i32, forward_z_q12: i32) -> bool {
    if dx == 0 && dz == 0 {
        return true;
    }
    // A world offset is under 2^15 and the forward vector is Q12, so the dot
    // fits i32 and every product below fits u64 without saturating. Anything
    // farther is not in view (the former saturating arithmetic said so too).
    const LIMIT: u32 = 1 << 15;
    if dx.unsigned_abs() >= LIMIT || dz.unsigned_abs() >= LIMIT {
        return false;
    }
    let dot = dx * forward_x_q12 + dz * forward_z_q12;
    if dot >= 0 {
        return true;
    }
    let dot2 = WideU::mul(dot.unsigned_abs(), dot.unsigned_abs());
    let len2 = dx.unsigned_abs() * dx.unsigned_abs() + dz.unsigned_abs() * dz.unsigned_abs();
    dot2.times(100) < WideU::mul(len2, 49).times(4096 * 4096)
}

/// Exact 100-unit TASK_MOVE_AWAY_PATH endpoint from the already-computed ideal
/// yaw. The supplied sine/cosine are for ideal_yaw+180 degrees in Q1.12.
#[inline(always)]
pub const fn move_away_goal(origin: [i32; 3], away_sin_q12: i32, away_cos_q12: i32) -> [i32; 3] {
    [
        origin[0] + ((away_sin_q12 * 100) >> 12),
        origin[1],
        origin[2] + ((away_cos_q12 * 100) >> 12),
    ]
}

#[inline(always)]
pub const fn script_at_mark(distance_sq: i32, start_pending: bool) -> bool {
    !start_pending && distance_sq <= SCRIPT_PLANT_RADIUS * SCRIPT_PLANT_RADIUS
}

/// Rotate a 12-bit yaw toward its target by the short arc, matching the
/// clamped steps produced by GoldSrc ChangeYaw.
#[inline(always)]
pub const fn script_face_yaw_step(cur: u16, target: u16, first: bool) -> u16 {
    let diff = (target.wrapping_sub(cur) & 0x0fff) as i32;
    let signed = if diff > 2048 { diff - 4096 } else { diff };
    let rate = if first {
        SCRIPT_FACE_FIRST_STEP_Q12
    } else {
        SCRIPT_FACE_STEP_Q12
    } as i32;
    let step = if signed < -rate {
        -rate
    } else if signed > rate {
        rate
    } else {
        signed
    };
    ((cur as i32 + step) & 0x0fff) as u16
}

/// Deterministic actor-aware scripted movement. The source MDLs report
/// scientist walk/run at 58.750/275.351 u/s and Barney at 61.414/362.384.
/// Sixteen active 10 Hz thinks provide exact cheap walk cadences without
/// fractional actor state; run rounds to 280/360 u/s.
#[inline(always)]
pub const fn script_move_speed(mode: u8, move_tick: u16, barney: bool) -> u16 {
    if mode == 2 {
        if barney {
            18
        } else {
            14
        }
    } else if (move_tick >> 1) & 15 == 15 {
        if barney {
            4
        } else {
            2
        }
    } else {
        3
    }
}

/// Both GoldSrc target-range tasks keep the current gait from 190 up
/// to (but excluding) 270 units. A fresh task starts walking.
#[inline(always)]
pub const fn follow_runs(d2: i32, was_running: bool) -> bool {
    d2 >= 270 * 270 || (was_running && d2 >= 190 * 190)
}

/// Advance one horizontal component using a centered signed-Q4 remainder.
/// The returned remainder is always in -8..=7, so a four-bit field is enough
/// to retain GoldSrc's sub-unit motion without another per-actor array.
#[inline(always)]
pub const fn script_q4_component_step(
    component: i32,
    step: i32,
    len: i32,
    residue: i32,
) -> (i32, i32) {
    if len <= 0 || step <= 0 {
        return (0, residue);
    }
    let numerator = component * step * 16;
    let qstep = if numerator >= 0 {
        (numerator + len / 2) / len
    } else {
        (numerator - len / 2) / len
    };
    let q = qstep + residue;
    let delta = (q + 8) >> 4;
    (delta, q - (delta << 4))
}

#[inline(always)]
pub const fn script_q4_decode(bits: u16) -> i32 {
    ((bits & 0xF) as i32 ^ 8) - 8
}

#[inline(always)]
pub const fn script_q4_encode(residue: i32) -> u16 {
    residue as u16 & 0xF
}

#[inline(always)]
pub const fn script_timeout_speed(mode: u8, barney: bool) -> u16 {
    if mode == 2 {
        if barney {
            18
        } else {
            14
        }
    } else {
        3
    }
}

pub const PROP_SCI_FOLLOWING: u8 = 4;
pub const PROP_SCRIPT_NOINTERRUPT: u8 = 32;

/// PossessEntity replaces m_hTargetEnt with the cinematic. IsFollowing
/// requires a player there, and CineCleanup never restores the old leader.
#[inline(always)]
pub const fn script_possess_flags(flags: u8, no_interrupt: bool) -> u8 {
    let keep = flags & !(PROP_SCI_FOLLOWING | PROP_SCRIPT_NOINTERRUPT);
    keep | if no_interrupt {
        PROP_SCRIPT_NOINTERRUPT
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScriptOwnedUse {
    /// This script owns no actor yet, so it may search for a free candidate.
    Search,
    /// A startup-primed actor belongs to this script and Use should start it.
    AssignPrimed,
    /// The same script is already playing; GoldSrc ignores the duplicate Use.
    IgnorePlaying,
}

#[inline(always)]
pub const fn script_owned_use(has_owner: bool, owner_is_primed: bool) -> ScriptOwnedUse {
    if !has_owner {
        ScriptOwnedUse::Search
    } else if owner_is_primed {
        ScriptOwnedUse::AssignPrimed
    } else {
        ScriptOwnedUse::IgnorePlaying
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScriptPrimeGate {
    /// This is an ordinary fired script; priming does not constrain it.
    Execute,
    /// The actor is owned by the script but the one-second CineThink is pending,
    /// or it has reached its mark and must remain there until Use.
    Hold,
    /// A primed walk/run has reached CineThink and must arm its route timeout.
    StartMove,
}

/// A targeted scripted_sequence with m_iszIdle possesses and positions its
/// actor during map startup, then waits for Use. The high bit reuses the
/// existing mode byte so this waiting ownership costs no per-prop RAM.
#[inline(always)]
pub const fn script_primed_mode(mode: u8) -> u8 {
    SCRIPT_PRIMED_BIT | (mode & !SCRIPT_PRIMED_BIT)
}

#[inline(always)]
pub const fn script_is_primed(mode: u8) -> bool {
    mode & SCRIPT_PRIMED_BIT != 0
}

#[inline(always)]
pub const fn script_base_mode(mode: u8) -> u8 {
    mode & !(SCRIPT_PRIMED_BIT | SCRIPT_ROUTE_BIT | SCRIPT_DETOUR_BIT)
}

#[inline(always)]
pub const fn script_route_mode(mode: u8, routed: bool) -> u8 {
    if routed {
        mode | SCRIPT_ROUTE_BIT
    } else {
        mode & !SCRIPT_ROUTE_BIT
    }
}

#[inline(always)]
pub const fn script_uses_route(mode: u8) -> bool {
    mode & SCRIPT_ROUTE_BIT != 0
}

#[inline(always)]
pub const fn script_detour_mode(mode: u8, detour: bool) -> u8 {
    if detour {
        mode | SCRIPT_DETOUR_BIT
    } else {
        mode & !SCRIPT_DETOUR_BIT
    }
}

#[inline(always)]
pub const fn script_uses_detour(mode: u8) -> bool {
    mode & SCRIPT_DETOUR_BIT != 0
}

/// Decide whether a targeted script with `m_iszIdle` may act this tick.
///
/// The existing actor state distinguishes a walk/run whose route deadline is
/// already live from one still waiting for GoldSrc's one-second CineThink. This
/// lets both deadlines reuse the gesture timer without another per-actor byte.
#[inline(always)]
pub const fn script_prime_gate(
    encoded_mode: u8,
    actor_is_moving: bool,
    start_deadline_reached: bool,
) -> ScriptPrimeGate {
    if !script_is_primed(encoded_mode) {
        return ScriptPrimeGate::Execute;
    }
    match script_base_mode(encoded_mode) {
        0 => ScriptPrimeGate::Hold,
        SCRIPT_FACE_MODE => ScriptPrimeGate::Execute,
        1 | 2 if actor_is_moving => ScriptPrimeGate::Execute,
        1 | 2 if start_deadline_reached => ScriptPrimeGate::StartMove,
        1 | 2 => ScriptPrimeGate::Hold,
        _ if start_deadline_reached => ScriptPrimeGate::Execute,
        _ => ScriptPrimeGate::Hold,
    }
}

/// Untargeted scripted_sequences with only an idle sequence possess their
/// actor forever in GoldSrc; they do not immediately complete and fire their
/// ordinary target. Authored-key flags are used instead of cooked clip
/// availability so an unsupported animation cannot change entity semantics.
#[inline(always)]
pub const fn script_untargeted_idle_holds(has_idle: bool, has_play: bool) -> bool {
    has_idle && !has_play
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FollowUse {
    Ignore,
    Decline,
    Start,
    Stop,
}

#[inline(always)]
pub const fn script_play_slot(kind: u8, movement: u16, slot: u8) -> u8 {
    if slot != u8::MAX
        && kind == PROP_TYPE_SCRIPTED_SITTING_SCI
        && movement == hl_format::logic::SCANNER_SITTER_WALK
    {
        hl_format::logic::SCANNER_SITTER_SLOT
    } else {
        slot
    }
}

#[inline(always)]
pub const fn selector_kind(code: u8) -> Option<u8> {
    let code = code & SCRIPT_SELECTOR_MASK;
    if code == SCRIPT_SELECTOR_NONE {
        None
    } else {
        Some(code - 1)
    }
}

/// LimitFollowers(player, 1) visits each friend class before moving on.
/// Once a scientist has run TalkInit, a guard enumerates scientists first.
/// CScientist::FriendNumber rotates that list, putting guards before other
/// standing scientists. Seated scientists have no FollowerUse. Keep the
/// first live follower of the preferred class, with stable ties.
#[inline(always)]
pub fn displaced_follower(
    kept: &mut Option<(usize, bool)>,
    recruiting_scientist: bool,
    slot: usize,
    scientist: bool,
) -> Option<usize> {
    let preferred = scientist != recruiting_scientist;
    if let Some((current, was_preferred)) = *kept {
        if was_preferred || !preferred {
            return Some(slot);
        }
        *kept = Some((slot, true));
        return Some(current);
    }
    *kept = Some((slot, preferred));
    None
}

/// GoldSrc `FollowerUse` distilled to the state this port stores.
///
/// A current follower may always be dismissed.  A dead or player-provoked scientist never starts following.
/// Pre-disaster scientists decline with a spoken reply.  An interruptible script
/// may be cancelled by StartFollowing; a NOINTERRUPT script may not.
#[inline(always)]
pub const fn follow_use(
    alive: bool,
    following: bool,
    predisaster: bool,
    provoked: bool,
    scripted: bool,
    script_nointerrupt: bool,
) -> FollowUse {
    if !alive {
        FollowUse::Ignore
    } else if following {
        FollowUse::Stop
    } else if predisaster {
        FollowUse::Decline
    } else if provoked || (scripted && script_nointerrupt) {
        FollowUse::Ignore
    } else {
        FollowUse::Start
    }
}

/// Largest view-space component the use score is defined for. PlayerUse only
/// considers things within 64 units, so the vector is at most about 111
/// units long; 4096 leaves a very wide margin and keeps every square and the
/// 51/49 gate below 2^32, so the score is plain `u32` arithmetic.
const USE_SCORE_MAX_COMPONENT: i32 = 4096;

/// The score is the squared tangent of the angle off the view axis in Q16:
/// `side2 / forward2` scaled by 2^16. Only called after the 0.7 gate, which
/// keeps `side2` under 1.05 * `forward2`, so the scaled ratio stays below
/// 70,000 and the quotient fits `u32` with room to spare. `forward2` is
/// positive because `vz` is.
#[optimize(size)]
#[inline]
fn angular_score(side2: u32, forward2: u32) -> i32 {
    psx_math::int32::mul_div_u32(side2, 1 << 16, forward2).min(i32::MAX as u32) as i32
}

#[optimize(size)]
/// GoldSrc `FIND_ENTITY_IN_SPHERE` measures from the search point to the
/// nearest point of each entity AABB, not to its origin/centre. The comparison
/// is strict (`distance^2 < radius^2`). Rejecting an axis outside the small
/// search cube first keeps all remaining squares safely inside i32.
#[inline]
pub fn aabb_in_search_radius(point: [i32; 3], mins: [i32; 3], maxs: [i32; 3], radius: i32) -> bool {
    if radius <= 0 {
        return false;
    }
    let mut distance_sq = 0i32;
    let mut axis = 0usize;
    while axis < 3 {
        let delta = if point[axis] < mins[axis] {
            mins[axis] - point[axis]
        } else if point[axis] > maxs[axis] {
            point[axis] - maxs[axis]
        } else {
            0
        };
        if delta >= radius {
            return false;
        }
        distance_sq += delta * delta;
        axis += 1;
    }
    distance_sq < radius * radius
}

#[optimize(size)]
/// Vector from `point` to the nearest point of an AABB. This is the exact
/// geometric result of GoldSrc's `VecBModelOrigin - eye` followed by
/// `UTIL_ClampVectorToBox(..., size * 0.5)` before normalization.
#[inline]
pub fn nearest_aabb_delta(point: [i32; 3], mins: [i32; 3], maxs: [i32; 3]) -> [i32; 3] {
    let mut out = [0i32; 3];
    let mut axis = 0usize;
    while axis < 3 {
        out[axis] = if point[axis] < mins[axis] {
            mins[axis] - point[axis]
        } else if point[axis] > maxs[axis] {
            maxs[axis] - point[axis]
        } else {
            0
        };
        axis += 1;
    }
    out
}

#[optimize(size)]
/// GoldSrc PlayerUse's normalized forward-dot gate (`VIEW_FIELD_NARROW =
/// 0.7`), scored so a smaller integer is a better-centred candidate.
#[inline]
pub fn player_use_score(vx: i32, vy: i32, vz: i32) -> Option<i32> {
    scientist_use_score(vx, vy, vz)
}

/// PlayerUse acknowledges live talkers before FollowerUse checks speech,
/// provocation or a non-interruptible cinematic. Keep controls available.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TalkerAim {
    Miss,
    Busy,
    Ready(i32),
}

#[inline(always)]
pub fn talker_aim(vx: i32, vy: i32, vz: i32, in_line: bool, action: FollowUse) -> TalkerAim {
    match scientist_use_score(vx, vy, vz) {
        None => TalkerAim::Miss,
        Some(_) if in_line || action == FollowUse::Ignore => TalkerAim::Busy,
        Some(score) => TalkerAim::Ready(score),
    }
}

#[optimize(size)]
/// GoldSrc scientist PlayerUse view gate: normalized forward dot strictly >0.7.
#[inline]
pub fn scientist_use_score(vx: i32, vy: i32, vz: i32) -> Option<i32> {
    if vz <= 0 {
        return None;
    }
    let limit = USE_SCORE_MAX_COMPONENT as u32;
    let (ax, ay, az) = (vx.unsigned_abs(), vy.unsigned_abs(), vz.unsigned_abs());
    if ax > limit || ay > limit || az > limit {
        // Far beyond the 64 unit reach: nothing to use.
        return None;
    }
    let side2 = ax * ax + ay * ay;
    let forward2 = az * az;
    // vz/sqrt(vz^2+side^2) > 7/10  <=>  51*vz^2 > 49*side^2.
    if forward2 * 51 <= side2 * 49 {
        return None;
    }
    Some(angular_score(side2, forward2))
}

#[optimize(size)]
/// Use searches live entity bounds, including buttons after they slide away.
pub fn translated_use_bounds(
    mins: [i32; 3],
    maxs: [i32; 3],
    delta: [i32; 3],
) -> ([i32; 3], [i32; 3]) {
    (
        core::array::from_fn(|i| mins[i] + delta[i]),
        core::array::from_fn(|i| maxs[i] + delta[i]),
    )
}

#[optimize(size)]
pub fn scientist_in_use_range(player: [i32; 3], origin: [i32; 3], radius: i32) -> bool {
    aabb_in_search_radius(
        player,
        [origin[0] - 16, origin[1], origin[2] - 16],
        [origin[0] + 16, origin[1] + 72, origin[2] + 16],
        radius,
    )
}

#[optimize(size)]
/// CTalkMonster checks a standing friend's origin with z replaced by
/// absmax.z. SetObjectCollisionBox expands the 72-unit hull by one.
#[inline(always)]
pub fn talker_hull_top(mut pos: [i32; 3]) -> [i32; 3] {
    pos[1] += 73;
    pos
}

/// Vector from the player eye to the nearest point of a standing scientist's
/// GoldSrc 32x32x72 bbox, matching UTIL_ClampVectorToBox.
#[inline]
pub fn scientist_bbox_delta(eye: [i32; 3], actor_origin: [i32; 3]) -> [i32; 3] {
    let center = [actor_origin[0], actor_origin[1] + 36, actor_origin[2]];
    let half = [16, 36, 16];
    let mut out = [0; 3];
    let mut axis = 0usize;
    while axis < 3 {
        let delta = center[axis] - eye[axis];
        out[axis] = if delta > half[axis] {
            delta - half[axis]
        } else if delta < -half[axis] {
            delta + half[axis]
        } else {
            0
        };
        axis += 1;
    }
    out
}

#[inline(always)]
pub fn script_actor_eligible(
    kind: u8,
    movement: u16,
    wanted: u8,
    active: bool,
    hp: u8,
    busy: bool,
    delta: [i32; 3],
    radius: i32,
) -> bool {
    if !active || hp == 0 || busy || radius < 0 {
        return false;
    }
    // Only the three c1a1b scanner walks have a sitter slot. A tagged
    // request must still select a scientist with its authored radius.
    let scanner = movement == hl_format::logic::SCANNER_SITTER_WALK;
    if scanner {
        if wanted != 0 || radius != 150 || (kind != 0 && kind != PROP_TYPE_SCRIPTED_SITTING_SCI) {
            return false;
        }
    } else if kind != wanted {
        return false;
    }
    script_point_in_range(delta, radius, scanner)
}

#[cfg(test)]
pub fn script_candidate_eligible(
    kind: u8,
    wanted_kind: u8,
    active: bool,
    health: u8,
    script_busy: bool,
    delta: [i32; 3],
    radius: i32,
) -> bool {
    script_actor_eligible(
        kind,
        0,
        wanted_kind,
        active,
        health,
        script_busy,
        delta,
        radius,
    )
}

#[inline(always)]
fn script_point_in_range(mut delta: [i32; 3], radius: i32, scanner: bool) -> bool {
    // The map's radius comes from the signed 16-bit wait field. Once each
    // component is in range, 3 * 32767^2 fits u32 even on the diagonal.
    if radius <= i16::MAX as i32 {
        let r = radius as u32;
        // AABB searches are strict, ordinary point searches inclusive.
        // FIND_ENTITY_IN_SPHERE uses absolute bounds, expanded by one.
        // Centre the 72-unit standing hull above the feet. Even wrapping
        // at i32::MAX leaves the centre far outside this 150-unit search.
        if scanner {
            delta[1] = delta[1].wrapping_add(36);
        }
        let mut d2 = scanner as u32;
        let mut i = 0;
        while i < 3 {
            let half = if !scanner {
                0
            } else if i == 1 {
                37
            } else {
                17
            };
            let d = delta[i].unsigned_abs().saturating_sub(half);
            if d > r {
                return false;
            }
            d2 += d * d;
            i += 1;
        }
        return d2 <= r * r;
    }
    // Three squares of at most 2^31 each stay below 2^64; the former saturating
    // signed sum only saturated above 2^63, which no radius squared (at most
    // 2^62) reaches, so the comparison is the same.
    let sq = |v: i32| WideU::mul(v.unsigned_abs(), v.unsigned_abs());
    let d2 = sq(delta[0])
        .saturating_add(sq(delta[1]))
        .saturating_add(sq(delta[2]));
    d2 <= WideU::mul(radius as u32, radius as u32)
}

#[optimize(size)]
/// Fail-safe deadline for an authored walk/run sequence. It gives normal path
/// finding 2.5x the straight-line travel time plus 2.5 seconds, then allows the
/// runtime to plant the actor on the script mark so a cinematic can never hold
/// its completion target forever. The deadline reuses the existing gesture
/// timer; it does not add actor state.
#[inline]
pub fn script_move_timeout_ticks(distance: u32, speed_per_tick: u16) -> u16 {
    let speed = speed_per_tick.max(1) as u32;
    let ticks = 50u32.saturating_add(distance.saturating_mul(5) / (speed * 2));
    ticks.clamp(
        SCRIPT_MOVE_TIMEOUT_MIN as u32,
        SCRIPT_MOVE_TIMEOUT_MAX as u32,
    ) as u16
}

// ---------------------------------------------------------------------------
// Healing the player (CScientist: slHeal, CanHeal, Heal).
//
// A scientist that is following the player and stands within 128 units of him
// walks up to 50 units, faces him, pulls the needle (36 frames at 15 fps),
// gives the shot (24 frames, the heal event on frame 17) and puts the needle
// away (21 frames). The heal needs the player at or below half health and the
// scientist's own one-minute clock to have run out; it adds `sk_scientist_heal`
// (25 on every skill). Nothing interrupts the schedule once it has begun.
// ---------------------------------------------------------------------------

/// The player is healed only at or below half of his 100 maximum.
pub const HEAL_HEALTH_MAX: u16 = 50;
/// TargetDistance() the idle-follow schedule must be within to offer a heal.
pub const HEAL_OFFER_RANGE: i32 = 128;
/// TASK_MOVE_TO_TARGET_RANGE 50: the needle comes out only this close.
#[allow(dead_code)]
pub const HEAL_WALK_RANGE: i32 = 50;
/// TASK_HEAL gives up when the player gets farther than this.
pub const HEAL_ABORT_RANGE: i32 = 90;
/// The heal event does nothing beyond this distance.
pub const HEAL_EVENT_RANGE: i32 = 100;
/// m_healTime: one minute at 20 ticks per second.
pub const HEAL_COOLDOWN_TICKS: u16 = 1_200;
/// pull_needle, give_shot and return_needle in 20 Hz ticks (48, 32, 28).
pub const HEAL_PULL_TICKS: u8 = 48;
pub const HEAL_SHOT_TICKS: u8 = 32;
pub const HEAL_RETURN_TICKS: u8 = 28;
/// A heal in progress counts `left` down from this to zero.
pub const HEAL_TOTAL_TICKS: u8 = HEAL_PULL_TICKS + HEAL_SHOT_TICKS + HEAL_RETURN_TICKS;
/// Frame 17 of 24 at 15 fps is 22.7 ticks into give_shot.
pub const HEAL_EVENT_LEFT: u8 = HEAL_RETURN_TICKS + HEAL_SHOT_TICKS - 23;

/// Local clip, duration and elapsed ticks. A range abort jumps straight to
/// return_needle, so use the same countdown as the gameplay event.
pub fn heal_pose(left: u8) -> (usize, usize, usize) {
    let (clip, ticks, end) = if left > HEAL_RETURN_TICKS + HEAL_SHOT_TICKS {
        (0, HEAL_PULL_TICKS, HEAL_TOTAL_TICKS)
    } else if left > HEAL_RETURN_TICKS {
        (1, HEAL_SHOT_TICKS, HEAL_RETURN_TICKS + HEAL_SHOT_TICKS)
    } else {
        (2, HEAL_RETURN_TICKS, HEAL_RETURN_TICKS)
    };
    (clip, ticks as usize, (end - left) as usize)
}

/// Studio events 2 and 3 at frames 25 and 11 respectively, rounded up
/// from 15 fps to the first 20 Hz simulation tick at or after each event.
pub fn needle_visible(left: u8) -> bool {
    left <= HEAL_TOTAL_TICKS - 34 && left > HEAL_RETURN_TICKS - 15
}

/// CanHeal's health test (the clock is checked separately).
#[inline(always)]
pub const fn heal_wanted(player_health: u16) -> bool {
    player_health > 0 && player_health <= HEAL_HEALTH_MAX
}

/// FIdleSpeak's remark on the player's wounds: the worst not yet `said` (bit 2 an eighth
/// of full health or less, bit 1 a quarter, bit 0 half), or 3 for none.
pub fn player_hurt_remark(health: u16, said: u8) -> u8 {
    let mut k = 3u8;
    while k > 0 {
        k -= 1;
        if health > 0 && health <= 50 >> k && said & 1 << k == 0 {
            return k;
        }
    }
    3
}

// ---------------------------------------------------------------------------
// Barney shot by the player (CBarney::TakeDamage, CTalkMonster::IsFacing).
//
// With no enemy of his own, a Barney the player hurts decides whether the
// player meant it: facing him within about 15 degrees, or a second hit after
// an earlier "hey, careful", makes him angry for good (provoked: he stops
// following and treats the player as an enemy). Otherwise he only grows
// suspicious. A Barney already fighting something shrugs it off as crossfire.
// ---------------------------------------------------------------------------

/// Barney's response to one player hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HurtReaction {
    Ignore,
    Suspicious,
    Provoked,
}

#[inline(always)]
pub const fn barney_hurt_reaction(has_enemy: bool, suspicious: bool, facing: bool) -> HurtReaction {
    if has_enemy {
        HurtReaction::Ignore
    } else if suspicious || facing {
        HurtReaction::Provoked
    } else {
        HurtReaction::Suspicious
    }
}

/// IsFacing: the player's view yaw (Q12) points at the monster, whose bearing
/// from the player is `to_him`, within a dot product of 0.96 (16.26 degrees,
/// 185 units of 4096).
#[inline(always)]
pub const fn player_faces(view_yaw: u16, to_him: u16) -> bool {
    let d = (to_him.wrapping_sub(view_yaw) & 0x0fff) as i32;
    d <= 185 || d >= 4096 - 185
}

/// The heal event (give_shot frame 17) fires while `left` ticks remain, and
/// does something only if the player still wants it and is within reach.
#[inline(always)]
pub const fn heal_event(left: u8, dist2: i32, still_wanted: bool) -> bool {
    left == HEAL_EVENT_LEFT && still_wanted && dist2 <= HEAL_EVENT_RANGE * HEAL_EVENT_RANGE
}

/// TASK_HEAL completes early when the player walks off during the shot: the
/// scientist skips straight to putting the needle away. Returns the new
/// `left` when that happens.
#[inline(always)]
pub const fn heal_abort(left: u8, dist2: i32) -> Option<u8> {
    if left > HEAL_RETURN_TICKS
        && left < HEAL_RETURN_TICKS + HEAL_SHOT_TICKS
        && dist2 > HEAL_ABORT_RANGE * HEAL_ABORT_RANGE
    {
        Some(HEAL_RETURN_TICKS)
    } else {
        None
    }
}

/// TakeHealth on the player: up to the 100 maximum.
#[inline(always)]
pub const fn healed_health(health: u16, amount: u16) -> u16 {
    let total = health.saturating_add(amount);
    if total > 100 {
        100
    } else {
        total
    }
}

/// Actor-local m_healTime. The eight low bytes belong to nearby movers
/// and the first three high bytes to navigation. Use four of the remaining
/// high bytes for the AI deadline, which outlives the 16-bit map clock.
#[inline(never)]
#[optimize(size)]
pub fn set_heal_remaining(row: &mut [u16; 8], now: u32, remaining: u16) {
    let deadline = now.wrapping_add(u32::from(remaining));
    for (word, byte) in row[3..7].iter_mut().zip(deadline.to_le_bytes()) {
        *word = (*word & 255) | (u16::from(byte) << 8);
    }
}

#[inline(never)]
#[optimize(size)]
pub fn heal_remaining(row: &[u16; 8], now: u32) -> u16 {
    let deadline = u32::from_le_bytes([
        (row[3] >> 8) as u8,
        (row[4] >> 8) as u8,
        (row[5] >> 8) as u8,
        (row[6] >> 8) as u8,
    ]);
    let left = deadline.wrapping_sub(now);
    if left <= u32::from(HEAL_COOLDOWN_TICKS) {
        left as u16
    } else {
        0
    }
}

/// Transition rows use only the low bytes for kind, health and state.
/// Carry the same duration and injury remarks as the snapshot, plus
/// m_nSpeak so crossing a landmark doesn't restart the idle banter.
#[inline]
pub fn carry_speech(row: &mut [u16; 8], saved: u16, spoke: u8) {
    row[0] = (row[0] & 255) | (saved << 8);
    row[1] = (row[1] & 255) | (saved & 0xff00);
    row[2] = (row[2] & 255) | (u16::from(spoke) << 8);
}

#[inline]
pub fn carried_speech(row: &[u16; 8]) -> (u16, u8) {
    ((row[0] >> 8) | (row[1] & 0xff00), (row[2] >> 8) as u8)
}

#[inline(always)]
pub const fn pack_carry_state(
    base_state: u8,
    following: bool,
    provoked: bool,
    predisaster: bool,
    hello_said: bool,
) -> u8 {
    (base_state & CARRY_STATE_MASK)
        | if following { CARRY_FOLLOW_BIT } else { 0 }
        | if provoked { CARRY_PROVOKED_BIT } else { 0 }
        | if predisaster {
            CARRY_PREDISASTER_BIT
        } else {
            0
        }
        | if hello_said { CARRY_HELLO_SAID_BIT } else { 0 }
}

#[inline(always)]
pub const fn unpack_carry_state(state: u8) -> (u8, bool, bool, bool, bool) {
    (
        state & CARRY_STATE_MASK,
        state & CARRY_FOLLOW_BIT != 0,
        state & CARRY_PROVOKED_BIT != 0,
        state & CARRY_PREDISASTER_BIT != 0,
        state & CARRY_HELLO_SAID_BIT != 0,
    )
}

// The game runs scientists on the schedule engine (sched.rs). This machine stays for the host tests
// and for the sibling project that includes this file, so the game build does not reach it.
/// CScientist's combat schedules, one actor's place in them: `slFear` (stop, face the
/// enemy, TASK_SAY_FEAR), `slScientistCover` (TASK_RUN_PATH_SCARED away until out of the
/// enemy's sight) and `slScientistHide` (ACT_CROUCH, then ACT_CROUCHIDLE for
/// TASK_WAIT_RANDOM 10 s), interrupted by seeing the enemy again; then the stand. The enemy
/// is forgotten after 15 s unseen (CTalkMonster's DisregardEnemy). Out of combat a scary
/// noise startles a calm scientist (`slScientistStartle`: crouch, crouch idle up to 1 s),
/// at most every 3 s.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FearPhase {
    None,
    Fear,
    Cover,
    Hide,
    Startle,
    Stand,
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fear {
    pub phase: FearPhase,
    /// Ticks in this phase.
    pub ticks: u16,
    /// The hide's length (the crouch plus the random wait).
    pub wait: u16,
    /// Ticks since the enemy was last seen.
    pub unseen: u16,
    /// Ticks since the last fear or startle ended.
    pub calm: u16,
}

#[allow(dead_code)]
impl Fear {
    pub const NONE: Fear = Fear {
        phase: FearPhase::None,
        ticks: 0,
        wait: 0,
        unseen: 0,
        calm: u16::MAX,
    };

    const fn calm() -> Fear {
        Fear {
            calm: 0,
            ..Fear::NONE
        }
    }
}

/// slFear's stop, face and fear sentence before the run (about a second).
pub const FEAR_TICKS: u16 = 20;
/// A run that finds no cover from the enemy's sight ends after this.
#[allow(dead_code)]
pub const COVER_MAX_TICKS: u16 = 80;
/// The crouch sequence: 21 frames at 18 fps.
#[allow(dead_code)]
pub const CROUCH_TICKS: u16 = 23;
/// crouchstand: 22 frames at 18 fps.
#[allow(dead_code)]
pub const STAND_TICKS: u16 = 23;
/// TASK_WAIT_RANDOM 10: up to ten seconds in the crouch.
#[allow(dead_code)]
pub const HIDE_WAIT_MAX: u16 = 200;
/// DisregardEnemy: fifteen seconds unseen.
#[allow(dead_code)]
pub const FORGET_TICKS: u16 = 300;
/// "Only cower every 3 seconds or so".
#[allow(dead_code)]
pub const STARTLE_EVERY: u16 = 60;
/// slScientistStartle's TASK_WAIT_RANDOM 1.0.
#[allow(dead_code)]
pub const STARTLE_WAIT_MAX: u16 = 20;
/// TASK_RANDOM_SCREAM 0.3: the scream as the startle begins, in tenths.
#[allow(dead_code)]
pub const fn startle_screams(roll: u16) -> bool {
    roll % 10 < 3
}

/// Units a tick of the scared run (run1: 179 units over 17 frames at 30 fps, 316 u/s).
pub const COVER_SPEED: i32 = 16;

/// One tick of the fear schedules. `threat` is whether the actor has an enemy at all (alive),
/// `new_enemy` whether it was just acquired, `sees` whether it is in sight now, `heard`
/// whether a combat or danger noise reaches it; `roll` any value for the random waits.
#[allow(dead_code)]
pub const fn fear_step(
    f: Fear,
    threat: bool,
    new_enemy: bool,
    sees: bool,
    heard: bool,
    roll: u16,
) -> Fear {
    let stand = Fear {
        phase: FearPhase::Stand,
        ticks: 0,
        wait: 0,
        unseen: 0,
        calm: 0,
    };
    if !threat {
        return match f.phase {
            FearPhase::Hide => stand,
            FearPhase::Startle if f.ticks + 1 >= f.wait => stand,
            FearPhase::Startle | FearPhase::Stand
                if f.ticks + 1 < STAND_TICKS || f.ticks + 1 < f.wait =>
            {
                Fear {
                    ticks: f.ticks + 1,
                    ..f
                }
            }
            FearPhase::None if heard && f.calm >= STARTLE_EVERY => Fear {
                phase: FearPhase::Startle,
                ticks: 0,
                wait: CROUCH_TICKS + roll % (STARTLE_WAIT_MAX + 1),
                unseen: 0,
                calm: 0,
            },
            FearPhase::None => Fear {
                calm: f.calm.saturating_add(1),
                ..f
            },
            _ => Fear::calm(),
        };
    }
    let unseen = if sees { 0 } else { f.unseen.saturating_add(1) };
    if new_enemy
        && matches!(
            f.phase,
            FearPhase::None | FearPhase::Stand | FearPhase::Startle
        )
    {
        return Fear {
            phase: FearPhase::Fear,
            ticks: 0,
            wait: 0,
            unseen,
            calm: 0,
        };
    }
    if unseen >= FORGET_TICKS {
        return fear_step(f, false, false, false, false, roll);
    }
    let ticks = f.ticks.saturating_add(1);
    let hide = Fear {
        phase: FearPhase::Hide,
        ticks: 0,
        wait: CROUCH_TICKS + roll % (HIDE_WAIT_MAX + 1),
        unseen,
        calm: 0,
    };
    let cover = Fear {
        phase: FearPhase::Cover,
        ticks: 0,
        wait: 0,
        unseen,
        calm: 0,
    };
    match f.phase {
        // Forgotten (or never feared): only a new enemy starts the schedules again.
        FearPhase::None => Fear {
            calm: f.calm.saturating_add(1),
            ..f
        },
        FearPhase::Stand | FearPhase::Startle => fear_step(f, false, false, false, false, roll),
        FearPhase::Fear if ticks >= FEAR_TICKS => cover,
        FearPhase::Cover if !sees || ticks >= COVER_MAX_TICKS => hide,
        // Seeing the enemy breaks the hide (slScientistHide's interrupts): run again.
        FearPhase::Hide if sees && ticks > CROUCH_TICKS => cover,
        // The wait ends unseen: the next cover search finds this spot again (still crouched).
        FearPhase::Hide if ticks >= f.wait => Fear {
            ticks: CROUCH_TICKS,
            wait: CROUCH_TICKS + roll % (HIDE_WAIT_MAX + 1),
            ..hide
        },
        _ => Fear { ticks, unseen, ..f },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lobby_listeners_use_the_speakers_origin_and_the_player_search_radius() {
        // c1a0's seated greetings specify a 50-unit speaker search.
        let at = [-598, -176, 514];
        assert!(player_listener_in_range(
            "player",
            50,
            at,
            [-598, -176, 614]
        ));
        assert!(player_listener_in_range(
            "player",
            50,
            at,
            [3497, -176, 514]
        ));
        assert!(!player_listener_in_range(
            "player",
            50,
            at,
            [3498, -176, 514]
        ));
        assert!(!player_listener_in_range(
            "player",
            50,
            at,
            [2402, 2824, 514]
        ));
        // c3a2a uses "Player" with an authored 1024-unit search.
        assert!(!player_listener_in_range(
            "Player",
            1024,
            at,
            [-598, 848, 514]
        ));
    }

    #[test]
    fn office_darkroom_waits_for_a_barnacle_release_but_interrupts_override() {
        // c1a2a lightsout_speaking has no interrupt. sci_speaker_1 does.
        assert!(!scripted_talk_ready(false, true, || unreachable!()));
        assert!(scripted_talk_ready(true, true, || unreachable!()));
        assert!(scripted_talk_ready(true, false, || unreachable!()));
        assert!(!scripted_talk_ready(false, false, || false));
        assert!(scripted_talk_ready(false, false, || true));
    }

    #[test]
    fn c1a0_argument_looks_at_the_scientist_before_the_player() {
        // Only horizontal components affect controller 0.
        let player = [-598, -176, 514];
        let scientist = [-364, -151, -272];
        for clip in [0, 1] {
            assert_eq!(
                idle_gaze(clip == 0, player, Some(scientist)),
                Some(scientist)
            );
        }
        assert_eq!(idle_gaze(true, player, None), Some(player));
        assert_eq!(idle_gaze(false, player, None), None);
    }

    #[test]
    fn c1a0_greetings_and_argument_belong_to_the_named_actor() {
        // Room 6 voices 20..22 belong to sittingtalker1..3. Voices 28..30
        // belong to argumentg, even with the other participant next to him.
        let actors = [(68, 25), (70, 25), (72, 25), (21, 0), (17, 15)];
        for (voice, selector, expected) in [
            (20, 68, 0),
            (21, 70, 1),
            (22, 72, 2),
            (28, 17, 4),
            (29, 17, 4),
            (30, 17, 4),
        ] {
            let speaker = actors
                .iter()
                .position(|&(name, kind)| named_sentence_matches(selector, name, kind, kind == 0));
            assert_eq!(speaker, Some(expected), "c1a0 voice {voice}");
        }
        assert!(named_sentence_matches(4, 4, 0, true));
        assert!(named_sentence_matches(6, 6, 56, false));
        assert!(!named_sentence_matches(5, 5, 2, false));
    }

    #[optimize(size)]
    #[test]
    fn microwave_overlapping_buttons_use_their_live_positions() {
        // c1a0d authors all five button hulls at this same position. A used
        // button slides diagonally away while the next one stays under aim.
        let mins = [-2164, -252, 1204];
        let maxs = [-2153, -224, 1216];
        let eye = [-2160, -224, 1160];
        let delta = nearest_aabb_delta(eye, mins, maxs);
        let next_button = player_use_score(delta[0], delta[1], delta[2]).unwrap();
        let (mins, maxs) = translated_use_bounds(mins, maxs, [38, 0, 38]);
        let delta = nearest_aabb_delta(eye, mins, maxs);
        let pressed_button = player_use_score(delta[0], delta[1], delta[2]).unwrap();
        assert!(next_button < pressed_button);
    }

    #[optimize(size)]
    #[test]
    fn npc_use_radius_measures_hull_not_floor_origin() {
        assert!(scientist_in_use_range([0, 36, 0], [75, 0, 0], 64));
        assert!(!scientist_in_use_range([0, 36, 0], [81, 0, 0], 64));
    }

    #[test]
    fn desk_guard_acknowledges_use_but_does_not_interrupt_his_sentence() {
        let guard = [-34, -204, 323];
        assert!(scientist_in_use_range([4, -204, 348], guard, 64));
        assert_eq!(scientist_bbox_delta([4, -176, 348], guard), [-22, 0, -9]);
        // c1a0, facing the guard at yaw 2474, then away at yaw 1574.
        let action = FollowUse::Decline;
        assert_eq!(talker_aim(12, 0, 20, true, action), TalkerAim::Busy);
        assert!(matches!(
            talker_aim(12, 0, 20, false, action),
            TalkerAim::Ready(_)
        ));
        for busy in [false, true] {
            assert_eq!(talker_aim(22, 0, -8, busy, action), TalkerAim::Miss);
        }
    }

    #[test]
    fn cowering_scientist_acknowledges_use_without_releasing_his_script() {
        // c1a0c console-room checkpoint. Face the cowering scientist at
        // 45 degrees between +x and -z, independently of his voice timer.
        let actor = [200, -144, 40];
        assert!(scientist_in_use_range([164, -108, 74], actor, 64));
        assert_eq!(scientist_bbox_delta([164, -80, 74], actor), [20, 0, -18]);
        let locked = follow_use(true, false, false, false, true, true);
        assert_eq!(locked, FollowUse::Ignore);
        assert_eq!(talker_aim(1, 0, 26, false, locked), TalkerAim::Busy);
        assert_eq!(talker_aim(-2, 0, -27, false, locked), TalkerAim::Miss);
        let free = follow_use(true, false, false, false, true, false);
        assert!(matches!(
            talker_aim(1, 0, 26, false, free),
            TalkerAim::Ready(_)
        ));
        let provoked = follow_use(true, false, false, true, false, false);
        assert_eq!(talker_aim(1, 0, 26, false, provoked), TalkerAim::Busy);
    }

    #[optimize(size)]
    #[test]
    fn a_third_follower_preserves_the_first_friend_in_class_order() {
        for recruit in [false, true] {
            // Compare the one-pass selection with the original class scans.
            for bits in 0u8..16 {
                let actors = [0, 1, 2, 3].map(|i| bits & (1 << i) != 0);
                let expected = actors.iter().position(|&s| s != recruit).unwrap_or(0);
                let mut kept = None;
                let mut dismissed = 0u8;
                for (slot, scientist) in actors.into_iter().enumerate() {
                    if let Some(old) = displaced_follower(&mut kept, recruit, slot, scientist) {
                        assert_eq!(dismissed & (1 << old), 0);
                        dismissed |= 1 << old;
                    }
                }
                assert_eq!(kept.unwrap().0, expected);
                assert_eq!(dismissed, 15 ^ (1 << expected));
            }
        }
    }

    #[test]
    fn follower_use_obeys_predisaster_provoked_dead_and_nointerrupt_rules() {
        assert_eq!(
            follow_use(true, false, false, false, false, false),
            FollowUse::Start
        );
        assert_eq!(
            follow_use(true, true, true, true, true, true),
            FollowUse::Stop
        );
        assert_eq!(
            follow_use(false, false, false, false, false, false),
            FollowUse::Ignore
        );
        assert_eq!(
            follow_use(true, false, true, false, false, false),
            FollowUse::Decline
        );
        assert_eq!(
            follow_use(true, false, false, true, false, false),
            FollowUse::Ignore
        );
        assert_eq!(
            follow_use(true, false, false, false, true, true),
            FollowUse::Ignore
        );
        assert_eq!(
            follow_use(true, false, false, false, true, false),
            FollowUse::Start
        );
    }

    #[test]
    fn use_score_matches_the_wide_form() {
        // The former i64 form, verbatim.
        let wide = |vx: i32, vy: i32, vz: i32| -> Option<i32> {
            if vz <= 0 {
                return None;
            }
            let side2 = (vx as i64)
                .saturating_mul(vx as i64)
                .saturating_add((vy as i64).saturating_mul(vy as i64));
            let forward2 = (vz as i64).saturating_mul(vz as i64);
            if forward2.saturating_mul(51) <= side2.saturating_mul(49) {
                return None;
            }
            let ax = vx.saturating_abs();
            let ay = vy.saturating_abs();
            let side2 = (ax as i64)
                .saturating_mul(ax as i64)
                .saturating_add((ay as i64).saturating_mul(ay as i64));
            let forward2 = (vz as i64).saturating_mul(vz as i64).max(1);
            Some(((side2 << 16) / forward2).min(i32::MAX as i64) as i32)
        };
        let edges = [
            -4096, -4095, -111, -64, -8, -7, -1, 0, 1, 7, 8, 64, 111, 4095, 4096,
        ];
        for &x in &edges {
            for &y in &edges {
                for &z in &edges {
                    assert_eq!(scientist_use_score(x, y, z), wide(x, y, z), "{x} {y} {z}");
                }
            }
        }
        // The whole realistic cube (use reach 64 gives vectors below 112), and
        // a coarse pass over the full supported range.
        for x in -120..=120 {
            for y in -120..=120 {
                for z in (-3..=120).step_by(1) {
                    assert_eq!(scientist_use_score(x, y, z), wide(x, y, z), "{x} {y} {z}");
                }
            }
        }
        let mut state = 0x1234_5679u32;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for _ in 0..1_000_000 {
            let x = (next() % 8193) as i32 - 4096;
            let y = (next() % 8193) as i32 - 4096;
            let z = (next() % 4098) as i32 - 1;
            assert_eq!(scientist_use_score(x, y, z), wide(x, y, z), "{x} {y} {z}");
        }
        // Beyond the supported range there is nothing to use.
        assert_eq!(scientist_use_score(0, 0, 4097), None);
        assert_eq!(scientist_use_score(4097, 0, 4096), None);
        assert_eq!(scientist_use_score(i32::MIN, 0, i32::MAX), None);
    }

    #[optimize(size)]
    #[test]
    fn scientist_use_score_stops_at_the_cone_edge() {
        assert!(scientist_use_score(22, 8, 70).is_some());
        assert_eq!(scientist_use_score(52, 0, 50), None);
        assert!(scientist_use_score(51, 0, 50).is_some());
    }

    #[test]
    fn script_radius_map_domain_and_extreme_coordinates() {
        for v in [i32::MIN, -32768, -1, 0, 1, 32767, i32::MAX] {
            for r in [0, 1, 150, 32767, 32768, i32::MAX] {
                for delta in [[v, 0, 0], [v, v, v], [0, v, 0], [1, 1, v]] {
                    let d2: i128 = delta.iter().map(|x| (*x as i128).pow(2)).sum();
                    assert_eq!(
                        script_candidate_eligible(1, 1, true, 40, false, delta, r),
                        d2 <= (r as i128).pow(2)
                    );
                }
            }
        }
        for r in 0..=i16::MAX as i32 {
            for d in [[r, 0, 0], [r, 1, 0], [0, 0, -r - 1], [r, r, r], [r / 2; 3]] {
                let d2: i64 = d.iter().map(|x| (*x as i64).pow(2)).sum();
                assert_eq!(
                    script_actor_eligible(1, 1, 1, true, 20, false, d, r),
                    d2 <= (r as i64).pow(2)
                );
            }
        }
    }

    #[test]
    fn occupied_retinal_mark_cannot_be_used_as_a_timeout_teleport() {
        let walk = hl_format::logic::SCANNER_SITTER_WALK;
        let mark = [117, -64, -710];
        let blocks = |p| scanner_mark_blocked(walk, mark, p, 36);
        // Real blocked i13co #5 and i14fo #2 versus clear #6 and #8.
        assert!(blocks([92, -28, -695]));
        assert!(blocks([147, -28, -692]));
        assert!(!blocks([118, -28, -597]));
        assert!(!blocks([132, -28, -599]));
        assert!(blocks([87, -28, -740]));
        assert!(!blocks([86, -28, -740]));
        assert!(!blocks([147, -28, -741]));
        assert!(scanner_mark_blocked(walk, mark, [117, -46, -710], 18));
        assert!(!scanner_mark_blocked(walk, mark, [117, 25, -710], 18));
        for other in [0, 1, 2, 3, 4, 5, walk + 1] {
            assert!(!scanner_mark_blocked(other, mark, [117, -28, -710], 36));
        }
    }

    #[test]
    fn retinal_search_checks_standing_scientist_bounds_at_bridge() {
        let walk = hl_format::logic::SCANNER_SITTER_WALK;
        let at = |delta| script_actor_eligible(54, walk, 0, true, 20, false, delta, 150);
        let edge = [149, 0, -26];
        assert!(script_actor_eligible(
            0, walk, 0, true, 20, false, edge, 150
        ));
        assert!(!script_actor_eligible(
            54, walk, 0, true, 20, false, [0; 3], 151
        ));
        assert!(!script_actor_eligible(
            1, walk, 1, true, 20, false, [0; 3], 150
        ));
        assert!(!script_actor_eligible(
            25, walk, 0, true, 20, false, edge, 150
        ));
        assert!(!script_actor_eligible(54, 1, 0, true, 20, false, edge, 150));
        assert!(!script_actor_eligible(
            54, walk, 0, true, 0, false, edge, 150
        ));
        assert!(!script_actor_eligible(
            54, walk, 0, true, 20, true, edge, 150
        ));
        assert!(!script_actor_eligible(
            54, walk, 0, false, 20, false, edge, 150
        ));
        assert!(!script_actor_eligible(0, 1, 0, true, 20, false, edge, 150));
        // Trigger at (117, -64, -710), standing scientist at (266, -64, -736).
        assert!(at([149, 0, -26]));
        assert!(at([166, 0, 0]));
        assert!(!at([167, 0, 0]));
        assert!(at([0, -222, 0]));
        assert!(!at([0, -223, 0]));
        assert!(at([0, 150, 0]));
        assert!(!at([0, 151, 0]));
        assert!(!at([166, 0, 45]));
        assert!(!at([492, -16, -475]));
        for axis in 0..3 {
            for v in (-256..=256).chain([i32::MIN, i32::MAX, i32::MAX - 35]) {
                let mut delta = edge;
                delta[axis] = v;
                let expected = aabb_in_search_radius(delta, [-17, -73, -17], [17, 1, 17], 150);
                assert_eq!(at(delta), expected);
            }
        }
    }

    #[optimize(size)]
    #[test]
    fn scanner_sitter_needs_native_binding_and_normal_actor_eligibility() {
        let walk = hl_format::logic::SCANNER_SITTER_WALK;
        assert_eq!(walk as u8, 1);
        let eligible = |kind, movement, live, hp, busy, dx| {
            script_actor_eligible(kind, movement, 0, live, hp, busy, [dx, 0, 0], 150)
        };
        assert!(eligible(54, walk, true, 20, false, 149));
        assert!(eligible(0, walk, true, 20, false, 149));
        assert!(!eligible(25, walk, true, 20, false, 0));
        assert!(!eligible(54, 1, true, 20, false, 0));
        assert!(!eligible(54, walk, false, 20, false, 0));
        assert!(!eligible(54, walk, true, 0, false, 0));
        assert!(!eligible(54, walk, true, 20, true, 0));
        assert!(eligible(54, walk, true, 20, false, 151));
        assert!(!eligible(54, walk, true, 20, false, 167));
        assert!(!eligible(0, 1, true, 20, false, 151));
        assert_eq!(script_play_slot(54, walk, 21), 10);
        assert_eq!(script_play_slot(0, walk, 21), 21);
        assert_eq!(script_play_slot(54, walk, u8::MAX), u8::MAX);
        assert_eq!(script_play_slot(54, 4, 9), 9);
    }

    #[test]
    fn retinal_class_selector_uses_first_eligible_living_scientist() {
        let candidates = [
            (0, true, 40, false, [100, 20, 0]),
            (0, true, 40, false, [30, 10, 0]),
        ];
        let selected = candidates
            .iter()
            .position(|&(kind, active, hp, busy, delta)| {
                script_candidate_eligible(kind, 0, active, hp, busy, delta, 150)
            });
        assert_eq!(selected, Some(0), "engine enumeration order beats distance");
        assert!(!script_candidate_eligible(
            1,
            0,
            true,
            40,
            false,
            [1, 0, 0],
            150
        ));
        assert!(!script_candidate_eligible(
            0,
            0,
            true,
            0,
            false,
            [1, 0, 0],
            150
        ));
        assert!(!script_candidate_eligible(
            0,
            0,
            true,
            40,
            true,
            [1, 0, 0],
            150
        ));
        assert!(!script_candidate_eligible(
            0,
            0,
            true,
            40,
            false,
            [151, 0, 0],
            150
        ));
    }

    #[optimize(size)]
    #[test]
    fn scientist_use_clamps_to_nearest_bbox_point() {
        assert_eq!(scientist_bbox_delta([0, 28, 0], [40, 0, 0]), [24, 0, 0]);
        assert_eq!(scientist_bbox_delta([0, 28, 0], [0, 0, 40]), [0, 0, 24]);
    }

    #[optimize(size)]
    #[test]
    fn player_use_searches_nearest_brush_bounds_with_strict_radius() {
        let mins = [100, -20, -10];
        let maxs = [108, 20, 10];
        assert!(aabb_in_search_radius([44, 0, 0], mins, maxs, 64));
        assert!(!aabb_in_search_radius([36, 0, 0], mins, maxs, 64));
        assert!(aabb_in_search_radius([104, 0, 0], mins, maxs, 64));
        assert_eq!(nearest_aabb_delta([150, 5, -30], mins, maxs), [-42, 0, 20]);
    }

    #[optimize(size)]
    #[test]
    fn player_use_matches_goldsrc_point_seven_forward_dot() {
        assert!(player_use_score(7, 0, 8).is_some());
        assert!(player_use_score(8, 0, 7).is_none());
        let centred = player_use_score(1, 0, 20).unwrap();
        let off_axis = player_use_score(7, 0, 20).unwrap();
        assert!(centred < off_axis);
    }

    #[optimize(size)]
    #[test]
    fn follow_bit_round_trips_through_existing_transition_state_byte() {
        let packed = pack_carry_state(2, true, true, false, true);
        assert_eq!(packed, 0xD2);
        assert_eq!(unpack_carry_state(packed), (2, true, true, false, true));
        assert_eq!(selector_kind(1), Some(0));
        assert_eq!(selector_kind(SCRIPT_SELECTOR_NONE), None);
        assert_eq!(
            selector_kind(0x80),
            None,
            "HAS_IDLE is not a class selector"
        );
        assert_eq!(selector_kind(0x82), Some(1));
    }

    #[optimize(size)]
    #[test]
    fn c1a0a_hello_sequence_matches_fixed_goldsrc_reference() {
        assert_eq!(hello_variant(7, 0, true), 5);
        assert_eq!(hello_variant(7, 1, true), 0);
        assert_eq!(hello_duration_ticks(7, 0), 61);
        assert_eq!(hello_duration_ticks(7, 1), 64);
    }

    #[optimize(size)]
    #[test]
    fn seated_scientists_keep_their_own_answer_clock() {
        // c1a0 slot 1 asks slot 0 at 1128. The asker's lock ends at 1229.
        // c1a0d slot 7 asks slot 10 at 616, and 10 asks 7 back at 1190.
        for (ask, lock) in [(1128, 1229), (616, 715), (1190, 1290)] {
            for roll in 0..=20 {
                let due = seated_response_at(ask, roll);
                assert!((61..=81).contains(&(due - ask)));
                assert!(due < lock);
            }
        }
        assert_eq!(seated_response_at(65475, 0), 0);
        assert_eq!(seated_response_at(65535, 20), 80);
        // An animation ending 90 ticks after the question can answer now.
        assert!(response_slot_open(false, true, true, true));
        assert!(!response_slot_open(false, false, true, true));
        assert!(!response_slot_open(false, true, false, true));
        assert!(!response_slot_open(false, true, true, false));
        assert!(response_slot_open(true, false, false, false));
    }

    #[test]
    fn locker_reply_takes_the_first_eligible_sequence_end() {
        // c1a0d, seated #7 asks #10 at tick 616. Cue 13 ends at 682.
        // The old question lock lasts until 715, missing the turn at 710.
        for roll in 0..=20 {
            let due = seated_response_at(616, roll);
            let answer = |ends: [u16; 2]| {
                ends.into_iter().find(|&tick| {
                    tick.wrapping_sub(due) < 0x8000
                        && response_slot_open(tick >= 715, true, true, true)
                })
            };
            // With 188 neutral polls at entry the first end comes after
            // the delay. With only 60, #10 must wait one more animation.
            assert_eq!(answer([710, 870]), Some(710));
            assert_eq!(answer([642, 802]), Some(802));
        }
    }

    #[test]
    fn opening_small_talk_matches_fixed_goldsrc_reference() {
        // c1a0: introroomgizmosci asks introwalkerguy1 at map tick 205.
        assert_eq!(predisaster_question_variant(6, 2), 14);
        assert_eq!(predisaster_question_duration_ticks(6, 2), 102);

        // c1a0d: tim, scientist1, then airlockwalkersci fill the global
        // speech channel while walking to their scripted marks.
        assert_eq!(predisaster_idle_variant(10, 4), 5);
        assert_eq!(predisaster_idle_duration_ticks(10, 4), 97);
        assert_eq!(predisaster_idle_variant(10, 0), 9);
        assert_eq!(predisaster_idle_duration_ticks(10, 0), 104);
        assert_eq!(predisaster_idle_variant(10, 2), 4);
        assert_eq!(predisaster_idle_duration_ticks(10, 2), 101);

        // c1a0a: the first two lobby scientists alternate question/answer.
        assert_eq!(predisaster_question_variant(7, 0), 8);
        assert_eq!(predisaster_question_duration_ticks(7, 0), 96);
        assert_eq!(scientist_answer_variant(7, 1), 4);
        assert_eq!(scientist_answer_duration_ticks(7, 1), 62);
        assert_eq!(predisaster_question_variant(7, 1), 1);
        assert_eq!(predisaster_question_duration_ticks(7, 1), 97);
        assert_eq!(scientist_answer_variant(7, 0), 23);
        assert_eq!(scientist_answer_duration_ticks(7, 0), 61);
    }

    #[optimize(size)]
    #[test]
    fn wide_view_cone_excludes_only_the_rear_wedge() {
        assert!(wide_view_cone(0, 100, 0, 4096));
        assert!(wide_view_cone(100, 0, 0, 4096));
        assert!(wide_view_cone(87, -50, 0, 4096)); // about 120 degrees
        assert!(!wide_view_cone(0, -100, 0, 4096));
        assert!(!wide_view_cone(50, -87, 0, 4096)); // about 150 degrees
    }

    #[optimize(size)]
    #[test]
    fn source_fifty_units_per_second_push_threshold_is_strict() {
        assert!(!client_push_speed(2, 0));
        assert!(!client_push_speed(1, 1));
        assert!(client_push_speed(3, 0));
        assert!(client_push_speed(-2, 1));
    }

    #[optimize(size)]
    #[test]
    fn talk_range_uses_hull_tops_and_is_strictly_under_five_hundred() {
        assert!(friend_in_talk_range([0, 72, 0], [499, 72, 0]));
        assert!(!friend_in_talk_range([0, 72, 0], [500, 72, 0]));
        assert!(!friend_in_talk_range([0, 72, 0], [400, 372, 0]));
        assert!(friend_in_talk_range([0, 72, 0], [399, 372, 0]));
        // The same standing scientist/player origins are closer when measured
        // from their matching hull tops, exactly as GoldSrc does.
        assert!(friend_in_talk_range([0, -72, 0], [499, -72, 0]));
    }

    #[optimize(size)]
    #[test]
    fn idle_hello_retries_on_the_source_task_cadence() {
        assert!(!idle_hello_attempt(11));
        assert!(idle_hello_attempt(12));
        assert!(!idle_hello_attempt(13));
        assert!(idle_hello_attempt(28));
        assert!(idle_hello_attempt(812));
        assert!(idle_hello_attempt(u16::MAX.wrapping_sub(3)));
    }

    #[optimize(size)]
    #[test]
    fn client_push_yaw_avoids_the_octant_linear_endpoint_error() {
        assert_eq!(precise_yaw_from_vec(0, 1), 0);
        assert_eq!(precise_yaw_from_vec(1, 0), 1024);
        assert_eq!(precise_yaw_from_vec(1, 1), 512);
        assert_eq!(precise_yaw_from_vec(-33, -15), 2795);
        // Scaling the contact vector must not change its direction.
        assert_eq!(
            precise_yaw_from_vec(-33_000, -15_000),
            precise_yaw_from_vec(-33, -15)
        );
    }

    #[optimize(size)]
    #[test]
    fn move_away_path_is_one_hundred_units_behind_ideal_yaw() {
        assert_eq!(move_away_goal([10, 20, 30], 4096, 0), [110, 20, 30]);
        assert_eq!(move_away_goal([10, 20, 30], 0, -4096), [10, 20, -70]);
    }

    #[optimize(size)]
    #[test]
    fn script_timeout_scales_with_route_and_is_bounded() {
        assert_eq!(script_move_timeout_ticks(0, 4), SCRIPT_MOVE_TIMEOUT_MIN);
        assert_eq!(script_move_timeout_ticks(800, 4), 550);
        assert_eq!(script_move_timeout_ticks(800, 8), 300);
        assert_eq!(
            script_move_timeout_ticks(u32::MAX, 1),
            SCRIPT_MOVE_TIMEOUT_MAX
        );
    }

    #[optimize(size)]
    #[test]
    fn lobby_write_waits_for_both_scientists_then_releases_in_either_actor_order() {
        // Two play-only walks in c1a0, mad arrives at 762, bucky at 770.
        for order in [[0usize, 1], [1, 0]] {
            let mut mode = [1, 1];
            let mut ready = [0, 0];
            let mut start = [0, 0];
            for now in 762..=772 {
                for i in order {
                    let arrival = [762, 770][i];
                    if now < arrival || mode[i] == 0 {
                        continue;
                    }
                    let q = 1 - i;
                    if script_pair_wait(12, 12, mode[q], ready[q], now, now == arrival) {
                        if mode[i] == 1 {
                            ready[i] = now;
                            mode[i] = SCRIPT_PAIR_WAIT;
                        }
                    } else {
                        mode[i] = 0;
                        start[i] = now;
                    }
                }
            }
            assert_eq!(start, [771, 771]);
        }
    }

    #[test]
    fn helipad_scientist_waits_for_the_running_guard_before_waving() {
        // Both helirun1 scripts request run-to-mark. The guard's detour
        // and lack of a play clip do not remove its DelayStart hold.
        assert!(script_pair_wait(
            9,
            9,
            script_detour_mode(2, true),
            222,
            60,
            true
        ));
        assert!(script_pair_wait(9, 9, 2, 222, 92, false));
        assert!(script_pair_wait(9, 9, SCRIPT_PAIR_WAIT, 60, 93, true));
        assert!(script_pair_wait(9, 9, SCRIPT_PAIR_WAIT, 93, 93, false));
        assert!(!script_pair_wait(9, 9, SCRIPT_PAIR_WAIT, 93, 94, false));
        assert!(!script_pair_wait(9, 9, script_primed_mode(2), 93, 94, true));
        assert!(!script_pair_wait(9, 10, 2, 222, 60, true));
    }

    #[test]
    fn a_cancelled_or_unrelated_actor_cannot_hold_a_scripted_walk() {
        assert!(!script_pair_wait(0, 0, 1, 0, 3, true));
        assert!(!script_pair_wait(12, 11, 1, 0, 3, true));
        for mode in [0, 3, 4, SCRIPT_FACE_MODE, script_primed_mode(1)] {
            assert!(!script_pair_wait(12, 12, mode, 0, 3, false));
        }
        assert!(script_pair_wait(
            12,
            12,
            script_route_mode(1, true),
            0,
            3,
            true
        ));
        assert!(!script_pair_wait(
            12,
            12,
            SCRIPT_PAIR_WAIT,
            u16::MAX,
            0,
            false
        ));
    }

    #[test]
    fn scripted_arrival_is_the_source_pre_move_eight_unit_gate() {
        assert!(script_at_mark(64, false));
        assert!(!script_at_mark(65, false));
        assert!(!script_at_mark(0, true));
    }

    #[optimize(size)]
    #[test]
    fn scripted_walk_and_run_match_each_source_actor_rate() {
        let mut scientist_walk = 0u16;
        let mut barney_walk = 0u16;
        for active_think in 0..16 {
            let tick = active_think * 2;
            scientist_walk += script_move_speed(1, tick, false);
            barney_walk += script_move_speed(1, tick, true);
        }
        assert_eq!(scientist_walk, 47, "58.75 units/s at 20 Hz");
        assert_eq!(barney_walk, 49, "61.25 units/s at 20 Hz");
        assert_eq!(script_move_speed(2, 0, false), 14);
        assert_eq!(script_move_speed(2, 0, true), 18);
        assert_eq!(script_timeout_speed(1, false), 3);
        assert_eq!(script_timeout_speed(2, false), 14);
        assert_eq!(script_timeout_speed(2, true), 18);
    }

    #[optimize(size)]
    #[test]
    fn barney_decides_by_enemy_suspicion_and_facing() {
        use HurtReaction::*;
        assert_eq!(barney_hurt_reaction(true, true, true), Ignore, "crossfire");
        assert_eq!(barney_hurt_reaction(false, false, false), Suspicious);
        assert_eq!(barney_hurt_reaction(false, false, true), Provoked);
        assert_eq!(barney_hurt_reaction(false, true, false), Provoked);
    }

    #[test]
    fn facing_is_the_096_dot_cone() {
        let deg = |d: i32| ((d * 4096 + 180) / 360) as u16 & 0x0fff;
        assert!(player_faces(deg(90), deg(90)));
        assert!(player_faces(deg(90), deg(90 + 16)));
        assert!(player_faces(deg(90), deg(90 - 16)));
        assert!(!player_faces(deg(90), deg(90 + 17)));
        assert!(!player_faces(deg(90), deg(90 - 17)));
        assert!(!player_faces(deg(90), deg(270)));
        // The wrap at yaw zero.
        assert!(player_faces(deg(5), deg(355)));
    }

    #[test]
    fn followers_keep_their_gait_between_the_two_source_thresholds() {
        for was_running in [false, true] {
            assert!(!follow_runs(190 * 190 - 1, was_running));
            assert_eq!(follow_runs(190 * 190, was_running), was_running);
            assert_eq!(follow_runs(270 * 270 - 1, was_running), was_running);
            assert!(follow_runs(270 * 270, was_running));
        }
        let mut running = false;
        for (distance, expected) in [
            (230, false),
            (269, false),
            (270, true),
            (231, true),
            (229, true),
            (190, true),
            (189, false),
            (230, false),
        ] {
            running = follow_runs(distance * distance, running);
            assert_eq!(running, expected);
            let mode = if running { 2 } else { 1 };
            assert_eq!(
                script_move_speed(mode, 0, false),
                if expected { 14 } else { 3 }
            );
            assert_eq!(
                script_move_speed(mode, 0, true),
                if expected { 18 } else { 3 }
            );
        }
    }

    #[test]
    fn scripted_face_uses_goldsrc_first_step_and_short_arc() {
        let deg = |d: u16| ((d as u32 * 4096 + 180) / 360) as u16 & 0x0fff;
        let target = 0;
        let first = script_face_yaw_step(deg(164), target, true);
        assert_eq!(first, deg(104));
        assert_eq!(script_face_yaw_step(first, target, false), deg(80));
        assert_eq!(script_face_yaw_step(deg(350), target, true), target);
        assert_eq!(script_face_yaw_step(deg(10), target, true), target);
    }

    #[optimize(size)]
    #[test]
    fn scripted_q4_motion_retains_exact_centered_remainders() {
        for residue in -8..=7 {
            assert_eq!(script_q4_decode(script_q4_encode(residue)), residue);
            for component in -64..=64 {
                for step in 1..=36 {
                    for len in step..=96 {
                        let numerator = component * step * 16;
                        let rounded = if numerator >= 0 {
                            (numerator + len / 2) / len
                        } else {
                            (numerator - len / 2) / len
                        };
                        let (delta, next) = script_q4_component_step(component, step, len, residue);
                        assert!((-8..=7).contains(&next));
                        assert_eq!(delta * 16 + next, rounded + residue);
                    }
                }
            }
        }
    }

    #[optimize(size)]
    #[test]
    fn primed_script_ownership_round_trips_in_the_existing_mode_byte() {
        for mode in 0..=4 {
            let primed = script_primed_mode(mode);
            assert!(script_is_primed(primed));
            assert_eq!(script_base_mode(primed), mode);
        }
        assert!(!script_is_primed(4));
        assert_eq!(script_base_mode(4), 4);

        let routed = script_route_mode(1, true);
        assert!(script_uses_route(routed));
        assert_eq!(script_base_mode(routed), 1);
        let primed_routed = script_primed_mode(routed);
        assert!(script_is_primed(primed_routed));
        assert!(script_uses_route(primed_routed));
        assert_eq!(script_base_mode(primed_routed), 1);

        let detour = script_detour_mode(2, true);
        assert!(script_uses_detour(detour));
        assert_eq!(script_base_mode(detour), 2);
        let primed_detour = script_primed_mode(detour);
        assert!(script_is_primed(primed_detour));
        assert!(script_uses_detour(primed_detour));
        assert_eq!(script_base_mode(primed_detour), 2);
        assert!(!script_uses_detour(script_detour_mode(
            primed_detour,
            false
        )));
    }

    #[optimize(size)]
    #[test]
    fn every_primed_move_mode_waits_for_cinethink_before_acting() {
        assert_eq!(SCRIPT_PRIME_DELAY_TICKS, 19);
        for mode in 1..=4 {
            let primed = script_primed_mode(mode);
            assert_eq!(
                script_prime_gate(primed, false, false),
                ScriptPrimeGate::Hold,
                "mode {mode} moved before the one-second startup deadline"
            );
        }
        assert_eq!(
            script_prime_gate(script_primed_mode(1), false, true),
            ScriptPrimeGate::StartMove
        );
        assert_eq!(
            script_prime_gate(script_primed_mode(2), false, true),
            ScriptPrimeGate::StartMove
        );
        assert_eq!(
            script_prime_gate(script_primed_mode(3), false, true),
            ScriptPrimeGate::Execute
        );
        assert_eq!(
            script_prime_gate(script_primed_mode(4), false, true),
            ScriptPrimeGate::Execute
        );
    }

    #[optimize(size)]
    #[test]
    fn primed_walk_route_deadline_reuses_the_same_timer_after_start() {
        for mode in [1, 2] {
            assert_eq!(
                script_prime_gate(script_primed_mode(mode), true, false),
                ScriptPrimeGate::Execute
            );
        }
        assert_eq!(
            script_prime_gate(script_primed_mode(0), false, true),
            ScriptPrimeGate::Hold,
            "an actor already planted at its idle mark must wait for Use"
        );
        assert_eq!(script_prime_gate(2, false, false), ScriptPrimeGate::Execute);
    }

    #[optimize(size)]
    #[test]
    fn primed_actor_keeps_turning_after_it_reaches_the_mark() {
        assert_eq!(
            script_prime_gate(script_primed_mode(SCRIPT_FACE_MODE), false, false),
            ScriptPrimeGate::Execute
        );
    }

    #[test]
    fn cinematic_replaces_player_target_until_recruited_again() {
        // c1a1b prop 14 is recruited before trigger *95 fires script 116.
        let owned = script_possess_flags(197, false);
        assert_eq!(owned, 193);
        let following = owned & PROP_SCI_FOLLOWING != 0;
        assert_eq!(
            follow_use(true, following, false, false, false, false),
            FollowUse::Start
        );
        // A non-interruptible scanner script cannot be dismissed as a follower.
        let locked = script_possess_flags(197, true);
        assert_eq!(locked, 225);
        let following = locked & PROP_SCI_FOLLOWING != 0;
        assert_eq!(
            follow_use(true, following, false, false, true, true),
            FollowUse::Ignore
        );
        let owned_bits = PROP_SCI_FOLLOWING | PROP_SCRIPT_NOINTERRUPT;
        for before in 0..=u8::MAX {
            for lock in [false, true] {
                let after = script_possess_flags(before, lock);
                assert_eq!(before & !owned_bits, after & !owned_bits);
                assert_eq!(after & PROP_SCI_FOLLOWING, 0);
                assert_eq!(after & PROP_SCRIPT_NOINTERRUPT != 0, lock);
            }
        }
    }

    #[optimize(size)]
    #[test]
    fn scripted_use_retries_busy_actors_but_not_its_own_playing_actor() {
        assert_eq!(script_owned_use(false, false), ScriptOwnedUse::Search);
        assert_eq!(script_owned_use(true, true), ScriptOwnedUse::AssignPrimed);
        assert_eq!(script_owned_use(true, false), ScriptOwnedUse::IgnorePlaying);
        assert_eq!(SCRIPT_RETRY_TICKS, 20);
        assert_eq!(
            u16::MAX.wrapping_sub(5).wrapping_add(SCRIPT_RETRY_TICKS),
            14,
            "retry deadlines must retain the runtime's wrapping-tick contract"
        );
    }

    #[optimize(size)]
    #[test]
    fn untargeted_idle_only_script_holds_without_firing_its_output() {
        assert!(script_untargeted_idle_holds(true, false));
        assert!(!script_untargeted_idle_holds(true, true));
        assert!(!script_untargeted_idle_holds(false, false));
    }

    #[optimize(size)]
    #[test]
    fn healing_tracks_the_model_events_and_aborted_shot() {
        let mut left = HEAL_TOTAL_TICKS;
        for (clip, frames) in [36, 24, 21].into_iter().enumerate() {
            let ticks = frames * 20 / 15;
            for elapsed in 0..ticks {
                assert_eq!(heal_pose(left), (clip, ticks, elapsed));
                let frame = elapsed * 15 / 20;
                assert_eq!(
                    needle_visible(left),
                    match clip {
                        0 => frame >= 25,
                        1 => true,
                        _ => frame < 11,
                    }
                );
                assert_eq!(left == HEAL_EVENT_LEFT, clip == 1 && elapsed == 23);
                left -= 1;
            }
        }
        assert!(!needle_visible(0));
        let abort = heal_abort(50, 91 * 91).unwrap();
        assert_eq!(heal_pose(abort), (2, 28, 0));
        assert!(needle_visible(abort));
    }

    #[test]
    fn heal_runs_pull_shot_return_and_fires_once_on_the_event() {
        // The caller counts `left` down one per tick; the event sits 71 ticks in.
        let mut heals = 0;
        let mut fired_at = 0;
        for tick in 0..HEAL_TOTAL_TICKS {
            let left = HEAL_TOTAL_TICKS - tick;
            if heal_event(left, 40 * 40, true) {
                heals += 1;
                fired_at = tick;
            }
            assert_eq!(heal_abort(left, 40 * 40), None);
        }
        assert_eq!(
            HEAL_TOTAL_TICKS, 108,
            "pull 2.4 s + shot 1.6 s + return 1.4 s"
        );
        assert_eq!(heals, 1);
        assert_eq!(fired_at, 71);
    }

    #[optimize(size)]
    #[test]
    fn walking_off_during_the_shot_skips_the_heal() {
        let mid_shot = HEAL_RETURN_TICKS + HEAL_SHOT_TICKS - 5;
        // 91 units away mid-shot: the schedule finishes early.
        assert_eq!(heal_abort(mid_shot, 91 * 91), Some(HEAL_RETURN_TICKS));
        assert_eq!(heal_abort(mid_shot, 90 * 90), None);
        // Not while pulling the needle or putting it away.
        assert_eq!(heal_abort(HEAL_TOTAL_TICKS - 3, 500 * 500), None);
        assert_eq!(heal_abort(HEAL_RETURN_TICKS, 500 * 500), None);
        // Outside the 100-unit reach at the event itself: no health either.
        assert!(!heal_event(HEAL_EVENT_LEFT, 101 * 101, true));
        assert!(heal_event(HEAL_EVENT_LEFT, 100 * 100, true));
        // Someone else healed him in the meantime.
        assert!(!heal_event(HEAL_EVENT_LEFT, 0, false));
    }

    #[optimize(size)]
    #[test]
    fn only_half_health_or_less_is_offered_a_shot_and_it_caps_at_100() {
        assert!(heal_wanted(50));
        assert!(heal_wanted(1));
        assert!(!heal_wanted(51));
        assert!(!heal_wanted(0));
        assert_eq!(healed_health(40, 25), 65);
        assert_eq!(healed_health(90, 25), 100);
    }

    #[test]
    fn a_follower_remarks_on_the_players_wounds_once_each_worst_first() {
        assert_eq!(player_hurt_remark(51, 0), 3);
        assert_eq!(player_hurt_remark(50, 0), 0);
        assert_eq!(player_hurt_remark(50, 0b001), 3);
        assert_eq!(player_hurt_remark(25, 0b001), 1);
        // A sudden drop: the worst line first, then the milder ones as FIdleSpeak falls through.
        assert_eq!(player_hurt_remark(12, 0), 2);
        assert_eq!(player_hurt_remark(12, 0b100), 1);
        assert_eq!(player_hurt_remark(12, 0b110), 0);
        assert_eq!(player_hurt_remark(12, 0b111), 3);
        assert_eq!(player_hurt_remark(0, 0), 3);
    }

    #[optimize(size)]
    #[test]
    fn each_scientist_waits_a_minute_between_shots() {
        let mut rows = [[0xa55au16; 8]; 113];
        for (pi, row) in rows.iter_mut().enumerate() {
            set_heal_remaining(row, 65500 + pi as u32, HEAL_COOLDOWN_TICKS);
            assert_eq!(&row[..3], &[0xa55a; 3]);
            assert_eq!(row[7], 0xa55a);
            for word in row.iter_mut() {
                assert_eq!(*word & 255, 0x5a);
                *word = (*word & 0xff00) | 0x77;
            }
        }
        for (pi, row) in rows.iter_mut().enumerate() {
            let start = 65500 + pi as u32;
            for dt in [0, 1, 1199, 1200, 1201, 34000, 65536, 131072] {
                assert_eq!(
                    heal_remaining(row, start + dt),
                    1200u32.saturating_sub(dt) as u16
                );
            }
            set_heal_remaining(row, start + 1, 0);
            assert_eq!(heal_remaining(row, start + 1), 0);
        }
    }

    #[test]
    fn a_carried_scientist_finishes_only_the_outstanding_wait() {
        let mut row = [0u16; 8];
        let start = u32::MAX - 500;
        set_heal_remaining(&mut row, start, HEAL_COOLDOWN_TICKS);
        let mut mail = [0x5a00, 0x9e14, 0x00fa, 4711, 123, 456, 789, 2345];
        let original = mail;
        for elapsed in [0, 255, 256, 500, 501, 512, 1199, 1200, 1201] {
            let left = heal_remaining(&row, start.wrapping_add(elapsed));
            carry_speech(&mut mail, left, 0);
            assert_eq!((mail[0] as u8, mail[1] as u8), (0, 20));
            assert_eq!(&mail[2..], &original[2..]);
            let mut arrived = [0xffff; 8];
            set_heal_remaining(&mut arrived, 70000, carried_speech(&mail).0);
            let wait = 1200u32.saturating_sub(elapsed);
            assert_eq!(heal_remaining(&arrived, 70000), wait as u16);
            assert_eq!(heal_remaining(&arrived, 70000 + wait), 0);
        }
    }

    #[test]
    fn fear_faces_runs_hides_and_forgets() {
        let mut f = fear_step(Fear::NONE, true, true, true, false, 0);
        assert_eq!(f.phase, FearPhase::Fear);
        for _ in 0..FEAR_TICKS {
            f = fear_step(f, true, false, true, false, 0);
        }
        assert_eq!(f.phase, FearPhase::Cover);
        // Out of sight: the hide, crouch first.
        f = fear_step(f, true, false, false, false, 40);
        assert_eq!((f.phase, f.wait), (FearPhase::Hide, CROUCH_TICKS + 40));
        // Seen again once crouched: run again.
        for _ in 0..CROUCH_TICKS + 1 {
            f = fear_step(f, true, false, false, false, 40);
        }
        assert_eq!(f.phase, FearPhase::Hide);
        f = fear_step(f, true, false, true, false, 40);
        assert_eq!(f.phase, FearPhase::Cover);
        // Fifteen seconds unseen: forgotten, and the stand plays.
        for _ in 0..FORGET_TICKS {
            f = fear_step(f, true, false, false, false, 0);
        }
        assert_eq!(f.phase, FearPhase::Stand);
        // The caller drops the forgotten enemy; a stand still running keeps going.
        assert_eq!(
            fear_step(f, true, false, false, false, 0).phase,
            FearPhase::Stand
        );
        for _ in 0..STAND_TICKS {
            f = fear_step(f, false, false, false, false, 0);
        }
        assert_eq!(f.phase, FearPhase::None);
    }

    #[test]
    fn a_dead_enemy_ends_the_fear_and_a_run_without_cover_ends() {
        let f = Fear {
            phase: FearPhase::Cover,
            ticks: 3,
            wait: 0,
            unseen: 0,
            calm: 0,
        };
        assert_eq!(
            fear_step(f, false, false, false, false, 0).phase,
            FearPhase::None
        );
        let mut f = f;
        for _ in 0..COVER_MAX_TICKS {
            f = fear_step(f, true, false, true, false, 7);
        }
        assert_eq!(f.phase, FearPhase::Hide);
    }

    #[test]
    fn a_noise_startles_a_calm_scientist_every_three_seconds() {
        let f = fear_step(Fear::NONE, false, false, false, true, 5);
        assert_eq!((f.phase, f.wait), (FearPhase::Startle, CROUCH_TICKS + 5));
        let mut f = f;
        for _ in 0..CROUCH_TICKS + 5 {
            f = fear_step(f, false, false, false, true, 5);
        }
        assert_eq!(f.phase, FearPhase::Stand);
        for _ in 0..STAND_TICKS {
            f = fear_step(f, false, false, false, true, 5);
        }
        assert_eq!(f.phase, FearPhase::None);
        // Too soon for another.
        f = fear_step(f, false, false, false, true, 5);
        assert_eq!(f.phase, FearPhase::None);
        for _ in 0..STARTLE_EVERY {
            f = fear_step(f, false, false, false, false, 5);
        }
        assert_eq!(
            fear_step(f, false, false, false, true, 5).phase,
            FearPhase::Startle
        );
        assert!(startle_screams(2) && !startle_screams(3));
    }
}

#[cfg(test)]
mod sentence_find_tests {
    use super::*;

    /// c1a0c's retinal_goodluck selects any monster_scientist within 300
    /// units. Rows are props in entity order.
    fn scientist(in_sphere: bool, accepts: bool, _d2: u32) -> SentenceCandidate {
        SentenceCandidate {
            named: false,
            voiced: true,
            alive: true,
            in_sphere,
            accepts,
        }
    }

    fn find(rows: &[SentenceCandidate]) -> SentenceFind {
        find_sentence_speaker(rows.len(), |i| rows[i])
    }

    #[test]
    fn an_empty_radius_waits_instead_of_speaking_from_nowhere() {
        // freak and console_guy at their consoles, cprguy across the map.
        let rows = [
            scientist(false, true, 600 * 600),
            scientist(false, true, 640 * 640),
            scientist(false, true, 900 * 900),
        ];
        assert_eq!(find(&rows), SentenceFind::Retry);
        assert_eq!(find(&[]), SentenceFind::Retry);
    }

    #[test]
    fn a_busy_scientist_in_the_radius_is_asked_again_later() {
        assert_eq!(find(&[scientist(true, false, 10)]), SentenceFind::Retry);
    }

    #[test]
    fn a_scientist_who_enters_after_a_failed_search_speaks() {
        let mut rows = [scientist(false, true, 400 * 400)];
        assert_eq!(find(&rows), SentenceFind::Retry);
        rows[0].in_sphere = true;
        assert_eq!(find(&rows), SentenceFind::Speaker(0));
    }

    #[test]
    fn two_eligible_scientists_follow_entity_order_not_distance() {
        // UTIL_FindEntityInSphere walks the edicts in order and FindEntity
        // takes the first acceptable one, whichever is nearer.
        let near_last = [
            scientist(true, true, 250 * 250),
            scientist(true, true, 20 * 20),
        ];
        assert_eq!(find(&near_last), SentenceFind::Speaker(0));
        let near_first = [
            scientist(true, true, 20 * 20),
            scientist(true, true, 250 * 250),
        ];
        assert_eq!(find(&near_first), SentenceFind::Speaker(0));
        // A refusing first candidate hands the line to the next acceptable one.
        let busy_first = [
            scientist(true, false, 20 * 20),
            scientist(true, true, 250 * 250),
        ];
        assert_eq!(find(&busy_first), SentenceFind::Speaker(1));
    }

    #[test]
    fn the_named_actor_wins_over_the_class_search() {
        let mut rows = [scientist(true, true, 1), scientist(false, true, 9)];
        rows[1].named = true;
        assert_eq!(find(&rows), SentenceFind::Speaker(1));
    }

    #[test]
    fn an_unresolved_name_never_borrows_a_nearby_human() {
        // c2a5d's sci_speak names "scientist": no entity has that name and no
        // class is called that, so nobody is in its sphere.
        let rows = [scientist(false, true, 10)];
        assert_eq!(find(&rows), SentenceFind::Retry);
    }

    #[test]
    fn a_dead_named_speaker_keeps_the_sentence_waiting() {
        let mut dead = scientist(false, true, 0);
        dead.named = true;
        dead.alive = false;
        assert_eq!(find(&[dead]), SentenceFind::Retry);
    }

    #[test]
    fn a_named_actor_the_port_does_not_voice_still_takes_the_line() {
        // A named grunt or generic monster can play a sentence in GoldSrc
        // (CanPlaySentence is IsAlive); the port plays it at the sentence.
        let mut grunt = scientist(false, true, 0);
        grunt.named = true;
        grunt.voiced = false;
        assert_eq!(
            find(&[scientist(true, true, 5), grunt]),
            SentenceFind::Ownerless
        );
    }
}

#[cfg(test)]
mod sentence_think_tests {
    use super::*;

    /// FindThink/DelayThink on a 20 Hz clock for c1a0c's retinal_goodluck:
    /// refire 3 s, duration 3 s, SF_SENTENCE_ONCE, used once at tick 0. The
    /// scientist reaches the radius at `arrives` (None: never). Returns the
    /// ticks at which the line played and its target fired.
    fn retinal(arrives: Option<u16>, until: u16) -> ([u16; 4], usize) {
        let refire = 60;
        let mut fired = [0u16; 4];
        let mut count = 0;
        let mut next = Some(0u16);
        let mut t = 0u16;
        while t <= until {
            if next == Some(t) {
                let here = arrives.is_some_and(|a| t >= a);
                let row = SentenceCandidate {
                    named: false,
                    voiced: true,
                    alive: true,
                    in_sphere: here,
                    accepts: true,
                };
                match find_sentence_speaker(1, |_| row) {
                    SentenceFind::Retry => next = Some(sentence_retry_at(t, refire)),
                    _ => {
                        fired[count] = t;
                        count += 1;
                        // SF_SENTENCE_ONCE: removed, never rearmed.
                        next = crate::logic_state::sentence_rearm(t, 120, true);
                    }
                }
            }
            t += 1;
        }
        (fired, count)
    }

    #[test]
    fn the_retinal_line_and_its_target_fire_once_at_the_first_retry_with_a_speaker() {
        assert_eq!(retinal(Some(0), 2000), ([0, 0, 0, 0], 1));
        // Asked at 0, 70, 140: the scientist arriving at 100 speaks at 140.
        assert_eq!(retinal(Some(100), 2000), ([140, 0, 0, 0], 1));
        assert_eq!(retinal(None, 2000).1, 0, "nobody arrives: nothing fires");
        assert_eq!(sentence_retry_at(u16::MAX - 5, 60), 64);
    }
}
