//! GoldSrc studio collision shared by actor traces and damage beams.
use psx_goldsrc::{hitbox_logic, model};
use psx_gte::math::{Mat3I16, Vec3I16};

#[inline(never)]
#[optimize(size)]
pub(crate) fn inverse_rotate_scaled(
    point: [i32; 3],
    origin: [i32; 3],
    rotation: &Mat3I16,
    scale: i32,
) -> [i32; 3] {
    let d = [
        point[0] - origin[0],
        point[1] - origin[1],
        point[2] - origin[2],
    ];
    [
        ((rotation.m[0][0] as i32 * d[0]
            + rotation.m[1][0] as i32 * d[1]
            + rotation.m[2][0] as i32 * d[2])
            >> 12)
            * scale,
        ((rotation.m[0][1] as i32 * d[0]
            + rotation.m[1][1] as i32 * d[1]
            + rotation.m[2][1] as i32 * d[2])
            >> 12)
            * scale,
        ((rotation.m[0][2] as i32 * d[0]
            + rotation.m[1][2] as i32 * d[1]
            + rotation.m[2][2] as i32 * d[2])
            >> 12)
            * scale,
    ]
}

#[inline(never)]
#[optimize(size)]
pub(crate) fn studio_box_fraction(
    start: [i32; 3],
    end: [i32; 3],
    bone: model::BoneTransform,
    mins: [i32; 3],
    maxs: [i32; 3],
) -> Option<i32> {
    let t = bone.translation;
    let origin = [i32::from(t.x), i32::from(t.y), i32::from(t.z)];
    let a = inverse_rotate_scaled(start, origin, &bone.rotation, 1);
    let b = inverse_rotate_scaled(end, origin, &bone.rotation, 1);
    hitbox_logic::ray_aabb_fraction_q12(a, b, mins, maxs)
}

#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_arch = "mips", link_section = ".text.kit.beam.segment")]
pub(crate) fn player_segment(
    bounds: &hl_format::beam::Bounds,
    pose: &hl_format::beam::Pose,
    start: [i32; 3],
    end: [i32; 3],
    pos: [i32; 3],
    rotation: &Mat3I16,
) -> Option<i32> {
    use hl_format::beam::SCALE;
    let a = inverse_rotate_scaled(start, pos, rotation, SCALE);
    let b = inverse_rotate_scaled(end, pos, rotation, SCALE);
    let mut best = 4096;
    for (tr, bounds) in pose.iter().zip(bounds) {
        let [x, y, z] = tr.translation;
        let bone = model::BoneTransform {
            rotation: Mat3I16 { m: tr.rotation },
            translation: Vec3I16::new(x, y, z),
        };
        if let Some(f) = studio_box_fraction(
            a,
            b,
            bone,
            bounds[0].map(i32::from),
            bounds[1].map(i32::from),
        ) {
            best = best.min(f);
        }
    }
    (best < 4096).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires newly cooked beam rooms"]
    fn player_beam_hits_follow_pose_and_leave_empty_hull_corners_clear() {
        use hl_format::beam::*;
        let rooms = std::env::var("HLPSX_ROOMS").unwrap_or_else(|_| "data/rooms".into());
        for (room, count) in [(24, 2), (36, 4)] {
            let m =
                crate::melee_trace_tests::load_room(&format!("{rooms}/room_{room}.psxc")).unwrap();
            let mut beams = 0;
            for i in 0..m.n_logic {
                let e = m.logic(i);
                if e.kind == crate::map::LOGIC_BEAM && e.aux_count >= 6 {
                    let ext = m.logic_aux(e.first_aux + 5);
                    assert_eq!(ext.delay_ticks & PLAYER != 0, ext.target > 0);
                    beams += usize::from(ext.target > 0);
                }
            }
            assert_eq!(beams, count);
            let data = m.beam_player().unwrap();
            let texture = std::fs::read(format!("{rooms}/room_{}.psxc", room + 1)).unwrap();
            let texture = texture.strip_suffix(MAGIC).unwrap();
            let vram = &texture[texture.len() - VRAM_BYTES..];
            let poses: std::vec::Vec<Pose> = (0..FRAMES)
                .map(|f| {
                    let words: [u16; 240] = core::array::from_fn(|i| {
                        let at = word_offset(f, i) * 2;
                        u16::from_le_bytes([vram[at], vram[at + 1]])
                    });
                    // The PS1 reads these same 240 halfwords in tile order.
                    unsafe { core::mem::transmute::<[u16; 240], Pose>(words) }
                })
                .collect();
            let rot = Mat3I16::rotate_y(0);
            let ray =
                |f, y, z| player_segment(data, &poses[f], [-80, y, z], [80, y, z], [0; 3], &rot);
            let neutral = stance(1, false, 1);
            let crouch = stance(1, true, 1);
            let mut empty = 0;
            let mut moved = 0;
            for y in -36..=36 {
                for z in -16..=16 {
                    let a = ray(neutral, y, z);
                    empty += usize::from(a.is_none());
                    moved += usize::from(a != ray(crouch, y, z));
                }
            }
            assert!(empty > 200 && moved > 200);
            assert!(ray(neutral, 0, 0).is_some());
            assert_ne!(ray(neutral, 29, 0), ray(crouch, 29, 0));
            for frame in 0..FRAMES {
                let [x, y, z] = poses[frame][11].translation.map(|v| i32::from(v) / SCALE);
                let f = player_segment(
                    data,
                    &poses[frame],
                    [x - 64, y, z],
                    [x + 64, y, z],
                    [0; 3],
                    &rot,
                );
                assert!(f.is_some(), "room {room}, head at frame {frame}");
            }
            println!("room {room} · {beams} damaging beams · {empty}/2409 rays clear · {moved} rays changed by duck");
        }
    }
}
