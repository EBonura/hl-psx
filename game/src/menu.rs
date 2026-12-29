//! Boot menu styled after Half-Life's original (WON) main menu, built
//! from the install's own assets via `host/hl-content` (git-ignored
//! data/menu/, like every other extracted asset):
//!   - BASIC_8X16 -- PSoXide's clean fixed-width 8x16 bitmap font. The original
//!                    GoldSrc QFONT has deliberately segmented digits that
//!                    become ambiguous at 320x240 (notably `0` in map names).
//!   - logo.tex    -- the real HALF-LIFE wordmark (resource/logo.tga), 4bpp w/
//!                    a transparent background.
//!   - bg.tex      -- the console background (gfx/conback.lmp), desaturated +
//!                    darkened; the only full-screen art a Steam copy ships
//!                    (the WON splash.bmp isn't present).
//! Colors are the scheme's: items orange 255 170 0, selected white with a faint
//! orange armed bar. Returns the chosen streamed room id.
//!
//! The functions only the title menu and the end card
//! use are linked into `.text.overlay.1.*`: the image MENU.OVL, which the core reads into the
//! world arena before each call into `run` or `ending` (`cdstream::core::load_menu`). What the
//! pause menu and play also use (`chapter_title`, `label_text`, `room_for_map_name`, the
//! tables) stays resident, as does everything else the compiler places on its own.

use crate::driver;
use crate::hltext;
use crate::pad_prompt::{self, pad};
use crate::pads;
use psx_font::{
    fonts::{BASIC_8X16, SPLEEN_5X8},
    FontAtlas,
};
use psx_gpu::display::DoubleBuffer;
use psx_gpu::material::TextureMaterial;
use psx_math::fmt::{i32_dec, I32_DEC_MAX};
const _: () = assert!(I32_DEC_MAX <= psx_display::Label::CAPACITY);
use psx_pad::{button, PadTracker, Port};
use psx_vram::{upload_bytes, upload_bytes_aligned, Clut, TextureDepth, TexturePage, VramRect};

const FONT_TPAGE: TexturePage = TexturePage::new(320, 0, TextureDepth::Bit4);
const FONT_CLUT: Clut = Clut::new(320, 256);

// Exact colors from valve/640_textscheme.txt "Primary Button Text".
const WHITE: (u8, u8, u8) = (238, 238, 230);
// The WON main menu is not text at retail: gfx/shell/btns_main.bmp holds a
// pre-rendered strip whose art is white, with a yellow frame for the armed row
// and the mnemonic letter underlined. A Steam install ships no such file, so
// Xash3D's CMenuPicButton falls back to drawing the label, which is what we do.
// The item colours start from Xash3D's: uiPromptTextColor for a normal row and
// uiPromptFocusColor for the armed one. At 320x240 on a TV those two (240 180 24
// and 255 255 0) are the same bright yellow, and a tester could not tell which
// row was armed. The original separates the states by more than hue: only the
// armed button lights up (the art's armed frame, Xash's focus pulse) and only it
// shows its help text. So an unarmed row is a quieter amber, the armed row is
// the art's near-white with the full halo pulsing under it, and the hint column
// shows the armed row's line alone.
const ITEM: (u8, u8, u8) = (240, 180, 24);
const ROW_IDLE: (u8, u8, u8) = (196, 138, 20);
const ITEM_ARMED: (u8, u8, u8) = (255, 248, 196);
const HINT: (u8, u8, u8) = (160, 160, 160);
const SHADOW: (u8, u8, u8) = (0, 0, 0);
const ITEM_SEL: (u8, u8, u8) = (255, 255, 255); // other screens' armed colour
const DIM: (u8, u8, u8) = (110, 110, 104);

pub use crate::map_catalog::*;

/// A string only the title menu reads, kept in MENU.OVL with the menu's code.
///
/// A literal is resident `.rodata` even when only overlay code uses it, so every hint, credit
/// line and screen title the front end draws used to cost main RAM for the whole game. Copied
/// into a `.rodata.overlay.1.*` static it travels with the overlay instead and costs nothing
/// while a map is loaded. Use it only where the menu overlay is in memory: in `run`, `ending`
/// and the statics they read.
macro_rules! ovl {
    ($text:expr) => {{
        const TEXT: &str = $text;
        #[link_section = ".rodata.overlay.1.menu_text"]
        static BYTES: [u8; TEXT.len()] = {
            let mut out = [0u8; TEXT.len()];
            let mut i = 0;
            while i < TEXT.len() {
                out[i] = TEXT.as_bytes()[i];
                i += 1;
            }
            out
        };
        // SAFETY: the bytes are a copy of a `str`.
        unsafe { core::str::from_utf8_unchecked(&BYTES) }
    }};
}

// The title film owns y=35..85, so every sub-screen starts below it. It used to
// start at 84 with the screen title at 58, which put the title across the
// wordmark and the scroll arrows at the very edges of the frame.
const PANEL_TITLE_Y: i16 = 92;
const VISIBLE_ROWS: i32 = 5;
const LIST_X: i16 = 20;
const LIST_Y: i16 = 114;
const ROW_H: i16 = 20;
const LIST_BOTTOM: i16 = LIST_Y + VISIBLE_ROWS as i16 * ROW_H;
/// Right-hand scroll track. A bar says how far through a list you are and costs
/// no vertical space; the up/down arrows it replaces cost a row at each end and
/// still collided with the wordmark and the bottom of the frame.
const SCROLL_X: i16 = 300;
const HINT_Y: i16 = 224;
// Retail puts the item column at 70/640 of the screen and the hint column at
// 235/640. Ours sits a little wider because an 8-pixel cell needs more room for
// the same label than Arial 17 does at twice the resolution.
const MAIN_X: i16 = 36;
const MAIN_Y: i16 = 88;
const HELP_X: i16 = 136;
/// Centres the 8-pixel hint line on the 16-pixel item.
const HELP_BASELINE: i16 = 4;

// ---------------------------------------------------------------------------
// Proportional spacing for the 8x16 face
//
// Retail sets its menus in Arial; the 8x16 face is a fixed cell, so narrow
// letters stand in wide gaps ("Conf iguration": the f's ink ends at column 5 of
// 8 and the i's starts at 2). Each glyph is placed by its own ink instead: the
// columns any of its rows light, then one clear column before the next glyph,
// so no pair can touch. The menu atlas and the gameplay atlas both hold the
// glyphs at a fixed cell, so this only moves where each one is drawn. Resident,
// because the pause menu sets its rows the same way.

/// Clear columns between two glyphs' ink.
const PROP_GAP: i16 = 1;
/// Advance of a space.
const PROP_SPACE: i16 = 4;

/// One step of proportional layout: with the pen at `pen`, glyph `ch` is drawn
/// with its cell at the first value (so its first inked column lands on the
/// pen), and the pen moves to the second. A space or a blank glyph only moves
/// the pen, by PROP_SPACE.
#[inline(never)]
#[optimize(size)]
pub(crate) fn prop_step(pen: i16, ch: u8) -> (i16, i16) {
    let rows = BASIC_8X16.bitmap;
    let mut ink = 0u8;
    let mut i = (ch as usize & 0x7f) * 16;
    let end = i + 16;
    while i < end {
        ink |= rows[i];
        i += 1;
    }
    if ink == 0 {
        return (pen, pen + PROP_SPACE);
    }
    let left = ink.leading_zeros() as i16;
    (
        pen - left,
        pen + 8 - ink.trailing_zeros() as i16 - left + PROP_GAP,
    )
}
const _: () = assert!(BASIC_8X16.glyph_h == 16 && BASIC_8X16.glyph_count == 128);

/// The one-byte glyph at `i` of ASCII `text`, as the font calls take it.
#[inline(always)]
pub(crate) fn glyph_at(text: &str, i: usize) -> &str {
    // SAFETY: menu text is ASCII, so every byte is a whole character.
    unsafe { text.get_unchecked(i..i + 1) }
}

/// Width of `text` laid out by `prop_step`.
#[optimize(size)]
pub(crate) fn prop_width(text: &str) -> i16 {
    let mut pen = 0;
    for &ch in text.as_bytes() {
        pen = prop_step(pen, ch).1;
    }
    pen - PROP_GAP
}

// Sentence case and retail's ordering: New game, Hazard course, Configuration,
// Load game, then ours. Retail's Multiplayer / Custom game / View readme /
// Previews / Quit have nothing to point at on a console.
#[link_section = ".rodata.overlay.1.menu_items"]
static MAIN_ITEMS: [&str; 7] = [
    ovl!("New game"),
    ovl!("Hazard course"),
    ovl!("Configuration"),
    ovl!("Load game"),
    ovl!("Chapters"),
    ovl!("Controls"),
    ovl!("Credits"),
];
/// The HelpText column, in the manner of resource/GameMenu.res.
#[link_section = ".rodata.overlay.1.menu_hints"]
static MAIN_HINTS: [&str; 7] = [
    ovl!("Start a new game."),
    ovl!("Learn how to play Half-Life."),
    ovl!("Change game settings."),
    ovl!("Load a previously saved game."),
    ovl!("Jump straight to any chapter."),
    ovl!("View the controller layout."),
    ovl!("About this port."),
];
#[link_section = ".rodata.overlay.1.menu_credits"]
static CREDIT_LINES: [(&str, (u8, u8, u8)); 8] = [
    (ovl!("Half-Life   Valve 1998"), WHITE),
    (ovl!("PS1 Port   hl-psx"), ITEM),
    (ovl!("Built with PSoXide GPL-2.0"), (96, 170, 170)),
    (ovl!("PSoXide engine/runtime"), (80, 130, 210)),
    (ovl!("Public Half-Life SDK source"), DIM),
    (ovl!("Assets from your HL install"), DIM),
    (ovl!("Unofficial fan port"), DIM),
    (ovl!("All rights to original creators"), DIM),
];

/// The menu as shown, published for tests that wait on game state (gate journeys and the
/// cross-emulator smoke): `[screen, row]`, screen 0 outside the menu, else 1 + the `MenuScreen`
/// (1 main, 2 chapters, 3 maps, 4 options), row the highlighted row of that screen. Written once
/// per menu frame and on leaving the menu.
#[no_mangle]
static mut MENU_STATE: [u8; 2] = [0; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuScreen {
    Main,
    Chapters,
    Maps,
    Options,
    Debug,
    Segments,
    Controls,
    Credits,
}

#[derive(Clone, Copy)]
struct MenuEdges {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
    ok: bool,
    back: bool,
}

// Assets extracted from the user's install plus the Rust-embedded Bonnie
// Studios mark shared with the Celeste Collection. Each .tex blob is
// `u16 w | u16 h | u16 clut[16] | u8 pix4...`. The SDK font stays linked (it is
// used in-game by hltext too); the bg + logo art is menu-only, so it STREAMS from
// WORLD.PAK chunk MENU_CHUNK_ID instead of sitting in always-resident .rodata
// (~33 KiB reclaimed). `run`/`ending` take the streamed blob (see split_menu).
pub const MENU_CHUNK_ID: u32 = 3003;
const LOGO_VRAM_X: u16 = 640; // clear of framebuffers (X<320) and the font atlas (X320..)
/// The backdrop is 8bpp now and needs 128 VRAM columns rather than 64, which
/// does not fit where it used to sit between the logo and the Bonnie plate. It
/// moves into the gap between the logo animation's right half, which ends at
/// 464, and the logo at 640.
///
/// 512 and not 464, even though 464 is where the gap starts: a texture page X
/// is a four-bit field in units of 64 pixels, so Tpage asserts on anything
/// else. 464 is a multiple of 16, which is the CLUT rule, not this one -- and
/// the assert fires as a panic, which on a no_std guest is a black screen with
/// no other symptom.
///
/// Its CLUT is 256 entries and cannot share the y=256 row the 16-entry CLUTs
/// use, where the free run is only 240 pixels wide. It sits one row lower,
/// clear of its own pixels, which stop at y=240.
const BG_VRAM_X: u16 = 512;
const BG_CLUT_X: u16 = 512;
const BG_CLUT_Y: u16 = 257;
// The 8x16 font occupies the 4bpp page at X=320. GoldSrc's 640x100
// `media/logo.avi` is cooked to its native 320x50 menu geometry and uploaded
// at X=384. It spans two 4bpp pages: pixels 0..255 at X=384 and 256..319 at
// X=448.
const LOGO_ANIM_VRAM_X: u16 = 384;
const LOGO_ANIM_RIGHT_VRAM_X: u16 = 448;

/// Number of `.tex` sections in the streamed menu chunk. Order must match
/// `pack()` in host/hl-content/src/menu.rs.
const MENU_SECTIONS: usize = 5;
const SECTION_BG: usize = 0;
const SECTION_LOGO: usize = 1;
// Section 2 is the studio splash's mark, drawn only by the intro program now (unused here).
const SECTION_LOGO_ANIM: usize = 3;
// The controller prompt sheet (hl-content pad_sheet.rs): the SDK tiles of pad_prompt.rs.
const SECTION_PAD: usize = 4;

/// Split the streamed menu chunk into its `.tex` sections. A short or failed
/// read yields empty slices, which upload_tex turns into 0x0 materials that
/// every draw helper skips -- the menu still runs, just unbranded.
#[link_section = ".text.overlay.1.menu_split_menu"]
fn split_menu(blob: &[u8]) -> [&[u8]; MENU_SECTIONS] {
    let mut out = [&blob[0..0]; MENU_SECTIONS];
    let header = 4 * MENU_SECTIONS;
    if blob.len() < header {
        return out;
    }
    let mut at = header;
    for (index, slot) in out.iter_mut().enumerate() {
        let len = u32::from_le_bytes([
            blob[index * 4],
            blob[index * 4 + 1],
            blob[index * 4 + 2],
            blob[index * 4 + 3],
        ]) as usize;
        *slot = blob.get(at..at + len).unwrap_or(&[]);
        at += len;
    }
    out
}

/// Upload a `.tex` blob to a free tpage at VRAM X = `vx`; return its material + size.
/// A too-short blob (failed stream) yields a 0x0 material the draw helpers skip.
/// Upload an 8bpp section: `u16 w | u16 h | u16 clut[256] | u8 pixels`.
///
/// Only the backdrop uses this, because only the backdrop has to span the
/// narrow band above the console's black crush with anything resembling a
/// gradient.
#[link_section = ".text.overlay.1.menu_upload_tex8"]
fn upload_tex8(blob: &[u8], vx: u16) -> (TextureMaterial, u16, u16) {
    const HEADER: usize = 4 + 512;
    if blob.len() < HEADER {
        return (TextureMaterial::new(0, 0), 0, 0);
    }
    let w = u16::from_le_bytes([blob[0], blob[1]]);
    let h = u16::from_le_bytes([blob[2], blob[3]]);
    if w == 0 || h == 0 || blob.len() < HEADER + w as usize * h as usize {
        return (TextureMaterial::new(0, 0), 0, 0);
    }
    // Two pixels per VRAM halfword at 8bpp, against four at 4bpp.
    upload_bytes(VramRect::new(vx, 0, w / 2, h), &blob[HEADER..]);
    upload_bytes(
        VramRect::new(BG_CLUT_X, BG_CLUT_Y, 256, 1),
        &blob[4..HEADER],
    );
    let tp = TexturePage::new(vx, 0, TextureDepth::Bit8);
    let cl = Clut::new(BG_CLUT_X, BG_CLUT_Y);
    (TextureMaterial::new(cl.uv_word(), tp.uv_word(0)), w, h)
}

#[optimize(size)]
#[link_section = ".text.overlay.1.menu_upload_tex"]
fn upload_tex(blob: &[u8], vx: u16) -> (TextureMaterial, u16, u16) {
    if blob.len() < 36 {
        return (TextureMaterial::new(0, 0), 0, 0);
    }
    let w = u16::from_le_bytes([blob[0], blob[1]]);
    let h = u16::from_le_bytes([blob[2], blob[3]]);
    if blob.len() < 36 + (w as usize * h as usize) / 2 || w == 0 || h == 0 {
        return (TextureMaterial::new(0, 0), 0, 0);
    }
    upload_bytes(VramRect::new(vx, 0, w / 4, h), &blob[36..]); // 4bpp pixels
    upload_bytes(VramRect::new(vx, 256, 16, 1), &blob[4..36]); // CLUT
    let tp = TexturePage::new(vx, 0, TextureDepth::Bit4);
    let cl = Clut::new(vx, 256);
    (TextureMaterial::new(cl.uv_word(), tp.uv_word(0)), w, h)
}

/// The conback texture stretched to fill the 320x240 screen.
#[link_section = ".text.overlay.1.menu_draw_bg"]
fn draw_bg(mat: TextureMaterial) {
    driver::quad_textured_material(
        [(0, 0), (320, 0), (0, 240), (320, 240)],
        [(0, 0), (255, 0), (0, 239), (255, 239)],
        mat,
    );
}

const LOGO_ANIM_HEADER: usize = 8 + 32;

/// Upload a newly selected cooker frame from GoldSrc's `media/logo.avi`.
///
/// The custom blob is `u16 w | u16 h | u16 frames | u16 cycle_vblanks |
/// u16 clut[16] | packed 4bpp frames...`. Invalid streamed data leaves the
/// materials inert so the caller can draw the static wordmark instead.
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_update_logo_anim"]
fn update_logo_anim(
    blob: &[u8],
    phase: i32,
    current_frame: &mut u16,
    current: &mut (TextureMaterial, TextureMaterial, u16, u16),
) {
    if blob.len() < LOGO_ANIM_HEADER {
        return;
    }
    let word = |at: usize| u16::from_le_bytes([blob[at], blob[at + 1]]);
    let w = word(0);
    let h = word(2);
    let frames = word(4);
    let cycle = word(6);
    if w != 320 || h == 0 || h > 256 || frames == 0 || cycle == 0 {
        return;
    }
    let tick = phase.rem_euclid(cycle as i32) as usize;
    let frame = (tick * frames as usize / cycle as usize).min(frames as usize - 1) as u16;
    if frame == *current_frame {
        return;
    }
    let frame_bytes = w as usize * h as usize / 2;
    let at = LOGO_ANIM_HEADER + frame as usize * frame_bytes;
    let Some(pixels) = blob.get(at..at + frame_bytes) else {
        return;
    };

    upload_bytes_aligned(VramRect::new(LOGO_ANIM_VRAM_X, 0, w / 4, h), pixels);
    upload_bytes(
        VramRect::new(LOGO_ANIM_VRAM_X, 256, 16, 1),
        &blob[8..LOGO_ANIM_HEADER],
    );
    // The title is a light sweep over the backdrop, so add it rather than
    // paint it. logo.avi's frames are letterboxed in their own near-black,
    // which as an opaque quad lays a lighter rectangle across the whole width
    // wherever the backdrop is darker than the film's black. Additively that
    // background contributes nothing and the streaks read as light, which is
    // what they are. Needs the 0x8000 semi-transparency bit on the cooked
    // palette (see build_logo_animation).
    let clut = Clut::new(LOGO_ANIM_VRAM_X, 256);
    let blend = psx_gpu::material::BlendMode::Add;
    let left = TexturePage::new(LOGO_ANIM_VRAM_X, 0, TextureDepth::Bit4);
    let right = TexturePage::new(LOGO_ANIM_RIGHT_VRAM_X, 0, TextureDepth::Bit4);
    let tint = (128, 128, 128);
    current.0 = TextureMaterial::blended(
        clut.uv_word(),
        left.uv_word(blend.texture_page_bits()),
        tint,
        blend,
    );
    current.1 = TextureMaterial::blended(
        clut.uv_word(),
        right.uv_word(blend.texture_page_bits()),
        tint,
        blend,
    );
    current.2 = w;
    current.3 = h;
    *current_frame = frame;
}

/// GoldSrc places the 640x100 movie at y=70 in a 640x480 menu. At half
/// resolution that is a 320x50 strip at y=35. The cooked 4bpp frame crosses
/// one texture-page boundary, so the rightmost 64 pixels use a second quad.
#[link_section = ".text.overlay.1.menu_draw_logo_anim"]
fn draw_logo_anim(left: TextureMaterial, right: TextureMaterial, w: u16, h: u16) {
    if w != 320 || h == 0 {
        return;
    }
    const Y: i16 = 35;
    let y1 = Y + h as i16;
    let v1 = (h - 1) as u8;
    driver::quad_textured_material(
        [(0, Y), (256, Y), (0, y1), (256, y1)],
        [(0, 0), (255, 0), (0, v1), (255, v1)],
        left,
    );
    driver::quad_textured_material(
        [(256, Y), (320, Y), (256, y1), (320, y1)],
        [(0, 0), (63, 0), (0, v1), (63, v1)],
        right,
    );
}

/// The textured HALF-LIFE wordmark, centered across the top.
#[link_section = ".text.overlay.1.menu_draw_logo"]
fn draw_logo(mat: TextureMaterial, w: u16, h: u16) {
    draw_logo_tinted(mat, w, h, 14, (128, 128, 128));
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_logo_tinted"]
fn draw_logo_tinted(mat: TextureMaterial, w: u16, h: u16, y0: i16, tint: (u8, u8, u8)) {
    if w == 0 || h == 0 {
        return;
    }
    let sw = 292i16;
    let sh = h as i16 * sw / w as i16;
    let x0 = 160 - sw / 2;
    let (uw, uh) = ((w - 1) as u8, (h - 1) as u8);
    driver::quad_textured_material(
        [(x0, y0), (x0 + sw, y0), (x0, y0 + sh), (x0 + sw, y0 + sh)],
        [(0, 0), (uw, 0), (0, uh), (uw, uh)],
        mat.with_tint(tint),
    );
}

// ---------------------------------------------------------------------------
// Menu text glow, as valve/resource/TrackerScheme.res defines it
//
// A retail menu item is two draws of the same string. "MenuLarge" is the crisp
// pass: antialias 1, blur 0, dropshadow 1. "MenuBlurLarge" is the halo, the
// same face at a lighter weight with antialias 0, blur 5 and additive 1, in
// BlurMenuColor. So the halo is a blurred copy of the letterform composited
// additively underneath, and the shadow is what keeps the glyph legible on top
// of it.
//
// We cannot blur the framebuffer (no VRAM readback), so the halo is its own
// texture: every printable glyph is blurred once into a padded cell at menu
// entry and drawn as one additive quad per glyph. Per PS1 rules an additive
// *textured* primitive needs the 0x8000 semi-transparency bit on every non-zero
// CLUT entry -- the trap the sprite pack hit in M39 -- so the palette is built
// here rather than borrowed from the font atlas.
//
// The blur has to be a real average, not a distance splat from the ink. A splat
// sets every pixel within its radius to a high value, which fills the gaps
// between letters and the counters of o, e and a, and the word ends up sitting
// on a soft orange slab -- a highlight bar, the one thing the effect exists to
// replace. Averaging leaves a pixel surrounded by background dim, which is what
// makes it read as light.
//
// One 4bpp page at X=832 (clear of the framebuffers and every other menu
// texture), 96 cells of 16x24 in 16 columns.
const GLOW_VRAM_X: u16 = 832;
const GLOW_FIRST_CHAR: u8 = 0x20;
const GLOW_CHAR_COUNT: usize = 96;
const GLOW_COLS: usize = 16;
const GLOW_CELL_W: usize = 16; // 8-pixel glyph plus a 4-pixel halo each side
const GLOW_CELL_H: usize = 24;
const GLOW_PAD_X: i16 = 4;
const GLOW_PAD_Y: i16 = 4;
/// Retail blurs a 28-pixel face by 5. Two box passes is the same reach on a
/// 16-pixel one, and the average is left as it falls: a one-pixel stroke blurred
/// over 5x5 peaks around a fifth, which is the rim an unarmed row wants. Any
/// gain baked in here multiplies with the draw tint and turns every row into a
/// blob of its own colour.
const GLOW_BLUR_PASSES: usize = 2;
const GLOW_GAIN: u32 = 1;
/// TrackerScheme.res BlurMenuColor.
const GLOW_RGB: (u8, u8, u8) = (255, 178, 67);
/// Texture modulation is `texel * tint / 128`, so 255 is roughly double. Retail
/// separates the two states by colour alone, which works for antialiased Arial
/// at 28 pixels; our one-pixel strokes get swallowed by a halo of their own hue,
/// so the armed row carries the strong glow and an unarmed row only a rim.
const GLOW_TINT_NORMAL: u8 = 96;
const GLOW_TINT_ARMED: u8 = 255;
/// The armed halo's low point: Xash3D pulses a focused item's colour on a sine;
/// a triangle between this and GLOW_TINT_ARMED over PULSE_FRAMES reads the same.
const GLOW_TINT_PULSE_LOW: u8 = 168;
const PULSE_FRAMES: u32 = 64;

/// The armed row's halo level this frame.
#[link_section = ".text.overlay.1.menu_armed_glow"]
fn armed_glow(phase: u32) -> u8 {
    let t = phase % PULSE_FRAMES;
    let up = if t < PULSE_FRAMES / 2 {
        t
    } else {
        PULSE_FRAMES - t
    };
    let span = (GLOW_TINT_ARMED - GLOW_TINT_PULSE_LOW) as u32;
    GLOW_TINT_PULSE_LOW + (up * span / (PULSE_FRAMES / 2)) as u8
}

#[link_section = ".text.overlay.1.menu_glow_material"]
fn glow_material(level: u8) -> TextureMaterial {
    TextureMaterial::blended(
        Clut::new(GLOW_VRAM_X, 256).uv_word(),
        TexturePage::new(GLOW_VRAM_X, 0, TextureDepth::Bit4)
            .uv_word(psx_gpu::material::BlendMode::Add.texture_page_bits()),
        (level, level, level),
        psx_gpu::material::BlendMode::Add,
    )
}

/// Rasterize every printable glyph into its padded cell, blur it, and upload
/// the cell. Per-cell uploads keep the whole build inside one 384-byte buffer
/// instead of staging a 27 KB atlas; this runs once per menu entry, where the
/// cost is invisible beside the streamed textures.
#[link_section = ".text.overlay.1.menu_upload_glow_atlas"]
fn upload_glow_atlas() {
    let font = &BASIC_8X16;
    let mut clut = [0u16; 16];
    for (level, entry) in clut.iter_mut().enumerate().skip(1) {
        let scale = |channel: u8| ((channel as usize * level) / 15) as u8;
        // 0x8000 marks the texel semi-transparent; without it the GPU draws an
        // additive textured primitive fully opaque.
        *entry = 0x8000 | bgr555(scale(GLOW_RGB.0), scale(GLOW_RGB.1), scale(GLOW_RGB.2));
    }
    upload_bytes(VramRect::new(GLOW_VRAM_X, 256, 16, 1), unsafe {
        core::slice::from_raw_parts(clut.as_ptr().cast::<u8>(), 32)
    });

    let mut alpha = [0u8; GLOW_CELL_W * GLOW_CELL_H];
    let mut rows = [0u16; crate::glow_blur::scratch_len(GLOW_CELL_W, GLOW_CELL_H)];
    let mut packed = [0u8; GLOW_CELL_W * GLOW_CELL_H / 2];
    for index in 0..GLOW_CHAR_COUNT {
        // The loading widget, if one is up, keeps turning through this CPU-bound setup.
        crate::loading_idle();
        alpha.fill(0);
        let glyph = GLOW_FIRST_CHAR as usize + index;
        for row in 0..font.glyph_h as usize {
            let bits = font.bitmap[glyph * font.glyph_h as usize + row];
            for column in 0..font.glyph_w as usize {
                if bits & (0x80 >> column) != 0 {
                    alpha[(row + GLOW_PAD_Y as usize) * GLOW_CELL_W
                        + column
                        + GLOW_PAD_X as usize] = 15;
                }
            }
        }
        for _ in 0..GLOW_BLUR_PASSES {
            crate::glow_blur::box3_pass(&mut alpha, &mut rows, GLOW_CELL_W, GLOW_CELL_H);
        }
        for level in alpha.iter_mut() {
            *level = ((*level as u32 * GLOW_GAIN).min(15)) as u8;
        }
        for (byte, pair) in packed.iter_mut().zip(alpha.chunks_exact(2)) {
            *byte = (pair[0] & 0x0f) | (pair[1] << 4);
        }
        let column = (index % GLOW_COLS) as u16;
        let row = (index / GLOW_COLS) as u16;
        upload_bytes(
            VramRect::new(
                GLOW_VRAM_X + column * (GLOW_CELL_W / 4) as u16,
                row * GLOW_CELL_H as u16,
                (GLOW_CELL_W / 4) as u16,
                GLOW_CELL_H as u16,
            ),
            &packed,
        );
    }
}

#[link_section = ".text.overlay.1.menu_bgr555"]
fn bgr555(r: u8, g: u8, b: u8) -> u16 {
    ((b as u16 >> 3) << 10) | ((g as u16 >> 3) << 5) | (r as u16 >> 3)
}

/// Lay the halo under `text`, glyph for glyph where `prop_step` puts the ink.
/// (No closures in overlay code: a closure is a function of its own, which
/// does not take its parent's `link_section` and would land in resident RAM.)
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_text_glow"]
fn draw_text_glow(x: i16, y: i16, text: &str, level: u8) {
    let material = glow_material(level);
    let mut pen = x;
    for &ch in text.as_bytes() {
        let (gx, next) = prop_step(pen, ch);
        pen = next;
        let code = ch as usize;
        if code > GLOW_FIRST_CHAR as usize && code < GLOW_FIRST_CHAR as usize + GLOW_CHAR_COUNT {
            let index = code - GLOW_FIRST_CHAR as usize;
            let u = ((index % GLOW_COLS) * GLOW_CELL_W) as u8;
            let v = ((index / GLOW_COLS) * GLOW_CELL_H) as u8;
            let (x0, y0) = (gx - GLOW_PAD_X, y - GLOW_PAD_Y);
            let (x1, y1) = (x0 + GLOW_CELL_W as i16, y0 + GLOW_CELL_H as i16);
            let (uw, vh) = (u + GLOW_CELL_W as u8 - 1, v + GLOW_CELL_H as u8 - 1);
            driver::quad_textured_material(
                [(x0, y0), (x1, y0), (x0, y1), (x1, y1)],
                [(u, v), (uw, v), (u, vh), (uw, vh)],
                material,
            );
        }
    }
}

/// A menu string set proportionally: the shadow (ETF_SHADOW) one pixel down
/// and right, then the glyphs. The halo, when there is one, goes under both.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_prop"]
fn draw_prop(font: &FontAtlas, x: i16, y: i16, text: &str, color: (u8, u8, u8)) {
    for (d, tint) in [(1, SHADOW), (0, color)] {
        let mut pen = x + d;
        for i in 0..text.len() {
            let ch = text.as_bytes()[i];
            let (gx, next) = prop_step(pen, ch);
            pen = next;
            if ch != b' ' {
                font.draw_text(gx, y + d, glyph_at(text, i), tint);
            }
        }
    }
}

// Small proportional-ish face for the help column beside each menu item, in the
// 4bpp page after the glow atlas. The retail menu prints its hint at the same size as the
// item; at 320x240 our 8x16 cell would leave room for eleven characters, so the
// column gets a 5x8 face instead and the two-column proportions come out close
// to the original's.
const HELP_VRAM_X: u16 = 896;
const HELP_TPAGE: TexturePage = TexturePage::new(HELP_VRAM_X, 0, TextureDepth::Bit4);
const HELP_CLUT: Clut = Clut::new(HELP_VRAM_X, 256);

#[link_section = ".text.overlay.1.menu_draw_centered"]
fn draw_centered(font: &FontAtlas, y: i16, text: &str, color: (u8, u8, u8)) {
    draw_prop(font, 160 - prop_width(text) / 2, y, text, color);
}

// Controller prompts (pad_prompt.rs): the SDK's 12 pixel colour tiles, eighteen in a row at the top of
// the one 4 bit page the menu leaves free (the logo ends at 720, the glow atlas starts at 832), with
// their palette on the 16 entry row like the other menu art. `upload_tex` puts both there.
const PAD_VRAM_X: u16 = 768;
const BACK_HINT: &str = concat!(pad!(MENU_BACK), " goes back");

/// A line of text with controller prompts in it (`pad!` bytes): each prompt is the SDK tile of
/// the bound button, centred on the font's line, two pixels clear of what follows.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_prompt"]
fn draw_prompt(font: &FontAtlas, x: i16, y: i16, text: &str, color: (u8, u8, u8)) {
    const T: i16 = pad_prompt::TILE as i16;
    let bytes = text.as_bytes();
    let top = y + (font.line_height() as i16 - T) / 2;
    let mut x = x;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(slot) = pad_prompt::slot_of(bytes[i]) {
            let u = (slot as i16 * T) as u8;
            let (u1, v1) = (u + T as u8 - 1, T as u8 - 1);
            driver::quad_textured_material(
                [(x, top), (x + T, top), (x, top + T), (x + T, top + T)],
                [(u, 0), (u1, 0), (u, v1), (u1, v1)],
                TextureMaterial::new(
                    Clut::new(PAD_VRAM_X, 256).uv_word(),
                    TexturePage::new(PAD_VRAM_X, 0, TextureDepth::Bit4).uv_word(0),
                ),
            );
            x += pad_prompt::ADVANCE;
            i += 1;
            continue;
        }
        let mut end = i;
        while end < bytes.len() && bytes[end] >= b' ' {
            end += 1;
        }
        // Prompt bytes are ASCII, so both cuts fall between characters.
        let run = unsafe { core::str::from_utf8_unchecked(bytes.get_unchecked(i..end)) };
        font.draw_text(x, y, run, color);
        x += font.text_width(run) as i16;
        i = end;
    }
}

/// Where a prompt line in the help face starts so that it sits centred on the screen.
const fn centred(text: &str) -> i16 {
    assert!(pad_prompt::all_shown(text));
    160 - pad_prompt::width(text, HELP_ADVANCE) / 2
}
/// The help face is a fixed cell.
const HELP_ADVANCE: i16 = SPLEEN_5X8.advance_x as i16;
const _: () = assert!(SPLEEN_5X8.glyph_advances.is_none());
const SELECT_HINT: &str = concat!(pad!(MENU_OK), " selects or toggles");
const ADJUST_HINT: &str = concat!(
    pad!(MENU_LEFT),
    pad!(MENU_RIGHT),
    " adjusts, ",
    pad!(MENU_BACK),
    " goes back"
);
const SCROLL_HINT: &str = concat!(
    pad!(MENU_UP),
    pad!(MENU_DOWN),
    " scrolls, ",
    pad!(MENU_BACK),
    " goes back"
);
const _: () = assert!(pad_prompt::all_shown(ADJUST_HINT));

/// Scroll indicator for a windowed list: dim track, amber thumb sized and
/// placed by the window. Drawn only when the list actually overflows.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_scroll_bar"]
fn draw_scroll_bar(first: i32, visible: i32, total: i32) {
    if total <= visible || visible <= 0 {
        return;
    }
    let (y0, y1) = (LIST_Y - 2, LIST_BOTTOM - 2);
    let track = y1 - y0;
    driver::quad_flat(
        [
            (SCROLL_X, y0),
            (SCROLL_X + 4, y0),
            (SCROLL_X, y1),
            (SCROLL_X + 4, y1),
        ],
        26,
        22,
        14,
    );
    let thumb = ((track as i32 * visible / total) as i16).max(8);
    let span = track - thumb;
    let travel = (span as i32 * first / (total - visible)) as i16;
    let top = y0 + travel.clamp(0, span);
    driver::quad_flat(
        [
            (SCROLL_X, top),
            (SCROLL_X + 4, top),
            (SCROLL_X, top + thumb),
            (SCROLL_X + 4, top + thumb),
        ],
        ITEM.0,
        ITEM.1,
        ITEM.2,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowState {
    Normal,
    Armed,
    Disabled,
}

/// A list row in the main menu's manner: MenuBlurLarge halo, drop shadow, then
/// the glyph. The armed row was a filled brown bar, which is the WON armed
/// colour but fights the halo the rest of the menu is drawn with.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_list_row"]
fn draw_list_row(font: &FontAtlas, x: i16, y: i16, text: &str, state: RowState) {
    let color = match state {
        RowState::Disabled => DIM,
        RowState::Armed => ITEM_ARMED,
        RowState::Normal => ROW_IDLE,
    };
    if state != RowState::Disabled {
        draw_text_glow(
            x,
            y,
            text,
            if state == RowState::Armed {
                GLOW_TINT_ARMED
            } else {
                GLOW_TINT_NORMAL
            },
        );
    }
    draw_prop(font, x, y, text, color);
}

/// One WON main-menu row: hint column, then the item.
///
/// Xash3D's CMenuPicButton falls back to plain text when `gfx/shell/btns_main`
/// is absent, which it is in a Steam install: `UI_DrawString` with
/// `ETF_SHADOW`, colorBase normally and colorFocus when armed. Retail draws the
/// same row from that bitmap strip, whose art is white with a yellow focus frame.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_menu_row"]
fn draw_menu_row(
    font: &FontAtlas,
    help: &FontAtlas,
    y: i16,
    item: &str,
    hint: &str,
    glow: Option<u8>,
) {
    let armed = glow.is_some();
    // uiColorHelp, 160 160 160, for the armed row only, as the original shows it.
    if armed {
        draw_prompt(help, HELP_X, y + HELP_BASELINE, hint, HINT);
    }
    // MenuBlurLarge: the blurred, additive copy of the letterform, underneath.
    draw_text_glow(MAIN_X, y, item, glow.unwrap_or(GLOW_TINT_NORMAL));
    // ETF_SHADOW, then the label. The button art's underlined mnemonic letter
    // was a keyboard accelerator; a pad has none, so it is not drawn.
    draw_prop(
        font,
        MAIN_X,
        y,
        item,
        if armed { ITEM_ARMED } else { ROW_IDLE },
    );
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_simple_list"]
fn draw_simple_list(
    font: &FontAtlas,
    help: &FontAtlas,
    items: &[&str],
    hint: &str,
    sel: usize,
    glow: u8,
) {
    let mut y = MAIN_Y;
    let mut i = 0usize;
    while i < items.len() {
        draw_menu_row(font, help, y, items[i], hint, (i == sel).then_some(glow));
        y += ROW_H;
        i += 1;
    }
}

struct Shell {
    bg: TextureMaterial,
    logo: TextureMaterial,
    lw: u16,
    lh: u16,
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_shell"]
fn draw_shell(
    font: &FontAtlas,
    shell: &Shell,
    anim: (TextureMaterial, TextureMaterial, u16, u16),
    title: &str,
) {
    if anim.2 == 0 {
        draw_logo(shell.logo, shell.lw, shell.lh);
    } else {
        draw_logo_anim(anim.0, anim.1, anim.2, anim.3);
    }
    if !title.is_empty() {
        draw_centered(font, PANEL_TITLE_Y, title, DIM);
    }
}

#[link_section = ".text.overlay.1.menu_wrap_move"]
fn wrap_move(sel: &mut i32, count: i32, input: MenuEdges) {
    if input.up {
        *sel = (*sel - 1 + count) % count;
    }
    if input.down {
        *sel = (*sel + 1) % count;
    }
}

#[inline]
#[link_section = ".text.overlay.1.menu_play_menu_move"]
fn play_menu_move() {
    unsafe { crate::sfx::play_vol(crate::sfx::MENU_MOVE, 3) };
}

#[inline]
#[link_section = ".text.overlay.1.menu_play_menu_accept"]
fn play_menu_accept() {
    unsafe { crate::sfx::play_vol(crate::sfx::MENU_ACCEPT, 2) };
}

/// One pad poll folded into the tracker's active-high mask: when the pad is
/// analog, left-stick deflection past a +-48 deadzone maps onto the d-pad bits.
#[link_section = ".text.overlay.1.menu_menu_buttons"]
fn menu_buttons() -> u16 {
    let pad = pads::poll(Port::One);
    let mut b = pad.buttons.bits();
    let (lx, ly) = pad.menu_stick();
    const DZ: i16 = 48;
    if ly < -DZ {
        b |= button::UP;
    }
    if ly > DZ {
        b |= button::DOWN;
    }
    if lx < -DZ {
        b |= button::LEFT;
    }
    if lx > DZ {
        b |= button::RIGHT;
    }
    b
}

/// Poll the pad and reduce it to per-frame menu edges. Every cursor step is a
/// fresh press (this menu has never auto-repeated; `pad.repeats(mask, delay,
/// rate)` is the one-line change if hold-to-scroll is ever wanted).
#[link_section = ".text.overlay.1.menu_poll_menu_edges"]
fn poll_menu_edges(pad: &mut PadTracker) -> MenuEdges {
    pad.update(menu_buttons());
    MenuEdges {
        up: pad.just_pressed(pad_prompt::MENU_UP),
        down: pad.just_pressed(pad_prompt::MENU_DOWN),
        left: pad.just_pressed(pad_prompt::MENU_LEFT),
        right: pad.just_pressed(pad_prompt::MENU_RIGHT),
        ok: pad.just_pressed(pad_prompt::MENU_OK | pad_prompt::MENU_OK_ALT),
        back: pad.just_pressed(pad_prompt::MENU_BACK | pad_prompt::MENU_BACK_ALT),
    }
}

/// The New game row's hint doubles as its difficulty selector, the way the
/// Configuration rows show `< value >`: Left/Right on the row changes it and
/// Cross starts the game on it. It adds no screen, so starting a game is still
/// a single press.
#[link_section = ".rodata.overlay.1.menu_skill_hints"]
static NEW_GAME_HINTS: [&str; 3] = [
    ovl!(concat!(
        "Difficulty:  ",
        pad!(MENU_LEFT),
        " Easy ",
        pad!(MENU_RIGHT)
    )),
    ovl!(concat!(
        "Difficulty:  ",
        pad!(MENU_LEFT),
        " Medium ",
        pad!(MENU_RIGHT)
    )),
    ovl!(concat!(
        "Difficulty:  ",
        pad!(MENU_LEFT),
        " Hard ",
        pad!(MENU_RIGHT)
    )),
];

#[link_section = ".text.overlay.1.menu_draw_main_menu"]
fn draw_main_menu(font: &FontAtlas, help: &FontAtlas, sel: usize, phase: u32, load_failed: bool) {
    let hint = if sel == 0 {
        NEW_GAME_HINTS[crate::settings::skill()]
    } else if load_failed {
        // The answer to Load game takes that row's help line, where the eye
        // already is, and stays only until the next press.
        ""
    } else {
        MAIN_HINTS[sel]
    };
    draw_simple_list(font, help, &MAIN_ITEMS, hint, sel, armed_glow(phase));
    if load_failed {
        help.draw_text(
            HELP_X,
            MAIN_Y + sel as i16 * ROW_H + HELP_BASELINE,
            ovl!("No saved game on the memory card."),
            WHITE,
        );
    }
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_chapter_menu"]
fn draw_chapter_menu(font: &FontAtlas, sel: i32) {
    let n = CHAPTERS.len() as i32;
    let max_first = (n - VISIBLE_ROWS).max(0);
    let first = (sel - VISIBLE_ROWS / 2).clamp(0, max_first);
    let last = (first + VISIBLE_ROWS).min(n);
    let mut y = LIST_Y;
    for i in first..last {
        let idx = i as usize;
        let enabled = idx < MAPS.len() && CHAPTER_ROOM[idx] >= 0;
        let state = if !enabled {
            RowState::Disabled
        } else if i == sel {
            RowState::Armed
        } else {
            RowState::Normal
        };
        draw_list_row(font, LIST_X, y, CHAPTERS[idx], state);
        y += ROW_H;
    }
    draw_scroll_bar(first, VISIBLE_ROWS, n);
}

/// Row labels for the settings list, shared with the in-game pause menu so the
/// two cannot drift apart. The pause version shows exactly these rows: the
/// Debug row that follows them here is already a page of its own there.
pub const OPT_LABELS: [&str; 7] = [
    "Screen X",
    "Screen Y",
    "Music",
    "SFX",
    "Move dead zone",
    "Look dead zone",
    "Brightness",
];
pub const N_OPTIONS: i32 = 8; // 7 adjustable values + Debug

/// What a chapter's sub-map list calls its rows. Players are shown "Part 2" rather than the
/// map's file name, which no released version of the game shows (the PC's own chapter list
/// starts each chapter at its first map and names nothing inside it). The longest lists
/// (On A Rail, Surface Tension) have ten maps.
pub const PARTS: [&str; 10] = [
    "Part 1", "Part 2", "Part 3", "Part 4", "Part 5", "Part 6", "Part 7", "Part 8", "Part 9",
    "Part 10",
];

/// Name of row `row` of a chapter's sub-map list.
pub fn part_name(row: usize) -> &'static str {
    PARTS.get(row).copied().unwrap_or("")
}

/// The chapter row a room belongs to, `HAZARD_CHAPTER` for the Hazard Course: what a save
/// slot says it holds.
#[cfg(not(feature = "semantic-input"))]
#[optimize(size)]
pub fn chapter_of_room(room: usize) -> usize {
    let rank = play_rank(room);
    let mut chapter = 0;
    while chapter < HAZARD_CHAPTER && chapter_rooms(chapter).1 <= rank {
        chapter += 1;
    }
    chapter
}

/// Title shown above a chapter's sub-map list.
pub fn chapter_title(chapter: usize) -> &'static str {
    if chapter >= HAZARD_CHAPTER {
        "Hazard course"
    } else {
        CHAPTERS[chapter]
    }
}

/// The maps inside one chapter, as parts. Row 0 is the chapter's authored entry
/// point and says so; the rest exist to drop straight into a later section.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_map_menu"]
fn draw_map_menu(font: &FontAtlas, help: &FontAtlas, chapter: usize, sel: i32) {
    let (start, end) = chapter_rooms(chapter);
    let n = (end - start) as i32;
    let max_first = (n - VISIBLE_ROWS).max(0);
    let first = (sel - VISIBLE_ROWS / 2).clamp(0, max_first);
    let last = (first + VISIBLE_ROWS).min(n);
    let mut y = LIST_Y;
    for i in first..last {
        let name = part_name(i as usize);
        let armed = i == sel;
        draw_list_row(
            font,
            LIST_X,
            y,
            name,
            if armed {
                RowState::Armed
            } else {
                RowState::Normal
            },
        );
        if i == 0 {
            let x = LIST_X + prop_width(name) + 8;
            help.draw_text(x, y + 4, ovl!("chapter start"), HINT);
        }
        y += ROW_H;
    }
    draw_scroll_bar(first, VISIBLE_ROWS, n);
}

/// Session-only cheat toggles, shared with the in-game pause menu.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_debug_menu"]
fn draw_debug_menu(font: &FontAtlas, help: &FontAtlas, sel: usize) {
    let labels = crate::settings::DEBUG_LABELS;
    let x_label = 40i16;
    let count = labels.len() as i32 + 2;
    let first = (sel as i32 - VISIBLE_ROWS / 2).clamp(0, (count - VISIBLE_ROWS).max(0));
    let last = (first + VISIBLE_ROWS).min(count);
    let mut y = LIST_Y;
    for i in first as usize..last as usize {
        let is_sel = i == sel;
        let label = if i < labels.len() {
            labels[i]
        } else if i == labels.len() {
            ovl!("Segment select")
        } else {
            ovl!("Back")
        };
        // The rows of every other list: no filled bar, the armed row lit.
        let state = if is_sel {
            RowState::Armed
        } else {
            RowState::Normal
        };
        draw_list_row(font, x_label, y, label, state);
        if i < labels.len() {
            let on = crate::settings::debug_on(1 << i);
            draw_prop(
                font,
                x_label + 152,
                y,
                if on { ovl!("On") } else { ovl!("Off") },
                if !on {
                    DIM
                } else if is_sel {
                    ITEM_ARMED
                } else {
                    ROW_IDLE
                },
            );
        }
        y += ROW_H;
    }
    draw_scroll_bar(first, VISIBLE_ROWS, count);
    draw_prompt(
        help,
        const { centred(SELECT_HINT) },
        214,
        ovl!(SELECT_HINT),
        DIM,
    );
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_segment_menu"]
fn draw_segment_menu(font: &FontAtlas, selection: &psx_segments::Selection) {
    let visible = selection.visible_range(VISIBLE_ROWS as usize);
    let mut y = LIST_Y;
    for row in visible.clone() {
        let segment = crate::segments::descriptor(row).unwrap();
        draw_list_row(
            font,
            LIST_X,
            y,
            segment.name,
            if selection.selected() == Some(row) {
                RowState::Armed
            } else {
                RowState::Normal
            },
        );
        y += ROW_H;
    }
    draw_scroll_bar(visible.start as i32, VISIBLE_ROWS, PLAY_ORDER.len() as i32);
    hltext::draw_centered_scaled(214, ovl!("Diagnostic reset"), hltext::SMALL_Q8, HINT);
    hltext::draw_centered_scaled(
        226,
        ovl!("Earned state not verified"),
        hltext::SMALL_Q8,
        DIM,
    );
}

/// 8-segment volume bar; filled segments up to `v` are lit, the rest dim.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_vol_bar"]
fn draw_vol_bar(x: i16, y: i16, v: i32, bright: bool) {
    let lit = if bright { ITEM_SEL } else { ITEM };
    for i in 0..8i16 {
        let sx = x + i * 13;
        let (r, g, b) = if (i as i32) < v { lit } else { (56, 56, 56) };
        driver::quad_flat(
            [
                (sx, y + 2),
                (sx + 10, y + 2),
                (sx, y + 15),
                (sx + 10, y + 15),
            ],
            r,
            g,
            b,
        );
    }
}

/// A `psx-display` label as the menus print it. The SDK builds labels in
/// capitals with British spelling (`CENTRE`, `BRIGHTER 3`); the rest of the
/// game's text is sentence case in US English, so this gives `Center`,
/// `Brighter 3`. `buf` holds the result.
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_label_text"]
fn label_text<'a>(
    label: &psx_display::Label,
    buf: &'a mut [u8; psx_display::Label::CAPACITY],
) -> &'a str {
    let bytes = label.as_bytes();
    let n = bytes.len().min(buf.len());
    let mut i = 0;
    while i < n {
        let b = bytes[i];
        buf[i] = if i > 0 && b.is_ascii_uppercase() {
            b + 32
        } else {
            b
        };
        i += 1;
    }
    if &buf[..n] == b"Centre" {
        buf[4] = b'e';
        buf[5] = b'r';
    }
    // SAFETY: `Label` only ever holds ASCII words and digits, and changing the
    // case of ASCII letters keeps them ASCII.
    unsafe { core::str::from_utf8_unchecked(&buf[..n]) }
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_options_menu"]
fn draw_options_menu(font: &FontAtlas, help: &FontAtlas, sel: usize) {
    // Two columns on the list's own grid: label at LIST_X, control at the far
    // side of the panel. The old layout began at y=60, which put the first row
    // across the wordmark, and marked the armed row with a filled bar.
    let x_label = LIST_X;
    let x_val = 176i16;
    const VISIBLE: usize = 5;
    let first = sel
        .saturating_sub(VISIBLE / 2)
        .min(N_OPTIONS as usize - VISIBLE);
    let last = (first + VISIBLE).min(N_OPTIONS as usize);
    let mut y = LIST_Y - 6;
    for i in first..last {
        let is_sel = i == sel;
        let state = if is_sel {
            RowState::Armed
        } else {
            RowState::Normal
        };
        let label = if i < OPT_LABELS.len() {
            OPT_LABELS[i]
        } else {
            "Debug"
        };
        draw_list_row(font, x_label, y, label, state);
        let col = if is_sel { ITEM_ARMED } else { ROW_IDLE };
        if (2..4).contains(&i) {
            draw_vol_bar(x_val, y, crate::settings::value(i), is_sel);
        } else if i < OPT_LABELS.len() {
            // Screen X/Y, stick deadzone and brightness are all "< value >"
            // rows. The picture rows say it in words (`LEFT 4`, `BRIGHTER 3`),
            // which are wider than a number, so their arrows sit further out.
            let mut buf = [0u8; psx_display::Label::CAPACITY];
            let label = crate::settings::option_label(i);
            let value = match &label {
                Some(label) => label_text(label, &mut buf),
                None => i32_dec(&mut buf, crate::settings::value(i)),
            };
            // The value centred between its arrows, words and numbers alike.
            let x_close = x_val + 100;
            draw_prompt(font, x_val - 4, y, pad!(MENU_LEFT), col);
            draw_prop(
                font,
                (x_val + 4 + x_close) / 2 - prop_width(value) / 2,
                y,
                value,
                col,
            );
            draw_prompt(font, x_close, y, pad!(MENU_RIGHT), col);
        }
        y += ROW_H;
    }
    draw_scroll_bar(first as i32, VISIBLE as i32, N_OPTIONS);
    draw_prompt(help, LIST_X, HINT_Y + 6, ovl!(ADJUST_HINT), HINT);
}

/// Rows visible in the credits window. The lines are set in the small face, so
/// the same panel holds more of them than a chapter list.
const CREDIT_ROWS: i32 = 9;
const CREDIT_ROW_H: i16 = 12;

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_credits_menu"]
fn draw_credits_menu(help: &FontAtlas, first: i32) {
    let n = CREDIT_LINES.len() as i32;
    let first = first.clamp(0, (n - CREDIT_ROWS).max(0));
    let last = (first + CREDIT_ROWS).min(n);
    let mut y = LIST_Y - 4;
    for i in first..last {
        let (text, color) = CREDIT_LINES[i as usize];
        let x = 160 - (help.text_width(text) as i16 / 2);
        help.draw_text(x, y, text, color);
        y += CREDIT_ROW_H;
    }
    draw_scroll_bar(first, CREDIT_ROWS, n);
    let (x, hint) = if n > CREDIT_ROWS {
        (const { centred(SCROLL_HINT) }, ovl!(SCROLL_HINT))
    } else {
        (const { centred(BACK_HINT) }, ovl!(BACK_HINT))
    };
    draw_prompt(help, x, HINT_Y + 6, hint, HINT);
}

// The Controls screen: the tiles of an action's bindings, then the action. A stick tile is the
// stick tilted (Move, Look); the click of a stick is a button of its own (the flashlight).
const CONTROL_LEFT: [(&str, &str); 6] = [
    (pad!(MOVE), "Move"),
    (
        concat!(
            pad!(MOVE_UP),
            pad!(MOVE_DOWN),
            pad!(MOVE_LEFT),
            pad!(MOVE_RIGHT)
        ),
        "Move",
    ),
    (pad!(LOOK), "Look"),
    (pad!(ATTACK), "Primary fire"),
    (pad!(ATTACK2), "Secondary fire"),
    (
        concat!(pad!(PREV_WEAPON), pad!(NEXT_WEAPON)),
        "Change weapon",
    ),
];
const CONTROL_RIGHT: [(&str, &str); 6] = [
    (pad!(JUMP), "Jump"),
    (pad!(DUCK), "Crouch"),
    (pad!(USE), "Use"),
    (pad!(RELOAD), "Reload"),
    (pad!(FLASHLIGHT), "Flashlight"),
    (concat!(pad!(PAUSE), pad!(PAUSE_ALT)), "Pause"),
];
/// Where each column's action names start; the tiles end two pixels of air and four before it.
const CONTROL_LEFT_X: i16 = 70;
const CONTROL_RIGHT_X: i16 = 228;
const _: () = {
    // The widest row of each column stays inside the screen's safe edge and clear of its neighbour.
    assert!(CONTROL_LEFT_X - 4 - 4 * pad_prompt::ADVANCE >= 8);
    assert!(CONTROL_LEFT_X + 14 * 8 <= CONTROL_RIGHT_X - 4 - 2 * pad_prompt::ADVANCE - 8);
    assert!(CONTROL_RIGHT_X + 10 * 8 <= 312);
    let mut i = 0;
    while i < 6 {
        assert!(pad_prompt::all_shown(CONTROL_LEFT[i].0) && CONTROL_LEFT[i].0.len() <= 4);
        assert!(pad_prompt::all_shown(CONTROL_RIGHT[i].0) && CONTROL_RIGHT[i].0.len() <= 2);
        assert!(CONTROL_LEFT[i].1.len() <= 14 && CONTROL_RIGHT[i].1.len() <= 10);
        i += 1;
    }
};

/// The two tables as the screen draws them, out of resident memory (`ovl!`); the consts above
/// stay the source the layout checks read.
macro_rules! ovl_controls {
    ($table:ident) => {
        [
            (ovl!($table[0].0), ovl!($table[0].1)),
            (ovl!($table[1].0), ovl!($table[1].1)),
            (ovl!($table[2].0), ovl!($table[2].1)),
            (ovl!($table[3].0), ovl!($table[3].1)),
            (ovl!($table[4].0), ovl!($table[4].1)),
            (ovl!($table[5].0), ovl!($table[5].1)),
        ]
    };
}
#[link_section = ".rodata.overlay.1.menu_controls_left"]
static CONTROL_LEFT_TEXT: [(&str, &str); 6] = ovl_controls!(CONTROL_LEFT);
#[link_section = ".rodata.overlay.1.menu_controls_right"]
static CONTROL_RIGHT_TEXT: [(&str, &str); 6] = ovl_controls!(CONTROL_RIGHT);

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_control_column"]
fn draw_control_column(font: &FontAtlas, rows: &[(&str, &str)], label_x: i16) {
    // Six rows below the screen title, on a tighter pitch than a list so the
    // last one clears the hint line.
    const CONTROL_ROW_H: i16 = 18;
    let mut y = LIST_Y - 4;
    let mut i = 0usize;
    while i < rows.len() {
        // Every byte of the first string is a tile.
        let tiles_x = label_x - 4 - rows[i].0.len() as i16 * pad_prompt::ADVANCE;
        draw_prompt(font, tiles_x, y, rows[i].0, WHITE);
        draw_prop(font, label_x, y, rows[i].1, WHITE);
        y += CONTROL_ROW_H;
        i += 1;
    }
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_draw_controls_menu"]
fn draw_controls_menu(font: &FontAtlas, help: &FontAtlas) {
    draw_control_column(font, &CONTROL_LEFT_TEXT, CONTROL_LEFT_X);
    draw_control_column(font, &CONTROL_RIGHT_TEXT, CONTROL_RIGHT_X);
    // No Back row: this screen has no other choice to make, so the button that
    // already leaves it is the whole interaction. Same for Credits.
    draw_prompt(
        help,
        const { centred(BACK_HINT) },
        HINT_Y + 6,
        ovl!(BACK_HINT),
        HINT,
    );
}

/// The campaign end card: white-in from the c5a1 fade, the wordmark, THE END,
/// and the credit lines. Waits for a button, then returns (to the main menu).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_ending"]
pub fn ending(fb: &mut DoubleBuffer, assets: &[u8]) {
    let font = FontAtlas::upload(&BASIC_8X16, FONT_TPAGE, FONT_CLUT);
    let (logo, lw, lh) = upload_tex(split_menu(assets)[SECTION_LOGO], LOGO_VRAM_X);
    let mut prev_any = true; // swallow the button that ended the fade
    let mut frame = 0u32;
    loop {
        driver::with(|gpu| fb.clear(gpu, (0, 0, 0)));
        draw_logo(logo, lw, lh);
        // Title, eight credit lines one pixel apart and the prompt all fit
        // under the logo inside the 240-line frame: the credits end at 215
        // and the prompt sits below them at 221..237.
        draw_centered(&font, 60, ovl!("THE END"), ITEM_SEL);
        let mut y = 80i16;
        let mut i = 0usize;
        while i < CREDIT_LINES.len() {
            hltext::draw_centered_scaled(y, CREDIT_LINES[i].0, hltext::SMALL_Q8, CREDIT_LINES[i].1);
            y += hltext::line_height_scaled(hltext::SMALL_Q8) - 1;
            i += 1;
        }
        if frame > 40 && (frame / 16) & 1 == 0 {
            draw_centered(&font, 221, ovl!("Press any button"), DIM);
        }
        driver::with(|gpu| gpu.wait_idle());
        driver::with(|gpu| psx_goldsrc::present::title_flip(fb, gpu));
        let pad = pads::poll(Port::One);
        let any = pad.buttons.bits() != 0;
        if any && !prev_any && frame > 40 {
            unsafe { crate::sfx::play(crate::sfx::BUTTON) };
            return;
        }
        prev_any = any;
        frame += 1;
    }
}

/// Run the menu until the player confirms a launch; returns its room id.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_run"]
pub fn run(fb: &mut DoubleBuffer, assets: &[u8]) -> usize {
    let font = FontAtlas::upload(&BASIC_8X16, FONT_TPAGE, FONT_CLUT);
    let help_font = FontAtlas::upload(&SPLEEN_5X8, HELP_TPAGE, HELP_CLUT);
    upload_glow_atlas();
    let sections = split_menu(assets);
    upload_tex(sections[SECTION_PAD], PAD_VRAM_X);
    let (logo, lw, lh) = upload_tex(sections[SECTION_LOGO], LOGO_VRAM_X);
    let (bg, _, _) = upload_tex8(sections[SECTION_BG], BG_VRAM_X);
    let shell = Shell { bg, logo, lw, lh };
    let mut title_phase = 0i32;
    let mut title_frame = u16::MAX;
    let mut title_anim = (
        TextureMaterial::new(0, 0),
        TextureMaterial::new(0, 0),
        0u16,
        0u16,
    );
    let mut screen = MenuScreen::Main;
    let mut main_sel = 0i32;
    let mut load_failed = false;
    let mut chapter_sel = 0i32;
    let mut options_sel = 0i32;
    let mut debug_sel = 0i32;
    let mut segment_selection = psx_segments::Selection::new(PLAY_ORDER.len());
    let mut credits_first = 0i32;
    // Chapter row whose sub-map list is open, and the row inside it.
    let mut map_chapter = 0usize;
    let mut map_sel = 0i32;
    let mut pad = PadTracker::new();
    pad.update(menu_buttons());
    pad.prime(); // swallow buttons (or stick) still held at menu entry until re-pressed

    // The setup above ran under the loading widget; the first frame replaces it.
    crate::end_loading();
    loop {
        if let Some(room) = crate::segments::poll_control() {
            loading_plate(fb, &font);
            // SAFETY: single-threaded guest.
            unsafe { MENU_STATE = [0; 2] };
            return room;
        }
        // The backdrop first: the GPU spends most of a title frame filling it, and the
        // pad exchange, the menu logic and the film upload below run while it does. In
        // the frame order they followed it, they waited for it, and the frame kept only
        // 55,500 of its 571,238 cycles to spare (696663c). Nothing above it depends on
        // this frame's input; a return below leaves it in the hidden buffer, which the
        // next frame anyone shows is drawn over.
        driver::with(|gpu| fb.clear(gpu, (0, 0, 0)));
        draw_bg(shell.bg);
        let row = match screen {
            MenuScreen::Main => main_sel,
            MenuScreen::Chapters => chapter_sel,
            MenuScreen::Maps => map_sel,
            MenuScreen::Options => options_sel,
            MenuScreen::Debug => debug_sel,
            _ => 0,
        };
        // SAFETY: single-threaded guest; only the menu writes this state.
        unsafe { MENU_STATE = [screen as u8 + 1, row as u8] };
        let input = poll_menu_edges(&mut pad);
        if input.up || input.down {
            play_menu_move();
        }
        match screen {
            MenuScreen::Main => {
                // A failed Load game is answered on its row until anything else is pressed.
                if input.up || input.down || input.left || input.right || input.back {
                    load_failed = false;
                }
                wrap_move(&mut main_sel, MAIN_ITEMS.len() as i32, input);
                if main_sel == 0 && (input.left || input.right) {
                    crate::settings::step_skill(if input.right { 1 } else { -1 });
                    play_menu_move();
                }
                if input.ok {
                    play_menu_accept();
                    match main_sel {
                        0 => {
                            crate::reset_weaponboxes_for_new_game();
                            // No screen of our own here: play() overlays its
                            // loading strip on this very frame a moment later.
                            loading_plate(fb, &font);
                            // SAFETY: single-threaded guest.
                            unsafe { MENU_STATE = [0; 2] };
                            return CHAPTER_ROOM[0] as usize;
                        }
                        1 => {
                            map_chapter = HAZARD_CHAPTER;
                            map_sel = 0;
                            screen = MenuScreen::Maps;
                        }
                        2 => screen = MenuScreen::Options,
                        // Load game: the room comes from the card, and the
                        // restore is applied by play() after its normal setup.
                        3 => match crate::load_saved_room() {
                            Some(room) => {
                                loading_plate(fb, &font);
                                // SAFETY: single-threaded guest.
                                unsafe { MENU_STATE = [0; 2] };
                                return room;
                            }
                            None => load_failed = true,
                        },
                        4 => screen = MenuScreen::Chapters,
                        5 => screen = MenuScreen::Controls,
                        _ => screen = MenuScreen::Credits,
                    }
                }
            }
            MenuScreen::Chapters => {
                wrap_move(&mut chapter_sel, CHAPTERS.len() as i32, input);
                if input.back {
                    play_menu_accept();
                    screen = MenuScreen::Main;
                } else if input.ok {
                    let idx = chapter_sel as usize;
                    if CHAPTER_ROOM[idx] >= 0 && (CHAPTER_ROOM[idx] as usize) < MAPS.len() {
                        play_menu_accept();
                        map_chapter = idx;
                        map_sel = 0;
                        screen = MenuScreen::Maps;
                    }
                }
            }
            // Sub-map list: the chapter's own first map is the normal entry
            // point, every later one is a direct spawn for testing a section
            // without replaying the chapter up to it.
            MenuScreen::Maps => {
                let (start, end) = chapter_rooms(map_chapter);
                wrap_move(&mut map_sel, (end - start) as i32, input);
                if input.back {
                    play_menu_accept();
                    screen = if map_chapter >= HAZARD_CHAPTER {
                        MenuScreen::Main
                    } else {
                        MenuScreen::Chapters
                    };
                } else if input.ok {
                    let room = PLAY_ORDER[start + map_sel as usize] as usize;
                    if room < MAPS.len() {
                        play_menu_accept();
                        loading_plate(fb, &font);
                        // SAFETY: single-threaded guest.
                        unsafe { MENU_STATE = [0; 2] };
                        return room;
                    }
                }
            }
            MenuScreen::Options => {
                wrap_move(&mut options_sel, N_OPTIONS, input);
                let idx = options_sel as usize;
                if idx < OPT_LABELS.len() && (input.left || input.right) {
                    let step = if idx < 2 {
                        2 // screen +-2 px
                    } else if idx == 4 || idx == 5 {
                        4 // radial deadzone axis units
                    } else {
                        1 // volume, brightness level
                    };
                    crate::settings::adjust(idx, if input.right { step } else { -step });
                    play_menu_move(); // restrained live feedback for each adjustment
                }

                if input.ok && idx == OPT_LABELS.len() {
                    play_menu_accept();
                    debug_sel = 0;
                    screen = MenuScreen::Debug;
                } else if input.back {
                    play_menu_accept();
                    screen = MenuScreen::Main;
                    crate::settings::persist_if_changed();
                }
            }
            MenuScreen::Debug => {
                let rows = crate::settings::DEBUG_LABELS.len() as i32;
                wrap_move(&mut debug_sel, rows + 2, input);
                if input.ok && debug_sel < rows {
                    play_menu_move();
                    crate::settings::debug_toggle(debug_sel as usize);
                } else if input.ok && debug_sel == rows {
                    play_menu_accept();
                    screen = MenuScreen::Segments;
                } else if input.back || input.ok {
                    play_menu_accept();
                    screen = MenuScreen::Options;
                }
            }
            MenuScreen::Segments => {
                if input.up {
                    segment_selection.previous();
                }
                if input.down {
                    segment_selection.next();
                }
                if input.back {
                    play_menu_accept();
                    screen = MenuScreen::Debug;
                } else if input.ok {
                    if let Some(row) = segment_selection.selected() {
                        if let Ok(room) = crate::segments::diagnostic_room(row) {
                            play_menu_accept();
                            loading_plate(fb, &font);
                            // SAFETY: single-threaded guest.
                            unsafe { MENU_STATE = [0; 2] };
                            return room;
                        }
                    }
                }
            }
            MenuScreen::Controls => {
                if input.back || input.ok {
                    play_menu_accept();
                    screen = MenuScreen::Main;
                }
            }
            MenuScreen::Credits => {
                let overflow = (CREDIT_LINES.len() as i32 - CREDIT_ROWS).max(0);
                if input.down {
                    credits_first = (credits_first + 1).min(overflow);
                    play_menu_move();
                }
                if input.up {
                    credits_first = (credits_first - 1).max(0);
                    play_menu_move();
                }
                if input.back || input.ok {
                    play_menu_accept();
                    screen = MenuScreen::Main;
                }
            }
        }

        update_logo_anim(
            sections[SECTION_LOGO_ANIM],
            title_phase,
            &mut title_frame,
            &mut title_anim,
        );
        match screen {
            MenuScreen::Main => {
                draw_shell(&font, &shell, title_anim, "");
                draw_main_menu(
                    &font,
                    &help_font,
                    main_sel as usize,
                    title_phase as u32,
                    load_failed,
                );
            }
            MenuScreen::Chapters => {
                draw_shell(&font, &shell, title_anim, ovl!("Chapter select"));
                draw_chapter_menu(&font, chapter_sel);
            }
            MenuScreen::Maps => {
                draw_shell(&font, &shell, title_anim, chapter_title(map_chapter));
                draw_map_menu(&font, &help_font, map_chapter, map_sel);
            }
            MenuScreen::Options => {
                draw_shell(&font, &shell, title_anim, "Configuration");
                draw_options_menu(&font, &help_font, options_sel as usize);
            }
            MenuScreen::Debug => {
                draw_shell(&font, &shell, title_anim, "Debug");
                draw_debug_menu(&font, &help_font, debug_sel as usize);
            }
            MenuScreen::Segments => {
                draw_shell(&font, &shell, title_anim, ovl!("Segment select"));
                draw_segment_menu(&font, &segment_selection);
            }
            MenuScreen::Controls => {
                draw_shell(&font, &shell, title_anim, ovl!("Controls"));
                draw_controls_menu(&font, &help_font);
            }
            MenuScreen::Credits => {
                draw_shell(&font, &shell, title_anim, ovl!("Credits"));
                draw_credits_menu(&help_font, credits_first);
            }
        }
        title_phase = title_phase.wrapping_add(1);

        driver::with(|gpu| gpu.wait_idle());
        driver::with(|gpu| psx_goldsrc::present::title_flip(fb, gpu));
    }
}

/// "Loading" on its black plate beside the spinner's square, over the menu's last frame in
/// both buffers, the moment a choice starts a map load: no frame is presented for it, so the
/// load does not wait. The load overlay draws the same word on the same plate once it is in
/// (main.rs `loading_word_idle`), so it is there from the first frame of every map load.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.menu_loading_plate"]
fn loading_plate(fb: &DoubleBuffer, font: &FontAtlas) {
    let back = fb.draw_origin().1 as u32;
    let mut y0 = fb.display_origin().1 as u32;
    loop {
        // GP0(E3h..E5h): this buffer's draw area and offset.
        psx_loading::Sink::packet(
            &mut psx_loading::Gp0,
            &[
                0xE300_0000 | y0 << 10,
                0xE400_0000 | (y0 + 239) << 10 | 319,
                0xE500_0000 | y0 << 11,
            ],
        );
        driver::quad_flat([(218, 204), (308, 204), (218, 228), (308, 228)], 0, 0, 0);
        // The title font's texel is full white and the GPU doubles a tint of 128: this shows
        // as the pause menu's amber (255, 170, 0).
        draw_prop(font, 226, 209, "Loading", (128, 85, 0));
        if y0 == back {
            break;
        }
        y0 = back;
    }
}

pub fn room_for_map_name(name: &str) -> Option<usize> {
    let mut i = 0usize;
    while i < MAPS.len() {
        if MAPS[i].as_bytes() == name.as_bytes() {
            return Some(i);
        }
        i += 1;
    }
    None
}
