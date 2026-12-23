//! Cook the collision bones of models/player.mdl for the two maps with
//! damaging beams through Office Complex. Positions are player-centred,
//! unlike world actors whose render model is anchored at their feet.
use super::*;
use hl_format::beam::*;

fn sample(b: &[u8], name: &str, pitch: f32, phase: f32) -> Result<Vec<Mat34>, String> {
    let i = |o| i32le(b, o).unwrap_or(-1);
    let f = |o| f32le(b, o).unwrap_or(0.);
    let n = i(140) as usize;
    let bones = i(144) as usize;
    let seq = (0..i(164))
        .find_map(|idx| {
            let p = (i(168) + 176 * idx) as usize;
            let label = b.get(p..p + 32)?;
            (label.split(|&c| c == 0).next()? == name.as_bytes()).then_some(p)
        })
        .ok_or_else(|| format!("missing player sequence {name}"))?;
    let frames = i(seq + 56);
    let blends = i(seq + 120);
    let index = i(seq + 124) as usize;
    if !(1..=128).contains(&n)
        || bones > b.len()
        || bones + n * 112 > b.len()
        || frames <= 0
        || !(1..=2).contains(&blends)
        || i(seq + 156) != 0
        || index > b.len()
        || index + n * 12 * blends as usize > b.len()
    {
        return Err(format!("invalid player sequence {name}"));
    }
    let frame = (phase * (frames - 1) as f32).round() as usize;
    let start = f(seq + 136);
    let stop = f(seq + 144);
    let t = if blends == 2 && stop > start {
        ((pitch - start) / (stop - start)).clamp(0., 1.)
    } else {
        0.
    };
    let mut world = Vec::<Mat34>::with_capacity(n);
    for bi in 0..n {
        let bone = bones + 112 * bi;
        let read = |blend| {
            let a = index + (bi + n * blend) * 12;
            let channel = |d: usize| {
                let at = a + 2 * d;
                let off = u16::from_le_bytes([b[at], b[at + 1]]) as usize;
                let delta = if off == 0 {
                    0
                } else {
                    anim_value(b, a + off, frame)
                };
                f(bone + 64 + d * 4) + f(bone + 88 + d * 4) * f32::from(delta)
            };
            (
                [channel(0), channel(1), channel(2)],
                angle_quat([channel(3), channel(4), channel(5)]),
            )
        };
        let (mut pos, mut q) = read(0usize);
        if t > 0. {
            let (to, mut r) = read(1usize);
            for d in 0..3 {
                pos[d] += (to[d] - pos[d]) * t;
            }
            let mut dot = q.iter().zip(r).map(|(&a, b)| a * b).sum::<f32>();
            if dot < 0. {
                r = r.map(|v| -v);
                dot = -dot;
            }
            let (wa, wb) = if dot > 0.99999 {
                (1. - t, t)
            } else {
                let a = dot.acos();
                (((1. - t) * a).sin() / a.sin(), (t * a).sin() / a.sin())
            };
            for d in 0..4 {
                q[d] = wa * q[d] + wb * r[d];
            }
        }
        let local = (quat_mat(q), pos);
        let parent = i(bone + 32);
        world.push(if parent < 0 {
            local
        } else {
            concat(
                world.get(parent as usize).ok_or("bad player bone parent")?,
                &local,
            )
        });
    }
    Ok(world)
}

fn cook(b: &[u8]) -> Result<Vec<i16>, String> {
    if b.get(..4) != Some(b"IDST") || i32le(b, 4) != Some(10) || i32le(b, 156) != Some(BOXES as i32)
    {
        return Err("player.mdl must have the native twenty studio boxes".into());
    }
    let first = i32le(b, 160).ok_or("missing player hitbox table")? as usize;
    let mut bones = Vec::new();
    let mut words = Vec::with_capacity(BYTES / 2);
    let order = [0, 2, 1];
    for box_index in 0..BOXES {
        let p = first + box_index * 32;
        bones.push(i32le(b, p).ok_or("missing player hitbox")? as usize);
        for (offset, expand) in [(8, -0.5), (20, 0.5)] {
            for axis in order {
                let v = f32le(b, p + offset + axis * 4).ok_or("missing player bounds")?;
                // sv_clienttrace defaults to one unit of trace width.
                words.push(((v + expand) * SCALE as f32).round() as i16);
            }
        }
    }
    let mut emit = |name: &str, pitch: f32, phase: f32| -> Result<(), String> {
        let pose = sample(b, name, pitch, phase)?;
        for &bone in &bones {
            let (rot, tr) = pose.get(bone).ok_or("bad player hitbox bone")?;
            for row in order {
                for col in order {
                    words.push((rot[row][col] * 4096.).round() as i16);
                }
            }
            for axis in order {
                words.push((tr[axis] * SCALE as f32).round() as i16);
            }
        }
        Ok(())
    };
    for weapon in ["crowbar", "onehanded", "shotgun"] {
        for stance in ["ref", "crouch"] {
            for pitch in [-45., 0., 45.] {
                for phase in [0., 0.5] {
                    emit(&format!("{stance}_aim_{weapon}"), pitch, phase)?;
                }
                for phase in [0., 0.33, 0.67, 1.] {
                    emit(&format!("{stance}_shoot_{weapon}"), pitch, phase)?;
                }
            }
        }
    }
    for k in 0..4 {
        emit("look_idle", 0., k as f32 / 4.)?;
    }
    for k in 0..6 {
        emit("jump", 0., k as f32 / 5.)?;
    }
    if words.len() * 2 != BYTES {
        return Err("player pose size mismatch".into());
    }
    Ok(words)
}

fn append_texture(tex: &mut Vec<u8>, words: &[i16]) {
    let at = tex.len();
    tex.resize(at + VRAM_BYTES, 0);
    for (frame, pose) in words[BOUNDS_BYTES / 2..]
        .chunks_exact(POSE_BYTES / 2)
        .enumerate()
    {
        for (i, w) in pose.iter().enumerate() {
            let offset = at + word_offset(frame, i) * 2;
            tex[offset..offset + 2].copy_from_slice(&w.to_le_bytes());
        }
    }
    tex.extend_from_slice(MAGIC);
}

pub(super) fn append(
    logic: &mut LogicCook,
    path: &str,
    texture: Option<&mut Vec<u8>>,
) -> Result<(), String> {
    let root = std::path::Path::new(path)
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or("no player model root")?;
    let b = std::fs::read(root.join("models/player.mdl")).map_err(|e| e.to_string())?;
    let words = cook(&b)?;
    for rec in &logic.ents {
        if rec.kind == LOGIC_BEAM && rec.aux_count >= 6 {
            let ext = &mut logic.aux[rec.first_aux as usize + 5];
            if ext.target > 0 {
                ext.delay_ticks |= PLAYER;
            }
        }
    }
    if let Some(tex) = texture {
        append_texture(tex, &words);
    }
    for pair in words[..BOUNDS_BYTES / 2].chunks_exact(2) {
        logic.aux.push(LogicAuxRec {
            target: pair[0] as u16,
            delay_ticks: pair[1] as u16,
        });
    }
    Ok(())
}

#[test]
#[ignore = "requires the original model via HL_DIR"]
fn player_boxes_follow_pitch_stance_and_fire() {
    let file =
        std::path::PathBuf::from(std::env::var_os("HL_DIR").unwrap()).join("models/player.mdl");
    let b = std::fs::read(file).unwrap();
    let words = cook(&b).unwrap();
    let mut texture = b"HLTX".to_vec();
    append_texture(&mut texture, &words);
    assert_eq!(&texture[..4], b"HLTX");
    let tiles = texture[4..].strip_suffix(MAGIC).unwrap();
    assert_eq!(tiles.len(), VRAM_BYTES);
    // Reconstruct the GPU's rectangular read independently of the packing function.
    for f in 0..FRAMES {
        let (x, y) = tile(f);
        let mut fetched = Vec::new();
        for row in 0..4 {
            let at = ((usize::from(y) + row) * WIDTH + usize::from(x)) * 2;
            fetched.extend(
                tiles[at..at + 128]
                    .chunks_exact(2)
                    .map(|w| i16::from_le_bytes([w[0], w[1]])),
            );
        }
        let start = (BOUNDS_BYTES + f * POSE_BYTES) / 2;
        assert_eq!(
            &fetched[..POSE_BYTES / 2],
            &words[start..start + POSE_BYTES / 2]
        );
        assert!(fetched[POSE_BYTES / 2..].iter().all(|w| *w == 0));
    }
    let pose = |idx| &words[BOXES * 6 + idx * BOXES * 12..BOXES * 6 + (idx + 1) * BOXES * 12];
    for weapon in 0..3 {
        let neutral = stance(weapon, false, 1);
        assert_ne!(pose(neutral), pose(stance(weapon, true, 1)));
        assert_ne!(pose(neutral), pose(stance(weapon, false, 0)));
        assert_ne!(pose(neutral), pose(stance(weapon, false, 2)));
        assert_ne!(pose(neutral), pose(neutral + 3));
        let head_y = |idx| pose(idx)[11 * 12 + 10] as i32;
        assert!(head_y(neutral) > head_y(stance(weapon, true, 1)));
    }
    assert_ne!(pose(JUMP), pose(FRAMES - 1));
    assert_eq!(words.len() * 2, BYTES);
}
