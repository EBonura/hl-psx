//! Optional, aligned speech appendix. Strip it before interpreting the
//! original room's end-relative door seals and sky boxes.
pub const MAGIC: &[u8; 4] = b"HVW1";
pub const EXTRA: [u8; 2] = [96, 99];
pub const COUNT: usize = 103;
pub const TABLE: usize = (COUNT * 4 + 15) & !15;
pub const FOOTER: usize = 16;

#[derive(Clone, Copy)]
pub struct Window<'a> {
    data: &'a [u8],
    pub slots: [u8; 2],
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

impl<'a> Window<'a> {
    /// Offsets are relative to the table. Zero keeps a resident sample.
    pub fn clip(self, id: u8) -> Option<&'a [u8]> {
        let at = word(self.data.get(..COUNT * 4)?, usize::from(id) * 4)?;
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
    for slot in window.slots {
        if slot >= EXTRA[0] {
            return None;
        }
        window.clip(slot)?;
    }
    Some((room.get(..len)?, Some(window)))
}
