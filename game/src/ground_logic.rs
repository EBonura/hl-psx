//! This port's placed-prop policy over the shared GoldSrc ground rules.
//!
//! The movement, slide and actor-sweep arithmetic lives in
//! `psx_goldsrc::ground_logic`; only which prop kinds drop to the floor and
//! which take the solid-world occlusion probe belong to the game.

pub use psx_goldsrc::ground_logic::*;

/// How far the contact recovery search may reach from a buried hull origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryReach {
    /// Only the engine's contact offsets, at most 2 units away.
    Local,
    /// The local offsets, then rings out to [`WIDE_RECOVERY_RADIUS_MAX`] units.
    Wide,
}

/// Smallest radius of the wide recovery rings; smaller offsets are the local ones.
pub const WIDE_RECOVERY_RADIUS_MIN: i32 = 3;

/// Largest radius of the wide recovery rings, in world units. It stays under
/// the 33 units of any pre-expanded clip wall, so a hop never lands on the far
/// side of one.
pub const WIDE_RECOVERY_RADIUS_MAX: i32 = 18;

/// The engine's `CONTACT_RECOVERY_OFFSETS`, repeated here in one byte per axis. The
/// game ships no other copy of that table, and this one is a quarter of its size.
const LOCAL_RECOVERY_OFFSETS: [[i8; 3]; 14] = [
    [0, 1, 0],
    [0, 2, 0],
    [1, 0, 0],
    [-1, 0, 0],
    [0, 0, 1],
    [0, 0, -1],
    [2, 0, 0],
    [-2, 0, 0],
    [0, 0, 2],
    [0, 0, -2],
    [1, 1, 0],
    [-1, 1, 0],
    [0, 1, 1],
    [0, 1, -1],
];

/// Directions of one wide ring, nearest first: the six axes (up, the
/// horizontal pair, then down), then the twelve edge diagonals.
const WIDE_RECOVERY_DIRECTIONS: [[i8; 3]; 18] = [
    [0, 1, 0],
    [1, 0, 0],
    [-1, 0, 0],
    [0, 0, 1],
    [0, 0, -1],
    [0, -1, 0],
    [1, 1, 0],
    [-1, 1, 0],
    [0, 1, 1],
    [0, 1, -1],
    [1, 0, 1],
    [1, 0, -1],
    [-1, 0, 1],
    [-1, 0, -1],
    [1, -1, 0],
    [-1, -1, 0],
    [0, -1, 1],
    [0, -1, -1],
];

/// The `index`th offset to try when a hull origin is buried in solid, nearest
/// first, or `None` once `reach` is exhausted.
///
/// The engine's contact offsets only reach two units, and a player
/// that sank four to six units into a clip slab (a vent lip met while an actor
/// pushed the origin sideways) stayed frozen there for good: every slide leg
/// started solid and gave up. [`RecoveryReach::Wide`] continues past them with
/// rings of growing radius, so the search costs at most
/// `14 + 16 * 18` clearance tests and only while the hull is stuck. Integer
/// arithmetic only.
#[inline(always)]
#[optimize(size)]
pub fn recovery_offset(index: usize, reach: RecoveryReach) -> Option<[i32; 3]> {
    if let Some(offset) = LOCAL_RECOVERY_OFFSETS.get(index) {
        return Some(offset.map(i32::from));
    }
    if reach == RecoveryReach::Local {
        return None;
    }
    let wide = index - LOCAL_RECOVERY_OFFSETS.len();
    let ring = wide / WIDE_RECOVERY_DIRECTIONS.len();
    let radius = WIDE_RECOVERY_RADIUS_MIN + ring as i32;
    if radius > WIDE_RECOVERY_RADIUS_MAX {
        return None;
    }
    let direction = WIDE_RECOVERY_DIRECTIONS[wide % WIDE_RECOVERY_DIRECTIONS.len()];
    Some([
        radius * i32::from(direction[0]),
        radius * i32::from(direction[1]),
        radius * i32::from(direction[2]),
    ])
}

/// Select GoldSrc's map-load floor handling for a placed prop kind.
pub const fn prop_spawn_floor_mode(kind: u8, is_item: bool) -> u8 {
    if is_item {
        SPAWN_FLOOR_DEEP
    } else if matches!(
        kind,
        // scientist, Barney, headcrab, terrestrial hostiles, roach/G-Man,
        // grounded bosses, assassin and scripted humans.
        0 | 1 | 2 | 5 | 6 | 7 | 8 | 9 | 10 | 14 | 15 | 16 | 18 | 51 | 52 | 53 | 54 | 55 | 56
    ) {
        SPAWN_FLOOR_STANDARD
    } else {
        SPAWN_FLOOR_AUTHORED
    }
}

/// SCRIPT_EVENT_DEAD marks a monster DEAD_DYING. Its slidebox stays
/// until CineCleanup drops the script and sets SOLID_NOT. Limit this to
/// the verified scientist, guard, headcrab and zombie hulls. Passive
/// monster_generic doubles can use the same skins without these hulls.
#[inline(always)]
pub const fn actor_blocks_player(kind: u8, health: u8, scripted: bool, passive: bool) -> bool {
    (health != 0 && kind != 56) || (scripted && !passive && matches!(kind, 0 | 1 | 2 | 5))
}

/// CheckTraceHullAttack uses head_hull, the same 32 by 36 box that a
/// ducked player sweeps. A nearer brush or actor wins over this candidate.
#[inline(always)]
pub fn head_hull_contact(
    from: [i32; 3],
    to: [i32; 3],
    mins: [i32; 3],
    maxs: [i32; 3],
    limit: i32,
) -> Option<i32> {
    sweep_player_actor(from, to, mins, maxs, 18)
        .map(|hit| hit.frac)
        .filter(|&frac| frac < limit)
}

/// Exercise the same suit calculation as the guest from a whole charge.
#[cfg(test)]
fn damage_after_armor(raw: u16, mut armor: u16) -> u16 {
    use crate::player_rules::{suit_absorb_halves, SuitTenths};
    let mut part = SuitTenths { armor, tenths: 0 };
    suit_absorb_halves(raw as u32 * 2, &mut armor, &mut part)
}

/// DamageForce from a floor-origin actor, in Q6 units per 20 Hz command.
/// The source is ten units below the centre of the attacker's own hull.
/// A ducked player has half the volume. Preserve small armoured impulses.
#[inline(always)]
pub fn actor_damage_q6(
    pos: [i32; 3],
    half_height: i32,
    player: [i32; 3],
    ducked: bool,
    damage: u16,
) -> [i32; 3] {
    let [x, y, z] = player;
    let (dx, dy, dz) = (x - pos[0], y - pos[1] - half_height + 10, z - pos[2]);
    let d2 = dx * dx + dy * dy + dz * dz;
    let scale = if d2 < 1 << 23 { 16 } else { 1 };
    let len = psx_math::int32::isqrt_i32(d2 * scale * scale).max(1);
    let force = (damage as i32 * if ducked { 32 } else { 16 }).min(3200);
    let axis = |d: i32| (d * force * scale + d.signum() * (len / 2)) / len;
    [axis(dx), axis(dy), axis(dz)]
}

/// Scripted shove along a Q12 forward or right vector. Speeds are in
/// units per command. Keep fractions until combined with DamageForce.
#[inline(always)]
pub fn shove_q6(dx: i32, dz: i32, speed: i32, up: i32) -> [i32; 3] {
    [(dx * speed + 32) >> 6, up * 64, (dz * speed + 32) >> 6]
}

/// HGRUNT_AE_KICK adds 100 units/s forward and 50 up. Preserve
/// the vertical half unit in the same Q6 units as the player's velocity.
#[inline(always)]
pub fn grunt_kick_q6(fwd: [i32; 3]) -> [i32; 3] {
    let mut impulse = shove_q6(fwd[0], fwd[2], 5, 0);
    impulse[1] = 160;
    impulse
}

/// CZombie::HandleAnimEvent pushes both monsters and clients along
/// the attacker's axes. Right and left claws sweep in opposite directions.
/// The heavy two-arm swing pulls its victim toward the attacker.
#[inline(always)]
pub fn zombie_shove_axis([s, c]: [i32; 2], event: u8) -> [i32; 2] {
    match event {
        1 => [-c, s],
        2 => [c, -s],
        _ => [-s, -c],
    }
}

/// CBaseMonster::TakeDamage pushes away from the zombie's centre minus
/// ten at 5 units/s per point after armour (double ducked). CZombie adds
/// 100 units/s along its own axes. Round once to the game's 20 Hz velocity.
/// The contact sweep bounds the delta, stock claws do at most 40 damage.
#[inline(always)]
pub fn zombie_knock(
    pos: [i32; 3],
    player: [i32; 3],
    ducked: bool,
    forward: [i32; 2],
    event: u8,
    damage: u16,
) -> [i32; 3] {
    let [x, y, z] = player;
    let (dx, dy, dz) = (x - pos[0], y - pos[1] - 26, z - pos[2]);
    let len = psx_math::int32::isqrt_i32(dx * dx + dy * dy + dz * dz).max(1);
    let force = damage as i32 * if ducked { 2048 } else { 1024 };
    let [kx, kz] = zombie_shove_axis(forward, event);
    let velocity = |d: i32, k: i32| (d * force / len + k * 5 + 2048) >> 12;
    [velocity(dx, kx), velocity(dy, 0), velocity(dz, kz)]
}

/// Whether an actor should be rejected by the port's render-only solid-world
/// line-of-sight optimization.
///
/// Hazard Course holograms are deliberately presented through display glass,
/// grates and narrow projector openings. GoldSrc does not ray-occlude studio
/// actors this way, so applying the optimization to type 56 makes a visible
/// Holo pop out as the camera ray crosses one of those brushes. PVS and sphere
/// culling still constrain it to the visible part of the room.
/// Dispenser cans are only a few units tall. The actor probe samples above
/// their visible mesh and hits the dispensing recess even when the can itself
/// is visible. Retain PVS/sphere rejection and normal GPU ordering for them.
/// A barnacle's origin sits in the ceiling brush it hangs from, so the probe
/// to it tests a point inside solid world and rejects the actor whenever the
/// camera is anywhere but straight below; a rejected actor is also one a
/// bullet cannot hurt (damage waits for the first draw).
pub const fn prop_uses_occlusion_probe(kind: u8) -> bool {
    kind != 56 && kind != 75 && kind != 12
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_zombie_sweeps_a_guard_sideways_or_pulls_with_both_arms() {
        // 100 units/s is five units per tick. A monster uses Q4, players Q6.
        for (event, expected) in [(1, [-5, 0, 0]), (2, [5, 0, 0]), (3, [0, 0, -5])] {
            let [x, z] = super::zombie_shove_axis([0, 4096], event);
            let mut moving = crate::monsterjump::State::EMPTY;
            moving.shove(super::shove_q6(x, z, 5, 0), None);
            assert_eq!(moving.step(moving.velocity), expected);
        }
        assert_eq!(super::zombie_shove_axis([4096, 0], 1), [0, 4096]);
        assert_eq!(super::zombie_shove_axis([-4096, 0], 3), [4096, 0]);
    }

    #[test]
    fn kick_delivers_forward_and_half_speed_up_only_at_contact() {
        let from = [0, 36, 0];
        let to = [70, 36, 0];
        let bounds = ([76, 0, -16], [108, 72, 16]);
        let t = super::head_hull_contact(from, to, bounds.0, bounds.1, 4096).unwrap();
        assert_eq!(
            super::head_hull_contact(from, to, bounds.0, bounds.1, t),
            None
        );
        assert_eq!(
            super::head_hull_contact(from, to, [76, 0, 17], [108, 72, 49], 4096),
            None
        );
        assert_eq!(super::grunt_kick_q6([0, 0, -4096]), [0, 160, -320]);
        assert_eq!(super::grunt_kick_q6([4096, 0, 0]), [320, 160, 0]);
    }

    /// DamageForce is 5 units a second for each point that gets past the suit, twice
    /// that for a ducked player: 64 in Q6 is one unit a tick, a quarter of that 5 u/s.
    #[test]
    fn a_crab_bite_a_sonic_wave_and_a_round_push_by_what_gets_through() {
        use super::{actor_damage_q6, damage_after_armor};
        // The player's centre level with ten under the middle of the biter's hull.
        let crab = [0, 0, 0];
        assert_eq!(
            actor_damage_q6(crab, 12, [30, 2, 0], false, damage_after_armor(10, 0)),
            [160, 0, 0]
        );
        assert_eq!(
            actor_damage_q6(crab, 12, [30, 2, 0], true, damage_after_armor(10, 0)),
            [320, 0, 0]
        );
        assert_eq!(
            actor_damage_q6(crab, 12, [0, 2, -30], false, damage_after_armor(10, 10)),
            [0, 0, -32]
        );
        // A hound's 15 from the middle of its 36 unit hull, a guard's round of 8 from his.
        assert_eq!(
            actor_damage_q6(crab, 18, [-100, 8, 0], false, 15),
            [-240, 0, 0]
        );
        assert_eq!(
            actor_damage_q6(crab, 36, [0, 26, 200], false, 8),
            [0, 0, 128]
        );
    }

    #[test]
    fn a_fractional_suit_charge_also_reduces_impact_force() {
        use crate::player_rules::{suit_absorb_halves, SuitTenths};
        let mut armor = 3;
        let mut part = SuitTenths { armor, tenths: 2 };
        // An 8-point bullet costs 3.2 power. Counting only the 3 shown
        // on the HUD doubled the shove even though health dropped by 1.
        let dealt = suit_absorb_halves(16, &mut armor, &mut part);
        assert_eq!((dealt, armor, part.tenths), (1, 0, 0));
        assert_eq!(
            super::actor_damage_q6([0; 3], 36, [100, 26, 0], false, dealt),
            [16, 0, 0]
        );
    }

    #[test]
    fn concurrent_sonic_waves_debit_the_suit_and_round_health_independently() {
        use crate::player_rules::{suit_absorb_halves, SuitTenths};
        let mut armor = 7;
        let mut part = SuitTenths { armor, tenths: 0 };
        // Two 8-point waves pass one point each. A single 16-point
        // pending hit would take three health instead of two.
        for _ in 0..2 {
            assert_eq!(suit_absorb_halves(16, &mut armor, &mut part), 1);
        }
        assert_eq!((armor, part.tenths), (0, 6));
    }

    #[test]
    fn the_vortigaunt_push_uses_actual_damage_and_player_hull_volume() {
        use super::{actor_damage_q6, damage_after_armor};
        let mark = [1541, -248, -416];
        let standing = [1443, -209, -410];
        let crouched = [1443, -227, -410];
        let shock = |armor| damage_after_armor(20, armor);
        assert_eq!(
            actor_damage_q6(mark, 36, standing, false, shock(0)),
            [-317, 42, 19]
        );
        assert_eq!(
            actor_damage_q6(mark, 36, crouched, true, shock(0)),
            [-638, -33, 39]
        );
        assert_eq!(
            actor_damage_q6(mark, 36, standing, false, shock(20)),
            [-63, 8, 4]
        );
        assert_eq!(shock(5), 10);
        assert_eq!(damage_after_armor(8, 4), 1);
        assert_eq!(damage_after_armor(8, 3), 2);
        assert_eq!(
            actor_damage_q6(mark, 36, [1541, -222, -416], false, 30),
            [0; 3]
        );
        assert_eq!(
            actor_damage_q6(mark, 36, [1565, -222, -416], true, 255),
            [3200, 0, 0]
        );
    }

    #[test]
    fn canal_bite_pull_competes_with_impact_but_throw_has_no_damage() {
        use super::{actor_damage_q6, damage_after_armor, shove_q6};
        let squid = [-750, -3040, 854];
        let player = [-821, -3004, 858];
        let pull = shove_q6(-4096, 0, -5, 5);
        let bite = |armor| {
            let force = actor_damage_q6(squid, 32, player, false, damage_after_armor(25, armor));
            [pull[0] + force[0], pull[1] + force[1], pull[2] + force[2]]
        };
        assert_eq!(bite(0), [-72, 397, 22]); // away from the squid
        assert_eq!(bite(30), [242, 335, 4]); // pulled closer
        assert_eq!(shove_q6(-4096, 0, 15, 15), [-960, 960, 0]);
        assert_eq!(shove_q6(-4056, -570, 15, 15), [-951, 960, -134]);
    }

    use super::{
        prop_spawn_floor_mode, prop_uses_occlusion_probe, recovery_offset, RecoveryReach,
        CONTACT_RECOVERY_OFFSETS, SPAWN_FLOOR_AUTHORED, SPAWN_FLOOR_DEEP, WIDE_RECOVERY_RADIUS_MAX,
        WIDE_RECOVERY_RADIUS_MIN,
    };

    #[test]
    fn scripted_death_keeps_a_slidebox_until_cleanup() {
        use super::actor_blocks_player;
        for kind in [0, 1, 2, 5] {
            assert!(actor_blocks_player(kind, 35, false, false));
            assert!(actor_blocks_player(kind, 0, true, false));
            assert!(!actor_blocks_player(kind, 0, false, false));
        }
        // The c1a1 laser puppets also use the guard model. Their
        // passive marker must keep them out of the new dying case.
        assert!(!actor_blocks_player(1, 0, true, true));
        assert!(actor_blocks_player(1, 35, true, true));
        assert!(!actor_blocks_player(56, 35, true, false));
        assert!(!actor_blocks_player(67, 0, true, true));
        assert!(!actor_blocks_player(26, 0, false, false));
    }

    #[test]
    fn c1a1a_claws_combine_post_armour_push_and_heading() {
        let swing = |event, damage, duck| {
            super::zombie_knock(
                [-1938, -288, 2],
                [-1998, if duck { -270 } else { -252 }, 2],
                duck,
                [-4096, 0],
                event,
                damage,
            )
        };
        assert_eq!(swing(1, 20, false), [-5, 1, -5]);
        assert_eq!(swing(2, 20, false), [-5, 1, 5]);
        assert_eq!(swing(3, 40, false), [-5, 2, 0]);
        assert_eq!(swing(1, 4, false), [-1, 0, -5]);
        assert_eq!(swing(3, 8, false), [3, 0, 0]);
        assert_eq!(swing(2, 20, true), [-10, -1, 5]);
        // A sidestepping player still gets the zombie's own lateral blow.
        assert_eq!(
            super::zombie_knock(
                [-1938, -288, 2],
                [-1994, -252, -30],
                false,
                [-4096, 0],
                1,
                20
            ),
            [-4, 1, -7],
        );
    }

    #[test]
    fn c1a1c_bite_traces_the_player_again_after_the_windup() {
        let from = [-750, -3008, 854];
        let to = [-820, -3008, 854];
        let player = |x, y, z, half, limit| {
            super::head_hull_contact(
                from,
                to,
                [x - 16, y - half, z - 16],
                [x + 16, y + half, z + 16],
                limit,
            )
        };
        let retreat = player(-841, -3004, 858, 36, 4096).unwrap();
        assert!(player(-841, -3004, 858, 36, retreat).is_none());
        assert!(player(-854, -3004, 858, 36, 4096).is_none());
        assert!(player(-810, -3004, 887, 36, 4096).is_none());
        assert!(player(-810, -3056, 854, 36, 4096).is_some());
        assert!(player(-810, -3056, 854, 18, 4096).is_none());
        assert!(player(-690, -3004, 854, 36, 4096).is_none());
        // A headcrab between the squid and Gordon takes the hit.
        assert!(super::head_hull_contact(
            from,
            to,
            [-807, -3040, 842],
            [-783, -3016, 866],
            retreat
        )
        .is_some());
    }

    /// The search the game runs: the first offset whose point `is_clear`, with how many
    /// points were tested.
    fn first_clear(
        pos: [i32; 3],
        reach: RecoveryReach,
        mut is_clear: impl FnMut([i32; 3]) -> bool,
    ) -> (Option<[i32; 3]>, usize) {
        let mut tested = 0;
        let mut index = 0;
        while let Some(offset) = recovery_offset(index, reach) {
            let point = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
            tested += 1;
            if is_clear(point) {
                return (Some(point), tested);
            }
            index += 1;
        }
        (None, tested)
    }

    /// Hull origins below `top` on y, inside the slab footprint, are solid.
    fn slab_solid(p: [i32; 3], top: i32) -> bool {
        p[1] < top && (-40..=40).contains(&p[0]) && (-40..=40).contains(&p[2])
    }

    #[test]
    fn local_reach_is_the_engine_contact_table() {
        let all: Vec<_> = (0..)
            .map_while(|index| recovery_offset(index, RecoveryReach::Local))
            .collect();
        assert_eq!(all, CONTACT_RECOVERY_OFFSETS);
    }

    #[test]
    fn wide_reach_lifts_a_hull_sunk_five_units_into_a_slab() {
        let top = -170;
        let stuck = [0, top - 5, 0];
        let (out, tested) = first_clear(stuck, RecoveryReach::Wide, |p| !slab_solid(p, top));
        assert_eq!(out, Some([0, top, 0]));
        // 14 local offsets, rings 3 and 4 offer nothing clear, ring 5 finds the lift first.
        assert_eq!(tested, 14 + 2 * 18 + 1);
        let (local, _) = first_clear(stuck, RecoveryReach::Local, |p| !slab_solid(p, top));
        assert_eq!(
            local, None,
            "the contact table alone leaves the hull buried"
        );
    }

    #[test]
    fn wide_reach_prefers_the_axis_over_a_diagonal_of_the_same_ring() {
        let (out, _) = first_clear([0; 3], RecoveryReach::Wide, |p| {
            p == [4, 4, 0] || p == [0, 4, 0]
        });
        assert_eq!(out, Some([0, 4, 0]));
    }

    #[test]
    fn wide_reach_is_bounded_and_gives_up_past_its_radius() {
        let deep = [0, -200, 0];
        // Only a point 19 units above the stuck origin is clear.
        let (out, tested) = first_clear(deep, RecoveryReach::Wide, |p| {
            p[1] > deep[1] + WIDE_RECOVERY_RADIUS_MAX
        });
        assert_eq!(out, None);
        let rings = (WIDE_RECOVERY_RADIUS_MAX - WIDE_RECOVERY_RADIUS_MIN + 1) as usize;
        assert_eq!(tested, 14 + rings * 18);
    }

    #[test]
    fn wide_offsets_are_distinct_and_never_repeat_a_local_one() {
        let mut seen: Vec<_> = (0..)
            .map_while(|index| recovery_offset(index, RecoveryReach::Wide))
            .collect();
        let total = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), total);
        // Every wide offset is at least WIDE_RECOVERY_RADIUS_MIN away along some axis.
        for offset in seen
            .iter()
            .filter(|o| !CONTACT_RECOVERY_OFFSETS.contains(o))
        {
            let reach = offset
                .iter()
                .map(|c| c.abs())
                .max()
                .expect("an offset has three components");
            assert!((WIDE_RECOVERY_RADIUS_MIN..=WIDE_RECOVERY_RADIUS_MAX).contains(&reach));
        }
    }

    #[test]
    fn sitting_scientists_and_hev_suits_drop_to_authored_supports() {
        assert_eq!(
            prop_spawn_floor_mode(25, false),
            SPAWN_FLOOR_AUTHORED,
            "the cooker preserves CSittingScientist short-hull support"
        );
        assert_eq!(prop_spawn_floor_mode(4, true), SPAWN_FLOOR_DEEP);
        assert_eq!(prop_spawn_floor_mode(3, true), SPAWN_FLOOR_DEEP);
        assert_eq!(prop_spawn_floor_mode(11, false), SPAWN_FLOOR_AUTHORED);
        assert_eq!(prop_spawn_floor_mode(12, false), SPAWN_FLOOR_AUTHORED);
    }

    #[test]
    fn holograms_and_dispenser_cans_bypass_the_solid_world_occlusion_optimization() {
        assert!(!prop_uses_occlusion_probe(56));
        assert!(!prop_uses_occlusion_probe(75));
        assert!(!prop_uses_occlusion_probe(12));
        assert!(prop_uses_occlusion_probe(0));
        assert!(prop_uses_occlusion_probe(1));
    }
}
