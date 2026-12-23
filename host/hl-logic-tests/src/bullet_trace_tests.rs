// SPDX-License-Identifier: GPL-2.0-or-later
//! Bullets against thin brushes of a real cooked room: c1a2's vent cover (brush entity 61),
//! two units thick, with four open slots across it. Needs the cook output (data/rooms); a source-only checkout skips.

use crate::melee_trace_tests::{load_room, mover};
use crate::phys;

/// c1a2 in play order (data/rooms/room_<2 * index>.psxc).
const C1A2_ROOM: &str = "data/rooms/room_36.psxc";
const VENT: usize = 61;

#[test]
fn every_bullet_aimed_at_a_slat_meets_the_vent() {
    let Some(m) = load_room(C1A2_ROOM) else {
        return;
    };
    let movers = [mover(m, VENT)];
    let (mut shots, mut missed) = (0, 0);
    // The hall in front of the vent, at a standing and a crouched eye.
    for x in (840..1120).step_by(7) {
        for eye_y in [-524, -512] {
            for (dy, dz) in [(0, 0), (0, 2), (1, -2), (-3, 1), (-5, -6), (1, 9)] {
                let eye = [x, eye_y, -400];
                let d = [823 - x, -512 + dy - eye_y, dz];
                let len = psx_math::int32::isqrt_i32(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
                let end = [0, 1, 2].map(|k| eye[k] + d[k] * 8192 / len);
                shots += 1;
                let hit = phys::trace_line(m, &movers, eye, end);
                if hit.is_none_or(|h| h.mover != VENT as i32) {
                    missed += 1;
                }
            }
        }
    }
    assert_eq!(missed, 0, "of {shots}");
}
