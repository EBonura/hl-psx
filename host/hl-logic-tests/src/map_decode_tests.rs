// SPDX-License-Identifier: GPL-2.0-or-later
//! Render-node and patch decoding against cooked chapters.

use crate::{
    map::{Map, PackedLoopVert},
    melee_trace_tests::load_room,
};

#[test]
fn point_trace_plane_pairs_match_independent_point_queries() {
    // Opening tram, cascade aftermath, bridge and Office laboratory.
    for room_id in [0, 22, 30, 36] {
        let Some(m) = load_room(&format!("data/rooms/room_{room_id}.psxc")) else {
            return;
        };
        for i in 0..m.n_nodes {
            let n = m.node_inline(i);
            let side = |v: [i32; 3]| {
                let sum = n.n[0] as i32 * v[0] + n.n[1] as i32 * v[1] + n.n[2] as i32 * v[2];
                (sum >> (crate::map::PLANE_NORMAL_FRAC_BITS - 5)).wrapping_sub(n.dist_q5)
            };
            let r = i as i32 % 8192 - 4096;
            for (a, b) in [
                ([0; 3], [-1; 3]),
                ([r, 3 * r, -r], [r + 1, 3 * r - 1, -r + 2]),
                ([-16000, 16000, -16000], [16000, -16000, 16000]),
            ] {
                let pair = m.node_segment_q5(i, a, b);
                assert_eq!(pair, (side(a), side(b), n.c0, n.c1));
                let lo = std::array::from_fn(|k| a[k].min(b[k]));
                let hi = std::array::from_fn(|k| a[k].max(b[k]));
                let distances: [i32; 8] = std::array::from_fn(|bits| {
                    side(std::array::from_fn(|k| {
                        if bits & (1 << k) == 0 {
                            lo[k]
                        } else {
                            hi[k]
                        }
                    }))
                });
                assert_eq!(
                    m.node_box_q5(i, lo, hi),
                    (
                        *distances.iter().min().unwrap(),
                        *distances.iter().max().unwrap(),
                        n.c0,
                        n.c1,
                    )
                );
                assert_eq!(m.node_side_q5(i, a), (pair.0, pair.2, pair.3));
                assert_eq!(m.node_side_q5(i, b), (pair.1, pair.2, pair.3));
            }
        }
    }
}

/// Needs the cooked rooms. The light state is guest-global and must be
/// exercised alone, even when running only the ignored tests.
#[test]
#[ignore = "run cooked_patch_lighting alone with --ignored --test-threads=1"]
fn cooked_patch_lighting() {
    let (mut patches, mut dynamic) = (0, 0);
    for room_id in (0..206).step_by(2) {
        let m = load_room(&format!("data/rooms/room_{room_id}.psxc")).unwrap();
        m.expand_light_palette();
        Map::reset_lightstyles();
        for (step, on) in [(0, 0), (3, u32::MAX), (11, 0x5555_5555)] {
            m.tick_lightstyles(step, on);
            for face in 0..m.n_faces {
                if !m.face_is_patch(face) {
                    continue;
                }
                m.select_dynamic_face(face);
                let (base, count) = m.face_tris(face);
                for p in 0..count {
                    let first = base + 4 * p;
                    let mut q = [PackedLoopVert::EMPTY; 4];
                    let blocked = m.patch_corners(first, &mut q);
                    for i in 0..4 {
                        let v = m.loop_vert(first + i);
                        assert_eq!((q[i].idx, q[i].uv, q[i].rgb), (v.idx, v.uv, v.rgb));
                        let bit = [0, 1, 3, 2][i];
                        assert_eq!(
                            (blocked >> bit) & 1,
                            (m.loop_vert_idx(first + i) >> 14) as u8 & 1
                        );
                    }
                    patches += 1;
                    dynamic += usize::from(Map::dynamic_loop_active());
                }
            }
        }
        Map::reset_dynamic_face();
        Map::reset_lightstyles();
    }
    eprintln!("{patches} cooked patch states, {dynamic} dynamically lit");
    assert!(dynamic > 0);
}
