// SPDX-License-Identifier: GPL-2.0-or-later
//! `HIT_REACH` bounds every hit box of every cooked model in every pose. Needs the cook output
//! (data/modelpack); a source-only checkout skips.

use hl_logic_tests::combat_defs::{hit_reach, HIT_REACH_CLIPS, N_MODEL_TYPES};
use psx_asset::hma1::Affine;
use psx_asset::hmd8::Model;

/// Barrels the game turns to its own angle: no bound.
const TURNED: core::ops::RangeInclusive<usize> = 20..=22;

/// The farthest hit box corner in the common clips.
fn reach(md: &Model) -> i32 {
    let Some(tracks) = md.tracks() else {
        return 0;
    };
    let mut far = 0i64;
    let mut bones = [Affine::ZERO; 80];
    let clips = md.clip_count().min(HIT_REACH_CLIPS);
    let samples = (0..clips).flat_map(|c| {
        (0..=tracks.model.clip_intervals(c) * 256)
            .step_by(64)
            .map(move |at| (c, at))
    });
    for (clip, at) in samples {
        let pose = md.pose(clip, clip, at, 0, &mut bones);
        for h in 0..md.hitbox_count() {
            let hit = md.hitbox(h);
            let bone = pose.bone(hit.bone, false, 0);
            let at = [bone.translation.x, bone.translation.y, bone.translation.z];
            for corner in 0..8 {
                let pick = |k: usize, lo: i16, hi: i16| {
                    i64::from(if corner >> k & 1 == 0 { lo } else { hi })
                };
                let v = [
                    pick(0, hit.bbmin.x, hit.bbmax.x),
                    pick(1, hit.bbmin.y, hit.bbmax.y),
                    pick(2, hit.bbmin.z, hit.bbmax.z),
                ];
                let mut d2 = 0;
                for k in 0..3 {
                    let row = bone.rotation.m[k];
                    let p = i64::from(at[k])
                        + ((0..3).map(|c| i64::from(row[c]) * v[c]).sum::<i64>() >> 12);
                    d2 += p * p;
                }
                far = far.max(d2);
            }
        }
    }
    let scale = (4096 / i32::from(md.local_to_world_q12()).max(1)).max(1);
    (far as f64).sqrt().ceil() as i32 / scale + 1
}

#[test]
fn every_cooked_hit_box_stays_inside_its_types_reach() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/modelpack");
    let Ok(variants) = std::fs::read_to_string(root.join("map-model-variants.txt")) else {
        eprintln!("no cooked models, skipping (source-only checkout)");
        return;
    };
    let mut models = std::collections::BTreeSet::new();
    for ty in 0..N_MODEL_TYPES {
        models.extend([(ty, 1300 + ty), (ty, 1500 + ty)]);
    }
    for line in variants
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let field: Vec<&str> = line.split('|').collect();
        models.insert((field[2].parse().unwrap(), field[3].parse().unwrap()));
    }
    let mut far = [0i32; N_MODEL_TYPES];
    for (ty, id) in models {
        let Ok(data) = std::fs::read(root.join(format!("chunk_{id}.psxm"))) else {
            continue;
        };
        let body = if &data[..4] == b"HMRG" {
            let n = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
            8..8 + n
        } else {
            0..data.len()
        };
        let md = Model::from_bytes_with_vertex_cap(&data.leak()[body], 4096);
        far[ty] = far[ty].max(reach(&md));
    }
    // Half a step of slack covers the poses between the samples.
    let want = far.iter().enumerate().map(|(ty, &r)| {
        let steps = (r + 4 + 7) / 8;
        if r <= 1 || steps > 64 || TURNED.contains(&ty) {
            0
        } else {
            steps
        }
    });
    let kept = (0..N_MODEL_TYPES).map(|ty| hit_reach(ty, 0).unwrap_or(0) / 8);
    assert_eq!(kept.collect::<Vec<_>>(), want.collect::<Vec<_>>());
}
