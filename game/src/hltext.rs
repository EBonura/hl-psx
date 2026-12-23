//! Scaled text: `psx_goldsrc::hltext` drawing through the overlay capture layer.

use crate::overlay::OverlayTail;
use psx_goldsrc::hltext as shared;

pub use shared::{line_height_scaled, text_width_gameplay_scaled, upload_gameplay_atlas, SMALL_Q8};

/// `psx_font::TextSink` over the in-game atlas.
pub type Sink = shared::Sink<OverlayTail>;

/// The in-game HUD/menu size.
pub const SMALL_SINK: Sink = Sink::new(SMALL_Q8);

#[inline(always)]
pub fn draw_text_gameplay_scaled(x: i16, y: i16, text: &str, scale_q8: u16, color: (u8, u8, u8)) {
    shared::draw_text_gameplay_scaled::<OverlayTail>(x, y, text, scale_q8, color);
}

#[inline(always)]
pub fn draw_text_scaled(x: i16, y: i16, text: &str, scale_q8: u16, color: (u8, u8, u8)) {
    shared::draw_text_scaled::<OverlayTail>(x, y, text, scale_q8, color);
}

#[inline(always)]
pub fn draw_centered_scaled(y: i16, text: &str, scale_q8: u16, color: (u8, u8, u8)) {
    shared::draw_centered_scaled::<OverlayTail>(y, text, scale_q8, color);
}

// Where `psx_goldsrc::hltext` keeps the gameplay atlas and its palette (its private constants:
// the last 4 bit gameplay page, texels 160.., and the sixteen entries after the HUD's).
const ATLAS_VRAM_X: u16 = 960 + 160 / 4;
const ATLAS_VRAM_Y: u16 = 256;
const ATLAS_CLUT_X: u16 = 976;
const ATLAS_CLUT_Y: u16 = 504;
/// The font's one ink, as `upload_gameplay_atlas` sets entry 1.
const ATLAS_INK: u16 = 0x4210;

/// A Hazard Course room names actions in its messages; the cook writes each as two characters
/// (`pad_prompt::CELLS`) in those two cells, over signs and digits no message of the course
/// (`pad_prompt::CELLS`) in those two cells, over the small letters no message of the course
/// uses, and give the tiles' coverage entry the font's ink, so a message draws its prompts
/// through the ordinary text path in its own colour. `upload_gameplay_atlas` runs first on every
/// load and puts the letters and the palette back, so no other room sees this.
/// Load overlay code and data: nothing resident.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.upload_pad_cells"]
pub fn upload_pad_cells() {
    use hl_format::pad;
    use psx_vram::{upload_16bpp, VramRect};
    let mut i = 0;
    while i < pad::ACTIONS {
        let (col, row) = pad::action_cell(i);
        upload_16bpp(
            VramRect::new(
                ATLAS_VRAM_X + (col * pad::CELL_W / 4) as u16,
                ATLAS_VRAM_Y + (row * pad::CELL_H) as u16,
                4,
                pad::CELL_H as u16,
            ),
            &crate::pad_prompt::CELLS[i],
        );
        i += 1;
    }
    // An upload is a whole number of 32 bit words: entries 14 and 15 together, 14 clear as the
    // atlas upload leaves it.
    upload_16bpp(
        VramRect::new(
            ATLAS_CLUT_X + crate::pad_prompt::INK_INDEX - 1,
            ATLAS_CLUT_Y,
            2,
            1,
        ),
        &[0, ATLAS_INK],
    );
}
