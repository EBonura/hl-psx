//! Optional, aligned speech appendix. Strip it before interpreting the
//! original room's end-relative door seals and sky boxes.
pub const MAGIC: &[u8; 4] = b"HVW1";
pub const EXTRA: [u8; 2] = [96, 99];
pub const COUNT: usize = (talk::FIRST + 2 * talk::SPEAKER) as usize;
/// The table entry after the lines: the suit's words (an `hl_format::hev` block of
/// the words the map stages instead of keeping in SPU RAM), last in the window.
pub const HEV: usize = COUNT;
/// The table entry after the suit's words: the rest of the follow and stay replies'
/// sentence groups (`reply`), in the rooms whose arena holds any.
pub const REPLIES: usize = HEV + 1;
pub const TABLE: usize = ((REPLIES + 1) * 4 + 15) & !15;
// The replies' entry takes table padding: no window grows by it.
const _: () = assert!(TABLE == ((HEV + 1) * 4 + 15) & !15);
/// `slots` of a window that carries no talk lines (only the suit's words).
pub const NO_SLOT: u8 = u8::MAX;
pub const FOOTER: usize = 16;

/// The talk monsters' lines after the disaster (CTalkMonster's groups): a scientist's
/// `SPEAKER` lines from `FIRST`, then Barney's, each group at its offset.
pub mod talk {
    pub const FIRST: u8 = 103;
    pub const SPEAKER: u8 = 19;
    /// TLK_PLHURT1 to 3: the player at half, a quarter and an eighth of full health.
    pub const PLAYER_HURT: u8 = 0;
    /// TLK_WOUND, then TLK_MORTAL.
    pub const WOUND: u8 = 3;
    pub const IDLE: u8 = 5;
    pub const IDLES: u8 = 2;
    pub const QUESTION: u8 = 7;
    pub const QUESTIONS: u8 = 2;
    pub const ANSWER: u8 = 9;
    pub const ANSWERS: u8 = 3;
    pub const STARE: u8 = 12;
    // The lines the sound bank has when it has the room, staged only where it has not.
    /// TLK_STOP (a follower left behind) and TLK_NOSHOOT.
    pub const STOP: u8 = 13;
    pub const SCARED: u8 = 14;
    /// The scientist's SC_HEAL; Barney's BA_KILL in the same place.
    pub const HEAL: u8 = 15;
    pub const KILL: u8 = 15;
    /// Barney's alone: his greeting, and BA_SHOT and BA_MAD to the player who shot him.
    pub const HELLO: u8 = 16;
    pub const SHOT: u8 = 17;
    pub const MAD: u8 = 18;
    /// Absolute ID. Only Barney has SHOT, freeing that scientist-row entry.
    pub const BA_SMELL: u8 = FIRST + SHOT;
}

/// The other members of the groups a talk monster answers +use from (CTalkMonster's
/// TLK_USE and TLK_UNUSE; SENTENCEG_PlayRndSz draws from the whole group). The block
/// at the table's `REPLIES` offset: one count per `group` (speaker * 2 + action:
/// Barney's follow and stay, then the scientist's) padded to `COUNTS`, then a table
/// like the window's own for ids `FIRST..`, then the clips. The group's first line
/// stays where it was (the bank, or the window under its bank id); the others answer
/// to `id(group, n)`.
pub mod reply {
    pub const GROUPS: usize = 4;
    /// Line ids from here are a group's further members, `MOST` to a group.
    pub const FIRST: u8 = 208;
    pub const MOST: u8 = 8;
    pub const COUNTS: usize = 16;
    pub const HEADER: usize = COUNTS + GROUPS * MOST as usize * 4;
    const _: () = assert!(super::COUNT <= FIRST as usize);
    const _: () = assert!(FIRST as usize + GROUPS * MOST as usize <= u8::MAX as usize);

    pub const fn id(group: u8, n: u8) -> u8 {
        FIRST + group * MOST + n
    }
}

#[derive(Clone, Copy)]
pub struct Window<'a> {
    data: &'a [u8],
    pub slots: [u8; 2],
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

impl<'a> Window<'a> {
    /// A radio strip in a room's private VRAM pages. The caller must validate
    /// both coordinates against the active reservation before reading it.
    pub fn radio(self, id: u8) -> Option<(u16, u16)> {
        let v = word(self.data.get(..COUNT * 4)?, id as usize * 4)? as u32;
        if v >> 24 != 0x80 {
            return None;
        }
        Some(((v >> 8) as u16, v as u8 as u16))
    }

    /// How many further members of reply group `group` the room holds.
    pub fn replies(self, group: usize) -> u8 {
        match self.reply_block() {
            Some(at) if group < reply::GROUPS => self.data[at + group],
            _ => 0,
        }
    }

    fn reply_block(self) -> Option<usize> {
        let at = word(self.data.get(..TABLE)?, REPLIES * 4)?;
        if at < TABLE || at & 15 != 0 || self.data.len() < at.checked_add(reply::HEADER)? {
            return None;
        }
        Some(at)
    }

    /// Offsets are relative to the table. Zero keeps a resident sample.
    pub fn clip(self, id: u8) -> Option<&'a [u8]> {
        let at = if id >= reply::FIRST {
            let entry = self.reply_block()? + reply::COUNTS + usize::from(id - reply::FIRST) * 4;
            word(self.data, entry)?
        } else {
            word(self.data.get(..COUNT * 4)?, usize::from(id) * 4)?
        };
        if at < TABLE || at & 15 != 0 {
            return None;
        }
        let clip = self.data.get(at..)?;
        let len = word(clip, 8)?.checked_add(12)?;
        if len < 48 || len & 15 != 0 {
            return None;
        }
        clip.get(..len)
    }

    /// The window holds talk lines (a window can carry only the suit's words).
    pub fn talks(self) -> bool {
        self.slots[0] != NO_SLOT
    }

    /// The suit's staged words: from the table's `HEV` offset to the window's end.
    pub fn hev(self) -> Option<&'a [u8]> {
        let at = word(self.data.get(..TABLE)?, HEV * 4)?;
        if at < TABLE || at & 15 != 0 {
            return None;
        }
        self.data.get(at..)
    }
}

pub fn split(room: &[u8], map: u16) -> Option<(&[u8], Option<Window<'_>>)> {
    if !room.ends_with(MAGIC) {
        return Some((room, None));
    }
    let end = room.len().checked_sub(FOOTER)?;
    let footer = &room[end..];
    let start = word(footer, 0)?;
    let len = word(footer, 4)?;
    if start & 15 != 0
        || start.checked_sub(len)? >= 16
        || u16::from_le_bytes([footer[10], footer[11]]) != map
    {
        return None;
    }
    let window = Window {
        data: room.get(start..end)?,
        slots: [footer[8], footer[9]],
    };
    if window.slots == [NO_SLOT; 2] {
        return Some((room.get(..len)?, Some(window)));
    }
    for slot in window.slots {
        if slot >= EXTRA[0] {
            return None;
        }
        window.clip(slot)?;
    }
    Some((room.get(..len)?, Some(window)))
}
