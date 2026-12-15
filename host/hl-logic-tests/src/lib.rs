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

/// Each rewritten 64-bit site against the former wide form, verbatim.
#[cfg(test)]
mod sweep_oracles;

#[path = "../../../game/src/monster_damage.rs"]
pub mod monster_damage;
#[path = "../../../game/src/pose_variants.rs"]
pub mod pose_variants;
#[path = "../../../game/src/squid_meal.rs"]
pub mod squid_meal;

#[path = "../../../game/src/sched_core.rs"]
pub mod sched_core;
