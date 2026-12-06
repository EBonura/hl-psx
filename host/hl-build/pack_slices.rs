//! Room slices of the WORLD.PAK table (`hl_format::pack_slice`): the rows only one room's load
//! asks for travel on the end of that room's own chunks instead of staying in the game's
//! resident table.
//!
//! [`append`] runs on the staged pack, after the order file is written and before mkisopsx
//! packs it: for every room it appends its slice rows to its texture chunk, then to its voice,
//! sprite and (compressed) world chunks, each part in the slack of the chunk's last sector, so
//! no chunk grows by a sector and every read of every load stays as it was. A part must hold
//! the row of every room chunk the load reads before the next part arrives. [`verify`] reads
//! the packed disc back and checks every room's parts against the pack's own table.

use super::Result;
use hl_format::pack_slice::{
    carrier_room, find_part, part_row, row_bytes, slice_room, texture_chunk, trailer_bytes, FIRST,
    ROOM_ROWS, ROW_BYTES, SPRITE_BASE, TABLE_ROWS, TRAILER_BYTES, VOICE_BASE,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const SECTOR: usize = 2048;

/// mkisopsx's sector count for a chunk of `bytes` (`psx_iso::build_world_pack_layout`).
fn sectors(bytes: usize) -> u32 {
    bytes.div_ceil(SECTOR).max(1) as u32
}

/// One room's plan: the parts on each carrier (texture, voice, sprite, world), in read order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RoomPlan {
    /// (carrier chunk, rows, flags) for every non-empty part.
    pub parts: Vec<(u32, Vec<u32>, u8)>,
    /// Sectors the carriers grew by (0 unless a slice did not fit any slack).
    pub grown_sectors: u32,
}

/// Plan room `room`'s parts. `rows` are its slice rows in disc order, `size` the staged size of
/// a chunk (`None`: not in the pack), `compressed` whether a chunk is HLZC framed.
pub fn plan_room(
    room: u32,
    rows: &[u32],
    size: &dyn Fn(u32) -> Option<usize>,
    compressed: &dyn Fn(u32) -> bool,
) -> RoomPlan {
    let texture = texture_chunk(room);
    let voice = VOICE_BASE + room;
    let sprite = SPRITE_BASE + room;
    let world = 2 * room;
    // The load reads these in this order (`play`): each may carry a part. The world chunk is a
    // carrier only when it is compressed, so the read of a raw world never needs more room
    // in the map window than the world itself.
    let carriers: Vec<u32> = [texture, voice, sprite, world]
        .into_iter()
        .filter(|&id| size(id).is_some() && (id != world || compressed(id)))
        .collect();
    let read_order = [texture, voice, sprite, world];
    let room_rows: Vec<u32> = rows
        .iter()
        .copied()
        .filter(|&id| pack_pos(&read_order, id).is_some())
        .collect();
    let greedy = || {
        let mut parts: Vec<(u32, Vec<u32>)> = Vec::new();
        let mut next = 0;
        for &carrier in &carriers {
            let bytes = size(carrier).unwrap_or(0);
            let slack = sectors(bytes) as usize * SECTOR - bytes;
            let fit = slack.saturating_sub(TRAILER_BYTES) / ROW_BYTES;
            let take = fit.min(255).min(rows.len() - next);
            parts.push((carrier, rows[next..next + take].to_vec()));
            next += take;
        }
        (next == rows.len()).then_some(parts)
    };
    // Every room chunk's row must arrive with a part read before the chunk itself.
    let in_time = |parts: &[(u32, Vec<u32>)]| {
        room_rows.iter().all(|&id| {
            let read_at = pack_pos(&read_order, id).unwrap_or(0);
            parts.iter().any(|(carrier, part)| {
                pack_pos(&read_order, *carrier).unwrap_or(usize::MAX) < read_at
                    && part.contains(&id)
            })
        })
    };
    let (parts, grown_sectors) = match greedy().filter(|parts| in_time(parts)) {
        Some(parts) => (parts, 0),
        None => {
            // No slack plan: the whole slice on the texture chunk, which grows.
            let bytes = size(texture).unwrap_or(0);
            let grown = bytes + rows.len() * ROW_BYTES + TRAILER_BYTES;
            (
                vec![(texture, rows.to_vec())],
                sectors(grown) - sectors(bytes),
            )
        }
    };
    // ROOM_ROWS goes on the part that completes the room chunks' rows.
    let mut seen = BTreeSet::new();
    let mut flagged = room_rows.is_empty();
    let mut plan = RoomPlan {
        parts: Vec::new(),
        grown_sectors,
    };
    for (carrier, part) in parts {
        if part.is_empty() {
            continue;
        }
        seen.extend(part.iter().copied());
        let mut flags = if plan.parts.is_empty() { FIRST } else { 0 };
        if !flagged && room_rows.iter().all(|id| seen.contains(id)) {
            flags |= ROOM_ROWS;
            flagged = true;
        }
        plan.parts.push((carrier, part, flags));
    }
    plan
}

fn pack_pos(order: &[u32], id: u32) -> Option<usize> {
    order.iter().position(|&x| x == id)
}

/// Every staged chunk file by id.
fn staged_files(staged: &Path) -> Result<BTreeMap<u32, PathBuf>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(staged)? {
        let dir = entry?.path();
        if !dir.is_dir() {
            continue;
        }
        for file in fs::read_dir(&dir)? {
            let path = file?.path();
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let id = stem
                .strip_prefix("room_")
                .or_else(|| stem.strip_prefix("chunk_"))
                .and_then(|n| n.parse::<u32>().ok());
            if let Some(id) = id {
                files.insert(id, path);
            }
        }
    }
    Ok(files)
}

fn read_order(order_file: &Path) -> Result<Vec<u32>> {
    let text = fs::read_to_string(order_file)?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.trim().parse::<u32>())
        .collect::<std::result::Result<_, _>>()?)
}

/// Append every room's slice parts to its staged chunks, and write the per-room report.
pub fn append(repository: &Path, staged: &Path, order_file: &Path) -> Result<()> {
    let order = read_order(order_file)?;
    let files = staged_files(staged)?;
    let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
    let mut framed: BTreeSet<u32> = BTreeSet::new();
    for &id in &order {
        let path = files
            .get(&id)
            .ok_or_else(|| format!("pack slices: chunk {id} of the order has no staged file"))?;
        let bytes = fs::read(path)?;
        if bytes.starts_with(b"HLZC") {
            framed.insert(id);
        }
        sizes.insert(id, bytes.len());
    }
    let resident = order.iter().filter(|&&id| slice_room(id).is_none()).count();
    let mut by_room: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &id in &order {
        if let Some(room) = slice_room(id) {
            by_room.entry(room).or_default().push(id);
        }
    }
    let original = sizes.clone();
    let mut plans = BTreeMap::new();
    for (&room, rows) in &by_room {
        if !sizes.contains_key(&texture_chunk(room)) {
            return Err(
                format!("pack slices: room {room} has slice rows but no texture chunk").into(),
            );
        }
        let plan = plan_room(room, rows, &|id| original.get(&id).copied(), &|id| {
            framed.contains(&id)
        });
        for (carrier, part, _) in &plan.parts {
            *sizes.get_mut(carrier).unwrap() += part.len() * ROW_BYTES + TRAILER_BYTES;
        }
        plans.insert(room, plan);
    }
    // Sector offsets from each room's texture chunk, on the final sizes.
    let mut start = BTreeMap::new();
    let mut next = 0u32;
    for &id in &order {
        start.insert(id, next);
        next += sectors(sizes[&id]);
    }
    let mut report = String::from("room,slice_rows,parts,grown_sectors\n");
    let (mut largest, mut largest_room, mut grown) = (0, 0, 0);
    for (&room, plan) in &plans {
        let base = start[&texture_chunk(room)];
        for (carrier, part, flags) in &plan.parts {
            let mut bytes = Vec::with_capacity(part.len() * ROW_BYTES + TRAILER_BYTES);
            for &id in part {
                let offset = start[&id].checked_sub(base).ok_or_else(|| {
                    format!("pack slices: chunk {id} lies before room {room}'s textures")
                })?;
                bytes.extend_from_slice(&row_bytes(id, offset, sizes[&id] as u32));
            }
            bytes.extend_from_slice(&trailer_bytes(room, part.len() as u8, *flags));
            let path = &files[carrier];
            let mut stored = fs::read(path)?;
            stored.extend_from_slice(&bytes);
            fs::write(path, stored)?;
        }
        let rows = by_room[&room].len();
        if rows > largest {
            (largest, largest_room) = (rows, room);
        }
        grown += plan.grown_sectors;
        if plan.grown_sectors > 0 {
            println!(
                "warning: room {room}'s pack slice fits no sector slack: its texture chunk grows by {} sector(s)",
                plan.grown_sectors
            );
        }
        let parts: Vec<String> = plan
            .parts
            .iter()
            .map(|(carrier, part, _)| format!("{carrier}:{}", part.len()))
            .collect();
        report.push_str(&format!(
            "{room},{rows},{},{}\n",
            parts.join(" "),
            plan.grown_sectors
        ));
    }
    let dir = repository.join(".hlpsx/reports");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("pack-slices.csv"), report)?;
    println!(
        "pack table: {resident} resident rows + largest room slice {largest} (room {largest_room}) \
         = {} of {TABLE_ROWS}; {} rooms, {grown} sector(s) grown",
        resident + largest,
        plans.len()
    );
    if resident + largest > TABLE_ROWS {
        return Err(format!(
            "the pack needs {} table rows in RAM (resident {resident}, largest slice {largest}), \
             more than the game's table ({TABLE_ROWS}, hl_format::pack_slice::TABLE_ROWS)",
            resident + largest
        )
        .into());
    }
    Ok(())
}

/// Check the packed disc `bin` (raw 2352-byte sectors): every room's parts, read back from its
/// chunks, name exactly the pack's own entries of its slice rows.
pub fn verify(bin: &Path) -> Result<()> {
    const RAW: usize = 2352;
    const HEADER: usize = 24;
    let image = fs::read(bin)?;
    let pack_lba = psx_pack::cd::WORLD_PACK_DEFAULT_LBA as usize;
    let user = |lba: usize, sectors: usize| -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(sectors * SECTOR);
        for s in lba..lba + sectors {
            let at = s * RAW + HEADER;
            out.extend_from_slice(
                image
                    .get(at..at + SECTOR)
                    .ok_or("pack slices: the disc ends inside WORLD.PAK")?,
            );
        }
        Ok(out)
    };
    let head = user(pack_lba, 1)?;
    let header =
        psx_pack::parse_header(&head).ok_or("pack slices: no WORLD.PAK header on the disc")?;
    let table = user(pack_lba, header.header_sectors as usize)?;
    let mut entries = BTreeMap::new();
    for index in 0..header.chunk_count as usize {
        let entry = psx_pack::parse_entry(&table, index).ok_or("pack slices: short pack table")?;
        if !hl_format::pack_slice::row_fits(entry.chunk_id, entry.sector_offset, entry.byte_size) {
            return Err(format!(
                "pack slices: chunk {} (sector {}, {} bytes) does not fit the game's RAM pack row \
                 (hl_format::pack_slice::row_fits)",
                entry.chunk_id, entry.sector_offset, entry.byte_size
            )
            .into());
        }
        entries.insert(entry.chunk_id, entry);
    }
    let resident = entries
        .keys()
        .filter(|&&id| slice_room(id).is_none())
        .count();
    let mut wanted: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for &id in entries.keys() {
        if let Some(room) = slice_room(id) {
            wanted.entry(room).or_default().insert(id);
        }
    }
    let mut largest = 0;
    for (&room, ids) in &wanted {
        let texture = entries
            .get(&texture_chunk(room))
            .ok_or_else(|| format!("pack slices: room {room} has no texture chunk on the disc"))?;
        let mut got = BTreeSet::new();
        for carrier in [
            texture_chunk(room),
            VOICE_BASE + room,
            SPRITE_BASE + room,
            2 * room,
        ] {
            let Some(entry) = entries.get(&carrier) else {
                continue;
            };
            debug_assert_eq!(carrier_room(carrier), Some(room));
            let mut bytes = user(
                pack_lba + entry.sector_offset as usize,
                entry.byte_size.div_ceil(SECTOR as u32) as usize,
            )?;
            bytes.truncate(entry.byte_size as usize);
            let Some(part) = find_part(&bytes, room) else {
                continue;
            };
            for index in 0..part.count {
                let (id, offset, size) = part_row(&bytes, &part, index);
                let real = entries.get(&id).ok_or_else(|| {
                    format!("pack slices: room {room} names chunk {id}, not in the pack")
                })?;
                if real.sector_offset != texture.sector_offset + offset || real.byte_size != size {
                    return Err(format!(
                        "pack slices: room {room}'s row for chunk {id} says sector {} size {size}, \
                         the pack has sector {} size {}",
                        texture.sector_offset + offset,
                        real.sector_offset,
                        real.byte_size
                    )
                    .into());
                }
                got.insert(id);
            }
        }
        if &got != ids {
            return Err(format!(
                "pack slices: room {room}'s parts name {} of its {} slice rows",
                got.intersection(ids).count(),
                ids.len()
            )
            .into());
        }
        largest = largest.max(ids.len());
    }
    if resident + largest > TABLE_ROWS {
        return Err(format!(
            "pack slices: the disc needs {} table rows, more than {TABLE_ROWS}",
            resident + largest
        )
        .into());
    }
    println!(
        "pack slices: {} rooms checked on the disc; resident {resident} + largest slice {largest} rows",
        wanted.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hl_format::pack_slice::{ALIAS_BASE, ALIAS_STRIDE};

    fn alias(room: u32, source: u32) -> u32 {
        ALIAS_BASE + room * ALIAS_STRIDE + source - 1000
    }

    #[test]
    fn the_slice_rule_matches_the_cluster_layout() {
        use super::super::pack_order;
        assert_eq!(pack_order::ROOM_ALIAS_BASE, ALIAS_BASE);
        assert_eq!(pack_order::ROOM_ALIAS_STRIDE, ALIAS_STRIDE);
        assert_eq!(pack_order::room_alias(5, 1300), alias(5, 1300));
    }

    #[test]
    fn parts_go_in_read_order_into_the_slack() {
        // Room 3: texture 7 has room for 2 rows, voice 3103 for 1, sprite 3303 for many.
        let sizes = BTreeMap::from([
            (7u32, 2 * SECTOR - (8 + 2 * 12)),
            (3103, SECTOR - (8 + 12)),
            (3303, 100),
            (6, 5000),
        ]);
        let rows = [
            3103,
            3303,
            6,
            alias(3, 1000),
            alias(3, 1300),
            alias(3, 1100),
        ];
        let plan = plan_room(3, &rows, &|id| sizes.get(&id).copied(), &|id| id == 6);
        assert_eq!(plan.grown_sectors, 0);
        assert_eq!(
            plan.parts,
            vec![
                (7, vec![3103, 3303], FIRST),
                (3103, vec![6], ROOM_ROWS),
                (
                    3303,
                    vec![alias(3, 1000), alias(3, 1300), alias(3, 1100)],
                    0
                ),
            ]
        );
    }

    #[test]
    fn a_slice_without_slack_grows_the_texture_chunk() {
        // No slack anywhere: the voice row could not arrive before the voice read.
        let sizes = BTreeMap::from([(7u32, SECTOR), (3103, SECTOR), (6, SECTOR)]);
        let rows = [3103, 6, alias(3, 1000)];
        let plan = plan_room(3, &rows, &|id| sizes.get(&id).copied(), &|_| true);
        assert_eq!(plan.grown_sectors, 1);
        assert_eq!(plan.parts, vec![(7, rows.to_vec(), FIRST | ROOM_ROWS)]);
    }

    #[test]
    fn a_room_without_sprites_completes_its_room_rows_before_the_world() {
        // No sprite chunk: the world row must be in by the time the sprite lookup misses.
        let sizes = BTreeMap::from([(7u32, 100), (3103, 100), (6, 100)]);
        let rows = [3103, 6, alias(3, 1000)];
        let plan = plan_room(3, &rows, &|id| sizes.get(&id).copied(), &|_| false);
        assert_eq!(plan.parts, vec![(7, rows.to_vec(), FIRST | ROOM_ROWS)]);
    }
}
