//! The cockroach (CRoach): its own MonsterThink, PickNewDest and Move, as decisions on
//! given random draws. The caller in main keeps the per-roach state, draws the numbers,
//! looks, samples the light and walks the steps.
//!
//! CRoach::MonsterThink thinks every 0.1 s while the player's PVS holds it, else every
//! 1 to 1.5 s. Idle (or eating), one think in four it looks 150 units around (Look(150):
//! anything alive that it fears, through walls) and runs from what it sees; with nothing
//! seen, one think in 150 of those it wanders off bored. Idle and on a brighter spot than
//! the one it settled on, it runs from the light; scared by light, it stops on the first
//! spot no brighter than that. PickNewDest picks a point 256 to 511 units off in a random
//! direction (at least 128 away on the flat), and one time in ten plays its skitter. Move
//! walks toward the point; one step in eight first probes 4 units ahead and picks a new
//! point when that is blocked; within one step of the point it stops and settles on the
//! light there; one step in 150 it skitters off elsewhere (not while fleeing light).
//! Touched by the moving player it is squashed (CRoach::Touch); any death removes it.
//!
//! Food scents use the same recent deaths as the bullsquid. Cockroaches can
//! only feed on their own floor and pause feeding after a scare.

/// m_iMode.
pub const MODE_IDLE: u8 = 0;
pub const MODE_BORED: u8 = 1;
pub const MODE_SCARED_BY_ENT: u8 = 2;
pub const MODE_SCARED_BY_LIGHT: u8 = 3;
pub const MODE_SMELL_FOOD: u8 = 4;
pub const MODE_EAT: u8 = 5;

/// Match the bullsquid's non-machine, classified bodies without emitting
/// the sixty-entry class switch inside the roach code kit.
#[inline(always)]
pub fn leaves_scent(kind: u8) -> bool {
    const MASKS: [u32; 2] = {
        let mut words = [0u32; 2];
        let mut i = 0;
        while i < 64 {
            let class = crate::senses::class_of(i);
            if class != crate::senses::CLASS_NONE && class != crate::senses::CLASS_MACHINE {
                words[(i >> 5) as usize] |= 1u32 << (i & 31);
            }
            i += 1;
        }
        words
    };
    let mask = if kind < 32 { MASKS[0] } else { MASKS[1] };
    kind < 64 && mask >> (kind & 31) & 1 != 0
}

/// CRoach::MonsterThink calls Eat(30 + RANDOM_LONG(0,14)) on fear.
pub const fn avoid_food_ticks(roll: u32) -> u16 {
    20 * (30 + roll as u16)
}

/// The source vertical gate is three units. PickNewDest offsets the two
/// horizontal coordinates independently by 3 - RANDOM_LONG(0,5).
#[inline(always)]
pub fn food_goal(pos: [i32; 3], source: [i32; 3], x: u32, z: u32) -> Option<[i16; 2]> {
    if (source[1] - pos[1]).abs() > 3 {
        return None;
    }
    let d = [source[0] - pos[0], source[1] - pos[1], source[2] - pos[2]];
    let radius = crate::squid_meal::SMELL_RANGE;
    if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > radius * radius {
        return None;
    }
    Some([
        (source[0] + 3 - x as i32) as i16,
        (source[2] + 3 - z as i32) as i16,
    ])
}

/// The think interval in the player's PVS (0.1 s), in 20 Hz ticks.
pub const THINK_NEAR: u16 = 2;
/// Out of it, RANDOM_FLOAT(1, 1.5) s: 20 ticks plus a draw of 0 to 10.
pub const THINK_FAR: u16 = 20;
pub const THINK_FAR_SPREAD: u32 = 11;
/// The first think waits a second for the lightmaps (m_fLightHacked).
pub const FIRST_THINK: u16 = 20;
/// Look(150).
pub const LOOK_RANGE: i32 = 150;
/// m_flGroundSpeed of the walk ("run", sequence 0 of roach.mdl: 23.2 units over six
/// frame steps at 30 fps), in units a second.
pub const GROUND_SPEED: i32 = 116;
/// Move's step, m_flGroundSpeed times the time since the last think (`ticks` at 20 Hz),
/// carrying the remainder (twentieths of a unit) from one think to the next.
pub const fn walk(ticks: u16, rem: u8) -> (i32, u8) {
    let total = GROUND_SPEED * ticks as i32 + rem as i32;
    (total / 20, (total % 20) as u8)
}
/// The blocked-path probe: WALK_MOVE of 4 units.
pub const PROBE_UNITS: i32 = 4;

/// What an idle (or eating) roach's think decides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Idle {
    /// Nothing: it stays.
    Stay,
    /// It saw something it fears (ROACH_SCARED_BY_ENT).
    Scared,
    /// Boredom (ROACH_BORED).
    Bored,
    /// The light went up (ROACH_SCARED_BY_LIGHT).
    Light,
}

/// MonsterThink for ROACH_IDLE: `look` is RANDOM_LONG(0,3), `bored` RANDOM_LONG(0,149),
/// `fears` what Look(150) found (only asked for when `look == 1`), `light` the light here
/// and `settled` m_flLastLightLevel.
pub fn idle(look: u32, bored: u32, fears: impl FnOnce() -> bool, light: u8, settled: u8) -> Idle {
    if look == 1 {
        if fears() {
            return Idle::Scared;
        }
        if bored == 1 {
            return Idle::Bored;
        }
    }
    if light > settled {
        Idle::Light
    } else {
        Idle::Stay
    }
}

/// PickNewDest's random point from `pos` (x, z): the direction's components are draws in
/// -4096..=4096 (RANDOM_FLOAT(-1, 1) in q12) and `dist` 256 to 511. None when it lands
/// within 128 units on the flat (the SDK draws again).
pub fn dest(pos: [i32; 2], dx: i32, dz: i32, dist: i32) -> Option<[i32; 2]> {
    let ox = (dx * dist) >> 12;
    let oz = (dz * dist) >> 12;
    if ox * ox + oz * oz < 128 * 128 {
        None
    } else {
        Some([pos[0] + ox, pos[1] + oz])
    }
}

/// Move's arrival: the point is within this think's step on the flat.
pub fn arrives(pos: [i32; 2], goal: [i32; 2], step: i32) -> bool {
    let (dx, dz) = (goal[0] - pos[0], goal[1] - pos[1]);
    dx * dx + dz * dz <= step * step
}

/// Move settles at the food rather than entering the ordinary idle loop.
pub const fn arrived_mode(mode: u8) -> u8 {
    if mode == MODE_SMELL_FOOD {
        MODE_EAT
    } else {
        MODE_IDLE
    }
}

/// Move's random skitter (one step in 150) is skipped on a run from the light.
pub const fn skitters(mode: u8, roll: u32) -> bool {
    roll == 1 && mode != MODE_SCARED_BY_LIGHT && mode != MODE_SMELL_FOOD
}

/// CRoach::Touch: the player's box (x, z half-width 16, his feet at `feet`, his height
/// `height`) moving at all, overlapping the roach's (-1,-1,0)..(1,1,2) at `pos`. The 18
/// unit step lets him touch it from just above.
pub fn squashed(pos: [i32; 3], player: [i32; 3], feet: i32, height: i32, moving: bool) -> bool {
    moving
        && (player[0] - pos[0]).abs() <= 17
        && (player[2] - pos[2]).abs() <= 17
        && feet <= pos[1] + 2
        && feet + height >= pos[1]
}

/// Killed: one time in five rch_die, else rch_smash.
pub const fn dies_crying(roll: u32) -> bool {
    roll == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_food_stays_on_the_same_floor_and_suppresses_random_detours() {
        assert!(leaves_scent(5) && leaves_scent(59));
        assert!(!leaves_scent(22) && !leaves_scent(61) && !leaves_scent(64));
        let pos = [1959, -567, -402];
        assert_eq!(food_goal(pos, [1959, -564, -402], 0, 5), Some([1962, -404]));
        assert_eq!(food_goal(pos, [1959, -571, -402], 0, 0), None);
        assert_eq!(food_goal(pos, [2343, -567, -402], 5, 0), Some([2341, -399]));
        assert_eq!(food_goal(pos, [2344, -567, -402], 0, 0), None);
        assert!(!skitters(MODE_SMELL_FOOD, 1));
        assert_eq!(arrived_mode(MODE_SMELL_FOOD), MODE_EAT);
        assert_eq!((avoid_food_ticks(0), avoid_food_ticks(14)), (600, 880));
    }

    #[test]
    fn idle_looks_one_think_in_four() {
        assert_eq!(idle(1, 0, || true, 10, 10), Idle::Scared);
        assert_eq!(idle(0, 1, || panic!("no look"), 10, 10), Idle::Stay);
        assert_eq!(idle(1, 1, || false, 10, 10), Idle::Bored);
        assert_eq!(idle(1, 2, || false, 10, 10), Idle::Stay);
    }

    #[test]
    fn light_scares_only_when_brighter() {
        assert_eq!(idle(0, 0, || false, 11, 10), Idle::Light);
        assert_eq!(idle(0, 0, || false, 10, 10), Idle::Stay);
        // A scare by sight comes first.
        assert_eq!(idle(1, 0, || true, 200, 10), Idle::Scared);
    }

    #[test]
    fn dest_is_at_least_128_out() {
        assert_eq!(dest([0, 0], 0, 0, 300), None);
        assert_eq!(dest([0, 0], 1024, 0, 256), None);
        assert_eq!(dest([10, 20], 4096, 0, 256), Some([266, 20]));
        assert_eq!(dest([0, 0], -4096, 4096, 511), Some([-511, 511]));
    }

    #[test]
    fn walk_averages_116_units_a_second() {
        let (mut sum, mut rem) = (0, 0);
        for _ in 0..10 {
            let (step, r) = walk(2, rem);
            sum += step;
            rem = r;
        }
        assert_eq!((sum, rem), (116, 0));
        // Out of the PVS a think 1.5 s after the last walks 174.
        assert_eq!(walk(30, 0), (174, 0));
    }

    #[test]
    fn arrival_and_skitter() {
        assert!(arrives([0, 0], [10, 0], 12));
        assert!(!arrives([0, 0], [13, 0], 12));
        assert_eq!(arrived_mode(MODE_SCARED_BY_LIGHT), MODE_IDLE);
        assert!(skitters(MODE_SCARED_BY_ENT, 1));
        assert!(!skitters(MODE_SCARED_BY_LIGHT, 1));
        assert!(!skitters(MODE_IDLE, 0));
    }

    #[test]
    fn squash_needs_a_moving_player_on_it() {
        let r = [100, 0, 100];
        assert!(squashed(r, [110, 36, 90], 0, 72, true));
        assert!(!squashed(r, [110, 36, 90], 0, 72, false));
        assert!(!squashed(r, [130, 36, 90], 0, 72, true));
        assert!(!squashed(r, [110, 100, 90], 64, 72, true));
    }
}
