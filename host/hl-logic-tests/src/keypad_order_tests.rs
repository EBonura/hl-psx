// SPDX-License-Identifier: GPL-2.0-or-later
//! The c1a0d microwave keypad against the real cooked room: five stay-pushed buttons
//! chained by masters, so the stew only comes after five presses in order. Needs the
//! cook output (data/rooms); a source-only checkout skips.

use crate::map::{self, Map};
use crate::scientist_logic;
use std::path::PathBuf;

/// c1a0d in play order (data/rooms/room_<2 * index>.psxc).
const C1A0D_ROOM: &str = "data/rooms/room_20.psxc";
/// The five keypad buttons' logic rows, in press order.
const KEYS: [usize; 5] = [79, 80, 81, 82, 83];
/// PlayerUse's search radius.
const SEARCH: i32 = 64;

fn room() -> Option<&'static Map> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(C1A0D_ROOM);
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!(
            "keypad: {} not found, skipping (source-only checkout)",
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

/// The use scan as `logic_use_candidate` runs it over the keypad: bounds moved by each
/// pressed button's travel, the nearest point of each box from the eye, the forward
/// cone, and the first row kept on a tie. `fwd` is a unit view direction in Q12.
fn pick(m: &Map, pressed: usize, feet: [i32; 3], eye: [i32; 3], fwd: [i32; 3]) -> Option<usize> {
    let mut best = None;
    let mut best_score = i32::MAX;
    for (n, li) in KEYS.into_iter().enumerate() {
        let r = m.logic(li);
        let travel = if n < pressed {
            m.entity(r.brush as usize).mv
        } else {
            [0; 3]
        };
        let (mins, maxs) = scientist_logic::translated_use_bounds(r.mins, r.maxs, travel);
        if !scientist_logic::aabb_in_search_radius(feet, mins, maxs, SEARCH) {
            continue;
        }
        let d = scientist_logic::nearest_aabb_delta(eye, mins, maxs);
        // View space with the eye's forward as z: the cone test needs only the forward
        // part and the length of what is left.
        let vz = (d[0] * fwd[0] + d[1] * fwd[1] + d[2] * fwd[2]) >> 12;
        let side = [
            d[0] - ((vz * fwd[0]) >> 12),
            d[1] - ((vz * fwd[1]) >> 12),
            d[2] - ((vz * fwd[2]) >> 12),
        ];
        let vx =
            psx_math::int32::isqrt_i32(side[0] * side[0] + side[1] * side[1] + side[2] * side[2]);
        if let Some(score) = scientist_logic::player_use_score(vx, 0, vz) {
            if score < best_score {
                best = Some(li);
                best_score = score;
            }
        }
    }
    best
}

/// The map chains the five buttons by masters and gives all five the same box, so no
/// stance or aim can reach a later button while an earlier one is still out: the scan
/// keeps the first of equal candidates, and that is the next unpressed button. A press
/// out of order is therefore not something a player can make here; what the masters
/// guard is the order the scan already imposes.
#[test]
fn the_keypad_offers_only_the_next_button() {
    let Some(m) = room() else { return };
    let first = m.logic(KEYS[0]);
    assert_eq!(first.arg1, 0, "the first button has no master");
    for w in KEYS.windows(2) {
        let (a, b) = (m.logic(w[0]), m.logic(w[1]));
        assert_eq!(a.kind, map::LOGIC_FUNC_BUTTON);
        assert_eq!(b.kind, map::LOGIC_FUNC_BUTTON);
        assert_eq!(
            (a.mins, a.maxs),
            (b.mins, b.maxs),
            "rows {} and {} differ",
            w[0],
            w[1]
        );
        assert_eq!(
            b.arg1, a.target,
            "row {} is not mastered by what row {} fires",
            w[1], w[0]
        );
        assert!(
            a.wait_ticks < 0 && b.wait_ticks < 0,
            "the buttons stay pushed"
        );
        assert_ne!(
            m.entity(a.brush as usize).mv,
            [0; 3],
            "a pressed button slides away"
        );
    }
    // Stances on the open side of the keypad (the room is at greater x), eye 28 above
    // the origin, aims over the whole face and a little past it.
    let (lo, hi) = (first.mins, first.maxs);
    let mut tried = 0;
    for pressed in 0..KEYS.len() {
        for sx in [hi[0] + 20, hi[0] + 40, hi[0] + 60] {
            for sz in [lo[2] - 24, (lo[2] + hi[2]) / 2, hi[2] + 24] {
                let feet = [sx, lo[1] - 20, sz];
                let eye = [feet[0], feet[1] + 28, feet[2]];
                for ty in [lo[1] - 6, lo[1], (lo[1] + hi[1]) / 2, hi[1], hi[1] + 6] {
                    for tz in [lo[2] - 6, lo[2], (lo[2] + hi[2]) / 2, hi[2], hi[2] + 6] {
                        let to = [hi[0] - eye[0], ty - eye[1], tz - eye[2]];
                        let len = psx_math::int32::isqrt_i32(
                            to[0] * to[0] + to[1] * to[1] + to[2] * to[2],
                        )
                        .max(1);
                        let fwd = [to[0] * 4096 / len, to[1] * 4096 / len, to[2] * 4096 / len];
                        if let Some(li) = pick(m, pressed, feet, eye, fwd) {
                            tried += 1;
                            let slot = KEYS.iter().position(|k| *k == li).unwrap();
                            // Either the next unpressed button, or one already pressed
                            // (inert: it stays pushed). Never a later, still locked one.
                            assert!(
                                slot <= pressed,
                                "{pressed} pressed, stance {feet:?} aim {to:?} offers row {li}"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(tried > 200, "only {tried} stances reached the keypad");
}

/// Audit listing: cargo test keypad_rows -- --ignored --nocapture
#[test]
#[ignore = "audit listing: cargo test keypad_rows -- --ignored --nocapture"]
fn keypad_rows() {
    let Some(m) = room() else { return };
    // Every button of the room first, so a control can be found by its wait and flags.
    for li in 0..m.n_logic {
        let r = m.logic(li);
        if r.kind == map::LOGIC_FUNC_BUTTON {
            println!(
                "button {li}: flags {:#x} wait {} target {} master {} sound {} mins {:?} maxs {:?}",
                r.spawnflags, r.wait_ticks, r.target, r.arg1, r.sound0, r.mins, r.maxs
            );
        }
    }
    // What the hand dryer (the stationary button with a 100 tick wait) fires.
    for li in 0..m.n_logic {
        let r = m.logic(li);
        if r.targetname == 70 {
            println!(
                "named 70: row {li} kind {} flags {:#x} wait {} delay {} target {} aux {}+{}",
                r.kind,
                r.spawnflags,
                r.wait_ticks,
                r.delay_ticks,
                r.target,
                r.first_aux,
                r.aux_count
            );
        }
    }
    for li in KEYS {
        let r = m.logic(li);
        println!(
            "logic {li}: kind {} flags {:#x} wait {} name {} target {} master {} brush {} mins {:?} maxs {:?}",
            r.kind, r.spawnflags, r.wait_ticks, r.targetname, r.target, r.arg1, r.brush, r.mins, r.maxs
        );
    }
}

/// Audit listing of any cooked room's buttons and the rows they fire:
/// HL_AUDIT_ROOM=12 cargo test control_rows -- --ignored --nocapture
#[test]
#[ignore = "audit listing: HL_AUDIT_ROOM=<n> cargo test control_rows -- --ignored --nocapture"]
fn control_rows() {
    let Ok(n) = std::env::var("HL_AUDIT_ROOM") else {
        return;
    };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/rooms")
        .join(format!("room_{n}.psxc"));
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let words: Vec<u32> = bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect();
    let data: &[u8] = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) };
    let m = Map::load(data);
    for li in 0..m.n_logic {
        let r = m.logic(li);
        if r.kind != map::LOGIC_FUNC_BUTTON {
            continue;
        }
        println!(
            "room {n} button {li}: flags {:#x} wait {} delay {} name {} target {} master {} sound {} mins {:?} maxs {:?} mv {:?}",
            r.spawnflags, r.wait_ticks, r.delay_ticks, r.targetname, r.target, r.arg1, r.sound0, r.mins, r.maxs,
            m.entity(r.brush as usize).mv
        );
        for ti in 0..m.n_logic {
            let t = m.logic(ti);
            if r.target != 0 && t.targetname == r.target {
                println!(
                    "    fires row {ti}: kind {} flags {:#x} wait {} delay {} target {} aux {}+{}",
                    t.kind,
                    t.spawnflags,
                    t.wait_ticks,
                    t.delay_ticks,
                    t.target,
                    t.first_aux,
                    t.aux_count
                );
            }
        }
    }
}
