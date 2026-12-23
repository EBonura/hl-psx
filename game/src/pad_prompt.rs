//! Controller prompts: the one place that says which physical button or stick an action is on.
//! The pictures are the SDK's own (`psx_font::buttons` and `sticks`); nothing else in the game
//! draws or spells a button.
//!
//! Menu text: a byte in `hl_format::pad` stands for a tile of the sheet the cook bakes from the
//! same modules into the streamed menu chunk (two sticks, then the sixteen buttons in
//! `psx_pad::button` order). `pad!` gives the byte of an action as a string literal, for
//! `concat!`; the asserts below hold each literal to the binding the game reads, so a changed
//! binding cannot leave a stale picture behind.
//!
//! Hazard Course messages: the cook writes an action as two characters
//! (`hl_format::pad::ACTION_CELLS`) and `CELLS` below is what those two cells of the gameplay
//! text atlas hold in a Hazard Course room: the ink tile of the action's binding.

pub use psx_font::{buttons, sticks};

use buttons::{Button, Style};
use hl_format::pad::{Action, ACTIONS, BUTTON_FIRST, CELL_H, STICK_FIRST, TILE as PAD_TILE};
use psx_pad::button;
use sticks::Stick;

// The bindings. main.rs reads the pad through these, the menu through the MENU_ ones.
pub const ATTACK: u16 = button::R2;
pub const ATTACK2: u16 = button::L2;
pub const JUMP: u16 = button::CROSS;
pub const DUCK: u16 = button::TRIANGLE;
pub const USE: u16 = button::SQUARE;
pub const RELOAD: u16 = button::CIRCLE;
pub const NEXT_WEAPON: u16 = button::R1;
pub const PREV_WEAPON: u16 = button::L1;
pub const FLASHLIGHT: u16 = button::L3;
pub const PAUSE: u16 = button::START;
pub const PAUSE_ALT: u16 = button::SELECT;
pub const MOVE_UP: u16 = button::UP;
pub const MOVE_DOWN: u16 = button::DOWN;
pub const MOVE_LEFT: u16 = button::LEFT;
pub const MOVE_RIGHT: u16 = button::RIGHT;
pub const MENU_OK: u16 = button::CROSS;
pub const MENU_OK_ALT: u16 = button::START;
pub const MENU_BACK: u16 = button::CIRCLE;
pub const MENU_BACK_ALT: u16 = button::SELECT;
pub const MENU_UP: u16 = button::UP;
pub const MENU_DOWN: u16 = button::DOWN;
pub const MENU_LEFT: u16 = button::LEFT;
pub const MENU_RIGHT: u16 = button::RIGHT;
/// The sticks (main.rs `live_semantic_sample`: the left one walks, the right one turns and looks).
/// Tilting, not clicking: the click of the left stick is `FLASHLIGHT`, a button.
pub const MOVE: Stick = Stick::Left;
pub const LOOK: Stick = Stick::Right;

/// The first prompt byte of a button: below every printable character.
pub const FIRST: u8 = BUTTON_FIRST;

/// The prompt byte of a single button.
pub const fn glyph(mask: u16) -> u8 {
    assert!(mask.is_power_of_two());
    FIRST + mask.trailing_zeros() as u8
}

/// The prompt byte of a stick.
pub const fn stick_glyph(stick: Stick) -> u8 {
    STICK_FIRST + stick as u8
}

/// The pad bit a prompt byte shows, if it is a button's.
#[inline(always)]
#[cfg(test)]
pub const fn tile_of(byte: u8) -> Option<usize> {
    let i = byte.wrapping_sub(FIRST);
    if i < 16 {
        Some(i as usize)
    } else {
        None
    }
}

/// The prompt byte of an action, as a literal for `concat!`.
macro_rules! pad {
    (MOVE) => {
        "\x0e"
    };
    (LOOK) => {
        "\x0f"
    };
    (PAUSE_ALT) => {
        "\x10"
    };
    (FLASHLIGHT) => {
        "\x11"
    };
    (PAUSE) => {
        "\x13"
    };
    (MOVE_UP) => {
        "\x14"
    };
    (MOVE_RIGHT) => {
        "\x15"
    };
    (MOVE_DOWN) => {
        "\x16"
    };
    (MOVE_LEFT) => {
        "\x17"
    };
    (MENU_UP) => {
        "\x14"
    };
    (MENU_RIGHT) => {
        "\x15"
    };
    (MENU_DOWN) => {
        "\x16"
    };
    (MENU_LEFT) => {
        "\x17"
    };
    (ATTACK2) => {
        "\x18"
    };
    (ATTACK) => {
        "\x19"
    };
    (PREV_WEAPON) => {
        "\x1a"
    };
    (NEXT_WEAPON) => {
        "\x1b"
    };
    (DUCK) => {
        "\x1c"
    };
    (RELOAD) => {
        "\x1d"
    };
    (MENU_BACK) => {
        "\x1d"
    };
    (JUMP) => {
        "\x1e"
    };
    (MENU_OK) => {
        "\x1e"
    };
    (USE) => {
        "\x1f"
    };
}
#[cfg(target_arch = "mips")]
pub(crate) use pad;

macro_rules! held_to_binding {
    ($($name:ident)*) => {
        $(const _: () = assert!(pad!($name).as_bytes()[0] == glyph($name));)*
        /// Every button's `pad!` literal with the binding it stands for.
        #[cfg(test)]
        pub const LITERALS: &[(u8, u16)] = &[$((pad!($name).as_bytes()[0], $name)),*];
    };
}
held_to_binding!(
    PAUSE_ALT FLASHLIGHT PAUSE MOVE_UP MOVE_RIGHT MOVE_DOWN MOVE_LEFT MENU_UP MENU_RIGHT MENU_DOWN
    MENU_LEFT ATTACK2 ATTACK PREV_WEAPON NEXT_WEAPON DUCK RELOAD MENU_BACK JUMP MENU_OK USE
);
const _: () = assert!(pad!(MOVE).as_bytes()[0] == stick_glyph(MOVE));
const _: () = assert!(pad!(LOOK).as_bytes()[0] == stick_glyph(LOOK));
/// Every stick's `pad!` literal with the binding it stands for.
#[cfg(test)]
pub const STICK_LITERALS: &[(u8, Stick)] = &[
    (pad!(MOVE).as_bytes()[0], MOVE),
    (pad!(LOOK).as_bytes()[0], LOOK),
];

/// Native tile size on screen and in the sheet, in pixels.
pub const TILE: usize = PAD_TILE;
/// Screen pixels a tile takes in a line of text: itself and two of air.
pub const ADVANCE: i16 = TILE as i16 + 2;

/// The sheet slot a prompt byte draws, if it is a prompt byte.
pub use hl_format::pad::slot_of;

/// Whether every byte of `text` below the space is a prompt byte. Asserted on the menu's lines
/// at compile time.
pub const fn all_shown(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] < b' ' && slot_of(bytes[i]).is_none() {
            return false;
        }
        i += 1;
    }
    true
}

/// Screen width of a prompt line in a fixed cell font of `advance` pixels.
pub const fn width(text: &str, advance: i16) -> i16 {
    let bytes = text.as_bytes();
    let (mut i, mut w) = (0, 0);
    while i < bytes.len() {
        w += if bytes[i] < b' ' { ADVANCE } else { advance };
        i += 1;
    }
    w
}

/// The button a prompt byte shows.
#[cfg(test)]
pub const fn button_of(byte: u8) -> Option<Button> {
    match tile_of(byte) {
        Some(i) => Some(buttons::ALL[i]),
        None => None,
    }
}

/// What an action is on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Bound {
    Button(u16),
    Stick(Stick),
}

/// The binding of each action a Hazard Course message can name.
pub const fn bound(action: Action) -> Bound {
    match action {
        Action::Use => Bound::Button(USE),
        Action::Jump => Bound::Button(JUMP),
        Action::Duck => Bound::Button(DUCK),
        Action::Reload => Bound::Button(RELOAD),
        Action::Attack => Bound::Button(ATTACK),
        Action::Attack2 => Bound::Button(ATTACK2),
        Action::Flashlight => Bound::Button(FLASHLIGHT),
        Action::Forward => Bound::Button(MOVE_UP),
        Action::Back => Bound::Button(MOVE_DOWN),
        Action::MoveLeft => Bound::Button(MOVE_LEFT),
        Action::MoveRight => Bound::Button(MOVE_RIGHT),
        Action::MoveStick => Bound::Stick(MOVE),
        Action::LookStick => Bound::Stick(LOOK),
    }
}

/// The SDK's ink tile of a binding.
pub const fn ink_tile(bound: Bound) -> [[u16; TILE / 4]; TILE] {
    match bound {
        Bound::Button(mask) => match Button::from_mask(mask) {
            Some(button) => button.px12(Style::Ink),
            None => panic!("a prompt shows one button"),
        },
        Bound::Stick(stick) => stick.px12(Style::Ink),
    }
}

/// Rows clear above the tile in its sixteen pixel cell pair, and pixels clear to its left.
pub const CELL_TOP: usize = (CELL_H - TILE) / 2;
const CELL_SHIFT: usize = ((16 - TILE) / 2) * 4;
/// VRAM words of one cell pair: sixteen pixels by sixteen rows.
pub const CELL_WORDS: usize = 4 * CELL_H;

const fn cells() -> [[u16; CELL_WORDS]; ACTIONS] {
    let mut out = [[0u16; CELL_WORDS]; ACTIONS];
    let mut i = 0;
    while i < ACTIONS {
        let tile = ink_tile(bound(hl_format::pad::ALL_ACTIONS[i]));
        let mut y = 0;
        while y < TILE {
            // The tile's three words two pixels (eight bits) to the right, in four.
            let [a, b, c] = tile[y];
            let at = (CELL_TOP + y) * 4;
            out[i][at] = a << CELL_SHIFT;
            out[i][at + 1] = (a >> (16 - CELL_SHIFT)) | (b << CELL_SHIFT);
            out[i][at + 2] = (b >> (16 - CELL_SHIFT)) | (c << CELL_SHIFT);
            out[i][at + 3] = c >> (16 - CELL_SHIFT);
            y += 1;
        }
        i += 1;
    }
    out
}

/// What the two atlas cells of each action hold in a Hazard Course room, baked from the module
/// at compile time. Only a map load uploads it, so it lives in the load overlay.
#[cfg_attr(target_arch = "mips", link_section = ".rodata.overlay.load.pad_cells")]
pub static CELLS: [[u16; CELL_WORDS]; ACTIONS] = cells();

/// The text palette entry the ink tiles use (the module's full coverage), and the font's own.
pub const INK_INDEX: u16 = 15;
