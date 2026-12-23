//! Camera cells of the inbound ride (host/hl-build/tram_cells.rs writes them, game/src/map.rs
//! reads them).

/// A cell is 64 units a side.
pub const CELL_SHIFT: i32 = 6;
/// Last word of a room that carries the table.
pub const TAG: [u8; 4] = *b"TVC1";
/// Bytes after the hidden bits: cell count, section length, tag.
pub const FOOTER: usize = 12;

/// The cell around `eye` in `leaf`: the leaf in the top 11 bits, then seven bits of each cell
/// coordinate. A leaf never spans the 8,192 units after which they repeat.
pub const fn key(leaf: usize, eye: [i32; 3]) -> u32 {
    let [x, y, z] = eye;
    (leaf as u32) << 21
        | (x << (14 - CELL_SHIFT)) as u32 & 0x7f << 14
        | (y << (7 - CELL_SHIFT)) as u32 & 0x7f << 7
        | (z >> CELL_SHIFT) as u32 & 0x7f
}
