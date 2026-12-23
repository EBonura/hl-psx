//! Walls that mix several pictures: textures named "-0name", "-1name" and so on.
//!
//! A map names one member of such a family on its faces, and GoldSrc draws each face with a member
//! picked from a table of random numbers by where the face starts in the texture's grid. The pick
//! is made here once, on the map as it is read, so the rest of the cook sees ordinary textures.
//! GoldSrc fills its table anew on every run, so only the rule can be matched, not an arrangement.

use crate::{
    f32le, i32le, miptex_name, u16le, Bsp, LUMP_EDGES, LUMP_FACES, LUMP_SURFEDGES, LUMP_TEXINFO,
    LUMP_TEXTURES, LUMP_VERTEXES, SZ_EDGE, SZ_FACE, SZ_SURFEDGE, SZ_TEXINFO, SZ_VERTEX,
};
use std::collections::{BTreeMap, HashMap};

/// Cells of the table on each axis.
const TABLE: i64 = 20;

/// The table's number for a cell: fixed, so a cook gives the same room every time.
fn table(x: i64, y: i64) -> u32 {
    let mut n = (y * TABLE + x + 1) as u32;
    for _ in 0..2 {
        n = (n ^ (n >> 16)).wrapping_mul(0x45d9_f3b5);
    }
    (n ^ (n >> 16)) & 0x7fff
}

/// The member a face with these texture coordinates takes, of `count`. A face starts at its lowest
/// coordinates, rounded down to a lightmap cell of 16 texels.
fn member(low: [f32; 2], size: [u32; 2], count: usize) -> usize {
    let cell = |k: usize| {
        let start = (low[k] / 16.0).floor() as i64 * 16;
        ((start + (i64::from(size[k]) << 16)) / i64::from(size[k])).rem_euclid(TABLE)
    };
    table(cell(0), cell(1)) as usize % count
}

/// The map with each face of a family given its own member's texture.
pub fn pick(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let bsp = Bsp::parse(&bytes)?;
    let textures = bsp.lump(LUMP_TEXTURES);
    let count = i32le(textures, 0).unwrap_or(0).max(0) as usize;
    let mut families: BTreeMap<String, Vec<(char, usize)>> = BTreeMap::new();
    let mut family_of: HashMap<usize, String> = HashMap::new();
    for texture in 0..count {
        let Some(at) = i32le(textures, 4 + texture * 4).filter(|&at| at >= 0) else {
            continue;
        };
        let name = miptex_name(textures, at as usize).to_ascii_lowercase();
        let mut letters = name.chars();
        if let (Some('-'), Some(digit @ '0'..='9')) = (letters.next(), letters.next()) {
            let family = letters.as_str().to_string();
            families
                .entry(family.clone())
                .or_default()
                .push((digit, texture));
            family_of.insert(texture, family);
        }
    }
    families.retain(|_, members| members.len() > 1);
    families.values_mut().for_each(|members| members.sort());
    if families.is_empty() {
        return Ok(bytes);
    }

    let mut texinfo = bsp.lump(LUMP_TEXINFO).to_vec();
    let mut faces = bsp.lump(LUMP_FACES).to_vec();
    let (vertices, edges) = (bsp.lump(LUMP_VERTEXES), bsp.lump(LUMP_EDGES));
    let surfedges = bsp.lump(LUMP_SURFEDGES);
    let mut made: HashMap<(usize, usize), u16> = HashMap::new();
    for face in 0..faces.len() / SZ_FACE {
        let at = face * SZ_FACE;
        let info = u16le(&faces, at + 10).unwrap_or(0) as usize * SZ_TEXINFO;
        let Some(named) = i32le(&texinfo, info + 32).filter(|&t| t >= 0) else {
            continue;
        };
        let named = named as usize;
        let Some(members) = family_of.get(&named).and_then(|f| families.get(f)) else {
            continue;
        };
        let axis: Vec<f32> = (0..8)
            .map(|k| f32le(&texinfo, info + k * 4).unwrap_or(0.0))
            .collect();
        let mut low = [f32::MAX; 2];
        let first = i32le(&faces, at + 4).unwrap_or(0) as usize;
        for corner in first..first + u16le(&faces, at + 8).unwrap_or(0) as usize {
            let edge = i32le(surfedges, corner * SZ_SURFEDGE).ok_or("face past the edge list")?;
            let end = edge.unsigned_abs() as usize * SZ_EDGE + if edge < 0 { 2 } else { 0 };
            let vertex = u16le(edges, end).ok_or("edge past the edge list")? as usize * SZ_VERTEX;
            let p = [0, 4, 8].map(|k| f32le(vertices, vertex + k).unwrap_or(0.0));
            for (k, low) in low.iter_mut().enumerate() {
                let a = &axis[k * 4..k * 4 + 4];
                *low = low.min(p[0] * a[0] + p[1] * a[1] + p[2] * a[2] + a[3]);
            }
        }
        let header = i32le(textures, 4 + named * 4).unwrap_or(0) as usize;
        let size = [16, 20].map(|k| i32le(textures, header + k).unwrap_or(64).max(1) as u32);
        let chosen = members[member(low, size, members.len())].1;
        if chosen == named {
            continue;
        }
        let entry = match made.get(&(info, chosen)) {
            Some(&entry) => entry,
            None => {
                let entry = u16::try_from(texinfo.len() / SZ_TEXINFO)
                    .map_err(|_| "too many texture placements")?;
                let mut copy = texinfo[info..info + SZ_TEXINFO].to_vec();
                copy[32..36].copy_from_slice(&(chosen as i32).to_le_bytes());
                texinfo.extend_from_slice(&copy);
                made.insert((info, chosen), entry);
                entry
            }
        };
        faces[at + 10..at + 12].copy_from_slice(&entry.to_le_bytes());
    }

    let mut out = bytes;
    for (lump, data) in [(LUMP_TEXINFO, texinfo), (LUMP_FACES, faces)] {
        let at = 4 + lump * 8;
        let start = (out.len() as i32).to_le_bytes();
        out[at..at + 4].copy_from_slice(&start);
        out[at + 4..at + 8].copy_from_slice(&(data.len() as i32).to_le_bytes());
        out.extend_from_slice(&data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pick follows where a face starts, repeats every twenty textures, and uses every member.
    #[test]
    fn a_face_takes_its_member_from_where_it_starts() {
        let at = |x: f32, y: f32| member([x, y], [64, 64], 4);
        assert_eq!(at(0.0, 0.0), at(63.9, 15.0));
        assert_eq!(at(-64.0, 128.0), at(-64.0 + 64.0 * 20.0, 128.0));
        let mut seen = [0; 4];
        for x in 0..20 {
            for y in 0..20 {
                seen[at(x as f32 * 64.0, y as f32 * 64.0)] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 60), "{seen:?}");
    }
}
