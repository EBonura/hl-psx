//! Controller prompts: the numbers the cook and the game must agree on. The pictures are the
//! SDK's (`psx_font::buttons` and `sticks`); which button an action is on is the game's
//! binding table (`game/src/pad_prompt.rs`). Nothing here names a button.

/// Native tile size, in pixels.
pub const TILE: usize = 12;

/// Menu text: the prompt byte of the left stick; the right stick follows.
pub const STICK_FIRST: u8 = 0x0e;
/// Menu text: the prompt byte of pad bit 0 (`psx_pad::button` order); the other fifteen follow.
pub const BUTTON_FIRST: u8 = 0x10;
/// Tiles on the menu's sheet: the two sticks, then the sixteen buttons, side by side.
pub const SHEET_TILES: usize = 18;
/// The sheet in pixels and in bytes of 4 bit pixels.
pub const SHEET_W: usize = SHEET_TILES * TILE;
pub const SHEET_BYTES: usize = SHEET_W * TILE / 2;
/// The sheet's section of the streamed menu chunk: `u16 w | u16 h | u16 clut[16] | pixels`.
pub const SHEET_TEX_BYTES: usize = 36 + SHEET_BYTES;

/// The sheet slot a menu prompt byte draws, if it is one.
#[inline(always)]
pub const fn slot_of(byte: u8) -> Option<u8> {
    let slot = byte.wrapping_sub(STICK_FIRST);
    if (slot as usize) < SHEET_TILES {
        Some(slot)
    } else {
        None
    }
}

/// The actions a Hazard Course message can name. The cook writes an action as its two
/// characters of [`ACTION_CELLS`]; the game puts the tile of whatever the action is bound to in
/// those two cells of the gameplay text atlas while a Hazard Course room is loaded, so the
/// message draws through the ordinary text path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Action {
    Use,
    Jump,
    Duck,
    Reload,
    Attack,
    Attack2,
    Flashlight,
    Forward,
    Back,
    MoveLeft,
    MoveRight,
    MoveStick,
    LookStick,
}

pub const ACTIONS: usize = 13;

/// Every action, by its number.
pub const ALL_ACTIONS: [Action; ACTIONS] = [
    Action::Use,
    Action::Jump,
    Action::Duck,
    Action::Reload,
    Action::Attack,
    Action::Attack2,
    Action::Flashlight,
    Action::Forward,
    Action::Back,
    Action::MoveLeft,
    Action::MoveRight,
    Action::MoveStick,
    Action::LookStick,
];

/// The gameplay atlas: 8 by 16 cells, twelve a row, from the space.
pub const ATLAS_COLS: usize = 12;
pub const ATLAS_FIRST: u8 = b' ';
pub const CELL_W: usize = 8;
pub const CELL_H: usize = 16;

/// The two characters of each action: thirteen pairs of signs and digits that no Hazard Course
/// message uses (the letters, both cases, stay letters). The cook proves it on every cook: it
/// counts the characters of a Hazard Course string that fall on these cells and refuses the
/// room unless there are none (host/hl-bsp `pad_prompt_text`).
pub const ACTION_CELLS: [[u8; 2]; ACTIONS] = [
    *b"\"#", *b"$%", *b"()", *b"23", *b"45", *b"67", *b"89", *b":;", *b"<=", *b">?", *b"\\]",
    *b"^_", *b"|}",
];

/// Atlas column and row of an action's left cell.
pub const fn action_cell(action: usize) -> (usize, usize) {
    let index = (ACTION_CELLS[action][0] - ATLAS_FIRST) as usize;
    (index % ATLAS_COLS, index / ATLAS_COLS)
}

/// The two characters of an action, as text.
pub const fn action_text(action: Action) -> &'static str {
    match core::str::from_utf8(&ACTION_CELLS[action as usize]) {
        Ok(text) => text,
        Err(_) => panic!("action cells are ASCII"),
    }
}

/// Whether a character belongs to an action's cells: such a character cannot be told from a
/// prompt in a Hazard Course room.
pub const fn is_action_char(byte: u8) -> bool {
    let mut i = 0;
    while i < ACTIONS {
        if byte == ACTION_CELLS[i][0] || byte == ACTION_CELLS[i][1] {
            return true;
        }
        i += 1;
    }
    false
}

// Each pair is two neighbouring cells of one row starting on an even column: sixteen pixels
// starting on a whole word of the 4 bit page, which holds a twelve pixel tile with two clear on
// each side. No cell is used twice.
const _: () = {
    let mut i = 0;
    while i < ACTIONS {
        let [a, b] = ACTION_CELLS[i];
        assert!(b == a + 1 && a > ATLAS_FIRST && b < 127);
        assert!(ALL_ACTIONS[i] as usize == i);
        let (col, _) = action_cell(i);
        assert!(col % 2 == 0 && col + 1 < ATLAS_COLS);
        let mut j = 0;
        while j < i {
            assert!(ACTION_CELLS[j][0] != a);
            j += 1;
        }
        i += 1;
    }
};
