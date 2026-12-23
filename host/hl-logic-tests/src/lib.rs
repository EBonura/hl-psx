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
#[path = "../../../game/src/decal_light.rs"]
pub mod decal_light;
#[path = "../../../game/src/dlight.rs"]
pub mod dlight;
#[path = "../../../game/src/glow_blur.rs"]
pub mod glow_blur;
pub use combat_defs::{N_AMMO, N_WEAPONS};
#[path = "../../../game/src/air_navigation.rs"]
pub mod air_navigation;
#[path = "../../../game/src/autoaim.rs"]
pub mod autoaim;
#[path = "../../../game/src/env_sound_audio.rs"]
pub mod env_sound_audio;
#[path = "../../../game/src/gonarch.rs"]
pub mod gonarch;
#[path = "../../../game/src/hecu_grenades.rs"]
pub mod hecu_grenades;
#[path = "../../../game/src/leech.rs"]
pub mod leech;
#[cfg(test)]
#[path = "../../../game/logic_budget.rs"]
mod logic_budget;
#[path = "../../../game/src/monsterjump.rs"]
pub mod monsterjump;
#[path = "../../../game/src/player_rules.rs"]
pub mod player_rules;
#[path = "../../../game/src/proj_logic.rs"]
pub mod proj_logic;
#[path = "../../../game/src/prop_pool.rs"]
pub mod prop_pool;
#[path = "../../../game/src/quad_bounds.rs"]
pub mod quad_bounds;
#[path = "../../../game/src/roach.rs"]
pub mod roach;
#[path = "../../../game/src/senses.rs"]
pub mod senses;
#[path = "../../../game/src/talk_lines.rs"]
pub mod talk_lines;
#[path = "../../../game/src/tentacle.rs"]
pub mod tentacle;
#[path = "../../../game/src/throwable.rs"]
pub mod throwable;
#[path = "../../../game/src/title_channels.rs"]
pub mod title_channels;
#[path = "../../../game/src/trigger_rules.rs"]
pub mod trigger_rules;
#[path = "../../../game/src/weapon_store.rs"]
pub mod weapon_store;
#[cfg(test)]
mod weapon_store_tests;
#[path = "../../../game/src/weaponbox.rs"]
pub mod weaponbox;

#[path = "../../../game/src/pan.rs"]
pub mod pan;
#[path = "../../../game/src/sfx.rs"]
pub mod sfx;

#[path = "../../../game/src/save.rs"]
pub mod save;

#[path = "../../../game/src/brightness.rs"]
pub mod brightness;
#[path = "../../../game/src/options_record.rs"]
pub mod options_record;

#[path = "../../../game/src/map_catalog.rs"]
pub mod map_catalog;

#[path = "../../../game/src/segments.rs"]
pub mod segments;

#[path = "../../../game/src/ground_logic.rs"]
pub mod ground_logic;

#[path = "../../../game/src/pushable_water.rs"]
pub mod pushable_water;

#[path = "../../../game/src/impact.rs"]
pub mod impact;
#[path = "../../../game/src/logic_state.rs"]
pub mod logic_state;
#[path = "../../../game/src/projectile_state.rs"]
mod projectile_state;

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

#[cfg(test)]
#[path = "../../../game/src/tram_packets.rs"]
pub mod tram_packets;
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
#[path = "../../../game/src/own_think.rs"]
pub mod own_think;
#[path = "../../../game/src/pose_variants.rs"]
pub mod pose_variants;
#[path = "../../../game/src/squid_meal.rs"]
pub mod squid_meal;

#[path = "../../../game/src/sched_core.rs"]
pub mod sched_core;

// The cooked-map reader and the trace code, so melee and other world traces
// can be tested against a real cooked room.
#[path = "../../../game/src/map.rs"]
pub mod map;
#[path = "../../../game/src/phys.rs"]
pub mod phys;
#[path = "../../../game/src/studio_ray.rs"]
pub mod studio_ray;
#[path = "../../../shared/tram_cells.rs"]
pub mod tram_cells;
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
    ((row[0] as i32 * e[0]) + (row[1] as i32 * e[1]) + (row[2] as i32 * e[2]))
        >> map::PLANE_NORMAL_FRAC_BITS
}
/// The game's entity cap (room_budget::MAX_ENTS, generated by the build).
pub const MAX_ENTS: usize = 178;

/// Stand-in for the game's lookup of where a brush is now (`sfx.rs` asks it for a move loop;
/// no test here keys one).
pub unsafe fn brush_sound_at(_ei: usize) -> [i32; 3] {
    [0; 3]
}
#[cfg(test)]
mod bullet_trace_tests;
#[cfg(test)]
mod keypad_order_tests;
#[cfg(test)]
mod map_decode_tests;
#[cfg(test)]
mod melee_trace_tests;
#[cfg(test)]
mod opening_supplies;
#[cfg(test)]
mod swim_tests;

#[test]
fn c1a1_pause_at_ladder_base_then_back_away() {
    use crate::phys::Player;
    let Some(m) = opening_supplies::room(12) else {
        return;
    };
    // c1a1, brush *105. The normal journey pauses here before climbing.
    let ladder = (0..m.n_ents)
        .map(|i| m.entity(i))
        .find(|e| e.kind == 4 && e.center == [871, 329, 1947])
        .unwrap();
    let step = |p: &mut Player, fwd, jump| {
        p.update_climb(m, &[], fwd, 0, jump, 2048, 0, ladder.center, ladder.mv);
    };
    // PM_LadderMove treats each non-zero axis as a button. Even a light
    // horizontal input takes the full 200 u/s while climbing diagonally.
    for strafe in [1, 127] {
        let mut p = Player::new([880, -112, 1962]);
        p.update_climb(
            m,
            &[],
            127,
            strafe,
            false,
            2048,
            0,
            ladder.center,
            ladder.mv,
        );
        assert_eq!(p.pos, [870, -102, 1962]);
        p.update_climb(m, &[], 0, -strafe, false, 2048, 0, ladder.center, ladder.mv);
        assert_eq!(p.pos, [880, -102, 1962]);
    }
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
        assert!(!ladder_logic::touches_attached(
            p.pos,
            ladder.center,
            ladder.mv
        ));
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
    let Some(m) = opening_supplies::room(16) else {
        return;
    };
    let find = |model| {
        (0..m.n_ents)
            .find(|&i| m.entity(i).submodel == model)
            .unwrap()
    };
    // Each ladder meets a solid func_wall above an empty world leaf.
    for (base, ladder, x, up, z) in [(9, 14, 1498, 52, -426), (3, 6, 1150, -188, -313)] {
        let id = find(base);
        let floor = m.entity(id);
        let ladder = m.entity(find(ladder));
        assert_eq!((floor.kind, ladder.kind), (0, 4));
        let movers = [Mover {
            head: floor.head,
            head0: floor.head0 as i32,
            off: [0; 3],
            center: floor.center,
            radius: floor.radius,
            id: id as i16,
            cells: 0,
            rc: 4096,
            rs: 0,
        }
        .placed()];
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

/// The c1a1c lift landing where a cold chain with the crab bite's push stopped (x 776, floor -2700,
/// z -1264, facing west). A bite's impulse is at most 2.5 units a tick away from the crab and mostly
/// upward from a floor crab; on the ground the walk drops the vertical part, so neither one bite a
/// tick nor three hold the walk on the strip west of x 776.
#[test]
fn bite_impulses_do_not_hold_the_walk_on_the_c1a1c_landing() {
    use crate::phys::Player;
    let Some(m) = opening_supplies::room(15) else {
        return;
    };
    let run = |impulse: [i32; 3], every: usize| {
        let mut p = Player::new([794, -2696, -1264]);
        for _ in 0..8 {
            p.update(m, &[], 0, 0, false, 0, 3073, 0, player_rules::WALK_Q6);
        }
        assert!(p.on_ground);
        assert_eq!(p.pos[1], -2700);
        let mut ticks = 0;
        while p.pos[0] > 700 && ticks < 60 {
            if ticks % every == 0 {
                p.add_actor_impulse(impulse);
            }
            p.update(m, &[], 127, 0, false, 0, 3073, 0, player_rules::WALK_Q6);
            ticks += 1;
        }
        (ticks, p.pos)
    };
    let (free, free_pos) = run([0; 3], 1);
    assert!(free < 12 && free_pos[0] <= 700, "{free} {free_pos:?}");
    for (impulse, every) in [
        ([160, 0, 0], 1),
        ([60, 150, 0], 1),
        ([180, 450, 0], 1),
        ([480, 500, 0], 3),
    ] {
        let (ticks, pos) = run(impulse, every);
        assert!(
            ticks <= free + 4 && pos[0] <= 700,
            "{impulse:?} {ticks} {pos:?}"
        );
    }
}

/// The controller prompt bindings and the baked tile sheet, from the game itself.
#[path = "../../../game/src/pad_prompt.rs"]
pub mod pad_prompt;

#[cfg(test)]
mod pad_prompt_tests {
    use super::pad_prompt::{self, buttons, sticks, Bound};
    use hl_format::pad::{self, Action};

    /// A pixel of a module tile (four a word, the leftmost in the low bits).
    fn tile_pixel(tile: &[[u16; 3]; 12], x: usize, y: usize) -> u16 {
        (tile[y][x / 4] >> ((x % 4) * 4)) & 15
    }

    /// A pixel of a baked cell pair: sixteen by sixteen.
    fn cell_pixel(cell: &[u16; pad_prompt::CELL_WORDS], x: usize, y: usize) -> u16 {
        (cell[y * 4 + x / 4] >> ((x % 4) * 4)) & 15
    }

    #[test]
    fn the_hazard_course_cells_are_the_module_s_ink_tiles_of_the_bindings() {
        let expected: [(Action, [[u16; 3]; 12]); pad::ACTIONS] = [
            (
                Action::Use,
                buttons::Button::from_mask(pad_prompt::USE)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Jump,
                buttons::Button::from_mask(pad_prompt::JUMP)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Duck,
                buttons::Button::from_mask(pad_prompt::DUCK)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Reload,
                buttons::Button::from_mask(pad_prompt::RELOAD)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Attack,
                buttons::Button::from_mask(pad_prompt::ATTACK)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Attack2,
                buttons::Button::from_mask(pad_prompt::ATTACK2)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Flashlight,
                buttons::Button::from_mask(pad_prompt::FLASHLIGHT)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Forward,
                buttons::Button::from_mask(pad_prompt::MOVE_UP)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::Back,
                buttons::Button::from_mask(pad_prompt::MOVE_DOWN)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::MoveLeft,
                buttons::Button::from_mask(pad_prompt::MOVE_LEFT)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::MoveRight,
                buttons::Button::from_mask(pad_prompt::MOVE_RIGHT)
                    .unwrap()
                    .px12(buttons::Style::Ink),
            ),
            (
                Action::MoveStick,
                pad_prompt::MOVE.px12(buttons::Style::Ink),
            ),
            (
                Action::LookStick,
                pad_prompt::LOOK.px12(buttons::Style::Ink),
            ),
        ];
        for (i, (action, tile)) in expected.iter().enumerate() {
            assert_eq!(*action as usize, i);
            let cell = &pad_prompt::CELLS[i];
            for y in 0..16 {
                for x in 0..16 {
                    let (tx, ty) = (x as isize - 2, y as isize - 2);
                    let want = if (0..12).contains(&tx) && (0..12).contains(&ty) {
                        tile_pixel(tile, tx as usize, ty as usize)
                    } else {
                        0
                    };
                    assert_eq!(cell_pixel(cell, x, y), want, "{action:?} at {x},{y}");
                    // The ink style at this size is clear or full coverage: the one palette
                    // entry the game sets for it is the whole style.
                    assert!(want == 0 || want == pad_prompt::INK_INDEX);
                }
            }
        }
        // The click of a stick is a button; tilting it is the stick's own tile.
        assert_eq!(
            pad_prompt::bound(Action::Flashlight),
            Bound::Button(psx_pad::button::L3)
        );
        assert_eq!(
            pad_prompt::bound(Action::MoveStick),
            Bound::Stick(sticks::Stick::Left)
        );
        assert_eq!(
            pad_prompt::bound(Action::LookStick),
            Bound::Stick(sticks::Stick::Right)
        );
        assert_ne!(
            sticks::Stick::Left.px12(buttons::Style::Ink),
            buttons::Button::L3.px12(buttons::Style::Ink)
        );
        // Each action's two characters are two neighbouring cells of one atlas row.
        for i in 0..pad::ACTIONS {
            let [a, b] = pad::ACTION_CELLS[i];
            let (col, row) = pad::action_cell(i);
            assert_eq!(((a - 32) as usize % 12, (a - 32) as usize / 12), (col, row));
            assert_eq!(
                ((b - 32) as usize % 12, (b - 32) as usize / 12),
                (col + 1, row)
            );
            assert!(!a.is_ascii_alphabetic() && !b.is_ascii_alphabetic());
        }
    }

    #[test]
    fn every_prompt_literal_shows_the_button_the_game_reads() {
        assert!(pad_prompt::LITERALS.len() >= 21);
        for &(byte, mask) in pad_prompt::LITERALS {
            assert_eq!(byte, pad_prompt::glyph(mask));
            assert_eq!(
                pad_prompt::button_of(byte),
                buttons::Button::from_mask(mask)
            );
            assert_eq!(pad_prompt::button_of(byte).unwrap().mask(), mask);
            // Its place on the cooked sheet: after the two sticks, in pad bit order.
            assert_eq!(
                pad_prompt::slot_of(byte),
                Some(2 + mask.trailing_zeros() as u8)
            );
        }
        for &(byte, stick) in pad_prompt::STICK_LITERALS {
            assert_eq!(byte, pad_prompt::stick_glyph(stick));
            assert_eq!(pad_prompt::slot_of(byte), Some(stick as u8));
            assert!(
                pad_prompt::button_of(byte).is_none(),
                "a stick is not a button"
            );
        }
        assert_eq!(pad_prompt::STICK_LITERALS.len(), 2);
        assert_eq!(
            pad_prompt::stick_glyph(sticks::Stick::Left),
            pad::STICK_FIRST
        );
        assert_eq!(
            pad_prompt::stick_glyph(sticks::Stick::Right),
            pad::STICK_FIRST + 1
        );
        // Module order is the pad's bit order.
        assert_eq!(buttons::Button::Cross.mask(), psx_pad::button::CROSS);
        assert_eq!(buttons::Button::Select.mask(), psx_pad::button::SELECT);
        assert_eq!(buttons::Button::Square.mask(), psx_pad::button::SQUARE);
        // Printable text is never taken for a prompt, and every prompt byte has a tile.
        for byte in 0x20..=0x7eu8 {
            assert!(pad_prompt::slot_of(byte).is_none());
        }
        assert_eq!(
            (0..=255u8)
                .filter(|b| pad_prompt::slot_of(*b).is_some())
                .count(),
            pad::SHEET_TILES
        );
        // A line is measured as it is drawn: 14 a tile, the cell for a character.
        assert_eq!(pad_prompt::width("\x1d goes back", 5), 14 + 10 * 5);
        assert!(pad_prompt::all_shown(
            "\x0e\x0f\x10\x14\x16\x17\x15\x1d\x1e\x1f ok"
        ));
        assert!(!pad_prompt::all_shown("\x0d no"), "not a prompt byte");
    }
}

#[cfg(test)]
#[path = "../../../game/src/pvs_compile.rs"]
mod pvs_compile;
#[cfg(test)]
mod pvs_heads;

#[test]
fn c1a0c_fallen_pipes_clear_with_a_standing_jump() {
    use crate::phys::Player;
    let Some(m) = opening_supplies::room(9) else {
        return;
    };
    // At the crossing the two diagonal brushes meet at a sharp angle.
    // The reference rises 44.7 units and lands on the high side of the
    // slope. Losing a unit in each bump sends Gordon onto the low shelf.
    for z in [639, 640] {
        for yaw in [1018, 1024] {
            let mut p = Player::new([572, -324, z]);
            p.on_ground = true;
            let mut apex = p.pos[1];
            let mut landed = false;
            for tick in 0..32 {
                p.update(
                    m,
                    &[],
                    -127,
                    0,
                    tick == 0,
                    0,
                    yaw,
                    0,
                    crate::player_rules::WALK_Q6,
                );
                if !landed {
                    apex = apex.max(p.pos[1]);
                    if p.on_ground {
                        assert_eq!(apex, -279, "z={z} yaw={yaw}");
                        assert!(p.pos[1] > -288, "landed on lower shelf at {:?}", p.pos);
                        landed = true;
                    }
                }
            }
            assert!(landed && p.pos[0] < 292, "jump stalled at {:?}", p.pos);
        }
    }
}

#[test]
fn a_beam_between_standing_and_duck_height_passes_over_a_ducking_player() {
    use psx_goldsrc::hitbox_logic::ray_aabb_fraction_q12;
    let hits = |half_height, beam_height| {
        let (mins, maxs) = trigger_rules::player_bounds([0, half_height, 0], half_height);
        ray_aabb_fraction_q12([-64, beam_height, 0], [64, beam_height, 0], mins, maxs).is_some()
    };
    assert!(hits(36, 48));
    assert!(!hits(18, 48));
    assert!(hits(18, 35));
    assert!(!hits(18, -1));
    assert!(!hits(36, -1));
}

#[test]
fn cascade_has_a_visible_dry_surface_and_the_canals_are_still_wet() {
    // The c1a0e Xen visit stands on brush *66 with feet inside its
    // translucent slab. Only its contents are empty, not its geometry.
    for (room, model, wet) in [(11, 66, false), (15, 73, true), (18, 54, true)] {
        let Some(m) = opening_supplies::room(room) else {
            return;
        };
        let brush = (0..m.n_ents)
            .map(|i| m.entity(i))
            .find(|e| e.submodel == model)
            .expect("missing water surface");
        assert!(brush.water_surface());
        assert_eq!(brush.swimmable(), wet);
        if !wet {
            for (i, point) in [-2191, 2833, -3516].into_iter().enumerate() {
                assert!((brush.center[i] - point).abs() <= brush.mv[i]);
            }
        }
    }
}
