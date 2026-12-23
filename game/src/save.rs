//! Memory-card save/load: one save file on the card in either port.
//!
//! A save is the player's checkpoint (where he stands, his arsenal, the
//! globals) plus the map progress store (`mapsnap`): the save point of the map
//! he is in and the departure capture of every map visited since the game
//! started, as retail keeps each level in the save. Loading restores the
//! checkpoint over a fresh start of the saved map, lays its save point over
//! it, and every other visited map is found as it was left.
//!
//! ## Why this fits
//!
//! The file is the checkpoint (about 200 bytes) and the store (at most 16 KiB,
//! so at most three card blocks), and it stages through `SCRATCH_XY`, which is
//! per-frame projection scratch. Saving and loading run from the pause menu or
//! the title with no render in flight. Staging invalidates the retained
//! camera key even when the player stands still across a save. That keeps
//! the card's staging at zero resident RAM.

use crate::{N_AMMO, N_WEAPONS};

/// Directory name on the card. The BIOS shows `title` in its manager; the file
/// name follows the retail `BExxx-xxxxx<id>` convention so a real console lists
/// it beside commercial saves.
#[cfg(any(test, target_arch = "mips"))]
const FILE_SAVE: &str = "BESLES-00000HLPSX001";
#[cfg(any(test, target_arch = "mips"))]
const TITLE_SAVE: &str = "HALF-LIFE";
/// The options record (`settings::Saved`), one block beside the save.
#[cfg(target_arch = "mips")]
const FILE_SETTINGS: &str = "BESLES-00000HLPSX003";

/// Which physical card port. Hardcoding port 1 meant a player whose slot-1
/// card was full simply could not save.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Port {
    One,
    Two,
}

/// Where a save lives: one save file on the card in either port. (Builds
/// before 12-11 also listed a second, automatic file that nothing writes.)
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub port: Port,
}

impl Target {
    pub const ALL: [Target; 2] = [Target { port: Port::One }, Target { port: Port::Two }];
    #[optimize(size)]
    #[cfg(not(feature = "semantic-input"))]
    pub const fn label(self) -> &'static str {
        match self.port {
            Port::One => "Card 1",
            Port::Two => "Card 2",
        }
    }
}

/// Version 5 appends the authored weaponbox consumed mask; legacy versions
/// 2..4 remain readable and start with no recorded box removals.
/// Version 6 appends the map's progress (`mapsnap`) after the v5 fields.
/// Version 7 carries every visited map's progress instead (the `mapsnap`
/// store, the save point among them), as retail keeps each level in the save.
/// Version 8 saves the beam, battery and its next tick before the store.
/// Version 10 keeps a shotgun's staged reload and pending pump.
const SAVE_VERSION_SHOTGUN: u16 = 10;
/// Version 9 keeps motion, fractional displacement, support and attack locks.
const SAVE_VERSION_MOTION: u16 = 9;
const SAVE_VERSION_FLASH: u16 = 8;
const SAVE_VERSION_STORE: u16 = 7;
const SAVE_VERSION_SNAP: u16 = 6;
const SAVE_VERSION: u16 = 5;
const SAVE_VERSION_WITH_SKILL: u16 = 4;
/// Version 3 lacks the difficulty field; those saves were played on the
/// values the port then hardcoded, which were Easy's.
const SAVE_VERSION_NO_SKILL: u16 = 3;
/// Version 2 also lacks the gravity field; it decodes with normal gravity.
const SAVE_VERSION_NO_GRAVITY: u16 = 2;
const SAVE_MAGIC: u32 = u32::from_le_bytes(*b"HLSV");

/// A saved origin alone loses the next movement step, even for a player
/// apparently standing still but decelerating on a fractional tangent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Motion {
    pub velocity_q6: [i16; 3],
    pub carry_q6: [i8; 3],
    pub support: i16,
}

impl Motion {
    pub const AIR: i16 = -3; // -2 synthetic tram, -1 world, otherwise brush
    pub const EMPTY: Self = Self {
        velocity_q6: [0; 3],
        carry_q6: [0; 3],
        support: Self::AIR,
    };
}

/// Player state, shared across level changes but captured once per manual save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flashlight {
    pub on: bool,
    pub battery: u8,
    pub timer: u8,
}

impl Flashlight {
    pub const SPAWN: Self = Self {
        on: false,
        battery: 99,
        timer: 1,
    };
}

/// Serialised checkpoint. Plain little-endian scalars written by hand rather
/// than a transmute: the layout is a file format that outlives any struct
/// padding decision the compiler makes.
#[derive(Clone, Copy)]
pub struct Checkpoint {
    pub room_id: u16,
    pub pos: [i32; 3],
    pub motion: Motion,
    pub attack_wait: u8,
    pub switch_wait: u8,
    /// Active weapon reload clock and shotgun pump. Only CShotgun persists
    /// special reload state, so other weapons ignore these on restore.
    pub weapon_phase: [u8; 2],
    pub yaw: u16,
    pub pitch: i16,
    pub health: u16,
    pub armor: u16,
    pub suit: bool,
    pub flashlight: Flashlight,
    pub crouch: bool,
    pub longjump: bool,
    pub owned: u16,
    pub current: u8,
    pub clips: [u16; N_WEAPONS],
    pub ammo: [u16; N_AMMO],
    pub global_hash: [u16; 32],
    pub global_on: [bool; 32],
    pub global_count: u16,
    /// Whether `pos` is meaningful. A manual save records where the player is
    /// standing; an autosave fires at a level change and the destination map's
    /// own spawn is the correct arrival, so it clears this rather than
    /// recording a position that belongs to the map being left.
    pub has_pos: bool,
    /// The player's gravity (pev->gravity) in Q12, 4096 = normal. Xen sets
    /// 0.6 with a trigger_gravity and later maps inherit it.
    pub gravity: u16,
    /// Difficulty, skill.cfg level minus one (0 Easy, 1 Medium, 2 Hard).
    pub skill: u8,
    /// Monotonic write counter. With two slots and no clock on the console,
    /// this is what "most recent" means: each write takes the highest sequence
    /// on the card and adds one.
    pub sequence: u32,
    pub weaponbox_removed: u32,
    /// The map-progress payload a loaded save carries: where it sits in the
    /// buffer the save was decoded from, and whether it is the store of
    /// every visited map (versions 7 and 8) or one capture taken at `snap_tick`.
    pub snap_tick: u16,
    pub snap_at: u16,
    pub snap_len: u16,
    pub snap_store: bool,
}

impl Checkpoint {
    pub const EMPTY: Self = Self {
        room_id: 0,
        pos: [0; 3],
        motion: Motion::EMPTY,
        attack_wait: 0,
        switch_wait: 0,
        weapon_phase: [0; 2],
        yaw: 0,
        pitch: 0,
        health: 0,
        armor: 0,
        suit: false,
        flashlight: Flashlight::SPAWN,
        crouch: false,
        longjump: false,
        owned: 0,
        current: 0,
        clips: [0; N_WEAPONS],
        ammo: [0; N_AMMO],
        global_hash: [0; 32],
        global_on: [false; 32],
        global_count: 0,
        has_pos: false,
        gravity: 4096,
        skill: 0,
        sequence: 0,
        weaponbox_removed: 0,
        snap_tick: 0,
        snap_at: 0,
        snap_len: 0,
        snap_store: false,
    };

    /// GoldSrc refuses to save a dead player (`Can't save: dead`); a save
    /// point is only ever a living one.
    #[inline(always)]
    pub const fn can_save(&self) -> bool {
        self.health > 0
    }
}

/// Cursor-based writer. Every field is length-checked against the staging
/// buffer, so a future field that outgrows it truncates the save instead of
/// walking off the end of the scratch it borrows.
struct Writer<'a> {
    buf: &'a mut [u8],
    at: usize,
}

impl<'a> Writer<'a> {
    #[optimize(size)]
    #[inline(never)]
    fn u8(&mut self, v: u8) {
        if self.at < self.buf.len() {
            self.buf[self.at] = v;
            self.at += 1;
        }
    }
    #[optimize(size)]
    #[inline(never)]
    fn u16(&mut self, v: u16) {
        self.u8(v as u8);
        self.u8((v >> 8) as u8);
    }
    #[optimize(size)]
    #[inline(never)]
    fn u32(&mut self, v: u32) {
        self.u16(v as u16);
        self.u16((v >> 16) as u16);
    }
    #[optimize(size)]
    fn i32(&mut self, v: i32) {
        self.u32(v as u32);
    }
    #[inline(never)]
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.u8(x);
        }
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    #[optimize(size)]
    #[inline(never)]
    fn u8(&mut self) -> u8 {
        let v = self.buf.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        v
    }
    #[optimize(size)]
    #[inline(never)]
    fn u16(&mut self) -> u16 {
        u16::from(self.u8()) | (u16::from(self.u8()) << 8)
    }
    #[optimize(size)]
    #[inline(never)]
    fn u32(&mut self) -> u32 {
        u32::from(self.u16()) | (u32::from(self.u16()) << 16)
    }
    #[optimize(size)]
    fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
}

/// Serialise into `buf`, returning the byte count. Ends with a sum check over
/// the payload: the card's own per-frame XOR catches media damage, this catches
/// a short or interleaved write.
#[cfg(test)]
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn encode(cp: &Checkpoint, buf: &mut [u8]) -> usize {
    encode_inner(cp, None, buf)
}

/// A version 6 save: the checkpoint plus one map's progress.
#[cfg(test)]
pub fn encode_snap(cp: &Checkpoint, snap: &[u8], tick: u16, buf: &mut [u8]) -> usize {
    encode_inner(cp, Some((snap, Some(tick))), buf)
}

/// A version 10 save: the moving player's checkpoint plus the progress store.
#[cfg(any(test, target_arch = "mips"))]
pub fn encode_store(cp: &Checkpoint, store: &[u8], buf: &mut [u8]) -> usize {
    encode_inner(cp, Some((store, None)), buf)
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
fn encode_inner(cp: &Checkpoint, snap: Option<(&[u8], Option<u16>)>, buf: &mut [u8]) -> usize {
    let mut w = Writer { buf, at: 0 };
    w.u32(SAVE_MAGIC);
    w.u16(match snap {
        None => SAVE_VERSION,
        Some((_, Some(_))) => SAVE_VERSION_SNAP,
        Some((_, None)) => SAVE_VERSION_SHOTGUN,
    });
    w.u16(cp.room_id);
    for c in cp.pos {
        w.i32(c);
    }
    w.u16(cp.yaw);
    w.u16(cp.pitch as u16);
    w.u16(cp.health);
    w.u16(cp.armor);
    w.u8(cp.suit as u8);
    w.u8(cp.crouch as u8);
    w.u8(cp.longjump as u8);
    w.u8(cp.current);
    w.u16(cp.owned);
    for v in cp.clips {
        w.u16(v);
    }
    for v in cp.ammo {
        w.u16(v);
    }
    for v in cp.global_hash {
        w.u16(v);
    }
    for v in cp.global_on {
        w.u8(v as u8);
    }
    w.u16(cp.global_count);
    w.u8(cp.has_pos as u8);
    w.u32(cp.sequence);
    w.u16(cp.gravity);
    w.u8(cp.skill);
    w.u32(cp.weaponbox_removed);
    if let Some((bytes, tick)) = snap {
        if let Some(tick) = tick {
            w.u16(tick);
        } else {
            w.u8(cp.flashlight.battery | ((cp.flashlight.on as u8) << 7));
            w.u8(cp.flashlight.timer);
            for v in cp.motion.velocity_q6 {
                w.u16(v as u16);
            }
            for f in cp.motion.carry_q6 {
                w.u8(f as u8);
            }
            w.u16(cp.motion.support as u16);
            w.u8(cp.attack_wait);
            w.u8(cp.switch_wait);
            w.u16(u16::from_le_bytes(cp.weapon_phase));
        }
        w.u16(bytes.len() as u16);
        w.bytes(bytes);
    }
    let end = w.at;
    let sum = checksum(&w.buf[..end]);
    w.u32(sum);
    w.at
}

/// Parse `buf`, rejecting a wrong magic, a wrong version, or a bad checksum.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub fn decode(buf: &[u8]) -> Option<Checkpoint> {
    let mut r = Reader { buf, at: 0 };
    if r.u32() != SAVE_MAGIC {
        return None;
    }
    let version = r.u16();
    if version != SAVE_VERSION_SHOTGUN
        && version != SAVE_VERSION_MOTION
        && version != SAVE_VERSION_FLASH
        && version != SAVE_VERSION_STORE
        && version != SAVE_VERSION_SNAP
        && version != SAVE_VERSION
        && version != SAVE_VERSION_WITH_SKILL
        && version != SAVE_VERSION_NO_SKILL
        && version != SAVE_VERSION_NO_GRAVITY
    {
        return None;
    }
    let mut cp = Checkpoint::EMPTY;
    cp.room_id = r.u16();
    for c in cp.pos.iter_mut() {
        *c = r.i32();
    }
    cp.yaw = r.u16();
    cp.pitch = r.u16() as i16;
    cp.health = r.u16();
    cp.armor = r.u16();
    cp.suit = r.u8() != 0;
    cp.crouch = r.u8() != 0;
    cp.longjump = r.u8() != 0;
    cp.current = r.u8();
    cp.owned = r.u16();
    for v in cp.clips.iter_mut() {
        *v = r.u16();
    }
    for v in cp.ammo.iter_mut() {
        *v = r.u16();
    }
    for v in cp.global_hash.iter_mut() {
        *v = r.u16();
    }
    for v in cp.global_on.iter_mut() {
        *v = r.u8() != 0;
    }
    cp.global_count = r.u16();
    cp.has_pos = r.u8() != 0;
    cp.sequence = r.u32();
    if version >= SAVE_VERSION_NO_SKILL {
        cp.gravity = r.u16();
    }
    if version >= SAVE_VERSION_WITH_SKILL {
        cp.skill = r.u8().min(2);
    }
    if version >= SAVE_VERSION {
        cp.weaponbox_removed = r.u32();
        if cp.weaponbox_removed & !crate::weaponbox::VALID_REMOVED_MASK != 0 {
            return None;
        }
    }
    if version >= SAVE_VERSION_FLASH {
        let flags = r.u8();
        let on = flags & 0x80 != 0;
        let battery = flags & 0x7f;
        let timer = r.u8();
        let valid = if on {
            cp.suit && battery > 0 && timer > 0 && timer <= crate::player_rules::FLASH_DRAIN_TICKS
        } else {
            (timer > 0 || battery == 100) && timer <= crate::player_rules::FLASH_CHARGE_TICKS
        };
        if battery > 100 || !valid {
            return None;
        }
        cp.flashlight = Flashlight { on, battery, timer };
    }
    if version >= SAVE_VERSION_MOTION {
        for v in &mut cp.motion.velocity_q6 {
            *v = r.u16() as i16;
        }
        for f in &mut cp.motion.carry_q6 {
            *f = r.u8() as i8;
            if !(-63..=63).contains(f) {
                return None;
            }
        }
        cp.motion.support = r.u16() as i16;
        if cp.motion.support < Motion::AIR {
            return None;
        }
        cp.attack_wait = r.u8();
        cp.switch_wait = r.u8();
    }
    if version >= SAVE_VERSION_SHOTGUN {
        cp.weapon_phase = r.u16().to_le_bytes();
    }
    if version >= SAVE_VERSION_SNAP {
        cp.snap_store = version >= SAVE_VERSION_STORE;
        if !cp.snap_store {
            cp.snap_tick = r.u16();
        }
        cp.snap_len = r.u16();
        cp.snap_at = r.at as u16;
        r.at += cp.snap_len as usize;
    }
    let end = r.at;
    let stored = r.u32();
    if r.at > buf.len() || stored != checksum(&buf[..end]) {
        return None;
    }
    Some(cp)
}

fn checksum(bytes: &[u8]) -> u32 {
    // The one FNV-1a (the same hash the cook and runtime share for globalnames).
    psx_pack::fnv1a32(bytes)
}

/// Outcome of a card operation: the pause menu shows one line for it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardResult {
    Ok,
    NoCard,
    Failed,
    /// Not enough free blocks for the save (a replacement needs room for the
    /// old and the new copy while it is written).
    Full,
    /// The card is not formatted; a save formats it only when asked to.
    Blank,
}

#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
fn with_card<T>(port: Port, f: impl FnOnce(&mut psx_mc::Card<psx_mc::HardwareCard>) -> T) -> T {
    let hw = match port {
        Port::One => psx_mc::Slot::One,
        Port::Two => psx_mc::Slot::Two,
    };
    let mut card = psx_mc::Card::new(psx_mc::HardwareCard::new(hw));
    f(&mut card)
}

/// Read `file` from the card in `port` into `buf`: its length. The one read path:
/// the save slots and the options record share it, so the card driver's read
/// exists once in the image (a second call site next to an inlined one doubled it
/// under the profile-guided build).
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
fn card_read(port: Port, file: &str, buf: &mut [u8]) -> Result<usize, CardResult> {
    with_card(port, |card| match card.is_formatted() {
        Err(_) => Err(CardResult::NoCard),
        Ok(false) => Err(CardResult::Failed),
        Ok(true) => card.read(file, buf).map_err(|_| CardResult::Failed),
    })
}

/// Write `data` as `file` on the card in `port`. A blank card is formatted first
/// only when `format_blank` says so (the player has said yes to it); otherwise
/// it is left alone and reported `Blank`.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
fn card_write(port: Port, file: &str, title: &str, data: &[u8], format_blank: bool) -> CardResult {
    with_card(port, |card| match card.is_formatted() {
        Err(_) => CardResult::NoCard,
        Ok(formatted) => {
            if !formatted {
                if !format_blank {
                    return CardResult::Blank;
                }
                if card.format().is_err() {
                    return CardResult::Failed;
                }
            }
            match card.write(file, title, data) {
                Ok(()) => CardResult::Ok,
                Err(psx_mc::Error::NoSpace) => CardResult::Full,
                Err(_) => CardResult::Failed,
            }
        }
    })
}

/// Write the checkpoint and the progress `store` to the card in `target`'s
/// port. `format` says the player agreed to format a blank card.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
pub fn write(
    target: Target,
    cp: &Checkpoint,
    store: &[u8],
    staging: &mut [u8],
    format: bool,
) -> CardResult {
    let next = latest_sequence(staging).wrapping_add(1);
    let mut stamped = *cp;
    stamped.sequence = next;
    let len = encode_store(&stamped, store, staging);
    if len > staging.len() {
        return CardResult::Failed;
    }
    card_write(target.port, FILE_SAVE, TITLE_SAVE, &staging[..len], format)
}

/// The record codec, out of line and sized for space: inlined into the card
/// closures below it costs about twice as much.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.settings_decode"]
fn settings_decode(bytes: &[u8]) -> Option<crate::options_record::Saved> {
    crate::options_record::Saved::decode(bytes).ok()
}

#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
fn settings_encode(p: &crate::options_record::Saved, out: &mut [u8]) -> Option<usize> {
    p.encode(out).ok()
}

/// The options record from the first card that holds one, port 1 first.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.1.read_settings"]
pub fn read_settings() -> Option<crate::options_record::Saved> {
    let mut bytes = [0u8; psx_settings::MAX_RECORD_LEN];
    for port in [Port::One, Port::Two] {
        if let Ok(len) = card_read(port, FILE_SETTINGS, &mut bytes) {
            if let Some(p) = settings_decode(&bytes[..len]) {
                return Some(p);
            }
        }
    }
    None
}

/// Write the options record to the first formatted card with room for it. An
/// unformatted card is left alone: a setting is not worth a card's directory,
/// so only a save (which asks first) formats.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
pub fn write_settings(p: &crate::options_record::Saved) -> bool {
    let mut bytes = [0u8; psx_settings::MAX_RECORD_LEN];
    let Some(len) = settings_encode(p, &mut bytes) else {
        return false;
    };
    for port in [Port::One, Port::Two] {
        let result = card_write(
            port,
            FILE_SETTINGS,
            "HALF-LIFE SETTINGS",
            &bytes[..len],
            false,
        );
        if result == CardResult::Ok {
            return true;
        }
    }
    false
}

/// Highest sequence on either card, 0 when neither holds a readable save.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
fn latest_sequence(staging: &mut [u8]) -> u32 {
    let mut best = 0;
    for target in Target::ALL {
        if let Ok(cp) = read(target, staging) {
            best = best.max(cp.sequence);
        }
    }
    best
}

/// The most recently written slot. This is what a bare "Load" resumes: with no
/// clock on the console the write counter is the only ordering available.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
// Only the title menu loads a save (`load_saved_room`), so it runs in the menu overlay.
#[link_section = ".text.overlay.1.save_read_latest"]
pub fn read_latest(staging: &mut [u8]) -> Result<Checkpoint, CardResult> {
    let mut best: Option<Checkpoint> = None;
    let mut err = CardResult::Failed;
    for target in Target::ALL {
        match read(target, staging) {
            Ok(cp) => {
                if best.map_or(true, |b| cp.sequence > b.sequence) {
                    best = Some(cp);
                }
            }
            // A missing card in one port is not a failure when the other has a save.
            Err(e) => err = e,
        }
    }
    best.ok_or(err)
}

/// Read the checkpoint back. A missing file and a corrupt one both report
/// `Failed`: there is nothing the player can do differently between them.
#[cfg(target_arch = "mips")]
#[inline(never)]
#[optimize(size)]
pub fn read(target: Target, staging: &mut [u8]) -> Result<Checkpoint, CardResult> {
    let len = card_read(target.port, FILE_SAVE, staging)?;
    decode(&staging[..len]).ok_or(CardResult::Failed)
}

#[optimize(size)]
#[cfg(not(target_arch = "mips"))]
pub fn write(
    _target: Target,
    _cp: &Checkpoint,
    _store: &[u8],
    _staging: &mut [u8],
    _format: bool,
) -> CardResult {
    CardResult::NoCard
}

#[optimize(size)]
#[cfg(not(target_arch = "mips"))]
pub fn read(_target: Target, _staging: &mut [u8]) -> Result<Checkpoint, CardResult> {
    Err(CardResult::NoCard)
}

#[optimize(size)]
#[cfg(not(target_arch = "mips"))]
pub fn read_latest(_staging: &mut [u8]) -> Result<Checkpoint, CardResult> {
    Err(CardResult::NoCard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[optimize(size)]
    fn sample() -> Checkpoint {
        let mut cp = Checkpoint::EMPTY;
        cp.room_id = 42;
        cp.pos = [-1234, 5678, -90];
        cp.yaw = 0x0abc;
        cp.pitch = -700;
        cp.health = 87;
        cp.armor = 33;
        cp.suit = true;
        cp.longjump = true;
        cp.owned = 0b101;
        cp.current = 3;
        cp.clips[3] = 25;
        cp.ammo[1] = 150;
        cp.global_hash[2] = 1698;
        cp.global_on[2] = true;
        cp.global_count = 3;
        cp.has_pos = true;
        cp.sequence = 7;
        cp.gravity = 2458;
        cp.skill = 2;
        cp.weaponbox_removed = (1 << 0) | (1 << 28);
        cp
    }

    #[optimize(size)]
    #[test]
    fn round_trips_every_field() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf);
        let back = decode(&buf[..len]).expect("decodes");
        let cp = sample();
        assert_eq!(back.room_id, cp.room_id);
        assert_eq!(back.pos, cp.pos);
        assert_eq!(back.yaw, cp.yaw);
        assert_eq!(back.pitch, cp.pitch);
        assert_eq!(back.health, cp.health);
        assert_eq!(back.armor, cp.armor);
        assert!(back.suit && back.longjump && !back.crouch);
        assert_eq!(back.owned, cp.owned);
        assert_eq!(back.current, cp.current);
        assert_eq!(back.clips, cp.clips);
        assert_eq!(back.ammo, cp.ammo);
        assert_eq!(back.global_hash, cp.global_hash);
        assert_eq!(back.global_on[2], true);
        assert_eq!(back.global_count, cp.global_count);
        assert_eq!(back.sequence, cp.sequence);
        assert_eq!(back.gravity, cp.gravity);
        assert_eq!(back.skill, cp.skill);
        assert_eq!(back.weaponbox_removed, cp.weaponbox_removed);
        assert!(back.has_pos);
    }

    #[optimize(size)]
    #[test]
    fn version_two_saves_load_with_normal_gravity() {
        // A version 2 payload is the version 3 one without the trailing
        // gravity field, under the old version number and its own checksum.
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf) - 4 - 4 - 1 - 2;
        buf[4..6].copy_from_slice(&SAVE_VERSION_NO_GRAVITY.to_le_bytes());
        let sum = checksum(&buf[..len]);
        buf[len..len + 4].copy_from_slice(&sum.to_le_bytes());
        let back = decode(&buf[..len + 4]).expect("version 2 decodes");
        assert_eq!(back.gravity, 4096);
        assert_eq!(back.skill, 0);
        assert_eq!(back.sequence, 7);
        assert_eq!(back.weaponbox_removed, 0);
    }

    #[optimize(size)]
    #[test]
    fn version_three_saves_load_on_easy() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf) - 4 - 4 - 1;
        buf[4..6].copy_from_slice(&SAVE_VERSION_NO_SKILL.to_le_bytes());
        let sum = checksum(&buf[..len]);
        buf[len..len + 4].copy_from_slice(&sum.to_le_bytes());
        let back = decode(&buf[..len + 4]).expect("version 3 decodes");
        assert_eq!(back.gravity, 2458);
        assert_eq!(back.skill, 0);
        assert_eq!(back.weaponbox_removed, 0);
    }

    #[optimize(size)]
    #[test]
    fn version_four_preserves_inventory_and_defaults_box_removals() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf) - 4 - 4;
        buf[4..6].copy_from_slice(&SAVE_VERSION_WITH_SKILL.to_le_bytes());
        let sum = checksum(&buf[..len]);
        buf[len..len + 4].copy_from_slice(&sum.to_le_bytes());
        let back = decode(&buf[..len + 4]).expect("version 4 decodes");
        assert_eq!(back.ammo, sample().ammo);
        assert_eq!(back.owned, sample().owned);
        assert_eq!(back.skill, 2);
        assert_eq!(back.weaponbox_removed, 0);
    }

    #[optimize(size)]
    #[test]
    fn valid_checksum_cannot_admit_unbound_box_bits() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf);
        buf[len - 8..len - 4].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        let sum = checksum(&buf[..len - 4]);
        buf[len - 4..len].copy_from_slice(&sum.to_le_bytes());
        assert!(decode(&buf[..len]).is_none());
    }

    #[optimize(size)]
    #[test]
    fn rejects_corruption_and_stale_layouts() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf);
        // A flipped payload byte must not decode: the player would otherwise
        // resume with silently wrong ammo or globals.
        buf[16] ^= 0x40;
        assert!(decode(&buf[..len]).is_none());
        buf[16] ^= 0x40;
        assert!(decode(&buf[..len]).is_some());
        buf[4] = 0xff; // version
        assert!(decode(&buf[..len]).is_none());
        buf[0] = 0; // magic
        assert!(decode(&buf[..len]).is_none());
    }

    #[test]
    fn a_dead_player_cannot_save() {
        let mut cp = sample();
        cp.health = 1;
        assert!(cp.can_save());
        cp.health = 0;
        assert!(!cp.can_save());
    }

    #[optimize(size)]
    #[test]
    fn one_save_per_card_port() {
        assert_eq!(Target::ALL.len(), 2);
        assert!(Target::ALL[0].port == Port::One);
        assert!(Target::ALL[1].port == Port::Two);
        assert_ne!(Target::ALL[0].label(), Target::ALL[1].label());
        assert!(FILE_SAVE.len() <= 20 && TITLE_SAVE.len() <= 32);
    }

    #[optimize(size)]
    #[test]
    fn payload_fits_one_card_block_with_room_to_spare() {
        let mut buf = [0u8; 512];
        let len = encode(&sample(), &mut buf);
        assert!(len < 8192, "one block is 8192 bytes, payload is {len}");
        assert!(len < buf.len(), "sample must fit the test buffer");
    }

    #[test]
    fn version_six_carries_the_map_progress_after_the_checkpoint() {
        let mut buf = [0u8; 512];
        let snap = [9u8, 8, 7, 6, 5];
        let len = encode_snap(&sample(), &snap, 1234, &mut buf);
        let back = decode(&buf[..len]).expect("decodes");
        assert_eq!(back.snap_tick, 1234);
        assert_eq!(back.snap_len, 5);
        assert_eq!(
            &buf[back.snap_at as usize..back.snap_at as usize + 5],
            &snap
        );
        assert_eq!(back.room_id, 42);
        assert_eq!(back.weaponbox_removed, sample().weaponbox_removed);
        // A flipped progress byte fails the checksum.
        buf[back.snap_at as usize + 2] ^= 1;
        assert!(decode(&buf[..len]).is_none());
        // Older saves carry no progress.
        let mut old = [0u8; 512];
        let n = encode(&sample(), &mut old);
        assert_eq!(decode(&old[..n]).unwrap().snap_len, 0);
        assert!(!back.snap_store);
    }

    #[test]
    fn c1a1b_manual_save_preserves_the_beam_and_the_partial_battery_clock() {
        let mut cp = sample();
        let mut buf = [0u8; 1024];
        for state in [
            Flashlight {
                on: true,
                battery: 94,
                timer: 21,
            },
            Flashlight {
                on: false,
                battery: 94,
                timer: 3,
            },
            Flashlight {
                on: false,
                battery: 0,
                timer: 4,
            },
            Flashlight {
                on: false,
                battery: 100,
                timer: 0,
            },
        ] {
            cp.flashlight = state;
            let n = encode_store(&cp, &[1, 2, 3], &mut buf);
            let back = decode(&buf[..n]).unwrap();
            assert_eq!(back.flashlight, state);
            assert_eq!(back.pos, cp.pos);
            let at = back.snap_at as usize;
            assert_eq!(&buf[at..at + back.snap_len as usize], &[1, 2, 3]);
        }
    }

    #[test]
    fn reloaded_lamp_obeys_the_remaining_time_without_a_free_recharge() {
        use crate::player_rules::tick_flashlight_battery;
        let mut cp = sample();
        cp.flashlight = Flashlight {
            on: true,
            battery: 94,
            timer: 21,
        };
        let mut buf = [0u8; 512];
        let n = encode_store(&cp, &[], &mut buf);
        let lamp = decode(&buf[..n]).unwrap().flashlight;
        let mut s = (lamp.on, lamp.battery, lamp.timer, false);
        for t in 1..=21 {
            s = tick_flashlight_battery(s.0, s.1, s.2);
            match t {
                6 => assert_eq!(s, (true, 94, 15, false)),
                20 => assert_eq!(s, (true, 94, 1, false)),
                21 => assert_eq!(s, (true, 93, 24, false)),
                _ => {}
            }
        }
        assert_eq!(tick_flashlight_battery(false, 94, 1), (false, 95, 4, false));
    }

    #[test]
    fn store_rejects_invalid_lamp_states_and_still_fits_the_full_map_store() {
        let mut cp = sample();
        let mut buf = [0u8; 16 * 1024 + 512];
        let store = [0x42; 16 * 1024];
        let n = encode_store(&cp, &store, &mut buf);
        let back = decode(&buf[..n]).unwrap();
        assert_eq!(back.snap_len as usize, store.len());
        let at = back.snap_at as usize;
        assert_eq!(&buf[at..at + store.len()], &store);
        assert_eq!(n, at + store.len() + 4);
        assert!(decode(&buf[..n - 1]).is_none());
        buf[at - 4] ^= 1;
        assert!(decode(&buf[..n]).is_none());
        for (suit, on, battery, timer) in [
            (true, true, 101, 24),
            (true, true, 0, 24),
            (false, true, 99, 24),
            (true, true, 92, 25),
            (true, true, 92, 0),
            (true, false, 92, 0),
            (true, false, 92, 5),
        ] {
            cp.suit = suit;
            cp.flashlight = Flashlight { on, battery, timer };
            let n = encode_store(&cp, &[], &mut buf);
            assert!(decode(&buf[..n]).is_none());
        }
    }

    #[test]
    fn card_keeps_the_next_movement_step_on_floor_lift_and_in_air() {
        let mut cp = sample();
        let mut buf = [0u8; 512];
        for support in [Motion::AIR, -2, -1, 4] {
            cp.motion = Motion {
                velocity_q6: [-35, -6231, 1023],
                carry_q6: [28, -9, -16],
                support,
            };
            let len = encode_store(&cp, &[42], &mut buf);
            let loaded = decode(&buf[..len]).unwrap();
            let mut player = crate::phys::Player::new(loaded.pos);
            player.restore_motion(loaded.motion, 5);
            assert_eq!(player.saved_motion(), cp.motion);
            assert_eq!(player.on_ground, support != Motion::AIR);
            assert_eq!(player.planar_velocity_q6(), (-35, 1023));
            assert_eq!(player.vertical_velocity_q6(), -6231);
            assert_eq!(buf[loaded.snap_at as usize], 42);
            if support == 4 {
                player.restore_motion(loaded.motion, 4);
                assert!(!player.on_ground);
                assert_eq!(player.ground_mover, -1);
            }
        }
        cp.motion.carry_q6[2] = 64;
        let len = encode_store(&cp, &[], &mut buf);
        assert!(decode(&buf[..len]).is_none());
    }

    #[test]
    fn save_after_a_double_blast_keeps_the_spent_ammo_and_attack_lock() {
        use crate::combat_defs::{SHOTGUN_ALT_COOLDOWN, W_SHOTGUN};
        let mut cp = sample();
        cp.current = W_SHOTGUN as u8;
        cp.owned |= 1 << W_SHOTGUN;
        cp.clips[W_SHOTGUN] = 6;
        cp.attack_wait = SHOTGUN_ALT_COOLDOWN;
        let mut buf = [0u8; 512];
        let len = encode_store(&cp, &[], &mut buf);
        let back = decode(&buf[..len]).unwrap();
        assert_eq!(back.clips[W_SHOTGUN], 6);
        assert_eq!(back.attack_wait, 30);
        assert_eq!(back.switch_wait, 0);
    }

    #[test]
    fn shotgun_phase_survives_a_card_save_without_consuming_an_extra_shell() {
        use crate::combat_defs::{AMMO_BUCK, W_SHOTGUN};
        let mut cp = sample();
        cp.current = W_SHOTGUN as u8;
        cp.owned |= 1 << W_SHOTGUN;
        cp.clips[W_SHOTGUN] = 5;
        cp.ammo[AMMO_BUCK] = 7;
        let mut buf = [0u8; 512];
        for phase in [[0, 19], [0x80 | 12, 0], [0x40 | 8, 0]] {
            cp.weapon_phase = phase;
            let len = encode_store(&cp, &[91, 2], &mut buf);
            let back = decode(&buf[..len]).unwrap();
            assert_eq!(back.weapon_phase, phase);
            assert_eq!(back.clips[W_SHOTGUN], 5);
            assert_eq!(back.ammo[AMMO_BUCK], 7);
            assert_eq!(buf[back.snap_at as usize], 91);
        }
        cp.current = crate::combat_defs::W_MP5 as u8;
        cp.owned |= 1 << cp.current;
        for pending in [[0, 1], [0x40 | 21, 0], [0x80 | 21, 0]] {
            cp.weapon_phase = pending;
            let len = encode_store(&cp, &[91, 2], &mut buf);
            let back = decode(&buf[..len]).unwrap();
            assert_eq!(back.current, cp.current);
            assert_eq!(back.weapon_phase, pending);
        }
    }

    #[test]
    fn version_ten_carries_the_progress_store() {
        let mut buf = [0u8; 2048];
        let store: [u8; 1000] = core::array::from_fn(|i| (i * 7) as u8);
        let len = encode_store(&sample(), &store, &mut buf);
        let back = decode(&buf[..len]).expect("decodes");
        assert!(back.snap_store);
        assert_eq!(back.snap_len, 1000);
        let at = back.snap_at as usize;
        assert_eq!(&buf[at..at + 1000], &store);
        assert_eq!(back.room_id, 42);
        assert_eq!(back.sequence, 7);
        buf[at + 999] ^= 1;
        assert!(decode(&buf[..len]).is_none());
    }
}
