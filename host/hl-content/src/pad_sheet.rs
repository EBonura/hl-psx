//! The controller prompt sheet of the title menu, baked from the SDK's own tiles
//! (`psx_font::buttons` and `sticks`) into a section of the streamed menu chunk. No sheet or
//! palette file is kept anywhere: the bytes are made here, at cook time, from the modules' exports.

use crate::Result;
use hl_format::pad::{SHEET_BYTES, SHEET_TEX_BYTES, SHEET_TILES, SHEET_W, TILE};
use psx_font::{buttons, sticks};
use std::fs;
use std::path::Path;

use buttons::Style;

/// The colour tile of a sheet slot: the two sticks, then the buttons in pad bit order
/// (`hl_format::pad::slot_of`).
pub fn tile(slot: usize) -> [[u16; TILE / 4]; TILE] {
    match slot {
        0 => sticks::Stick::Left.px12(Style::Colour),
        1 => sticks::Stick::Right.px12(Style::Colour),
        _ => buttons::ALL[slot - 2].px12(Style::Colour),
    }
}

/// The section: width, height, the module's palette, the tiles side by side.
pub fn tex() -> Result<Vec<u8>> {
    let mut blob = Vec::with_capacity(SHEET_TEX_BYTES);
    blob.extend_from_slice(&(SHEET_W as u16).to_le_bytes());
    blob.extend_from_slice(&(TILE as u16).to_le_bytes());
    for word in buttons::CLUT {
        blob.extend_from_slice(&word.to_le_bytes());
    }
    let tiles: Vec<_> = (0..SHEET_TILES).map(tile).collect();
    for y in 0..TILE {
        for tile in &tiles {
            for word in tile[y] {
                blob.extend_from_slice(&word.to_le_bytes());
            }
        }
    }
    assert_eq!(blob.len(), 36 + SHEET_BYTES);
    Ok(blob)
}

pub fn build(output: &Path) -> Result<()> {
    let blob = tex()?;
    fs::write(output.join("pad.tex"), &blob)?;
    println!(
        "pad.tex: {SHEET_W}x{TILE} 4bpp SDK controller tiles, {} bytes",
        blob.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(blob: &[u8], x: usize, y: usize) -> u8 {
        let byte = blob[36 + (y * SHEET_W + x) / 2];
        if x % 2 == 0 {
            byte & 15
        } else {
            byte >> 4
        }
    }

    #[test]
    fn the_menu_sheet_is_the_sdk_modules_tiles_and_palette() {
        let blob = tex().unwrap();
        assert_eq!(blob.len(), SHEET_TEX_BYTES);
        assert_eq!(&blob[..4], &[216, 0, 12, 0]);
        for (i, word) in buttons::CLUT.iter().enumerate() {
            assert_eq!(
                u16::from_le_bytes([blob[4 + i * 2], blob[5 + i * 2]]),
                *word
            );
        }
        let mut expected: Vec<[[u16; 3]; 12]> = vec![
            sticks::Stick::Left.px12(Style::Colour),
            sticks::Stick::Right.px12(Style::Colour),
        ];
        expected.extend(buttons::ALL.iter().map(|b| b.px12(Style::Colour)));
        assert_eq!(expected.len(), SHEET_TILES);
        for (slot, tile) in expected.iter().enumerate() {
            for y in 0..TILE {
                for x in 0..TILE {
                    let want = (tile[y][x / 4] >> ((x % 4) * 4)) as u8 & 15;
                    assert_eq!(
                        pixel(&blob, slot * TILE + x, y),
                        want,
                        "slot {slot} at {x},{y}"
                    );
                }
            }
        }
        // A button's slot is its prompt byte's, for every pad bit.
        for (bit, button) in buttons::ALL.iter().enumerate() {
            assert_eq!(button.mask(), 1 << bit);
            assert_eq!(
                hl_format::pad::slot_of(hl_format::pad::BUTTON_FIRST + bit as u8),
                Some(bit as u8 + 2)
            );
        }
    }
}
