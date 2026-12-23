//! Weapon chunks kept in the arena words no actor packet has reached on this map, so a switch
//! back to one reads nothing from the disc and leaves the song playing.
//!
//! The chunks are packed from the end of the space downward, the oldest first. The actor packet
//! stream fills the same space from its start; [`Store::reach`] takes the highest word it has
//! used and drops what it reached. Nothing is written below that mark, so a packet the GPU still
//! reads is never touched and the stream has the room it always had.

/// Four weapons and their sound banks.
const SLOTS: usize = 6;
/// Chunks from this id on are sound banks. A weapon without its bank needs the disc anyway, so
/// a bank gives way only to another bank.
const BANKS: u16 = hl_format::weapon_audio::BANK_CHUNK_BASE as u16;

#[derive(Clone, Copy)]
struct Entry {
    id: u16,
    bytes: u16,
    /// First word in the space.
    at: usize,
}

impl Entry {
    #[optimize(size)]
    fn words(&self) -> usize {
        (self.bytes as usize + 3) / 4
    }
}

pub struct Store {
    len: usize,
    /// Oldest first, each right below the one before it.
    entries: [Entry; SLOTS],
    /// Words of the space, and the highest one the actor stream has used.
    space: usize,
    reached: usize,
}

impl Store {
    pub const EMPTY: Store = Store {
        len: 0,
        entries: [Entry {
            id: 0,
            bytes: 0,
            at: 0,
        }; SLOTS],
        space: 0,
        reached: 0,
    };

    /// Forget everything: a new map with `space` words.
    #[optimize(size)]
    pub fn reset(&mut self, space: usize) {
        self.len = 0;
        self.space = space;
        self.reached = 0;
    }

    fn held(&self) -> &[Entry] {
        // SAFETY: `len` never passes SLOTS.
        unsafe { self.entries.get_unchecked(..self.len) }
    }

    /// First word in use.
    fn low(&self) -> usize {
        self.held().last().map_or(self.space, |e| e.at)
    }

    /// Where chunk `id` lies: its first word in the space and its length in bytes.
    #[optimize(size)]
    #[inline(never)]
    pub fn find(&self, id: u16) -> Option<(usize, usize)> {
        let e = self.held().iter().find(|e| e.id == id)?;
        Some((e.at, e.bytes as usize))
    }

    /// Drop chunk `id` if it is here, and close its gap.
    ///
    /// # Safety
    /// `base` is the first of the `space` words given to [`Store::reset`].
    #[optimize(size)]
    #[inline(never)]
    pub unsafe fn remove(&mut self, base: *mut u32, id: u16) {
        let mut gap = 0;
        let mut kept = 0;
        for i in 0..self.len {
            let mut e = *self.entries.get_unchecked(i);
            if e.id == id {
                gap = e.words();
                continue;
            }
            if gap != 0 {
                // Upward onto words that are free by now, from the last word down.
                let mut k = e.words();
                while k != 0 {
                    k -= 1;
                    base.add(e.at + gap + k).write(base.add(e.at + k).read());
                }
                e.at += gap;
            }
            *self.entries.get_unchecked_mut(kept) = e;
            kept += 1;
        }
        self.len = kept;
    }

    /// The actor stream has used the space up to `word`: the newest chunks it reached are gone.
    #[inline]
    pub fn reach(&mut self, word: usize) {
        if word > self.reached {
            self.give_back(word);
        }
    }

    #[optimize(size)]
    #[inline(never)]
    fn give_back(&mut self, word: usize) {
        self.reached = word;
        while self.low() < word.min(self.space) {
            self.len -= 1;
        }
    }

    /// Copy chunk `id` in, dropping the oldest weapons to make room, then for a bank the oldest
    /// banks, but never `spare`. A chunk that cannot fit is not kept and drops nothing.
    ///
    /// # Safety
    /// As [`Store::remove`]; `from` holds `bytes` bytes, word-aligned, outside the space.
    #[optimize(size)]
    #[inline(never)]
    pub unsafe fn keep(
        &mut self,
        base: *mut u32,
        id: u16,
        from: *const u32,
        bytes: usize,
        spare: u16,
    ) {
        let words = bytes.div_ceil(4);
        if bytes == 0 || bytes > u16::MAX as usize || self.find(id).is_some() {
            return;
        }
        loop {
            // The oldest chunk that may go, a weapon first, and what the others need.
            let mut victim = 0;
            let mut need = self.reached + words;
            let mut stay = 0;
            for e in self.held() {
                if e.id == spare || (e.id >= BANKS && id < BANKS) {
                    need += e.words();
                    stay += 1;
                } else if victim == 0 || (victim >= BANKS && e.id < BANKS) {
                    victim = e.id;
                }
            }
            if need > self.space || stay == SLOTS {
                return;
            }
            if self.len < SLOTS && self.reached + words <= self.low() {
                break;
            }
            self.remove(base, victim);
        }
        let at = self.low() - words;
        *self.entries.get_unchecked_mut(self.len) = Entry {
            id,
            bytes: bytes as u16,
            at,
        };
        self.len += 1;
        core::ptr::copy_nonoverlapping(from, base.add(at), words);
    }
}
