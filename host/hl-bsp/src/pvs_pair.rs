//! Lossless HLMJ world-leaf PVS encoding. Source BSP visibility remains in its
//! original GoldSrc form for cook-time spawn and world-pipeline decisions.

use hl_format::pvs_pair;

const SOURCE_LEAF_SIZE: usize = 28;
const SOURCE_VISOFS: usize = 4;

fn source_row(vis: &[u8], leaves: &[u8], leaf: usize, width: usize) -> Result<Vec<u8>, String> {
    let pos = leaf
        .checked_mul(SOURCE_LEAF_SIZE)
        .and_then(|n| n.checked_add(SOURCE_VISOFS))
        .ok_or_else(|| format!("leaf {leaf} source offset overflow"))?;
    let bytes: [u8; 4] = leaves
        .get(pos..pos + 4)
        .ok_or_else(|| format!("leaf {leaf} source record truncated"))?
        .try_into()
        .unwrap();
    let offset = i32::from_le_bytes(bytes);
    let mut row = vec![0u8; width];
    if offset < 0 {
        row.fill(0xff);
        return Ok(row);
    }
    let mut input = offset as usize;
    let mut output = 0usize;
    while output < width {
        let value = *vis
            .get(input)
            .ok_or_else(|| format!("leaf {leaf} PVS truncated"))?;
        input += 1;
        if value != 0 {
            row[output] = value;
            output += 1;
        } else {
            let count = *vis
                .get(input)
                .ok_or_else(|| format!("leaf {leaf} zero run truncated"))?
                as usize;
            input += 1;
            if count == 0 || count > width - output {
                return Err(format!("leaf {leaf} PVS zero run exceeds row"));
            }
            output += count;
        }
    }
    Ok(row)
}

fn rle(row: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::new();
    let mut i = 0usize;
    while i < row.len() {
        if row[i] != 0 {
            encoded.push(row[i]);
            i += 1;
        } else {
            let start = i;
            while i < row.len() && row[i] == 0 && i - start < 255 {
                i += 1;
            }
            encoded.extend_from_slice(&[0, (i - start) as u8]);
        }
    }
    encoded
}

/// A delta must be at least this many bytes shorter than the anchor row to earn its chain.
const MIN_SAVING: usize = 1;
/// Earliest leaf the first-pass encoder looks back to (the 7-bit distance it was built for).
/// Its decode work per row is the bound the final encoding keeps to.
const FIRST_PASS_DISTANCE: usize = 127;
/// Decode work of one chain link beyond its stream steps (`pvs_pair::decode`: the chain walk
/// and the stream walk's setup), in stream steps.
const LINK_STEPS: usize = 3;

/// Encoded length and decode steps (one per literal byte or zero run) of the zero-run stream of
/// `row`, or of `row ^ reference`. Gives up (None) once the length passes `limit`.
fn rle_cost(row: &[u8], reference: Option<&[u8]>, limit: usize) -> Option<(usize, usize)> {
    let byte = |i: usize| reference.map_or(row[i], |r| row[i] ^ r[i]);
    let (mut len, mut steps, mut i) = (0usize, 0usize, 0usize);
    while i < row.len() {
        if byte(i) != 0 {
            len += 1;
            i += 1;
        } else {
            let start = i;
            while i < row.len() && byte(i) == 0 && i - start < 255 {
                i += 1;
            }
            len += 2;
        }
        steps += 1;
        if len > limit {
            return None;
        }
    }
    Some((len, steps))
}

/// Each row's reference (0 for an anchor) and decode work, choosing per row the shortest stream
/// among the anchor and the deltas against the `window` previous rows whose chains have room,
/// and, with `bound`, whose decode work stays within the bound's.
fn choose(rows: &[Vec<u8>], window: usize, bound: Option<&[usize]>) -> (Vec<usize>, Vec<usize>) {
    let n = rows.len();
    let mut reference = vec![0usize; n + 1];
    let mut depth = vec![0usize; n + 1];
    let mut work = vec![0usize; n + 1];
    for leaf in 1..=n {
        let row = &rows[leaf - 1];
        let (anchor_len, anchor_steps) = rle_cost(row, None, usize::MAX).unwrap();
        let (mut best_len, mut best_work, mut best_ref) =
            (anchor_len, anchor_steps + LINK_STEPS, 0usize);
        let limit = bound.map_or(usize::MAX, |b| b[leaf]);
        for distance in 1..=window.min(leaf - 1) {
            let earlier = leaf - distance;
            if depth[earlier] + 1 > pvs_pair::MAX_DELTAS {
                continue;
            }
            let Some((len, steps)) = rle_cost(row, Some(&rows[earlier - 1]), best_len) else {
                continue;
            };
            let total = work[earlier] + steps + LINK_STEPS;
            if len + MIN_SAVING > anchor_len || total > limit {
                continue;
            }
            // The first pass keeps the old rule (the nearest of equal lengths); the final pass
            // takes the shorter stream, then the cheaper decode.
            let better = if bound.is_none() {
                len + MIN_SAVING <= best_len
            } else {
                len < best_len || (len == best_len && total < best_work)
            };
            if better {
                (best_len, best_work, best_ref) = (len, total, earlier);
            }
        }
        reference[leaf] = best_ref;
        depth[leaf] = if best_ref == 0 {
            0
        } else {
            depth[best_ref] + 1
        };
        work[leaf] = best_work;
    }
    (reference, work)
}

pub(crate) fn encode(
    vis: &[u8],
    leaves: &[u8],
    world_leaves: usize,
) -> Result<(Vec<u8>, Vec<u32>), String> {
    if world_leaves == 0 {
        return Err("world has no PVS leaves".into());
    }
    let width = world_leaves.div_ceil(8);
    let mut rows = Vec::with_capacity(world_leaves);
    for leaf in 1..=world_leaves {
        rows.push(source_row(vis, leaves, leaf, width)?);
    }
    // First the encoding of the 7-bit distance, whose decode work per row bounds this one's;
    // then every earlier leaf is a candidate, within that bound.
    let (_, bound) = choose(&rows, FIRST_PASS_DISTANCE, None);
    let (reference, work) = choose(&rows, pvs_pair::MAX_DISTANCE, Some(&bound));
    if let Some(leaf) = (1..=world_leaves).find(|&leaf| work[leaf] > bound[leaf]) {
        return Err(format!(
            "leaf {leaf} PVS row decodes slower than its first-pass row"
        ));
    }
    let mut blob = Vec::new();
    let mut offsets = vec![0u32; world_leaves + 1];
    for leaf in 1..=world_leaves {
        let offset = u32::try_from(blob.len()).map_err(|_| "PVS offset exceeds u32")?;
        if offset as usize > pvs_pair::MAX_OFFSET {
            return Err("PVS offset exceeds the tagged range".into());
        }
        let row = &rows[leaf - 1];
        if reference[leaf] == 0 {
            offsets[leaf] = pvs_pair::anchor_tag(offset);
            blob.extend_from_slice(&rle(row));
        } else {
            let earlier = &rows[reference[leaf] - 1];
            let xor: Vec<_> = row.iter().zip(earlier).map(|(&a, &b)| a ^ b).collect();
            offsets[leaf] = pvs_pair::delta_tag(offset, (leaf - reference[leaf]) as u32);
            blob.extend_from_slice(&rle(&xor));
        }
    }
    offsets[0] = offsets[1];
    let mut packed_leaves = Vec::with_capacity(offsets.len() * 8);
    for &offset in &offsets {
        packed_leaves.extend_from_slice(&offset.to_le_bytes());
        packed_leaves.extend_from_slice(&0u32.to_le_bytes());
    }
    if !pvs_pair::validate(&blob, &packed_leaves, world_leaves, width) {
        return Err("new PVS failed shared decoder validation".into());
    }
    for (i, expected) in rows.iter().enumerate() {
        let mut actual = vec![0u8; width];
        if !pvs_pair::decode(&blob, &packed_leaves, i + 1, width, &mut actual, false)
            || actual != *expected
        {
            return Err(format!("leaf {} replacement PVS mismatch", i + 1));
        }
        actual.fill(0x55);
        if !pvs_pair::decode(&blob, &packed_leaves, i + 1, width, &mut actual, true)
            || actual
                .iter()
                .zip(expected)
                .any(|(&got, &want)| got != (want | 0x55))
        {
            return Err(format!("leaf {} merged PVS mismatch", i + 1));
        }
    }
    Ok((blob, offsets))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(offsets: &[i32]) -> Vec<u8> {
        let mut out = vec![0u8; offsets.len() * SOURCE_LEAF_SIZE];
        for (leaf, &offset) in offsets.iter().enumerate() {
            out[leaf * SOURCE_LEAF_SIZE + SOURCE_VISOFS..][..4]
                .copy_from_slice(&offset.to_le_bytes());
        }
        out
    }

    #[test]
    fn roundtrip_pair_and_legacy_all_visible_source() {
        let source = [
            0x80, 0x40, 0x22, 0x20, 0x55, 0x77, 0x99, 0x11, 0x80, 0x40, 0x23, 0x20, 0x55, 0x77,
            0x99, 0x11,
        ];
        let mut source_offsets = vec![-1; 58];
        source_offsets[1] = 0;
        source_offsets[2] = 8;
        let (blob, offsets) = encode(&source, &leaves(&source_offsets), 57).unwrap();
        assert_eq!(offsets[0], offsets[1]);
        assert_eq!(offsets[2] & 0x8000_0000, 0x8000_0000);
        assert!(!blob.is_empty());
    }

    #[test]
    fn malformed_source_run_rejected() {
        assert!(encode(&[0, 0], &leaves(&[-1, 0]), 1).is_err());
        assert!(encode(&[0, 2], &leaves(&[-1, 0]), 1).is_err());
    }
}
