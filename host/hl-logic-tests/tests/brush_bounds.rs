// SPDX-License-Identifier: GPL-2.0-or-later
//! The boxes measured for brush entities at a map load leave every trace's answer alone: in every
//! cooked room, random segments round each brush meet it exactly as they do without its box. A
//! separate test binary, because the boxes are the game's one table. Needs the cook output
//! (data/rooms); a source-only checkout skips.

use hl_logic_tests::map::Map;
use hl_logic_tests::phys::{self, Mover};

fn load(path: &std::path::Path) -> &'static Map {
    let bytes = std::fs::read(path).unwrap();
    // The game keeps the room in a u32-aligned buffer.
    let words: Vec<u32> = bytes
        .chunks(4)
        .map(|c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            u32::from_le_bytes(w)
        })
        .collect();
    let words: &'static [u32] = Box::leak(words.into_boxed_slice());
    // SAFETY: the words hold at least `bytes.len()` bytes and are never freed.
    let data = unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) };
    Box::leak(Box::new(Map::load(data)))
}

#[test]
fn a_brush_box_never_changes_what_a_trace_meets() {
    let rooms = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rooms");
    let (mut met, mut sphere, mut boxed) = (0u32, 0u32, 0u32);
    for map in 0..120 {
        // Geometry rooms are the even files.
        let path = rooms.join(format!("room_{}.psxc", map * 2));
        if !path.exists() {
            continue;
        }
        let m = load(&path);
        let mut seed = 0x1234_5678u32 ^ map;
        let mut roll = move |n: i32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as i32 % (2 * n + 1) - n
        };
        for ei in 0..m.n_ents.min(hl_logic_tests::MAX_ENTS) {
            let e = m.entity(ei);
            // SAFETY: this test alone runs in this process.
            unsafe { phys::measure_solid_reach(m, ei, &e) };
            let radius = e.radius as i32;
            let own = Mover {
                head: e.head,
                head0: e.head0 as i32,
                off: e.origin,
                center: [0, 1, 2].map(|k: usize| e.center[k] + e.origin[k]),
                radius: e.radius,
                id: ei as i16,
                cells: 0,
                rc: 4096,
                rs: 0,
            }
            .placed();
            // A mover no brush entity owns has no box.
            let bare = Mover { id: -5, ..own };
            for i in 0..400 {
                let from = own.center.map(|c| c + roll(radius + 40));
                let to = from.map(|c| c + roll([6, 40, 400, 3000][i % 4]));
                let (a, b) = ([own], [bare]);
                let line = |mv: &[Mover]| {
                    phys::trace_line(m, mv, from, to)
                        .map(|h| (h.frac, h.pos, h.normal, h.mover == -1))
                };
                let plain = line(&b);
                assert_eq!(line(&a), plain, "room {map} brush {ei} {from:?} {to:?}");
                met += u32::from(plain.is_some_and(|h| !h.3));
                let hull = |mv: &[Mover]| {
                    [m.hull1_head, m.hull3_head].map(|head| {
                        phys::hull_obstacle(m, head, mv, from, to).map(|(f, who)| (f, who == -1))
                    })
                };
                assert_eq!(hull(&a), hull(&b), "room {map} brush {ei} {from:?} {to:?}");
                assert_eq!(
                    phys::point_in_movers(m, &a, from),
                    phys::point_in_movers(m, &b, from)
                );
                if let Some(enters) = phys::actor_line_through_movers(m, &a, from, to) {
                    let inside = |p| phys::point_in_movers(m, &a, p);
                    assert_eq!(enters, inside(to) && !inside(from));
                }
                assert_eq!(
                    phys::actor_line_clear_movers(m, &a, from, to),
                    phys::actor_line_clear_movers(m, &b, from, to)
                );
                assert_eq!(
                    phys::line_clear_movers_sight(m, &a, from, to),
                    phys::line_clear_movers_sight(m, &b, from, to)
                );
                let low = [0, 1, 2].map(|k: usize| from[k].min(to[k]));
                let high = [0, 1, 2].map(|k: usize| from[k].max(to[k]));
                let mut out = [phys::ZERO_MOVER; 1];
                sphere += phys::movers_near_box(&b, low, high, &mut out)
                    .unwrap()
                    .len() as u32;
                boxed += phys::movers_near_box(&a, low, high, &mut out)
                    .unwrap()
                    .len() as u32;
            }
        }
    }
    eprintln!("{met} brush hits; {sphere} segments in a sphere, {boxed} in a box");
    assert!(met == 0 || boxed < sphere);
}
