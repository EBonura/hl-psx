// SPDX-License-Identifier: GPL-2.0-or-later
//! Melee against real cooked rooms: c1a2 scripted claws and the c1a1c bridge cover
//! (brush entity 66, a louvred grate the chain route breaks crouched from
//! above). Needs the cook output (data/rooms); a source-only checkout skips.

use crate::map::Map;
use crate::phys::{self, Mover, RayHit};
use psx_gte::math::Mat3I16;
use std::path::PathBuf;

/// c1a1c in play order (data/rooms/room_<2 * index>.psxc).
const C1A1C_ROOM: &str = "data/rooms/room_30.psxc";
const COVER: usize = 66;
/// The swing's line (CCrowbar::Swing) and the reach the port used before.
const LINE: i32 = 32;
const OLD_REACH: i32 = 48;
const CROUCH_VIEW_HEIGHT: i32 = 12;

fn room() -> Option<&'static Map> {
    load_room(C1A1C_ROOM)
}

pub(super) fn load_room(file: &str) -> Option<&'static Map> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(file);
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!(
            "melee: {} not found, skipping (source-only checkout)",
            path.display()
        );
        return None;
    };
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
    let data: &'static [u8] =
        unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) };
    Some(Box::leak(Box::new(Map::load(data))))
}

/// Brush entity `ei` as the per-tick mover table builds a static, unrotated one.
pub(super) fn mover(m: &Map, ei: usize) -> Mover {
    let e = m.entity(ei);
    Mover {
        head: e.head,
        head0: e.head0 as i32,
        off: e.origin,
        center: phys::mover_bounds_center(e.center, e.origin, 4096, 0, e.head0 as i32),
        radius: e.radius,
        id: ei as i16,
        cells: 0,
        rc: 4096,
        rs: 0,
    }
    .placed()
}

/// main.rs's view_rotation without roll or punch: the forward row.
fn forward(yaw: u16, pitch: i16) -> [i32; 3] {
    let view_yaw = 0u16.wrapping_sub(yaw >> 4);
    let r = Mat3I16::rotate_x((pitch >> 4) as u16).mul(&Mat3I16::rotate_y(view_yaw));
    [r.m[2][0] as i32, r.m[2][1] as i32, r.m[2][2] as i32]
}

/// The crouched gun position and the point `reach` along the view
/// (fire_hitscan's shot_ray_component with no spread).
fn swing(pos: [i32; 3], yaw: u16, pitch: i16, reach: i32) -> ([i32; 3], [i32; 3]) {
    let eye = [pos[0], pos[1] + CROUCH_VIEW_HEIGHT, pos[2]];
    let f = forward(yaw, pitch);
    let end = [
        eye[0] + psx_math::int32::mul_div_i32(f[0], reach, 4096),
        eye[1] + psx_math::int32::mul_div_i32(f[1], reach, 4096),
        eye[2] + psx_math::int32::mul_div_i32(f[2], reach, 4096),
    ];
    (eye, end)
}

fn crowbar(m: &Map, movers: &[Mover], pos: [i32; 3], yaw: u16, pitch: i16) -> Option<RayHit> {
    let (eye, end) = swing(pos, yaw, pitch, LINE);
    phys::crowbar_world_hit(m, movers, eye, end)
}

fn old_line(m: &Map, movers: &[Mover], pos: [i32; 3], yaw: u16, pitch: i16) -> Option<RayHit> {
    let (eye, end) = swing(pos, yaw, pitch, OLD_REACH);
    phys::trace_line(m, movers, eye, end)
}

fn dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    psx_math::int32::isqrt_i32(d[0] * d[0] + d[1] * d[1] + d[2] * d[2])
}

/// The chain's two recorded swings (2 MiB emulator runs, tick logs of
/// LOGIC_PLAYER_POS/YAW/PITCH at the first swing of step 2049): c8 missed for
/// 600 ticks, u7 broke the cover with its first swing.
const C8: ([i32; 3], u16, i16) = ([-998, -2559, -341], 2112, -447);
const U7: ([i32; 3], u16, i16) = ([-997, -2559, -342], 2137, -439);
/// The crouched player's floor beside the cover (feet: centre - 18).
const FLOOR_UP: i32 = -2577;

#[test]
fn the_old_48_unit_line_decided_the_chain_by_slat_luck() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // c8: the centre line passes between the louvres.
    assert!(old_line(m, &movers, C8.0, C8.1, C8.2).is_none());
    // u7: it meets a louvre, but farther than CCrowbar::Swing's 32-unit line.
    let (eye, _) = swing(U7.0, U7.1, U7.2, LINE);
    let hit = old_line(m, &movers, U7.0, U7.1, U7.2).expect("u7 line hit");
    assert_eq!(hit.mover, COVER as i32);
    assert!(dist(hit.pos, eye) > LINE, "{} units", dist(hit.pos, eye));
}

#[test]
fn from_the_recorded_spots_the_original_swing_strikes_the_floor_beside_the_cover() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    for (name, (pos, yaw, pitch)) in [("c8", C8), ("u7", U7)] {
        // The line falls a unit short of the louvres, the head hull meets the
        // cover, and FindHullIntersection's nearest corner line ends on the
        // world floor the player crouches on, so the world takes the blow.
        let (eye, end) = swing(pos, yaw, pitch, LINE);
        assert!(
            phys::trace_line(m, &movers, eye, end).is_none(),
            "{name}: line misses"
        );
        let hit = crowbar(m, &movers, pos, yaw, pitch).unwrap_or_else(|| panic!("{name}: no hit"));
        assert_eq!(
            (hit.mover, hit.pos[1]),
            (-1, FLOOR_UP),
            "{name}: {:?}",
            hit.pos
        );
    }
}

#[test]
fn over_the_cover_every_downward_swing_breaks_it() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // Nine units further out over the louvres than the recorded spots.
    let over = [-998, -2559, -350];
    for pitch in [-900i16, -800, -700, -600, -500, -447, -400, -300] {
        let hit = crowbar(m, &movers, over, U7.1, pitch).map(|h| h.mover);
        assert_eq!(hit, Some(COVER as i32), "pitch {pitch}");
    }
}

#[test]
fn a_line_hit_wins_and_no_swing_strikes_through_solid() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    for pos in [C8.0, [-998, -2550, -390]] {
        for yaw in (0..4096u16).step_by(64) {
            for pitch in [-600i16, 0, 300] {
                let (eye, end) = swing(pos, yaw, pitch, LINE);
                let Some(hit) = phys::crowbar_world_hit(m, &movers, eye, end) else {
                    continue;
                };
                if let Some(line) = phys::trace_line(m, &movers, eye, end) {
                    assert_eq!((hit.pos, hit.mover), (line.pos, line.mover), "yaw {yaw}");
                }
                // Short of the struck point the way is clear of the world.
                let short = [
                    eye[0] + (hit.pos[0] - eye[0]) * 3 / 4,
                    eye[1] + (hit.pos[1] - eye[1]) * 3 / 4,
                    eye[2] + (hit.pos[2] - eye[2]) * 3 / 4,
                ];
                assert!(
                    phys::line_clear_world(m, eye, short),
                    "{pos:?} yaw {yaw} pitch {pitch}: {:?}",
                    hit.pos
                );
                // No farther than FindHullIntersection's longest line.
                assert!(
                    dist(hit.pos, eye) <= 2 * LINE + 29,
                    "{pos:?} yaw {yaw}: {:?}",
                    hit.pos
                );
            }
        }
    }
}

#[test]
fn a_wall_edge_only_the_hull_meets_is_struck_and_the_open_crawlway_is_not() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // Over the cover, looking level along +x: the line runs clear, the head
    // hull meets the wall 16 units to the side.
    let over = [-998, -2550, -390];
    let (eye, end) = swing(over, 1536, 0, LINE);
    assert!(phys::trace_line(m, &movers, eye, end).is_none());
    let hit = phys::crowbar_world_hit(m, &movers, eye, end).expect("wall edge struck");
    assert_eq!(hit.mover, -1);
    // FindHullIntersection: a corner line can end past the 32-unit line.
    assert!(dist(hit.pos, eye) <= 2 * LINE + 29);
    // Level along the crawlway from the recorded spot: nothing in reach.
    let (eye, end) = swing(C8.0, 0, 0, LINE);
    assert!(phys::crowbar_world_hit(m, &movers, eye, end).is_none());
}

#[test]
fn an_actor_behind_the_struck_cover_is_not_hit() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // fire_hitscan puts the world hit on its own 48-unit scale; an actor is
    // only struck when its fraction is not beyond that.
    let over = [-998, -2559, -350];
    let (eye, end48) = swing(over, U7.1, -600, OLD_REACH);
    let (_, end32) = swing(over, U7.1, -600, LINE);
    let hit = phys::crowbar_world_hit(m, &movers, eye, end32).expect("cover");
    assert_eq!(hit.mover, COVER as i32);
    let limit = view_frac(eye, U7.1, -600, hit.pos);
    let beyond = [
        hit.pos[0] + (end48[0] - eye[0]) / 4,
        hit.pos[1] + (end48[1] - eye[1]) / 4,
        hit.pos[2] + (end48[2] - eye[2]) / 4,
    ];
    let before = [
        (eye[0] + hit.pos[0]) / 2,
        (eye[1] + hit.pos[1]) / 2,
        (eye[2] + hit.pos[2]) / 2,
    ];
    assert!(
        view_frac(eye, U7.1, -600, beyond) > limit,
        "under the grate stays behind it"
    );
    assert!(
        view_frac(eye, U7.1, -600, before) <= limit,
        "in front of it is struck first"
    );
}

/// fire_hitscan's scale for ranking a melee hit: depth along the view
/// (dot12 of the forward row) over the 48-unit reach, Q0.12.
fn view_frac(eye: [i32; 3], yaw: u16, pitch: i16, pos: [i32; 3]) -> i32 {
    let f = forward(yaw, pitch);
    let depth =
        (f[0] * (pos[0] - eye[0]) + f[1] * (pos[1] - eye[1]) + f[2] * (pos[2] - eye[2])) >> 12;
    psx_math::int32::mul_div_i32(depth, 4096, OLD_REACH)
}

#[test]
fn the_route_stop_band_over_the_cover_breaks_it_from_either_height() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // The chain steps to y <= -350 before it swings; it may stop a few units
    // further, crouched on the floor or up on the cover, at the recorded aims.
    for up in [-2559, -2550] {
        for y in [-350, -353, -356, -360, -365] {
            for x in [-1002, -998] {
                for (yaw, pitch) in [
                    (2031u16, -449i16),
                    (U7.1, U7.2),
                    (C8.1, C8.2),
                    (2031, -500),
                    (2031, -400),
                ] {
                    let hit = crowbar(m, &movers, [x, up, y], yaw, pitch).map(|h| h.mover);
                    assert_eq!(
                        hit,
                        Some(COVER as i32),
                        "{:?} yaw {yaw} pitch {pitch}",
                        [x, up, y]
                    );
                }
            }
        }
    }
}

#[test]
fn an_aim_point_at_the_players_feet_turns_the_swing_off_the_cover() {
    let Some(m) = room() else { return };
    let movers = [mover(m, COVER)];
    // hl-side cand2b2's chain stopped at y -365, 7 units short of the old aim point (-1004, -372): the aim turned
    // the view to yaw 2369 and every swing at the route's pitch struck the world. Facing the cover breaks it.
    let spot = [-996, -2550, -365];
    for pitch in [-470i16, -450, -440, -420] {
        assert_eq!(
            crowbar(m, &movers, spot, 2369, pitch).map(|h| h.mover),
            Some(-1),
            "pitch {pitch}"
        );
        for yaw in [2031u16, 2048, 2080] {
            assert_eq!(
                crowbar(m, &movers, spot, yaw, pitch).map(|h| h.mover),
                Some(COVER as i32),
                "yaw {yaw} pitch {pitch}"
            );
        }
    }
}

/// mark_clip's shared start: from the box's node of the world tree and over the movers near the box,
/// every segment inside the box traces exactly as from the root over every mover.
#[test]
fn a_trace_from_the_box_node_over_the_near_movers_matches_the_full_trace() {
    let Some(m) = room() else { return };
    let all: Vec<Mover> = (0..m.n_ents)
        .filter(|&ei| m.entity(ei).head0 > 0 || m.entity(ei).head > 0)
        .map(|ei| mover(m, ei))
        .collect();
    let mut s = 0x9e37_79b9u32;
    let mut r = |n: i32| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s % (2 * n as u32 + 1)) as i32 - n
    };
    let (mut started_deep, mut filtered, mut hits) = (0, 0, 0);
    for _ in 0..4000 {
        // Box centres across the room's extent, boxes of mark size.
        let c = [r(1500) - 700, r(300) - 2500, r(1500) - 900];
        let e = [4 + r(20).abs(), 4 + r(20).abs(), 4 + r(20).abs()];
        let low = [c[0] - e[0], c[1] - e[1], c[2] - e[2]];
        let high = [c[0] + e[0], c[1] + e[1], c[2] + e[2]];
        let world = phys::world_start_for_box(m, low, high);
        let mut near = [phys::ZERO_MOVER; 8];
        let movers = phys::movers_near_box(&all, low, high, &mut near).unwrap_or(&all);
        if movers.len() < all.len() {
            filtered += 1;
        }
        for _ in 0..8 {
            let p =
                |r: &mut dyn FnMut(i32) -> i32| [c[0] + r(e[0]), c[1] + r(e[1]), c[2] + r(e[2])];
            let a = p(&mut r);
            let b = p(&mut r);
            let full = phys::trace_line(m, &all, a, b);
            let fast = phys::trace_line_at(m, movers, a, b, -1, world);
            let key = |h: phys::RayHit| (h.frac, h.pos, h.normal, h.mover);
            assert_eq!(full.map(key), fast.map(key), "{a:?} {b:?}");
            hits += full.is_some() as i32;
        }
        started_deep += (world_depth(world) > 0) as i32;
    }
    assert!(
        started_deep > 1000 && filtered > 1000 && hits > 100,
        "{started_deep} {filtered} {hits}"
    );
}

fn world_depth(w: phys::WorldStart) -> u8 {
    w.depth()
}

/// tick_shard's per-shard start memo: short world-only traces through it match trace_line, for
/// shards that walk on through several cells (memo reused, then recomputed) over many ticks.
#[test]
fn shard_traces_through_the_cell_start_memo_match_root_traces() {
    let Some(m) = room() else { return };
    let mut s = 0x2545_f491u32;
    let mut r = |n: i32| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s % (2 * n as u32 + 1)) as i32 - n
    };
    let (mut deep, mut hits, mut steps) = (0, 0, 0);
    let key = |h: phys::RayHit| (h.frac, h.pos, h.normal, h.mover);
    for _ in 0..200 {
        // One burst: 40 shards round a centre, each with its own memo, 30 ticks of steps.
        let c = [r(1500) - 700, r(300) - 2500, r(1500) - 900];
        let mut memo = [phys::CellStart::EMPTY; 40];
        let mut pos: Vec<[i32; 3]> = (0..40)
            .map(|_| [c[0] + r(48), c[1] + r(48), c[2] + r(48)])
            .collect();
        let vel: Vec<[i32; 3]> = (0..40).map(|_| [r(12), r(12), r(12)]).collect();
        for _ in 0..30 {
            for j in 0..40 {
                let a = pos[j];
                let b = [a[0] + vel[j][0], a[1] + vel[j][1], a[2] + vel[j][2]];
                let w = memo[j].start_for(m, a, b);
                let full = phys::trace_line(m, &[], a, b);
                assert_eq!(
                    full.map(key),
                    phys::trace_line_at(m, &[], a, b, -1, w).map(key),
                    "{a:?} {b:?}"
                );
                deep += (w.depth() > 0) as i32;
                hits += full.is_some() as i32;
                steps += 1;
                pos[j] = b;
            }
        }
    }
    assert!(
        deep > steps / 2 && hits > 100,
        "{deep} of {steps}, {hits} hits"
    );
}

/// prop_spawn_floor_y_down's nine columns: from the start of a box holding all of them, each
/// downward world trace matches the root trace.
#[test]
fn floor_columns_from_their_box_start_match_root_traces() {
    let Some(m) = room() else { return };
    let mut s = 0x6a09_e667u32;
    let mut r = |n: i32| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s % (2 * n as u32 + 1)) as i32 - n
    };
    let (mut deep, mut hits) = (0, 0);
    for _ in 0..3000 {
        let pos = [r(1500) - 700, r(300) - 2500, r(1500) - 900];
        let rad = r(24).abs();
        let down = r(200);
        let w = phys::world_start_for_box(
            m,
            [pos[0] - rad, pos[1] - down, pos[2] - rad],
            [pos[0] + rad, pos[1] + 24, pos[2] + rad],
        );
        for (dx, dz) in [
            (0, 0),
            (-rad, 0),
            (rad, 0),
            (0, -rad),
            (0, rad),
            (-rad, -rad),
            (-rad, rad),
            (rad, -rad),
            (rad, rad),
        ] {
            let (a, b) = (
                [pos[0] + dx, pos[1] + 24, pos[2] + dz],
                [pos[0] + dx, pos[1] - down, pos[2] + dz],
            );
            let key = |h: phys::RayHit| (h.frac, h.pos, h.normal, h.mover);
            let full = phys::trace_line(m, &[], a, b);
            assert_eq!(
                full.map(key),
                phys::trace_line_at(m, &[], a, b, -1, w).map(key),
                "{a:?} {b:?}"
            );
            hits += full.is_some() as i32;
        }
        deep += (w.depth() > 0) as i32;
    }
    assert!(deep > 500 && hits > 500, "{deep} {hits}");
}

#[test]
fn office_scripted_claws_obey_glass_and_trigger_only_doors() {
    use hl_format::anim_event::{RULES, ZOMBIE_ATTACK, ZOMBIE_BOTH};
    let Some(m) = load_room("data/rooms/room_36.psxc") else {
        return;
    };
    let find = |name: &str| {
        (0..m.n_logic)
            .map(|i| m.logic(i))
            .find(|r| m.logic_name(r.targetname) == name)
            .expect("Office script or breakable")
    };
    for (script, slot, direction, brush, trigger_only) in [
        ("ripdoorstart2", ZOMBIE_BOTH, [-70, 0], "rampage1", false),
        (
            "ripdoorstart5",
            ZOMBIE_ATTACK,
            [70, 0],
            "rampage3break1",
            true,
        ),
        (
            "zombie_doorbreak_ss",
            ZOMBIE_ATTACK,
            [0, -70],
            "shatter_entry_door2",
            false,
        ),
    ] {
        let r = find(script);
        assert_eq!(m.logic_name(r.arg0), "ripzombie");
        assert_eq!(m.logic_aux(r.first_aux).target & 63, slot as u16 + 1);
        assert!(RULES.contains(&(5, slot)));
        let [x, y, z] = r.origin;
        let from = [x, y + 36, z];
        let to = [x + direction[0], y + 36, z + direction[1]];
        let panel = find(brush);
        assert_eq!(panel.spawnflags & 1 != 0, trigger_only);
        let mv = mover(m, panel.brush as usize);
        let (frac, owner) = phys::hull_obstacle(m, m.hull3_head, &[mv], from, to).unwrap();
        assert_eq!(owner, mv.id as i32, "{script}");
        // Gordon behind the intact panel cannot take this strike.
        let [a, b, c] = to;
        assert!(crate::ground_logic::head_hull_contact(
            from,
            to,
            [a - 16, b - 36, c - 16],
            [a + 16, b + 36, c + 16],
            frac,
        )
        .is_none());
    }
}

#[test]
fn c1a1f_headcrab_can_see_over_the_lip_without_raising_its_hit_point() {
    use crate::{combat_defs::MODEL_DEFS, senses::sight_height};
    let Some(m) = load_room("data/rooms/room_34.psxc") else {
        return;
    };
    let (kind, start, _, _) = m.prop(4);
    assert_eq!((kind, start), (2, [-541, -167, -108]));
    let mut origin = phys::trace_line(m, &[], start, [-541, -240, -108])
        .unwrap()
        .pos;
    assert_eq!(origin, [-541, -171, -108]);
    let player_eye = [-544, -152, -271];
    let target = MODEL_DEFS[2].target_h;
    assert_eq!(target, 12);
    origin[1] += target;
    assert!(!phys::line_clear_world(m, origin, player_eye));
    origin[1] += sight_height(2, target) - target;
    assert_eq!(origin[1], -151);
    assert!(phys::line_clear_world(m, origin, player_eye));
    // Turning the same standing sample into a completed duck puts the
    // player below the lip. Using +28 after ducking exposes him again.
    let mut player = phys::Player::new([-544, -180, -271]);
    player.on_ground = true;
    player.set_crouch(m, &[], true);
    assert_eq!(player.pos, [-544, -198, -271]);
    let eye = |offset| [player.pos[0], player.pos[1] + offset, player.pos[2]];
    assert!(!phys::line_clear_world(m, origin, eye(CROUCH_VIEW_HEIGHT)));
    assert!(phys::line_clear_world(m, origin, eye(28)));
    assert_eq!(sight_height(59, 12), 20);
    assert_eq!(sight_height(8, 36), 36);
}

#[test]
fn c1a1a_zombie_looks_from_its_eyes_under_the_overhang() {
    use crate::{combat_defs::MODEL_DEFS, senses::sight_height};
    let Some(m) = load_room("data/rooms/room_26.psxc") else {
        return;
    };
    let (kind, feet, yaw, _) = m.prop(4);
    assert_eq!((kind, feet, yaw & 4095), (5, [-1938, -288, 2], 3072));
    let body = MODEL_DEFS[5].target_h;
    assert_eq!(body, 40);
    let from = |y| [feet[0], feet[1] + y, feet[2]];
    let eye = from(sight_height(5, body));
    // Branching from ticks 82349 and 82381: a jump, then a separate duck.
    // A ray from the middle of the body would pass just under the slab.
    for target in [[-2829, -179, -65], [-2509, -258, -64]] {
        assert!(phys::line_clear_world(m, from(body), target));
        assert!(!phys::line_clear_world(m, eye, target));
    }
    assert_eq!(eye[1], -233);
    assert_eq!(sight_height(55, MODEL_DEFS[55].target_h), 55);
}

#[test]
fn c1a1b_houndeye_can_aim_below_the_overhang_but_cannot_see_through_it() {
    use crate::{combat_defs::MODEL_DEFS, senses::sight_height};
    let Some(m) = load_room("data/rooms/room_28.psxc") else {
        return;
    };
    let (kind, feet, _, _) = m.prop(7);
    assert_eq!((kind, feet), (6, [224, -216, -608]));
    let target = MODEL_DEFS[6].target_h;
    assert_eq!(target, 20);
    let eye = sight_height(6, target);
    assert_eq!(eye, 27);
    let from = |h| [feet[0], feet[1] + h, feet[2]];
    let crouched_eye = [-49, -186, -517];
    assert!(phys::line_clear_world(m, from(target), crouched_eye));
    assert!(!phys::line_clear_world(m, from(eye), crouched_eye));
}

#[test]
fn c1a1c_squid_loses_sight_behind_the_canal_edge_at_model_eye_height() {
    use crate::{combat_defs::MODEL_DEFS, senses::sight_height};
    let Some(m) = load_room("data/rooms/room_30.psxc") else {
        return;
    };
    let (kind, start, _, _) = m.prop(3);
    assert_eq!((kind, start), (7, [-750, -2988, 854]));
    let feet = phys::trace_line(m, &[], start, [-750, -3138, 854])
        .unwrap()
        .pos;
    assert_eq!(feet, [-750, -3040, 854]);
    let body = MODEL_DEFS[7].target_h;
    let from = |y| [feet[0], feet[1] + y, feet[2]];
    assert_eq!(body, 32);
    let eye = from(sight_height(7, body));
    assert!(phys::line_clear_world(m, eye, [-1165, -3082, 345]));
    // Along the bank the centre of the hull sees over cover, but the
    // model eye (28 above the feet) no longer does.
    for target in [[-1208, -3080, 411], [-1235, -3074, 453]] {
        assert!(phys::line_clear_world(m, from(body), target));
        assert!(!phys::line_clear_world(m, eye, target));
    }
}

#[test]
fn c1a1b_after_zap_corridor_jamb_can_block_the_claw() {
    use crate::ground_logic::head_hull_contact;
    let Some(m) = load_room("data/rooms/room_28.psxc") else {
        return;
    };
    // Controller route vort-fight, slot 12 at SIM 1252. The door has
    // already broken and the actor has moved through its original box.
    let from = [1490, -212, -428];
    let to = [1421, -212, -442];
    // The stock BSP hull 3 is solid here from X 1470.27 to 1463.
    // Knockback sends the player just behind the jamb at X 1436.
    let contact =
        |x, limit| head_hull_contact(from, to, [x - 16, -245, -458], [x + 16, -173, -426], limit);
    let (wall, _) = phys::hull_obstacle(m, m.hull3_head, &[], from, to).unwrap();
    assert!(contact(1436, 4096).is_some());
    assert!(contact(1436, wall).is_none());
    assert!(contact(1446, wall).is_some());
}

#[test]
fn c1a1b_vortigaunt_strike_is_blocked_by_the_door_until_finalbust() {
    use crate::ground_logic::head_hull_contact;
    let Some(m) = load_room("data/rooms/room_28.psxc") else {
        return;
    };
    let (kind, feet, yaw, _) = m.prop(12);
    assert_eq!(
        (kind & 255, feet, yaw & 4095),
        (9, [1541, -248, -416], 3072)
    );
    let door = (0..m.n_ents)
        .find(|&ei| m.entity(ei).submodel == 98)
        .unwrap();
    let wall = mover(m, door);
    let from = [feet[0], feet[1] + 36, feet[2]];
    let to = [from[0] - 70, from[1], from[2]];
    let (frac, owner) = phys::hull_obstacle(m, m.hull3_head, &[wall], from, to).unwrap();
    assert_eq!(owner, door as i32);
    // A target who backs off after the claw sequence starts can still be
    // reached at the logged corridor position if blocking_wall is gone.
    let contact = |x, z, limit| {
        head_hull_contact(
            from,
            to,
            [x - 16, -245, z - 16],
            [x + 16, -173, z + 16],
            limit,
        )
    };
    assert!(contact(1443, -410, frac).is_none());
    assert!(phys::hull_obstacle(m, m.hull3_head, &[], from, to).is_none());
    assert!(contact(1443, -410, 4096).is_some());
    assert!(contact(1438, -410, 4096).is_none());
    assert!(contact(1497, -373, 4096).is_none());
}

#[test]
fn c1a1b_vent_witness_has_a_death_trace_but_no_warning_trace() {
    use crate::scientist_logic::talker_hull_top;
    let Some(m) = load_room("data/rooms/room_28.psxc") else {
        return;
    };
    let (kind, victim, _, _) = m.prop(8);
    assert_eq!((kind, victim), (0, [-304, -216, -696]));
    let vent = m.logic(55);
    assert_eq!(m.logic_name(vent.targetname), "vent_pull");
    assert_eq!(vent.arg0, m.prop_name(11));
    let witness = talker_hull_top(vent.origin);
    assert_eq!(witness, [-493, 1, -725]);
    // EnumFriends starts at the victim's feet. FindNearestFriend starts
    // at the top of the same hull and meets the lip of the vent.
    assert!(phys::line_clear_world(m, victim, witness));
    assert!(!phys::line_clear_world(m, talker_hull_top(victim), witness));
}

#[test]
fn c1a1b_friend_traces_stop_at_the_intact_glass_break_pane() {
    use crate::scientist_logic::talker_hull_top;
    let Some(m) = load_room("data/rooms/room_28.psxc") else {
        return;
    };
    let ei = (0..m.n_ents).find(|&i| m.entity(i).submodel == 1).unwrap();
    let mut pane = mover(m, ei);
    assert_ne!(m.entity(ei).blend, 0);
    pane.head0 |= phys::MOVER_SIGHT_GLASS;
    let victim = [720, -216, -608];
    let witness = talker_hull_top([720, -216, -490]);
    for from in [victim, talker_hull_top(victim)] {
        assert!(phys::line_clear_world(m, from, witness));
        assert!(phys::line_clear_movers_sight(m, &[pane], from, witness));
        assert!(!phys::line_clear_movers(m, &[pane], from, witness));
        assert!(phys::line_clear_movers(m, &[], from, witness));
    }
}

#[test]
fn squid_spit_hits_the_c1a1c_metal_vent_without_the_crowbar_bonus() {
    let Some(m) = room() else { return };
    // BSP model *86 spans y -128..-126. It is crowbar sensitive (256),
    // but CSquidSpit::Touch deals generic damage to its first obstruction.
    let vent = (0..m.n_logic)
        .map(|i| m.logic(i))
        .find(|l| {
            l.kind == crate::map::LOGIC_FUNC_BREAKABLE
                && l.arg0 == 20
                && l.arg1 == 2
                && mover(m, l.brush as usize).center == [-809, -2553, -127]
        })
        .expect("c1a1c vent *86");
    assert_eq!(vent.spawnflags, 256);
    use crate::logic_state::{breakable_hp_after_damage, BrushStrike};
    assert_eq!(
        breakable_hp_after_damage(vent.arg0, 1, BrushStrike::Grenade, true),
        18
    );
    assert_eq!(
        breakable_hp_after_damage(vent.arg0, 1, BrushStrike::Crowbar, true),
        0
    );
    let movers = [mover(m, vent.brush as usize)];
    let hit = phys::trace_line(m, &movers, [-809, -2553, -150], [-809, -2553, -105])
        .expect("45-unit projectile step crosses the vent");
    assert_eq!(hit.mover, vent.brush as i32);
    let mut hp = vent.arg0;
    for remaining in [10, 0] {
        assert!(!crate::throwable::spit_marks_surface(
            false,
            hit.mover,
            10,
            |ei, dmg| {
                assert_eq!(ei, vent.brush as usize);
                hp = breakable_hp_after_damage(hp, dmg, BrushStrike::Generic, true);
                true
            }
        ));
        assert_eq!(hp, remaining);
    }
}

#[test]
fn office_fragment_bounces_at_an_exact_endpoint_before_entering_solid() {
    let Some(m) = load_room("data/rooms/room_36.psxc") else {
        return;
    };
    // A headcrab gib from the Office hall. The next five-unit step
    // starts in solid if the preceding one discards its contact.
    let a = [1396, -532, -1750];
    let b = [1401, -531, -1745];
    let c = [1406, -532, -1740];
    let mut cell = phys::CellStart::EMPTY;
    assert_eq!(phys::debris_contact(m, a, b, cell.start_for(m, a, b)), None);
    assert!(phys::trace_line(m, &[], b, c).is_none());
    assert_eq!(
        phys::debris_contact(m, b, c, cell.start_for(m, b, c)),
        Some((c, [-4096, 0, 0]))
    );
}

#[test]
fn decal_diagonal_in_the_broken_console_can_cross_two_solids() {
    let Some(m) = load_room("data/rooms/room_34.psxc") else {
        return;
    };
    // c1a1f doors, {SCORCH3 at original BSP (198,210,-192).
    let a = [193, -197, 205];
    let b = [203, -187, 215];
    assert!(phys::trace_line(m, &[], a, b).is_none());
    assert!(phys::trace_line(m, &[], b, a).is_none());
    let hit = phys::decal_surface(m, [198, -192, 210]).expect("wall past the recess");
    assert_eq!(hit.normal, [-4096, 0, 0]);
    assert_eq!(hit.pos, [198, -192, 210]);
    assert!(phys::decal_surface(m, [210, -192, 210]).is_none());
}

#[test]
fn decal_diagonal_leaving_solid_retains_the_authored_center() {
    for (room, center) in [
        (18, [1002, -359, 303]),
        (24, [1631, -144, 1557]),
        (38, [1409, 64, -294]),
        (40, [194, 384, -1652]),
    ] {
        let Some(m) = load_room(&format!("data/rooms/room_{room}.psxc")) else {
            continue;
        };
        let hit = phys::decal_surface(m, center).expect("surface at scripted decal");
        assert_eq!(hit.pos, center);
        assert_ne!(hit.normal, [0; 3]);
    }
}

#[test]
fn decal_diagonal_parallel_to_microwave_hits_the_authored_wall() {
    let Some(m) = load_room("data/rooms/room_20.psxc") else {
        return;
    };
    for center in [[-2172, -236, 1244], [-2154, -236, 1222]] {
        let hit = phys::decal_surface(m, center).expect("inside microwave wall");
        assert_eq!(hit.pos, center);
        assert!(hit.normal[0].abs() > 2700 && hit.normal[2].abs() > 2700);
        assert_eq!(hit.normal[1], 0);
        assert_ne!(hit.normal[0].signum(), hit.normal[2].signum());
    }
}
