//! Room slices of the WORLD.PAK table.
//!
//! The game keeps the pack table in RAM so a load never seeks back to the pack's head for a
//! lookup. Most of the table is rows only one map's load ever asks for: its world, voice and
//! sprite chunks and the copies in its room cluster. Those rows (the slice rows, [`slice_room`])
//! are left out of the resident table the boot reads. hl-build appends them instead to chunks
//! the room's load reads anyway, ahead of the reads that need them: the room's texture chunk,
//! then its voice, sprite and (compressed) world chunks, in the slack of each one's last sector
//! when they fit, so the disc layout and every read stay the same. The game takes each part off
//! the end of the bytes it read before it decodes them (`cdstream.rs`).
//!
//! A part is `count` rows of [`ROW_BYTES`] then an [`TRAILER_BYTES`] trailer, at the end of
//! the chunk's stored bytes:
//!
//! ```text
//! row:      u32 chunk id | u32 sectors from the room's texture chunk | u32 byte size
//! trailer:  "HLPS" | u16 room | u8 count | u8 flags (FIRST, ROOM_ROWS)
//! ```
//!
//! Sector offsets are relative to the room's texture chunk (a resident row): WORLD.PAK lays
//! every chunk out back to back in the order file, so they depend only on the cluster's own
//! chunks, and hl-build checks every row against the packed disc.

/// Rows the game's resident pack table holds: the rows outside every slice, then the slice of
/// the room being loaded. hl-build refuses a pack whose resident rows plus its largest slice
/// do not fit.
/// The complete map and dialogue banks require 566 resident rows
/// and a maximum of 45 room rows (room 69, with its gib model copies). Each resident row
/// occupies 8 bytes.
pub const TABLE_ROWS: usize = 611;
/// One row: chunk id, sector offset, byte size.
pub const ROW_BYTES: usize = 12;
/// The trailer that ends a part.
pub const TRAILER_BYTES: usize = 8;
/// Trailer magic.
pub const MAGIC: [u8; 4] = *b"HLPS";
/// Flag: the first part of the room's slice (the texture chunk's); it replaces the slice the
/// previous load installed.
pub const FIRST: u8 = 1;
/// Flag: with this part every world, voice and sprite row of the room is in: a lookup of one
/// that is still missing means the room has no such chunk.
pub const ROOM_ROWS: u8 = 2;

/// Room cluster copies: `ALIAS_BASE + room * ALIAS_STRIDE + (source - ALIAS_SOURCE_FIRST)`
/// (host/hl-build/pack_order.rs `room_alias`).
pub const ALIAS_BASE: u32 = 1 << 20;
/// Alias ids per room.
pub const ALIAS_STRIDE: u32 = 4096;
/// The first shared chunk id a room may copy.
pub const ALIAS_SOURCE_FIRST: u32 = 1000;
/// The first shared chunk whose copy leads its room's cluster, read before the room's texture
/// chunk: the sound banks. Those copies stay resident; copies of the chunks below it (the glock
/// and the actor models) follow the world.
pub const HEAD_SOURCE_FIRST: u32 = 2990;
/// Voice chunks: `VOICE_BASE + room`.
pub const VOICE_BASE: u32 = 3100;
/// Sprite chunks: `SPRITE_BASE + room`.
pub const SPRITE_BASE: u32 = 3300;
/// Room world (`2 * room`) and texture (`2 * room + 1`) chunk ids are below this.
pub const ROOM_CHUNKS_END: u32 = 1000;

/// The room's texture chunk, the first chunk its load reads from its cluster.
pub const fn texture_chunk(room: u32) -> u32 {
    2 * room + 1
}

/// The room whose world, voice or sprite chunk `id` is, if it is one.
pub const fn room_chunk_room(id: u32) -> Option<u32> {
    if id < ROOM_CHUNKS_END && id % 2 == 0 {
        Some(id / 2)
    } else if id >= VOICE_BASE && id < SPRITE_BASE {
        Some(id - VOICE_BASE)
    } else if id >= SPRITE_BASE && id < SPRITE_BASE + (SPRITE_BASE - VOICE_BASE) {
        Some(id - SPRITE_BASE)
    } else {
        None
    }
}

/// The room whose slice holds the row of chunk `id`: its world, voice and sprite chunks and
/// the cluster copies that follow its world. `None`: a resident row.
pub const fn slice_room(id: u32) -> Option<u32> {
    if id >= ALIAS_BASE {
        let rel = id - ALIAS_BASE;
        if ALIAS_SOURCE_FIRST + rel % ALIAS_STRIDE < HEAD_SOURCE_FIRST {
            Some(rel / ALIAS_STRIDE)
        } else {
            None
        }
    } else {
        room_chunk_room(id)
    }
}

/// The room whose slice part chunk `id` may carry: its texture chunk, or a slice row's room
/// chunk (world, voice, sprite).
pub const fn carrier_room(id: u32) -> Option<u32> {
    if id < ROOM_CHUNKS_END && id % 2 == 1 {
        Some(id / 2)
    } else {
        room_chunk_room(id)
    }
}

/// One part found at the end of a chunk's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// The chunk's own bytes, before the part.
    pub payload_len: usize,
    /// Rows in the part; row `i` starts at `payload_len + i * ROW_BYTES`.
    pub count: usize,
    /// [`FIRST`] and [`ROOM_ROWS`].
    pub flags: u8,
}

/// The part at the end of `bytes`, the stored bytes of a chunk of room `room`, if there is one.
pub fn find_part(bytes: &[u8], room: u32) -> Option<Part> {
    let len = bytes.len();
    if len < TRAILER_BYTES {
        return None;
    }
    let trailer = &bytes[len - TRAILER_BYTES..];
    if trailer[..4] != MAGIC || u32::from(u16::from_le_bytes([trailer[4], trailer[5]])) != room {
        return None;
    }
    let count = trailer[6] as usize;
    let rows = count * ROW_BYTES + TRAILER_BYTES;
    if rows > len {
        return None;
    }
    Some(Part {
        payload_len: len - rows,
        count,
        flags: trailer[7],
    })
}

/// Row `index` of `part` in `bytes`: (chunk id, sectors from the texture chunk, byte size).
pub fn part_row(bytes: &[u8], part: &Part, index: usize) -> (u32, u32, u32) {
    let at = part.payload_len + index * ROW_BYTES;
    let word = |k: usize| {
        u32::from_le_bytes([
            bytes[at + k],
            bytes[at + k + 1],
            bytes[at + k + 2],
            bytes[at + k + 3],
        ])
    };
    (word(0), word(4), word(8))
}

/// The bytes of one row.
pub fn row_bytes(id: u32, sectors: u32, byte_size: u32) -> [u8; ROW_BYTES] {
    let mut out = [0; ROW_BYTES];
    out[..4].copy_from_slice(&id.to_le_bytes());
    out[4..8].copy_from_slice(&sectors.to_le_bytes());
    out[8..].copy_from_slice(&byte_size.to_le_bytes());
    out
}

/// The trailer of a part of `count` rows (at most 255) of room `room`.
pub fn trailer_bytes(room: u32, count: u8, flags: u8) -> [u8; TRAILER_BYTES] {
    let mut out = [0; TRAILER_BYTES];
    out[..4].copy_from_slice(&MAGIC);
    out[4..6].copy_from_slice(&(room as u16).to_le_bytes());
    out[6] = count;
    out[7] = flags;
    out
}

/// What the table knows of a chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// Its sector offset and byte size.
    Found(u32, u32),
    /// The pack has no such chunk.
    Absent,
    /// The table cannot tell (not read yet, or another room's slice row): read the pack's
    /// own table.
    Unknown,
}

/// Largest chunk id a RAM row holds (the room aliases reach about 1.5 M).
pub const ROW_ID_MAX: u32 = (1 << 21) - 1;
/// Largest sector offset a RAM row holds (2 GiB of pack).
pub const ROW_SECTOR_MAX: u32 = (1 << 20) - 1;
/// Largest byte size a RAM row holds.
pub const ROW_BYTES_MAX: u32 = (1 << 23) - 1;

/// Whether a pack entry fits a RAM row; hl-build refuses a disc with one that does not.
pub const fn row_fits(id: u32, sector: u32, bytes: u32) -> bool {
    id <= ROW_ID_MAX && sector <= ROW_SECTOR_MAX && bytes <= ROW_BYTES_MAX
}

/// One row in two words: `a` is the chunk id (21 bits) under the byte size's top 11 bits, `b`
/// the sector offset (20 bits) under its low 12 bits ([`row_fits`]).
#[derive(Clone, Copy)]
struct Row {
    a: u32,
    b: u32,
}

impl Row {
    const fn new(id: u32, sector: u32, bytes: u32) -> Self {
        Self {
            a: id | (bytes >> 12) << 21,
            b: sector | (bytes & 0xfff) << 20,
        }
    }

    fn id(self) -> u32 {
        self.a & ROW_ID_MAX
    }

    fn sector(self) -> u32 {
        self.b & ROW_SECTOR_MAX
    }

    fn bytes(self) -> u32 {
        (self.a >> 21) << 12 | self.b >> 20
    }
}

/// The game's resident pack table: the rows outside every slice, read with the pack's head, then
/// the slice of the room being loaded, as its parts arrive (`game/src/cdstream.rs`).
pub struct Table {
    rows: [Row; TABLE_ROWS],
    /// Resident rows, then the slice up to `len`.
    resident: usize,
    len: usize,
    /// The resident rows are the pack's whole table outside the slices.
    filled: bool,
    /// More resident rows than `TABLE_ROWS` (the disc build refuses such a pack): a miss
    /// is not proof the chunk is absent.
    overflow: bool,
    /// The room whose slice follows the resident rows, plus one (0: none). Zero-initialised
    /// throughout, so a static table costs no executable bytes.
    slice: u32,
    /// Every world, voice and sprite row of that room is in.
    room_rows: bool,
}

impl Table {
    pub const fn new() -> Self {
        Self {
            rows: [Row { a: 0, b: 0 }; TABLE_ROWS],
            resident: 0,
            len: 0,
            filled: false,
            overflow: false,
            slice: 0,
            room_rows: false,
        }
    }

    pub fn filled(&self) -> bool {
        self.filled
    }

    /// Forget every row: the next read of the pack's head fills the table again.
    pub fn invalidate(&mut self) {
        self.filled = false;
    }

    /// Start a fill from the pack's table.
    pub fn begin_fill(&mut self) {
        self.resident = 0;
        self.len = 0;
        self.filled = false;
        self.overflow = false;
        self.slice = 0;
        self.room_rows = false;
    }

    /// One entry of the pack's table, in table order: kept unless a room slice holds it.
    pub fn offer(&mut self, id: u32, sector: u32, bytes: u32) {
        if slice_room(id).is_some() {
            return;
        }
        if self.resident == TABLE_ROWS || !row_fits(id, sector, bytes) {
            self.overflow = true;
            return;
        }
        self.rows[self.resident] = Row::new(id, sector, bytes);
        self.resident += 1;
    }

    pub fn end_fill(&mut self) {
        self.len = self.resident;
        self.filled = true;
    }

    pub fn lookup(&self, id: u32) -> Lookup {
        if !self.filled {
            return Lookup::Unknown;
        }
        let mut index = 0;
        while index < self.len {
            let row = self.rows[index];
            if row.id() == id {
                return Lookup::Found(row.sector(), row.bytes());
            }
            index += 1;
        }
        if self.overflow {
            return Lookup::Unknown;
        }
        match slice_room(id) {
            None => Lookup::Absent,
            // A room's copy that is not in its slice: the shared chunk stands in for it,
            // as for a copy the cook never made.
            Some(_) if id >= ALIAS_BASE => Lookup::Absent,
            Some(room) if room + 1 == self.slice && self.room_rows => Lookup::Absent,
            Some(_) => Lookup::Unknown,
        }
    }

    /// Take the part (if any) off the end of `bytes`, the stored bytes just read of chunk
    /// `id`, into the slice, and return the chunk's own length.
    pub fn take_part(&mut self, id: u32, bytes: &[u8]) -> usize {
        let Some(room) = carrier_room(id) else {
            return bytes.len();
        };
        let Some(part) = find_part(bytes, room) else {
            return bytes.len();
        };
        self.install(room, bytes, &part);
        part.payload_len
    }

    fn install(&mut self, room: u32, bytes: &[u8], part: &Part) {
        if !self.filled {
            return;
        }
        if part.flags & FIRST != 0 {
            self.len = self.resident;
            self.slice = room + 1;
            self.room_rows = false;
        } else if self.slice != room + 1 {
            return;
        }
        let Lookup::Found(base, _) = self.lookup(texture_chunk(room)) else {
            return;
        };
        let mut index = 0;
        while index < part.count && self.len < TABLE_ROWS {
            let (id, sector, size) = part_row(bytes, part, index);
            if !row_fits(id, base + sector, size) {
                break;
            }
            self.rows[self.len] = Row::new(id, base + sector, size);
            self.len += 1;
            index += 1;
        }
        if index < part.count {
            // Rows that do not fit: misses must not be taken as proof of absence.
            self.slice = 0;
            return;
        }
        if part.flags & ROOM_ROWS != 0 {
            self.room_rows = true;
        }
    }
}

#[cfg(test)]
mod table_tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn part(payload: &[u8], room: u32, rows: &[(u32, u32, u32)], flags: u8) -> Vec<u8> {
        let mut bytes = payload.to_vec();
        for &(id, sector, size) in rows {
            bytes.extend_from_slice(&row_bytes(id, sector, size));
        }
        bytes.extend_from_slice(&trailer_bytes(room, rows.len() as u8, flags));
        bytes
    }

    #[test]
    fn largest_slice_fits_and_excess_rows_remain_unknown() {
        // Room 69 has the largest slice. Fill the rest of the actual table
        // so the next row tests overflow even as the resident banks grow.
        const ROOM_LEN: usize = 31;
        let final_id = 1000 + (TABLE_ROWS - ROOM_LEN - 2) as u32;
        let mut table = Table::new();
        table.begin_fill();
        table.offer(139, 200, 900);
        for id in 1000..=final_id {
            table.offer(id, id + 33, 8);
        }
        table.end_fill();
        let mut rows: Vec<_> = (0..(ROOM_LEN - 1) as u32)
            .map(|i| (ALIAS_BASE + 69 * ALIAS_STRIDE + i, i + 1, i + 33))
            .collect();
        rows.push((138, 32, 64));
        rows.push((3169, 33, 65));
        for count in [ROOM_LEN, ROOM_LEN + 1, ROOM_LEN] {
            let chunk = part(b"tex", 69, &rows[..count], FIRST | ROOM_ROWS);
            assert_eq!(table.take_part(139, &chunk), 3);
            assert_eq!(table.lookup(final_id), Lookup::Found(final_id + 33, 8));
            assert_eq!(table.lookup(138), Lookup::Found(232, 64));
            let expected = if count > ROOM_LEN {
                Lookup::Unknown
            } else {
                Lookup::Absent
            };
            assert_eq!(table.lookup(3169), expected);
        }
    }

    #[test]
    fn resident_rows_and_one_room_slice() {
        let glock_copy = ALIAS_BASE + 3 * ALIAS_STRIDE;
        let mut table = Table::new();
        assert_eq!(table.lookup(7), Lookup::Unknown);
        table.begin_fill();
        // Room 3: texture chunk 7 resident, world 6, voice 3103, glock copy in the slice.
        let rows = [
            (3001, 30, 9000),
            (7, 500, 40_000),
            (9, 900, 1),
            (6, 520, 99),
            (3103, 600, 1),
        ];
        for (id, sector, size) in rows {
            table.offer(id, sector, size);
        }
        table.offer(glock_copy, 700, 5);
        table.end_fill();
        assert_eq!(table.lookup(7), Lookup::Found(500, 40_000));
        assert_eq!(table.lookup(3001), Lookup::Found(30, 9000));
        assert_eq!(table.lookup(3002), Lookup::Absent);
        // Slice rows are unknown until the room's parts arrive; a missing copy is absent.
        assert_eq!(table.lookup(6), Lookup::Unknown);
        assert_eq!(table.lookup(glock_copy), Lookup::Absent);

        let texture = part(b"tex", 3, &[(3103, 20, 1), (6, 21, 99)], FIRST | ROOM_ROWS);
        assert_eq!(table.take_part(7, &texture), 3);
        let voice = part(b"voice", 3, &[(glock_copy, 200, 5)], 0);
        assert_eq!(table.take_part(3103, &voice), 5);
        assert_eq!(table.lookup(3103), Lookup::Found(520, 1));
        assert_eq!(table.lookup(6), Lookup::Found(521, 99));
        assert_eq!(table.lookup(glock_copy), Lookup::Found(700, 5));
        // Room 3 has no sprite chunk.
        assert_eq!(table.lookup(3303), Lookup::Absent);
        // Another room's world is not in this slice.
        assert_eq!(table.lookup(8), Lookup::Unknown);

        // The next room's first part replaces the slice.
        let next = part(b"t", 4, &[(8, 1, 2)], FIRST);
        assert_eq!(table.take_part(9, &next), 1);
        assert_eq!(table.lookup(3103), Lookup::Unknown);
        assert_eq!(table.lookup(8), Lookup::Found(901, 2));
        // A part of another room than the slice's is ignored; a chunk without a part reads
        // whole.
        assert_eq!(table.take_part(3103, &voice), 5);
        assert_eq!(table.lookup(glock_copy), Lookup::Absent);
        assert_eq!(table.take_part(7, b"plain"), 5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_split_between_resident_and_slices() {
        // Room 7: world, voice and sprite are slice rows, the texture chunk is resident.
        assert_eq!(slice_room(14), Some(7));
        assert_eq!(slice_room(15), None);
        assert_eq!(slice_room(VOICE_BASE + 7), Some(7));
        assert_eq!(slice_room(SPRITE_BASE + 7), Some(7));
        // Copies after the world (glock, models) are slice rows; the kit and sound bank copies
        // that lead the cluster are resident.
        let alias = |room: u32, source: u32| ALIAS_BASE + room * ALIAS_STRIDE + source - 1000;
        assert_eq!(slice_room(alias(7, 1000)), Some(7));
        assert_eq!(slice_room(alias(7, 2211)), Some(7));
        assert_eq!(slice_room(alias(7, 2990)), None);
        assert_eq!(slice_room(alias(7, 3053)), None);
        // Shared chunks are resident.
        for id in [1000, 1300, 2211, 2990, 3000, 3031, 3052] {
            assert_eq!(slice_room(id), None, "{id}");
        }
        assert_eq!(carrier_room(15), Some(7));
        assert_eq!(carrier_room(14), Some(7));
        assert_eq!(carrier_room(alias(7, 1000)), None);
    }

    #[test]
    fn rows_keep_every_field_to_the_limits() {
        for (id, sector, bytes) in [
            (0, 0, 0),
            (ROW_ID_MAX, ROW_SECTOR_MAX, ROW_BYTES_MAX),
            (ALIAS_BASE + 103 * ALIAS_STRIDE + 2999, 48_537, 530_078),
            (1, ROW_SECTOR_MAX, 0xfff),
            (ROW_ID_MAX, 0, 0x1000),
        ] {
            let row = Row::new(id, sector, bytes);
            assert_eq!((row.id(), row.sector(), row.bytes()), (id, sector, bytes));
        }
        assert!(!row_fits(ROW_ID_MAX + 1, 0, 0));
        assert!(!row_fits(0, ROW_SECTOR_MAX + 1, 0));
        assert!(!row_fits(0, 0, ROW_BYTES_MAX + 1));
        // An entry past a row's range is kept out, and a miss is then no proof of absence.
        let mut table = Table::new();
        table.begin_fill();
        table.offer(5, ROW_SECTOR_MAX + 1, 1);
        table.end_fill();
        assert_eq!(table.lookup(5), Lookup::Unknown);
    }

    #[test]
    fn a_part_round_trips() {
        let mut bytes = b"HLZC payload".to_vec();
        bytes.extend_from_slice(&row_bytes(14, 90, 123_456));
        bytes.extend_from_slice(&row_bytes(3107, 45, 2048));
        bytes.extend_from_slice(&trailer_bytes(7, 2, FIRST | ROOM_ROWS));
        let part = find_part(&bytes, 7).expect("part");
        assert_eq!(part.payload_len, 12);
        assert_eq!(part.count, 2);
        assert_eq!(part.flags, FIRST | ROOM_ROWS);
        assert_eq!(part_row(&bytes, &part, 0), (14, 90, 123_456));
        assert_eq!(part_row(&bytes, &part, 1), (3107, 45, 2048));
        // Another room's chunk, or bytes without a trailer, carry no part.
        assert_eq!(find_part(&bytes, 8), None);
        assert_eq!(find_part(b"HLZC payload", 7), None);
        // A count larger than the bytes is not a part.
        let mut short = b"x".to_vec();
        short.extend_from_slice(&trailer_bytes(7, 3, 0));
        assert_eq!(find_part(&short, 7), None);
    }
}
