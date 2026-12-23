use crate::generators::bsp_entities;
use crate::Result;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const SPR_MAX: usize = 64;
const MAX_FRAMES: usize = 6;
const MAX_SPRITES_PER_MAP: usize = 12;
const MAX_FRAMES_PER_MAP: usize = 49;
// Per-map voice packs now span 3100..3202 (103 maps). Keep a full namespace
// gap so adding training maps cannot collide with per-map sprite chunks.
const CHUNK_BASE: usize = 3300;
const EXPLOSION_CHUNK: usize = 3002;
/// Frames the explosion itself keeps; the weapon sprites follow them in the pack.
const EXPLOSION_FRAMES: usize = 15;
const STEAM_FRAMES: usize = 16;
/// Resident decal splats (decals.wad), loaded every map like the explosion.
const DECAL_CHUNK: usize = 3004;
/// The weapon effects' sprites, resident on every map in the explosion's pack
/// (sprites 1.. of it): the tripmine and laser beams, the designator dot, the
/// glows, the Tau Cannon's beam, the Gluon Gun's beam and its flare, and one
/// full-grown frame of steam1, the explosions' smoke puff (TE_SMOKE), plus
/// the underwater grenade's bubble even in rooms without env_bubbles. (name,
/// first decoded frame, frames kept; `decode` keeps every second of steam1's
/// 16, so its 4 is frame 8)
const WEAPON_SPRITES: [(&str, usize, usize); 8] = [
    ("laserbeam.spr", 0, 1),
    ("laserdot.spr", 0, 1),
    ("hotglow.spr", 0, 1),
    ("smoke.spr", 0, 1),
    ("xbeam1.spr", 0, 1),
    ("xspark1.spr", 0, 4),
    ("steam1.spr", 4, 1),
    ("bubble.spr", 0, 1),
];
/// The SDK's random choices, in the order the runtime indexes them: bullet and
/// crowbar hits take DECAL_GUNSHOT1 + RANDOM_LONG(0,4) (CBaseEntity::DamageDecal),
/// red blood DECAL_BLOOD1 + RANDOM_LONG(0,5) and yellow blood DECAL_YBLOOD1 +
/// RANDOM_LONG(0,5) (UTIL_BloodDecalTrace), blasts DECAL_SCORCH1 or 2
/// (CGrenade::Explode, CEnvExplosion::Use) and hits on glass DECAL_GLASSBREAK1
/// + RANDOM_LONG(0,2) (CBreakable::DamageDecal).
const DECAL_FAMILIES: [(&str, usize); 5] = [
    ("{shot", 5),
    ("{blood", 6),
    ("{yblood", 6),
    ("{scorch", 2),
    ("{break", 3),
];
/// Every decal shares one 128x128 4bpp texture (one atlas window):
/// blood splats resampled into 32x32 cells in the top 96 rows; the bottom 32
/// rows hold the two scorches as 32x32 cells, then the gunshot holes at their
/// native 16x16 and the glass cracks reduced to 16x16, two rows of four.
const DECAL_ATLAS: usize = 128;

#[derive(Clone)]
struct Frame {
    width: usize,
    height: usize,
    indices: Vec<u8>,
    palette: Vec<[u8; 3]>,
}

#[derive(Clone)]
struct Sprite {
    source_frames: usize,
    texture_format: i32,
    blend: u8,
    base_width: u16,
    base_height: u16,
    frames: Vec<Frame>,
}

struct Crushed {
    width: u16,
    height: u16,
    clut: [u16; 16],
    pixels: Vec<u8>,
}

fn i32le(data: &[u8], offset: usize) -> Result<i32> {
    Ok(i32::from_le_bytes(
        data.get(offset..offset + 4)
            .ok_or("short i32")?
            .try_into()?,
    ))
}

fn u16le(data: &[u8], offset: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        data.get(offset..offset + 2)
            .ok_or("short u16")?
            .try_into()?,
    ))
}

fn push_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn bgr555(color: [u8; 3]) -> u16 {
    ((color[2] as u16 >> 3) << 10) | ((color[1] as u16 >> 3) << 5) | (color[0] as u16 >> 3)
}

fn find_case_insensitive(directory: &Path, wanted: &str) -> Result<Option<PathBuf>> {
    let wanted = wanted
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(wanted)
        .to_ascii_lowercase();
    let wanted = if wanted.ends_with(".spr") {
        wanted
    } else {
        format!("{wanted}.spr")
    };
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(current)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .file_name()
                .and_then(|v| v.to_str())
                .map(|v| v.eq_ignore_ascii_case(&wanted))
                == Some(true)
            {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

fn decode(path: &Path) -> Result<Sprite> {
    decode_frames(path, MAX_FRAMES)
}

fn decode_frames(path: &Path, limit: usize) -> Result<Sprite> {
    let data = fs::read(path)?;
    if data.len() < 42 || &data[..4] != b"IDSP" {
        return Err(format!("{}: not an IDSP sprite", path.display()).into());
    }
    let texture_format = i32le(&data, 12)?;
    let base_width = i32le(&data, 20)?.clamp(0, u16::MAX as i32) as u16;
    let base_height = i32le(&data, 24)?.clamp(0, u16::MAX as i32) as u16;
    let frame_count = i32le(&data, 28)?.max(0) as usize;
    let color_count = u16le(&data, 40)? as usize;
    let palette_at = 42usize;
    if palette_at + color_count * 3 > data.len() {
        return Err("sprite palette exceeds file".into());
    }
    let palette: Vec<[u8; 3]> = data[palette_at..palette_at + color_count * 3]
        .chunks_exact(3)
        .map(|v| [v[0], v[1], v[2]])
        .collect();
    let mut cursor = palette_at + color_count * 3;
    let max_frames = if matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("blood.spr" | "bloodspray.spr" | "bubble.spr")
    ) {
        frame_count
    } else {
        limit
    };
    let step = if frame_count > max_frames {
        (frame_count / max_frames).max(1)
    } else {
        1
    };
    let mut frames = Vec::new();
    for frame_index in 0..frame_count {
        let group = i32le(&data, cursor)?;
        cursor += 4;
        if group != 0 {
            let count = i32le(&data, cursor)?.max(0) as usize;
            cursor += 4 + count * 4;
        }
        let width = i32le(&data, cursor + 8)?;
        let height = i32le(&data, cursor + 12)?;
        cursor += 16;
        if width <= 0 || height <= 0 {
            return Err("invalid sprite frame size".into());
        }
        let size = width as usize * height as usize;
        let indices = data
            .get(cursor..cursor + size)
            .ok_or("sprite frame exceeds file")?
            .to_vec();
        cursor += size;
        if frame_index % step == 0 && frames.len() < max_frames {
            frames.push(Frame {
                width: width as usize,
                height: height as usize,
                indices,
                palette: palette.clone(),
            });
        }
    }
    Ok(Sprite {
        source_frames: frame_count,
        texture_format,
        blend: u8::from(texture_format == 1),
        base_width,
        base_height,
        frames,
    })
}

fn median_cut(mut colors: Vec<[u8; 3]>, count: usize) -> Vec<[u8; 3]> {
    if colors.is_empty() {
        return vec![[0, 0, 0]];
    }
    let mut boxes = vec![std::mem::take(&mut colors)];
    while boxes.len() < count {
        let mut best = None;
        for (index, colors) in boxes.iter().enumerate() {
            if colors.len() < 2 {
                continue;
            }
            let mut mins = [u8::MAX; 3];
            let mut maxs = [u8::MIN; 3];
            for color in colors {
                for channel in 0..3 {
                    mins[channel] = mins[channel].min(color[channel]);
                    maxs[channel] = maxs[channel].max(color[channel]);
                }
            }
            let (channel, extent) = (0..3)
                .map(|channel| (channel, maxs[channel] - mins[channel]))
                .max_by_key(|v| v.1)
                .unwrap();
            if best.map(|(_, _, old)| extent > old).unwrap_or(true) {
                best = Some((index, channel, extent));
            }
        }
        let Some((index, channel, _)) = best else {
            break;
        };
        boxes[index].sort_unstable_by_key(|color| color[channel]);
        let middle = boxes[index].len() / 2;
        let right = boxes[index].split_off(middle);
        boxes.insert(index + 1, right);
    }
    boxes
        .into_iter()
        .map(|colors| {
            let mut sum = [0u64; 3];
            for color in &colors {
                for channel in 0..3 {
                    sum[channel] += color[channel] as u64;
                }
            }
            [
                (sum[0] / colors.len() as u64) as u8,
                (sum[1] / colors.len() as u64) as u8,
                (sum[2] / colors.len() as u64) as u8,
            ]
        })
        .collect()
}

fn nearest(palette: &[[u8; 3]], color: [u8; 3]) -> u8 {
    palette
        .iter()
        .enumerate()
        .min_by_key(|(_, candidate)| {
            (0..3)
                .map(|channel| {
                    let delta = color[channel] as i32 - candidate[channel] as i32;
                    delta * delta
                })
                .sum::<i32>()
        })
        .map(|v| v.0 as u8)
        .unwrap_or(0)
}

fn power_of_two_at_most(value: usize, cap: usize) -> usize {
    let limit = value.min(cap);
    let mut result = 2usize;
    while result * 2 <= limit {
        result *= 2;
    }
    result
}

fn crush(frame: &Frame, blend: u8, cap: usize) -> Crushed {
    let width = power_of_two_at_most(frame.width, cap);
    let height = power_of_two_at_most(frame.height, cap);
    let mut colors = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let index = frame.indices
                [(y * frame.height / height) * frame.width + x * frame.width / width]
                as usize;
            colors.push(frame.palette.get(index).copied().unwrap_or([0, 0, 0]));
        }
    }
    let mut palette = median_cut(colors.clone(), 16);
    if blend == 1 {
        if let Some((darkest, _)) = palette
            .iter()
            .enumerate()
            .min_by_key(|(_, color)| color.iter().map(|&v| v as u16).sum::<u16>())
        {
            palette[darkest] = [0, 0, 0];
        }
    }
    let mut clut = [0u16; 16];
    for (output, color) in clut.iter_mut().zip(&palette) {
        *output = bgr555(*color) | if blend == 1 { 0x8000 } else { 0 };
    }
    let mut pixels = Vec::with_capacity(width * height / 2);
    for pair in colors.chunks(2) {
        let low = nearest(&palette, pair[0]);
        let high = pair
            .get(1)
            .map(|&color| nearest(&palette, color))
            .unwrap_or(0);
        pixels.push(low | (high << 4));
    }
    Crushed {
        width: width as u16,
        height: height as u16,
        clut,
        pixels,
    }
}

/// SPR_INDEXALPHA uses the index as opacity and the final palette colour
/// as its tint. PS1 represents nearest clear/half/opaque opacity; only the
/// half entry sets STP, so Average does not blend the opaque texels.
fn crush_bubble(frame: &Frame, cap: usize) -> Crushed {
    let width = power_of_two_at_most(frame.width, cap);
    let height = power_of_two_at_most(frame.height, cap);
    let tint = frame.palette.last().copied().unwrap_or([255; 3]);
    let opaque = bgr555(tint).max(1);
    let mut clut = [0u16; 16];
    clut[1] = opaque | 0x8000;
    clut[2] = opaque;
    let mut indices = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let alpha =
                frame.indices[(y * frame.height / height) * frame.width + x * frame.width / width];
            indices.push(if alpha < 64 {
                0
            } else if alpha < 192 {
                1
            } else {
                2
            });
        }
    }
    let pixels = indices
        .chunks(2)
        .map(|p| p[0] | (p.get(1).copied().unwrap_or(0) << 4))
        .collect();
    Crushed {
        width: width as u16,
        height: height as u16,
        clut,
        pixels,
    }
}

fn texture_blob(frame: &Crushed) -> Vec<u8> {
    let mut output = Vec::with_capacity(4 + 32 + frame.pixels.len());
    push_u16(&mut output, frame.width);
    push_u16(&mut output, frame.height);
    for color in frame.clut {
        push_u16(&mut output, color);
    }
    output.extend_from_slice(&frame.pixels);
    output
}

/// Per-map sprite list. The bool marks names referenced by env_beam/env_laser:
/// GoldSrc renders beams additive regardless of the .spr texFormat (lgtning.spr
/// is SPR_NORMAL), so beam textures must take the additive CLUT path in crush().
/// The same holds for an env_shooter's sprite gibs drawn additive or as glows.
fn map_sprite_names(bsp: &Path) -> Result<(Vec<(String, bool)>, bool, bool)> {
    const CLASSES: [&str; 7] = [
        "env_sprite",
        "env_glow",
        "env_spark",
        "env_explosion",
        "cycler_sprite",
        "env_beam",
        "env_laser",
    ];
    let mut seen = HashMap::<String, usize>::new();
    let mut result: Vec<(String, bool)> = Vec::new();
    let mut required_effects = false;
    let mut wet = false;
    let mut steam = false;
    for entity in bsp_entities(bsp)? {
        let class = entity.get("classname").map(String::as_str).unwrap_or("");
        if class == "env_explosion" {
            let flags = entity
                .get("spawnflags")
                .and_then(|v| v.trim().parse::<i32>().ok())
                .unwrap_or(0);
            steam |= flags & 8 == 0;
        }
        // Same brush-water selection as hl-bsp. A moving train may carry water.
        let skin = entity
            .get("skin")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .unwrap_or(0.0) as i32;
        wet |= (class == "func_water" && skin != -1) || (class == "func_train" && skin == -3);
        if class == "env_funnel" {
            if let Some(&i) = seen.get("flare6.spr") {
                result[i].1 = true;
            } else {
                seen.insert("flare6.spr".to_string(), result.len());
                result.push(("flare6.spr".to_string(), true));
            }
            required_effects = true;
            continue;
        }
        if class == "env_bubbles" {
            if !seen.contains_key("bubble.spr") {
                seen.insert("bubble.spr".to_string(), result.len());
                result.push(("bubble.spr".to_string(), true));
            }
            required_effects = true; // required effect textures share the same fail-closed limits
            continue;
        }
        if class == "env_blood" {
            required_effects = true;
            for base in ["bloodspray.spr", "blood.spr"] {
                if let Some(&i) = seen.get(base) {
                    result[i].1 = true;
                } else {
                    seen.insert(base.to_string(), result.len());
                    result.push((base.to_string(), true));
                }
            }
            continue;
        }
        // CEnvShooter::CreateGib: a sprite shootmodel flies as sprite gibs
        // drawn with the shooter's own render mode, so an additive or glow
        // shooter takes the additive texture path whatever the .spr says.
        let shooter = class == "env_shooter";
        if !CLASSES.contains(&class) && !shooter {
            continue;
        }
        let is_beam = class == "env_beam"
            || class == "env_laser"
            || (shooter && matches!(entity.get("rendermode").map(|m| m.trim()), Some("3" | "5")));
        let model = entity
            .get(if shooter { "shootmodel" } else { "model" })
            .or_else(|| entity.get("texture"))
            .cloned()
            .unwrap_or_default();
        if !model.to_ascii_lowercase().ends_with(".spr") {
            continue;
        }
        let base = model
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&model)
            .to_ascii_lowercase();
        match seen.get(&base) {
            Some(&i) => result[i].1 |= is_beam,
            None => {
                seen.insert(base.clone(), result.len());
                result.push((base, is_beam));
            }
        }
    }
    if required_effects && result.len() > MAX_SPRITES_PER_MAP {
        return Err("effect resources exceed per-map sprite residency".into());
    }
    result.truncate(MAX_SPRITES_PER_MAP);
    Ok((result, wet || has_water_leaf(&fs::read(bsp)?)?, steam))
}

// BSP30 lump 10. Slime and lava do not select the underwater explosion.
fn has_water_leaf(data: &[u8]) -> Result<bool> {
    let at = usize::try_from(i32le(data, 84)?)?;
    let len = usize::try_from(i32le(data, 88)?)?;
    if len % 28 != 0 {
        return Err("partial BSP leaf".into());
    }
    let leaves = data.get(at..at + len).ok_or("leaf lump outside BSP")?;
    Ok(leaves
        .chunks_exact(28)
        .any(|leaf| leaf[..4] == (-3i32).to_le_bytes()))
}

fn write_pack(
    output: &Path,
    records: &[(u8, u8, u16, u16, u16, u16, u16)],
    frames: &[Vec<u8>],
) -> Result<()> {
    let mut blob = Vec::new();
    blob.extend_from_slice(b"HSPR");
    push_u16(&mut blob, records.len() as u16);
    push_u16(&mut blob, frames.len() as u16);
    for &(frame_count, blend, first, base_width, base_height, width, height) in records {
        blob.push(frame_count);
        blob.push(blend);
        for value in [first, base_width, base_height, width, height] {
            push_u16(&mut blob, value);
        }
    }
    for frame in frames {
        blob.extend_from_slice(frame);
    }
    fs::write(output, blob)?;
    Ok(())
}

fn build_explosion(valve: &Path, output: &Path) -> Result<()> {
    let sprites = valve.join("sprites");
    let path = find_case_insensitive(&sprites, "zerogxplode.spr")?
        .or(find_case_insensitive(&sprites, "s_explod.spr")?)
        .ok_or("explosion sprite not found")?;
    // The map decoder samples six frames. The resident effect plays the full
    // original sequence, followed by weapon sprites with a fixed base slot.
    let sprite = decode_frames(&path, EXPLOSION_FRAMES)?;
    if sprite.frames.len() != EXPLOSION_FRAMES {
        return Err(format!("expected {EXPLOSION_FRAMES} frames in {}", path.display()).into());
    }
    let crushed: Vec<Crushed> = sprite
        .frames
        .iter()
        .map(|frame| crush(frame, 1, 32))
        .collect();
    let mut records = vec![(
        crushed.len() as u8,
        1,
        0,
        sprite.base_width,
        sprite.base_height,
        crushed[0].width,
        crushed[0].height,
    )];
    let mut frames: Vec<Vec<u8>> = crushed.iter().map(texture_blob).collect();
    // Then the weapon effects' sprites, frame numbers counted from the pack's start.
    for (name, first, keep) in WEAPON_SPRITES {
        let path = find_case_insensitive(&sprites, name)?
            .ok_or_else(|| format!("weapon sprite {name} not found"))?;
        let sprite = decode(&path)?;
        let bubble = name == "bubble.spr";
        if bubble && (sprite.texture_format != 2 || sprite.base_width != 16) {
            return Err("expected the 16-pixel index-alpha weapon bubble".into());
        }
        let crushed: Vec<Crushed> = sprite
            .frames
            .iter()
            .skip(first)
            .take(keep)
            .map(|frame| {
                if bubble {
                    crush_bubble(frame, SPR_MAX)
                } else {
                    crush(frame, 1, SPR_MAX)
                }
            })
            .collect();
        if crushed.is_empty() {
            return Err(format!("weapon sprite {name} has no frames").into());
        }
        records.push((
            crushed.len() as u8,
            (!bubble) as u8,
            (frames.len() - EXPLOSION_FRAMES) as u16,
            sprite.base_width,
            sprite.base_height,
            crushed[0].width,
            crushed[0].height,
        ));
        frames.extend(crushed.iter().map(texture_blob));
    }
    write_pack(
        &output.join(format!("chunk_{EXPLOSION_CHUNK}.psxa")),
        &records,
        &frames,
    )?;
    println!(
        "resident explosion and weapon sprites -> chunk_{EXPLOSION_CHUNK} ({}, {} frames)",
        path.display(),
        frames.len()
    );
    Ok(())
}

/// Mip level 0 of every `{` decal in a WAD3, by lower-case name.
fn wad_decals(path: &Path) -> Result<HashMap<String, (usize, usize, Vec<u8>)>> {
    let data = fs::read(path)?;
    if data.len() < 12 || &data[..4] != b"WAD3" {
        return Err(format!("{}: not a WAD3", path.display()).into());
    }
    let count = i32le(&data, 4)?.max(0) as usize;
    let directory = i32le(&data, 8)?.max(0) as usize;
    let mut out = HashMap::new();
    for i in 0..count {
        let entry = directory + i * 32;
        let at = i32le(&data, entry)?.max(0) as usize;
        let raw = data.get(entry + 16..entry + 32).ok_or("short WAD entry")?;
        let name = raw
            .split(|&b| b == 0)
            .next()
            .map(|v| String::from_utf8_lossy(v).to_ascii_lowercase())
            .unwrap_or_default();
        if !name.starts_with('{') {
            continue;
        }
        let width = i32le(&data, at + 16)?.max(0) as usize;
        let height = i32le(&data, at + 20)?.max(0) as usize;
        let mip0 = at + i32le(&data, at + 24)?.max(0) as usize;
        let pixels = data
            .get(mip0..mip0 + width * height)
            .ok_or("decal exceeds WAD")?
            .to_vec();
        out.insert(name, (width, height, pixels));
    }
    Ok(out)
}

/// One `size`x`size` cell of GoldSrc decal coverage. A `{` decal's texel index
/// is its alpha (the colour is the palette's last entry), so each cell texel is
/// the mean alpha of the source block it covers, reduced to three PS1 classes:
/// clear (index 0, CLUT 0x0000), half (semi-transparent), full (opaque).
fn decal_cell(width: usize, height: usize, alpha: &[u8], size: usize, coverage: bool) -> Vec<u8> {
    let mut cell = vec![0u8; size * size];
    for y in 0..size {
        let mut error = 0;
        for col in 0..size {
            let x = if y % 2 == 0 { col } else { size - 1 - col };
            let x0 = x * width / size;
            let x1 = ((x + 1) * width / size).max(x0 + 1);
            let y0 = y * height / size;
            let y1 = ((y + 1) * height / size).max(y0 + 1);
            let mut sum = 0usize;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    sum += alpha[sy * width + sx] as usize;
                }
            }
            let mean = sum / ((x1 - x0) * (y1 - y0));
            cell[y * size + x] = if coverage {
                // Only the center of SCORCH3 lands on the broken computer.
                // Keep its partial opacity instead of rounding it all to
                // black. Carry the error in half-blend steps along the row.
                let value = mean as i32 * 2 + error;
                let step = ((value + 127) / 255).clamp(0, 2);
                error = value - step * 255;
                [0, 1, 8][step as usize]
            } else if mean >= 150 {
                8
            } else if mean >= 50 {
                1
            } else {
                0
            };
        }
    }
    cell
}

fn decal_palettes(atlas: &mut [u8]) -> Result<[u16; 16]> {
    // Store the additional palette in 16 unused words of the same upload.
    // White and half-white are made of 7/F nibbles. Both palettes decode
    // 7 and F as transparent, so no mark gains pixels from the palette.
    let strip = &mut atlas[96 * DECAL_ATLAS..][..64];
    if strip.iter().any(|&x| x != 0) {
        return Err("named decal palette overlaps a visible mark".into());
    }
    let mut clut = [0u16; 16];
    for (i, entry) in clut.iter_mut().enumerate() {
        if i & 6 == 6 {
            continue;
        }
        *entry = match i & 9 {
            1 => 0xffff,
            8 => 0x7fff,
            _ => 0,
        };
        let white = match i & 6 {
            2 => 0xffff,
            4 => 0x7fff,
            _ => 0,
        };
        for j in 0..4 {
            strip[4 * i + j] = ((white >> (4 * j)) & 15) as u8;
        }
    }
    Ok(clut)
}

#[test]
fn named_decal_palette_does_not_paint_existing_marks() {
    let mut atlas = vec![0; DECAL_ATLAS * DECAL_ATLAS];
    let start = 96 * DECAL_ATLAS;
    atlas[start + 63] = 8;
    assert!(decal_palettes(&mut atlas).is_err());
    atlas[start + 63] = 0;
    let original = decal_palettes(&mut atlas).unwrap();
    let strip = &atlas[start..start + 64];
    let alternate =
        |i: usize| (0..4).fold(0u16, |v, j| v | (u16::from(strip[i * 4 + j]) << (4 * j)));
    for (a, base) in [(0, 0), (1, 0xffff), (8, 0x7fff)] {
        for (b, extra) in [(0, 0), (2, 0xffff), (4, 0x7fff)] {
            assert_eq!(original[a | b], base);
            assert_eq!(alternate(a | b), extra);
        }
    }
    for &i in strip {
        assert_eq!(original[usize::from(i)], 0);
        assert_eq!(alternate(usize::from(i)), 0);
    }
}

/// Pack "HDCL": magic | u8 decals | u8 per family (shot, blood, yblood,
/// scorch, glass, named scorch3, bigblood) | per decal u8 u, v, cell size, half-size in world
/// units (a decal is drawn one unit per source texel) | pad to 4 | one texture blob
/// (u16 w,h | u16 clut[16] | u8 pix4). The runtime tints each decal with its
/// vertex colour, so the CLUT is white.
fn build_decals(valve: &Path, output: &Path) -> Result<()> {
    let wad = valve.join("decals.wad");
    let decals = wad_decals(&wad)?;
    let mut atlas = vec![0u8; DECAL_ATLAS * DECAL_ATLAS];
    let mut records = Vec::new();
    let mut family_counts = Vec::new();
    let (mut splats, mut small, mut wide) = (0usize, 0usize, 0usize);
    for (prefix, count) in DECAL_FAMILIES {
        for n in 1..=count {
            let name = format!("{prefix}{n}");
            let (w, h, alpha) = decals
                .get(&name)
                .ok_or_else(|| format!("{}: {name} missing", wad.display()))?;
            let (size, cx, cy) = match prefix {
                "{shot" | "{break" => {
                    small += 1;
                    let k = small - 1;
                    (16, 64 + (k % 4) * 16, DECAL_ATLAS - 32 + (k / 4) * 16)
                }
                "{scorch" => {
                    wide += 1;
                    (32, (wide - 1) * 32, DECAL_ATLAS - 32)
                }
                _ => {
                    splats += 1;
                    (32, ((splats - 1) % 4) * 32, ((splats - 1) / 4) * 32)
                }
            };
            let bottom = if size == 32 && prefix != "{scorch" {
                DECAL_ATLAS - 32
            } else {
                DECAL_ATLAS
            };
            if cx + size > DECAL_ATLAS || cy + size > bottom || wide > 2 {
                return Err("decal atlas overflow".into());
            }
            let cell = decal_cell(*w, *h, alpha, size, false);
            for y in 0..size {
                for x in 0..size {
                    atlas[(cy + y) * DECAL_ATLAS + cx + x] = cell[y * size + x];
                }
            }
            records.extend_from_slice(&[
                cx as u8,
                cy as u8,
                size as u8,
                ((*w.max(h)) / 2).clamp(1, 255) as u8,
            ]);
        }
        family_counts.push(count as u8);
    }
    // Use bits 1 and 2 for the named 64x64 marks. The original 22 cells
    // use only bits 0 and 3, so the two masks can coexist in one texel.
    // Keep their family sizes unchanged: weapon blasts only roll scorch1/2.
    family_counts.extend([1, 2]);
    for (name, u, v) in [
        ("{scorch3", 0, 0),
        ("{bigblood1", 64, 0),
        ("{bigblood2", 64, 64),
    ] {
        let (w, h, alpha) = decals.get(name).ok_or_else(|| format!("{name} missing"))?;
        if w != h {
            return Err(format!("{name} must be square").into());
        }
        let mask = decal_cell(*w, *h, alpha, 64, name == "{scorch3");
        for (i, value) in mask.into_iter().enumerate() {
            atlas[(v + i / 64) * DECAL_ATLAS + u + i % 64] |= match value {
                0 => 0,
                1 => 2,
                8 => 4,
                _ => unreachable!(),
            };
        }
        records.extend([u as u8, v as u8, 64, (w / 2) as u8]);
    }
    let clut = decal_palettes(&mut atlas)?;
    let mut blob = Vec::new();
    blob.extend_from_slice(b"HDCL");
    blob.push((records.len() / 4) as u8);
    blob.extend_from_slice(&family_counts);
    assert_eq!(blob.len(), 12);
    blob.extend_from_slice(&records);
    while blob.len() % 4 != 0 {
        blob.push(0);
    }
    push_u16(&mut blob, DECAL_ATLAS as u16);
    push_u16(&mut blob, DECAL_ATLAS as u16);
    for entry in clut {
        push_u16(&mut blob, entry);
    }
    for pair in atlas.chunks(2) {
        blob.push(pair[0] | (pair[1] << 4));
    }
    fs::write(output.join(format!("chunk_{DECAL_CHUNK}.psxa")), &blob)?;
    println!(
        "resident decals -> chunk_{DECAL_CHUNK} ({} decals, {} bytes)",
        records.len() / 4,
        blob.len()
    );
    Ok(())
}

pub fn build(valve: &Path, map_list: &str, output: &Path) -> Result<()> {
    fs::create_dir_all(output)?;
    let sprite_dir = valve.join("sprites");
    let mut cache = HashMap::<String, Option<Sprite>>::new();
    let mut manifest = Vec::new();
    let wx_path =
        find_case_insensitive(&sprite_dir, "WXplo1.spr")?.ok_or("missing underwater explosion")?;
    let wx = decode_frames(&wx_path, EXPLOSION_FRAMES)?;
    if wx.frames.len() != EXPLOSION_FRAMES
        || (wx.base_width, wx.base_height) != (64, 64)
        || wx.frames.iter().any(|f| (f.width, f.height) != (64, 64))
    {
        return Err("unexpected underwater fireball geometry".into());
    }
    let steam_path =
        find_case_insensitive(&sprite_dir, "steam1.spr")?.ok_or("missing steam1.spr")?;
    let steam = decode_frames(&steam_path, STEAM_FRAMES + 1)?;
    if steam.texture_format != 2
        || steam.frames.len() != STEAM_FRAMES
        || steam.frames.iter().any(|f| (f.width, f.height) != (32, 48))
    {
        return Err("unexpected steam1 geometry or alpha format".into());
    }
    // TE_SMOKE uses the index as opacity, independent of the RGB palette.
    // Quantise to sixteen subtractive strengths, with zero fully transparent.
    let steam_frames: Vec<_> = steam
        .frames
        .iter()
        .map(|frame| {
            let mut art = Crushed {
                width: 32,
                height: 32,
                clut: [0; 16],
                pixels: vec![0; 512],
            };
            for i in 1..16 {
                art.clut[i] = bgr555([(i * 17) as u8; 3]) | 0x8000;
            }
            for (i, p) in art.pixels.iter_mut().enumerate() {
                let j = i / 16 * 48 / 32 * 32 + (i % 16) * 2;
                *p = (frame.indices[j] >> 4) | (frame.indices[j + 1] & 0xf0);
            }
            texture_blob(&art)
        })
        .collect();
    let wet_frames: Vec<_> = wx
        .frames
        .iter()
        .map(|f| texture_blob(&crush(f, 1, 32)))
        .collect();
    for (map_index, map_name) in map_list.split_whitespace().enumerate() {
        let bsp = valve.join("maps").join(format!("{map_name}.bsp"));
        if !bsp.exists() {
            continue;
        }
        let mut records = Vec::new();
        let mut frames = Vec::new();
        let mut placed_steam = None;
        let mut first = 0usize;
        let (names, wet, smoke) = map_sprite_names(&bsp)?;
        let required_effects = names
            .iter()
            .any(|(n, _)| n == "blood.spr" || n == "bubble.spr" || n == "flare6.spr");
        for (base, is_beam) in names {
            if !cache.contains_key(&base) {
                let decoded = find_case_insensitive(&sprite_dir, &base)?
                    .map(|path| decode(&path))
                    .transpose()?;
                cache.insert(base.clone(), decoded);
            }
            let Some(sprite) = cache.get(&base).and_then(Option::as_ref) else {
                if base == "blood.spr"
                    || base == "bloodspray.spr"
                    || base == "bubble.spr"
                    || base == "flare6.spr"
                {
                    return Err(format!("required effect resource missing: {base}").into());
                }
                continue;
            };
            // Beam textures render additive whatever their texFormat says.
            let bubble = base == "bubble.spr";
            if bubble && sprite.texture_format != 2 {
                return Err("bubble sprite must use original index alpha".into());
            }
            let blend = if bubble {
                0
            } else if is_beam {
                1
            } else {
                sprite.blend
            };
            let crushed: Vec<Crushed> = sprite
                .frames
                .iter()
                .map(|frame| {
                    if bubble {
                        crush_bubble(frame, SPR_MAX)
                    } else {
                        crush(frame, blend, SPR_MAX)
                    }
                })
                .collect();
            if crushed.is_empty() {
                continue;
            }
            if first + crushed.len() > MAX_FRAMES_PER_MAP {
                if required_effects {
                    return Err("effect map frames exceed per-map texture residency".into());
                }
                break;
            }
            let local_id = records.len();
            if base == "steam1.spr" && !is_beam {
                placed_steam = Some((local_id, manifest.len()));
            }
            records.push((
                crushed.len() as u8,
                blend,
                first as u16,
                sprite.base_width,
                sprite.base_height,
                crushed[0].width,
                crushed[0].height,
            ));
            frames.extend(crushed.iter().map(texture_blob));
            manifest.push(format!(
                "{map_index}|{local_id}|{base}|{}|{}|{}|{}|{}",
                blend,
                crushed.len(),
                sprite.base_width,
                sprite.base_height,
                sprite.source_frames
            ));
            first += crushed.len();
        }
        // Append before the underwater tail. Existing authored ids and explosion
        // atlas addresses stay unchanged. Only first-journey packs are audited.
        // Grenades can be carried across changelevels from c1a1b, even
        // into rooms without an authored env_explosion (or any sprites).
        let grenades = map_name.starts_with("c1a1") || map_name.starts_with("c1a2");
        if grenades || (smoke && map_name.starts_with("c1a0")) {
            if first + STEAM_FRAMES > MAX_FRAMES_PER_MAP || records.len() >= MAX_SPRITES_PER_MAP {
                return Err(format!("{map_name}: steam animation exceeds sprite budget").into());
            }
            // A named steam jet (e.g. gas_1) must run for the full authored
            // sequence before SF_SPRITE_ONCE turns it off. Share the complete
            // index-alpha tail without moving later textures or adding slots.
            if let Some((id, entry)) = placed_steam {
                records[id].0 = STEAM_FRAMES as u8;
                records[id].2 = first as u16;
                manifest[entry] =
                    format!("{map_index}|{id}|steam1.spr|0|{STEAM_FRAMES}|32|48|{STEAM_FRAMES}");
            }
            records.push((STEAM_FRAMES as u8, 1, first as u16, 32, 48, 32, 32));
            frames.extend(steam_frames.iter().cloned());
            first += STEAM_FRAMES;
        }
        if wet {
            // This final record belongs to weapon blasts. It never displaces
            // a map id or changes the shared atlas ahead of the PA pages.
            records.push((EXPLOSION_FRAMES as u8, 1, first as u16, 64, 64, 32, 32));
            frames.extend(wet_frames.iter().cloned());
        }
        if !records.is_empty() {
            write_pack(
                &output.join(format!("chunk_{}.psxa", CHUNK_BASE + map_index)),
                &records,
                &frames,
            )?;
        }
    }
    fs::write(output.join("manifest.txt"), manifest.join("\n") + "\n")?;
    println!(
        "sprites -> {} ({} entries)",
        output.display(),
        manifest.len()
    );
    build_explosion(valve, output)?;
    build_decals(valve, output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires local Valve source and an empty writable sprite probe directory"]
    fn full_steam_preserves_all_authored_and_water_frames() -> Result<()> {
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        let baseline = PathBuf::from(std::env::var("HL_SPRITE_CONTROL")?);
        let out = PathBuf::from(std::env::var("HL_SPRITE_PROBE")?);
        fs::create_dir(&out)?;
        let maps = include_str!("../map-list.txt");
        build(&valve, maps, &out)?;
        let mut animated = 0;
        let mut peak = 0;
        for (i, room) in maps.split_whitespace().enumerate() {
            let name = format!("chunk_{}.psxa", CHUNK_BASE + i);
            if !baseline.join(&name).exists() && !out.join(&name).exists() {
                continue;
            }
            let mut v = fs::read(out.join(&name))?;
            let n = v[4] as usize;
            let f = v[6] as usize;
            let end = 8 + 12 * n;
            let wet = v[end - 12] as usize == EXPLOSION_FRAMES;
            peak = peak.max(f);
            assert!(n <= MAX_SPRITES_PER_MAP + wet as usize);
            assert!(f <= MAX_FRAMES_PER_MAP + if wet { EXPLOSION_FRAMES } else { 0 });
            let original = if baseline.join(&name).exists() {
                fs::read(baseline.join(&name))?
            } else {
                b"HSPR\0\0\0\0".to_vec()
            };
            if v == original {
                continue;
            }
            let tail = end - 12 * (1 + wet as usize);
            let first = original[6] - if wet { EXPLOSION_FRAMES as u8 } else { 0 };
            assert_eq!(
                &v[tail..tail + 12],
                &[16, 1, first, 0, 32, 0, 48, 0, 32, 0, 32, 0]
            );
            let bytes = 36 + 32 * 32 / 2;
            let start = v.len() - bytes * (STEAM_FRAMES + if wet { EXPLOSION_FRAMES } else { 0 });
            let art = &v[start..start + bytes * STEAM_FRAMES];
            assert_eq!(
                art.chunks_exact(bytes)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                16
            );
            if room == "c1a0c" {
                // Trigger *19 plays gas_1 once at 12 fps. Its first frame must
                // equal the start of the complete smoke sequence, not the
                // first of six sampled frames. No other descriptor may move.
                let gas = 8 + 12;
                assert_eq!(&original[gas..gas + 4], &[6, 0, 1, 0]);
                assert_eq!(&v[gas..gas + 4], &[16, 0, first, 0]);
                assert!(fs::read_to_string(out.join("manifest.txt"))?
                    .lines()
                    .any(|line| line == "9|1|steam1.spr|0|16|32|48|16"));
                v[gas..gas + 4].copy_from_slice(&original[gas..gas + 4]);
            }
            v.drain(start..start + bytes * STEAM_FRAMES);
            v.drain(tail..tail + 12);
            v[4] -= 1;
            v[6] -= STEAM_FRAMES as u8;
            if wet {
                v[tail + 2] -= STEAM_FRAMES as u8;
            }
            assert_eq!(v, original, "{room}");
            animated += 1;
            println!("{room} {f} frames, {n} records, wet {wet}");
        }
        assert_eq!(animated, 14);
        println!("All 103 packs checked, {animated} rooms changed, peak {peak} frames");
        Ok(())
    }

    #[test]
    fn wet_fireball_only_selects_water_not_slime_or_lava() {
        let mut bsp = vec![0u8; 124 + 56];
        bsp[84..88].copy_from_slice(&124i32.to_le_bytes());
        bsp[88..92].copy_from_slice(&56i32.to_le_bytes());
        for contents in [-1i32, -2, -3, -4, -5] {
            bsp[152..156].copy_from_slice(&contents.to_le_bytes());
            assert_eq!(has_water_leaf(&bsp).unwrap(), contents == -3);
        }
        assert!(has_water_leaf(&bsp[..179]).is_err());
        bsp[88..92].copy_from_slice(&55i32.to_le_bytes());
        assert!(has_water_leaf(&bsp).is_err());
    }

    #[test]
    #[ignore = "requires local Valve source and freshly cooked rooms"]
    fn wet_fireball_matches_valve_across_rooms() -> Result<()> {
        let valve = PathBuf::from(std::env::var("HL_VALVE")?);
        let packs = PathBuf::from(std::env::var("HL_ENV_SOUND_COOKED_DATA")?).join("sprites");
        let path = find_case_insensitive(&valve.join("sprites"), "WXplo1.spr")?.unwrap();
        let wx = decode_frames(&path, EXPLOSION_FRAMES)?;
        let expected: Vec<u8> = wx
            .frames
            .iter()
            .flat_map(|f| texture_blob(&crush(f, 1, 32)))
            .collect();
        let mut wet_count = 0;
        let mut count = 0;
        for (i, room) in include_str!("../map-list.txt")
            .split_whitespace()
            .enumerate()
        {
            let (_, wet, _) = map_sprite_names(&valve.join("maps").join(format!("{room}.bsp")))?;
            let pack = packs.join(format!("chunk_{}.psxa", CHUNK_BASE + i));
            count += 1;
            if !wet && !pack.exists() {
                continue;
            }
            let data = fs::read(pack)?;
            let n = u16::from_le_bytes([data[4], data[5]]) as usize;
            let frames = u16::from_le_bytes([data[6], data[7]]) as usize;
            assert!(n <= MAX_SPRITES_PER_MAP + wet as usize);
            assert!(frames <= MAX_FRAMES_PER_MAP + if wet { EXPLOSION_FRAMES } else { 0 });
            assert_eq!(data.ends_with(&expected), wet, "{room}");
            if wet {
                let rec = 8 + 12 * (n - 1);
                assert_eq!(&data[rec..rec + 2], &[15, 1]);
                let first = u16::from_le_bytes([data[rec + 2], data[rec + 3]]) as usize;
                assert_eq!(first + EXPLOSION_FRAMES, frames);
                wet_count += 1;
            }
            if matches!(room, "c1a1b" | "c1a1c") {
                assert!(wet, "{room}");
            }
        }
        assert_eq!(count, 103);
        println!("WXplo1 in {wet_count} of {count} rooms");
        Ok(())
    }

    #[test]
    fn effect_resources_keep_required_frames_and_funnel_keeps_frame_zero() {
        let root = std::env::temp_dir().join(format!("hl-blood-frames-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for (name, count, expected) in [
            ("blood.spr", 9, 9),
            ("bloodspray.spr", 10, 10),
            ("ordinary.spr", 10, 6),
            ("flare6.spr", 20, 6),
            ("zerogxplode.spr", 15, 6),
        ] {
            let mut bytes = vec![0u8; 42];
            bytes[..4].copy_from_slice(b"IDSP");
            bytes[12..16].copy_from_slice(&3i32.to_le_bytes());
            bytes[20..24].copy_from_slice(&1i32.to_le_bytes());
            bytes[24..28].copy_from_slice(&1i32.to_le_bytes());
            bytes[28..32].copy_from_slice(&(count as i32).to_le_bytes());
            bytes[40..42].copy_from_slice(&(count as u16).to_le_bytes());
            for i in 0..count {
                bytes.extend_from_slice(&[i as u8; 3]);
            }
            for i in 0..count {
                bytes.extend_from_slice(&0i32.to_le_bytes());
                for value in [0i32, 0, 1, 1] {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
                bytes.push(i as u8);
            }
            let path = root.join(name);
            fs::write(&path, bytes).unwrap();
            let decoded = decode(&path).unwrap();
            assert_eq!(decoded.frames.len(), expected);
            assert_eq!(decoded.frames[0].indices, [0]);
            if name == "zerogxplode.spr" {
                let resident = decode_frames(&path, EXPLOSION_FRAMES).unwrap();
                let sources: Vec<_> = resident.frames.iter().map(|f| f.indices[0]).collect();
                assert_eq!(sources, (0..15).collect::<Vec<u8>>());
            }
            fs::remove_file(path).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn bubble_index_alpha_encodes_clear_half_and_opaque_in_actual_blob() {
        let frame = Frame {
            width: 4,
            height: 1,
            indices: vec![0, 128, 255, 64],
            palette: vec![[255; 3]; 256],
        };
        let crushed = crush_bubble(&frame, 64);
        let blob = texture_blob(&crushed);
        assert_eq!(u16::from_le_bytes([blob[4], blob[5]]), 0);
        assert_eq!(u16::from_le_bytes([blob[6], blob[7]]), 0xffff);
        assert_eq!(u16::from_le_bytes([blob[8], blob[9]]), 0x7fff);
        assert_eq!((crushed.width, crushed.height), (4, 2));
        assert_eq!(&blob[36..], &[0x10, 0x12, 0x10, 0x12]);
    }

    #[test]
    fn dimensions_are_power_of_two_and_capped() {
        assert_eq!(power_of_two_at_most(100, 64), 64);
        assert_eq!(power_of_two_at_most(31, 64), 16);
    }

    #[test]
    fn bgr555_keeps_red_in_low_bits() {
        assert_eq!(bgr555([255, 0, 0]), 31);
    }
}
