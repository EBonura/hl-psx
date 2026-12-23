// SPDX-License-Identifier: GPL-2.0-or-later
//! The opening's supplies as cooked, against the original maps' entity lumps:
//! every health kit, battery, suit, charger, soda machine, pistol, clip and
//! grenade from c1a0 to c1a1c. Needs the cook output (data/rooms); a
//! source-only checkout skips.

use crate::map::{self, Map};
use std::path::PathBuf;

pub(super) fn room(index: usize) -> Option<&'static Map> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(format!("data/rooms/room_{}.psxc", 2 * index));
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!(
            "supplies: {} not found, skipping (source-only checkout)",
            path.display()
        );
        return None;
    };
    let words: Vec<u32> = bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect();
    let words: &'static [u32] = Box::leak(words.into_boxed_slice());
    let data: &'static [u8] =
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) };
    Some(Box::leak(Box::new(Map::load(data))))
}

/// Cooked prop types (hl-bsp's prop table) that are supplies.
fn supply(ty: u16) -> Option<&'static str> {
    Some(match ty & 0x3fff {
        3 => "suit",
        4 => "battery",
        26 => "crowbar",
        27 => "glock",
        36 => "handgrenade",
        40 => "9mm clip",
        48 => "healthkit",
        75 => "soda",
        _ => return None,
    })
}

const OPENING: [(&str, usize); 11] = [
    ("c1a0", 6),
    ("c1a0a", 7),
    ("c1a0b", 8),
    ("c1a0c", 9),
    ("c1a0d", 10),
    ("c1a0e", 11),
    ("c1a1", 12),
    ("c1a1a", 13),
    ("c1a1b", 14),
    ("c1a1c", 15),
    ("c1a1f", 17),
];

#[test]
#[ignore = "audit listing: cargo test opening_supplies -- --ignored --nocapture"]
fn list_opening_supplies() {
    for (name, index) in OPENING {
        let Some(m) = room(index) else { return };
        for i in 0..m.n_props {
            let (ty, pos, _, _) = m.prop(i);
            if let Some(s) = supply(ty) {
                let dormant = if ty & 0x4000 != 0 { " (dormant)" } else { "" };
                println!(
                    "{name} prop {i}: {s}{dormant} at {} {} {}",
                    pos[0], pos[1], pos[2]
                );
            }
        }
        for i in 0..m.n_ents {
            let e = m.entity(i);
            if e.kind == 9 {
                println!(
                    "{name} pushable ent {i}: kind {} submodel *{} centre {:?}",
                    e.kind, e.submodel, e.center
                );
            }
        }
        for i in 0..m.n_logic {
            let l = m.logic(i);
            let k = match l.kind {
                map::LOGIC_HEALTH_CHARGER => "health charger",
                map::LOGIC_HEV_CHARGER => "suit charger",
                map::LOGIC_ENV_BEVERAGE => "soda machine",
                map::LOGIC_ITEM_SUIT => "suit (logic)",
                map::LOGIC_ITEM_BATTERY => "battery (logic)",
                _ => continue,
            };
            println!(
                "{name} logic {i}: {k} brush {} arg0 {} arg1 {} at {:?}..{:?} origin {:?}",
                l.brush, l.arg0, l.arg1, l.mins, l.maxs, l.origin
            );
        }
    }
}

#[test]
#[ignore = "audit listing: cargo test list_computer_breakables -- --ignored --nocapture"]
fn list_computer_breakables() {
    for (name, index) in OPENING {
        let Some(m) = room(index) else { return };
        for i in 0..m.n_logic {
            let l = m.logic(i);
            if l.kind == crate::map::LOGIC_FUNC_BREAKABLE && l.arg1 == 6 {
                println!(
                    "{name} logic {i}: brush {} flags {:#x} health {} origin {:?} mins {:?} maxs {:?}",
                    l.brush, l.spawnflags, l.arg0, l.origin, l.mins, l.maxs
                );
            }
        }
    }
}

#[test]
#[ignore = "audit listing: cargo test list_fixed_loops -- --ignored --nocapture"]
fn list_fixed_loops() {
    for (name, index) in OPENING {
        let Some(m) = room(index) else { return };
        for i in 0..m.n_logic {
            let l = m.logic(i);
            let class = match l.kind {
                crate::map::LOGIC_FUNC_DOOR => "door",
                crate::map::LOGIC_FUNC_ROTATING => "rotating",
                _ => continue,
            };
            if l.sound0 != u8::MAX {
                println!(
                    "{name} logic {i}: {class} brush {} flags {:#x} sound {} speed {} mins {:?} maxs {:?}",
                    l.brush, l.spawnflags, l.sound0, l.speed, l.mins, l.maxs
                );
            }
        }
    }
}
