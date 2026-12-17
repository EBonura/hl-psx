// SPDX-License-Identifier: GPL-2.0-or-later
//! Host runner for the pure-logic modules of the PlayStation crate.
//!
//! `game/` is `no_std` + `no_main` and only links for `mipsel-sony-psx`, so its
//! `#[cfg(test)] mod tests` blocks could never run: several modules carried
//! tests that nothing executed. This crate includes those modules by path and
//! runs them on the host, which is the only place a `cargo test` can happen.
//!
//! Only modules whose logic is arithmetic and layout -- no GPU, GTE, SPU or CD
//! -- can be included. Anything hardware-facing must be `cfg`-gated inside the
//! module itself, as `save` gates its card transport on `target_arch = "mips"`.
//!
//! Run with `cargo test --manifest-path host/hl-logic-tests/Cargo.toml`.
//!
//! Modules shared with the other GoldSrc port (pickup, ladder, pushable,
//! visibility, hitbox, ordering, semantic input and the core ground rules)
//! live in `psx-goldsrc` and are tested there.

// The game marks cold and per-tick logic `#[optimize(size)]`; the included
// modules carry the attribute, which the host build accepts on this nightly.
#![feature(optimize_attribute)]
extern crate alloc;

/// The actor roster and arsenal tables, included from the game itself so the
/// modules below see the real arsenal dimensions and the parity audit reads the
/// real numbers.
#[path = "../../../game/src/combat_defs.rs"]
pub mod combat_defs;
#[path = "../../../game/src/glow_blur.rs"]
pub mod glow_blur;
#[path = "../../../game/src/decal_light.rs"]
pub mod decal_light;
#[path = "../../../game/src/dlight.rs"]
pub mod dlight;
pub use combat_defs::{N_AMMO, N_WEAPONS};
#[path = "../../../game/src/air_navigation.rs"]
pub mod air_navigation;
#[path = "../../../game/src/autoaim.rs"]
pub mod autoaim;
#[path = "../../../game/src/talk_lines.rs"]
pub mod talk_lines;
#[path = "../../../game/src/monsterjump.rs"]
pub mod monsterjump;
#[path = "../../../game/src/env_sound_audio.rs"]
pub mod env_sound_audio;
#[path = "../../../game/src/gonarch.rs"]
pub mod gonarch;
#[path = "../../../game/src/hecu_grenades.rs"]
pub mod hecu_grenades;
#[path = "../../../game/src/prop_pool.rs"]
pub mod prop_pool;
#[path = "../../../game/src/leech.rs"]
pub mod leech;
#[path = "../../../game/src/player_rules.rs"]
pub mod player_rules;
#[path = "../../../game/src/proj_logic.rs"]
pub mod proj_logic;
#[path = "../../../game/src/roach.rs"]
pub mod roach;
#[path = "../../../game/src/senses.rs"]
pub mod senses;
#[path = "../../../game/src/tentacle.rs"]
pub mod tentacle;
#[path = "../../../game/src/throwable.rs"]
pub mod throwable;
#[path = "../../../game/src/trigger_rules.rs"]
pub mod trigger_rules;
#[path = "../../../game/src/weaponbox.rs"]
pub mod weaponbox;

#[path = "../../../game/src/sfx.rs"]
pub mod sfx;

#[path = "../../../game/src/save.rs"]
pub mod save;

#[path = "../../../game/src/options_record.rs"]
pub mod options_record;
#[path = "../../../game/src/brightness.rs"]
pub mod brightness;

#[path = "../../../game/src/map_catalog.rs"]
pub mod map_catalog;

#[path = "../../../game/src/segments.rs"]
pub mod segments;

#[path = "../../../game/src/ground_logic.rs"]
pub mod ground_logic;

#[path = "../../../game/src/pushable_water.rs"]
pub mod pushable_water;

#[path = "../../../game/src/logic_state.rs"]
pub mod logic_state;
#[path = "../../../game/src/mapsnap_port.rs"]
mod mapsnap_port;

#[path = "../../../game/src/gman_damage.rs"]
pub mod gman_damage;
#[path = "../../../game/src/scientist_logic.rs"]
pub mod scientist_logic;

#[path = "../../../game/src/tram_logic.rs"]
pub mod tram_logic;

#[path = "../../../game/src/tram_follower.rs"]
pub mod tram_follower;

#[path = "../../../game/src/render.rs"]
pub mod render;

#[path = "../../../game/src/beverage.rs"]
pub mod beverage;

#[cfg(test)]
mod parity;
#[path = "../../../game/src/setpiece_logic.rs"]
pub mod setpiece_logic;

#[path = "../../../game/src/door_transition.rs"]
pub mod door_transition;
#[path = "../../../game/src/env_blood.rs"]
pub mod env_blood;
#[path = "../../../game/src/env_bubbles.rs"]
pub mod env_bubbles;
#[path = "../../../game/src/env_funnel.rs"]
pub mod env_funnel;
#[path = "../../../game/src/env_sound.rs"]
pub mod env_sound;

#[path = "../../../game/src/turret_aim.rs"]
pub mod turret_aim;

#[path = "../../../game/src/sentry_wake.rs"]
pub mod sentry_wake;

#[path = "../../../game/src/hev.rs"]
pub mod hev;
#[path = "../../../game/src/packet_probe.rs"]
pub mod packet_probe;

/// Each rewritten 64-bit site against the former wide form, verbatim.
#[cfg(test)]
mod sweep_oracles;

#[path = "../../../game/src/monster_damage.rs"]
pub mod monster_damage;
#[path = "../../../game/src/pose_variants.rs"]
pub mod pose_variants;
#[path = "../../../game/src/squid_meal.rs"]
pub mod squid_meal;
#[path = "../../../game/src/own_think.rs"]
pub mod own_think;

#[path = "../../../game/src/sched_core.rs"]
pub mod sched_core;

// The cooked-map reader and the trace code, so melee and other world traces
// can be tested against a real cooked room.
#[path = "../../../game/src/map.rs"]
pub mod map;
#[path = "../../../game/src/phys.rs"]
pub mod phys;
/// map.rs only takes the cold-start brightness curve from the settings module
/// (which needs the GPU crate); the host uses the curve at its default.
pub mod settings {
    pub fn bright_cold(v: u8) -> u8 {
        v
    }
}
use psx_goldsrc::{ladder_logic, pushable};
/// main.rs's plane test, which map.rs reaches as `super::dot_plane`.
#[inline(always)]
fn dot_plane(row: [i16; 3], e: [i32; 3]) -> i32 {
    ((row[0] as i32 * e[0]) + (row[1] as i32 * e[1]) + (row[2] as i32 * e[2])) >> map::PLANE_NORMAL_FRAC_BITS
}
/// The game's entity cap (room_budget::MAX_ENTS, generated by the build).
pub const MAX_ENTS: usize = 178;
#[cfg(test)]
mod melee_trace_tests;
#[cfg(test)]
mod opening_supplies;

#[test]
fn c1a1_pause_at_ladder_base_then_back_away() {
    use crate::phys::Player;
    let Some(m) = opening_supplies::room(12) else { return };
    // c1a1, brush *105. The normal journey pauses here before climbing.
    let ladder = (0..m.n_ents)
        .map(|i| m.entity(i))
        .find(|e| e.kind == 4 && e.center == [871, 329, 1947])
        .unwrap();
    let step = |p: &mut Player, fwd, jump| {
        p.update_climb(m, &[], fwd, 0, jump, 2048, 0, ladder.center, ladder.mv);
    };
    for crouch in [false, true] {
        let mut p = Player::new([880, -112, 1962]);
        p.on_ground = true;
        p.set_crouch(m, &[], crouch);
        let start = p.pos;
        for _ in 0..8 {
            step(&mut p, 0, false);
        }
        assert_eq!(p.pos, start);
        step(&mut p, -127, false);
        assert_eq!(p.pos, [880, start[1], 1972]);
        assert!(!ladder_logic::touches_attached(p.pos, ladder.center, ladder.mv));
    }
    let mut p = Player::new([880, -112, 1962]);
    step(&mut p, 127, false);
    assert_eq!(p.pos, [880, -102, 1962]);
    step(&mut p, -127, false);
    assert_eq!(p.pos, [880, -112, 1962]);
    step(&mut p, 0, true);
    assert_eq!(p.pos, [880, -112, 1976]);
}

#[test]
fn c1a1d_ladder_brush_floors_never_grant_the_world_step() {
    use crate::phys::{Mover, Player};
    let Some(m) = opening_supplies::room(16) else { return };
    let find = |model| (0..m.n_ents).find(|&i| m.entity(i).submodel == model).unwrap();
    // Each ladder meets a solid func_wall above an empty world leaf.
    for (base, ladder, x, up, z) in [(9, 14, 1498, 52, -426), (3, 6, 1150, -188, -313)] {
        let id = find(base);
        let floor = m.entity(id);
        let ladder = m.entity(find(ladder));
        assert_eq!((floor.kind, ladder.kind), (0, 4));
        let movers = [Mover {
            head: floor.head,
            head0: floor.head0,
            off: [0; 3],
            center: floor.center,
            radius: psx_math::int32::isqrt_i32(floor.r2),
            id: id as i32,
            rc: 4096,
            rs: 0,
        }];
        let step = |p: &mut Player, fwd, jump| {
            p.update_climb(m, &movers, fwd, 0, jump, 2048, 0, ladder.center, ladder.mv);
        };
        for (pause, fwd, jump, delta) in [
            (8, -127, false, [0, 0]),
            (8, 127, false, [10, 0]),
            (8, 0, true, [0, 14]),
            (0, -127, false, [0, 0]),
        ] {
            let mut p = Player::new([x, up + 8, z + 4]);
            for _ in 0..8 {
                p.update(m, &movers, 0, 0, false, 0, 2048, 0, player_rules::WALK_Q6);
            }
            assert!(!ladder_logic::touches(p.pos, ladder.center, ladder.mv));
            p.update(m, &movers, 57, 0, false, 0, 2048, 0, player_rules::WALK_Q6);
            assert_eq!(p.pos, [x, up, z]);
            assert!(p.on_ground && p.ground_mover == id as i16);
            assert!(ladder_logic::touches(p.pos, ladder.center, ladder.mv));
            for _ in 0..pause {
                step(&mut p, 0, false);
            }
            step(&mut p, fwd, jump);
            assert_eq!(p.pos, [x, up + delta[0], z + delta[1]]);
        }
    }
}

#[cfg(test)]
#[path = "../../../game/src/tex_slot.rs"]
mod tex_slot;

#[path = "../../../game/src/radio_order.rs"]
mod radio_order;
