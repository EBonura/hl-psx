//! GoldSrc chunk streaming uses the SDK's owner (`psx_goldsrc::chunk_stream`): blocking loads and
//! the weapon-switch session. This facade supplies the game's resident pack table and
//! persistent viewmodel-entry capacity.
pub use psx_goldsrc::chunk_stream::{ChunkLoad, StreamPump};

/// The `split` of a chunk with no uncompressed tail: all of its own bytes decode.
#[inline(always)]
pub fn whole(_: &[u32], len: usize) -> usize {
    len
}

/// The game's WORLD.PAK table: the rows outside every room slice (`hl_format::pack_slice`),
/// read with the pack's head, then the slice of the room being loaded, which arrives on the
/// end of the room's own chunks. Every level load starts with lookups, and reading the table
/// there would cost a seek to the pack head and one back to the room's chunks, so the rows stay
/// in RAM; the slices keep that RAM to the rows the current room can ask for.
#[cfg(target_arch = "mips")]
mod table {
    pub use hl_format::pack_slice::{Lookup, Table};
}

#[cfg(target_arch = "mips")]
mod target {
    use psx_goldsrc::chunk_stream::{CachedStreamer, PacketArena};
    struct Arena;
    // The SDK's own table cache holds no rows: a pack has more chunks than that, so every
    // lookup the persistent entries miss comes to `CoreReader::find_entry`, which answers from
    // the game's table (`super::table`).
    unsafe impl PacketArena for Arena {
        const CAPACITY: usize = 0;
        #[inline(always)]
        unsafe fn storage() -> *mut u8 {
            core::ptr::NonNull::<u32>::dangling().as_ptr().cast()
        }
        #[inline(always)]
        unsafe fn invalidate_render_cache() {}
    }
    type Owner = CachedStreamer<super::core::CoreReader, Arena, 32>;
    static mut OWNER: Owner = unsafe { Owner::new(super::core::CoreReader) };
    #[inline(always)]
    unsafe fn owner() -> &'static mut Owner {
        &mut *core::ptr::addr_of_mut!(OWNER)
    }
    #[inline(always)]
    pub unsafe fn invalidate_cache() {
        owner().invalidate_cache();
        super::core::table().invalidate();
    }
    #[inline]
    pub fn prime_persistent_entries(first_id: u32, count: usize) {
        unsafe { owner().prime_persistent_entries(first_id, count) }
    }
    /// Read chunk `id` into `dst` and decode it in place. A room slice part on its end goes
    /// into the table first, and the decode sees only the chunk's own bytes.
    #[optimize(size)]
    pub fn load_chunk_decompressed(id: u32, dst: &mut [u32]) -> Option<super::ChunkLoad> {
        load_chunk_split(id, dst, super::whole)
    }

    /// [`load_chunk_decompressed`], but `split` first takes an uncompressed tail off the chunk's
    /// own bytes (it gets them and their length) and returns the length left to decode.
    #[optimize(size)]
    pub fn load_chunk_split(
        id: u32,
        dst: &mut [u32],
        split: fn(&[u32], usize) -> usize,
    ) -> Option<super::ChunkLoad> {
        // The stored bytes land at the end of `dst`, where the in-place decode reads them from,
        // so they are not moved there first.
        let (at, stored_len) = unsafe { owner().load_chunk_at_end(id, dst) }?;
        let words = &dst[at / 4..];
        // SAFETY: the words viewed as their own bytes; the read wrote `stored_len` of them.
        let stored =
            unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), stored_len) };
        let own_len = split(words, super::core::table().take_part(id, stored));
        // SAFETY: nothing else touches `dst` while it decodes.
        let raw_len = unsafe {
            let bytes =
                core::slice::from_raw_parts_mut(dst.as_mut_ptr().cast::<u8>(), dst.len() * 4);
            psx_pack::decompress_hlzc_staged(bytes, at, own_len).unwrap_or(0)
        };
        (raw_len != 0).then_some(super::ChunkLoad {
            stored_len,
            raw_len,
        })
    }

    // ---- Interrupt-serviced chunk sessions (the weapon-switch viewmodel stream) ----
    //
    // The owner starts the read with the polled reader (prepare, Setloc, ReadN), hands each
    // sector to the CD interrupt (`psx_cdstream::drain`), and ends it with the reader's Pause.
    // A blocking load, a prime or a new session closes an open one first, inside the owner.
    #[inline]
    pub unsafe fn stream_begin(id: u32, dst: *mut u32, words: usize) -> bool {
        super::core::IN_PLAY = true;
        let begun = owner().stream_begin(id, dst, words);
        super::core::IN_PLAY = false;
        begun
    }
    #[inline]
    pub unsafe fn stream_pump() -> super::StreamPump {
        owner().stream_pump()
    }
    /// Send the drive to chunk `id` without waiting, so the seek of the [`stream_begin`] that
    /// follows is a short one. `false` sends nothing. The drive must be stopped.
    #[inline]
    pub unsafe fn seek_begin(id: u32) -> bool {
        super::core::seek_begin(id)
    }
    /// Whether no seek is out. Looks once, never waits.
    #[inline]
    pub unsafe fn seek_done() -> bool {
        super::core::seek_done()
    }
    #[inline]
    pub fn stream_active() -> bool {
        unsafe { owner().stream_active() }
    }
    #[inline]
    pub fn stream_abort() {
        unsafe { owner().stream_abort() }
    }
}
#[cfg(target_arch = "mips")]
pub use target::*;

/// The resident scene core's CD calls (CORE-ABI.md section 3, P2-STREAM-CLIENT.md). The slot
/// symbols come from psx-core (feature `link`), which puts the core in the window at boot.
#[cfg(target_arch = "mips")]
pub mod core {
    use psx_core::link::SteadyStream;
    use psx_goldsrc::chunk_stream::{ChunkReader, DrainPoll, PACK_LBA};
    use psx_pack::cd::SECTOR_WORDS;
    use psx_pack::{
        entry_location, parse_entry_at, parse_header, PackEntry, ENTRY_BYTES, SECTOR_BYTES,
    };

    extern "C" {
        fn psx_core_pause() -> u32;
        fn psx_core_client_attach() -> u32;
        fn psx_core_client_detach();
        fn psx_core_set_idle_hook(hook: Option<extern "C" fn()>);
    }

    static mut ATTACHED: bool = false;

    /// Read one sector into `dst` through the core (blocking, ends paused). A disc that does not
    /// read is tried until it does, so only a load or the boot may call it.
    pub fn read(lba: u32, dst: &mut [u32; SECTOR_WORDS]) -> bool {
        // SAFETY: the core owns the drive; `dst` is one whole sector, borrowed for the call.
        unsafe { psx_core::link::read_steady(lba, 1, dst.as_mut_ptr(), None) };
        true
    }

    /// Words of the scene table copy: the header and five rows (three images, two scenes).
    const TABLE_WORDS: usize = 16 + 8 * 5;
    static mut TABLE: [u32; TABLE_WORDS] = [0; TABLE_WORDS];

    /// The title menu overlay's image in Half-Life's own scene table (hl-build's manifest:
    /// PSX.EXE, HLGAME.EXE, then MENU.OVL; a test disc without the intro keeps the numbering with
    /// a placeholder at image 1). A constant, not the handoff block's scene id: nested under the
    /// demo disc's launcher, the first entry carries the launcher table's scene id.
    const MENU_IMAGE: u32 = 2;

    /// Read the pre-play title menu's code (MENU.OVL, menu.rs's `.text.overlay.1.*`) into the
    /// world arena's start before a call into it. A volatile overlay: the core reads it on every
    /// call, since a map overwrites that memory. The menu cannot run without it: a disc that does
    /// not read is tried until it does, and a refusal is the core's fatal screen with its code.
    pub fn load_menu() {
        crate::kit::leave();
        let image = MENU_IMAGE;
        psx_core::link::load_image_steady(image, scene_table());
        // Link-time symbol: only its address is taken (it is MENU.OVL's size).
        let own = core::ptr::addr_of!(__overlay_1_bytes) as u32;
        // SAFETY: single-threaded; the read just ended, so the tail's words are this load's.
        let tail = psx_core::link::image_tail(image, own, scene_table());
        unsafe { *core::ptr::addr_of_mut!(TAIL) = tail };
    }

    extern "C" {
        /// MENU.OVL's size in bytes (psoxide-overlay.ld), for `image_tail`.
        static __overlay_1_bytes: u32;
    }

    /// WORLD.PAK's first sectors as MENU.OVL's tail brought them in (hl-build's `tail=` on its
    /// line: the overlay sits right before the pack, so the same read carries on into the pack's
    /// header). The words lie in the world arena right after the menu's code, where the menu art
    /// and every map load later write. So the tail is good for one read only: `load_menu` sets it,
    /// and the first `start_read` after it takes it (when that read starts at the pack's first
    /// sector) or drops it (any other read), before anything can have written over those words.
    /// `None` on a disc that gives MENU.OVL no tail, and after that first read: then every read
    /// comes from the disc, as it always does.
    static mut TAIL: Option<&'static [u32]> = None;

    /// The read `start_read` served from [`TAIL`]: the tail's words not yet handed out and the
    /// sector they stand for. When they run out mid-read the read goes on from the disc at that
    /// sector. `None` while a disc read (or none) is open.
    static mut FROM_TAIL: Option<(&'static [u32], u32)> = None;

    /// The program's copy of the scene table, for switches and image loads: psx-core reads
    /// SCENES.TBL into it on the first one that needs it, so a boot that never switches or loads
    /// an image reads nothing.
    #[allow(dead_code)]
    pub fn scene_table() -> &'static mut [u32] {
        // SAFETY: single-threaded; the one borrow lives for one core call.
        unsafe { &mut *core::ptr::addr_of_mut!(TABLE) }
    }

    pub fn set_idle_hook(hook: Option<extern "C" fn()>) {
        // SAFETY: a plain store in the core.
        unsafe { psx_core_set_idle_hook(hook) }
    }

    static mut PACK_TABLE: super::table::Table = super::table::Table::new();

    /// The game's pack table (`super::table`).
    pub fn table() -> &'static mut super::table::Table {
        // SAFETY: single-threaded; the CD paths never hold two borrows at once.
        unsafe { &mut *core::ptr::addr_of_mut!(PACK_TABLE) }
    }

    /// The open read starts at the pack's head and the table is not filled: its first
    /// `read_sector` reads the whole table on in the same read (`fill_table`).
    static mut FILL_ARMED: bool = false;

    extern "C" {
        fn psx_core_cd(op: u32, a: usize, b: u32, c: *mut u8) -> u32;
    }

    /// A SeekL is out and its second answer has not been taken yet.
    static mut SEEKING: bool = false;
    /// Looks [`seek_finish`] gives a seek (each takes some microseconds; a seek under a second).
    const SEEK_LOOKS: u32 = 400_000;

    #[optimize(size)]
    pub unsafe fn seek_begin(id: u32) -> bool {
        let super::table::Lookup::Found(sector, _) = table().lookup(id) else {
            return false;
        };
        let msf = psx_io::cd::lba_to_bcd_msf(psx_io::disc_base::shift_lba(PACK_LBA + sector));
        for (command, params) in [(psx_hw::cd::CMD_SETLOC, 3), (psx_hw::cd::CMD_SEEKL, 0)] {
            let b = params | (command as u32) << 8;
            if psx_core_cd(0, msf.as_ptr() as usize, b, core::ptr::null_mut()) & 0xff != 0 {
                return false;
            }
        }
        SEEKING = true;
        true
    }

    #[optimize(size)]
    pub unsafe fn seek_done() -> bool {
        if SEEKING {
            // SAFETY: single-threaded, and the song's player leaves the drive alone meanwhile.
            let mut cd = psx_io::periph::Cd::steal();
            let flag = cd.irq_flag_value();
            if flag == 0 {
                return false;
            }
            // The second answer, or a refusal: the read that follows seeks for itself then.
            cd.discard_response();
            cd.acknowledge_irq(flag);
            SEEKING = false;
        }
        true
    }

    /// Every read starts on a drive that is not seeking.
    #[inline(never)]
    #[optimize(size)]
    unsafe fn seek_finish() {
        let mut looks = SEEK_LOOKS;
        while !seek_done() && looks != 0 {
            looks -= 1;
        }
        SEEKING = false;
    }

    /// The open read of a load. It never fails: a bad sector is tried again until it reads
    /// (`psx_core::link::disc_failures` counts, and the loading strip says so). `None` while the
    /// open read is a weapon switch's, which may fail.
    static mut STREAM: Option<SteadyStream> = None;
    /// The read being started is a weapon switch's, in play (`stream_begin`).
    pub static mut IN_PLAY: bool = false;

    /// goldsrc's transport on the core's stream-client calls.
    pub struct CoreReader;

    impl CoreReader {
        /// One sector of the open read: from the menu's tail while it lasts, then the disc.
        unsafe fn next_sector(&mut self, dst: &mut [u32; SECTOR_WORDS]) -> bool {
            if let Some((words, lba)) = *core::ptr::addr_of!(FROM_TAIL) {
                if words.len() >= SECTOR_WORDS {
                    dst.copy_from_slice(&words[..SECTOR_WORDS]);
                    *core::ptr::addr_of_mut!(FROM_TAIL) = Some((&words[SECTOR_WORDS..], lba + 1));
                    return true;
                }
                // The tail is spent: the read goes on from the disc where the tail stopped.
                *core::ptr::addr_of_mut!(FROM_TAIL) = None;
                STREAM = Some(SteadyStream::open(lba));
            }
            match (*core::ptr::addr_of_mut!(STREAM)).as_mut() {
                Some(stream) => stream.sector(dst.as_mut_ptr()),
                None => return psx_core::link::stream_sector(dst.as_mut_ptr()) == 0,
            }
            true
        }

        /// Read the pack's table on from its first sector into the game's table, the same read
        /// the SDK's own cache made, then leave the first sector in `dst` as if only it had been
        /// read (the SDK's probe takes the chunk count from it and asks the game from then on).
        #[optimize(size)]
        unsafe fn fill_table(&mut self, dst: &mut [u32; SECTOR_WORDS]) -> bool {
            if !self.next_sector(dst) {
                return false;
            }
            let Some(header) = parse_header(bytes(dst)) else {
                return false;
            };
            let mut head = [0u32; 7];
            head.copy_from_slice(&dst[..7]);
            let table = table();
            table.begin_fill();
            let mut sector = 0;
            let mut index = 0;
            while index < header.chunk_count {
                let (at, within) = entry_location(index);
                if at >= header.header_sectors {
                    return false;
                }
                while sector < at {
                    if !self.next_sector(dst) {
                        return false;
                    }
                    sector += 1;
                }
                let entry = if within + ENTRY_BYTES <= SECTOR_BYTES {
                    parse_entry_at(bytes(dst), within)
                } else {
                    let first = SECTOR_BYTES - within;
                    let mut stitched = [0u8; ENTRY_BYTES];
                    stitched[..first].copy_from_slice(&bytes(dst)[within..]);
                    if at + 1 >= header.header_sectors || !self.next_sector(dst) {
                        return false;
                    }
                    sector += 1;
                    stitched[first..].copy_from_slice(&bytes(dst)[..ENTRY_BYTES - first]);
                    parse_entry_at(&stitched, 0)
                };
                let Some(entry) = entry else {
                    return false;
                };
                table.offer(entry.chunk_id, entry.sector_offset, entry.byte_size);
                index += 1;
            }
            table.end_fill();
            dst[..7].copy_from_slice(&head);
            true
        }

        unsafe fn header_sector(
            &mut self,
            lba: u32,
            scratch: &mut [u32; SECTOR_WORDS],
            loaded: &mut u32,
            sector: u32,
        ) -> bool {
            if *loaded == sector {
                return true;
            }
            let ok = self.start_read(lba + sector) && self.read_sector(scratch);
            self.stop();
            if ok {
                *loaded = sector;
            }
            ok
        }
    }

    fn bytes(scratch: &[u32; SECTOR_WORDS]) -> &[u8] {
        // SAFETY: the words viewed as their own bytes.
        unsafe { core::slice::from_raw_parts(scratch.as_ptr().cast::<u8>(), SECTOR_BYTES) }
    }

    impl ChunkReader for CoreReader {
        unsafe fn prepare(&mut self) -> bool {
            // Opening the stream prepares the drive.
            true
        }
        unsafe fn start_read(&mut self, lba: u32) -> bool {
            crate::loadmark::cd_start();
            seek_finish();
            let tail = (*core::ptr::addr_of_mut!(TAIL)).take();
            *core::ptr::addr_of_mut!(FROM_TAIL) = None;
            FILL_ARMED = lba == PACK_LBA && !table().filled();
            match tail {
                Some(words) if lba == PACK_LBA && words.len() >= SECTOR_WORDS => {
                    *core::ptr::addr_of_mut!(FROM_TAIL) = Some((words, lba));
                }
                // A weapon switch never waits for a bad disc: play goes on and asks again.
                _ if IN_PLAY => {
                    STREAM = None;
                    return psx_core::link::stream_open(lba, 0) == 0;
                }
                _ => STREAM = Some(SteadyStream::open(lba)),
            }
            true
        }
        unsafe fn read_sector(&mut self, dst: &mut [u32; SECTOR_WORDS]) -> bool {
            if FILL_ARMED {
                FILL_ARMED = false;
                return self.fill_table(dst);
            }
            self.next_sector(dst)
        }
        unsafe fn stop(&mut self) {
            // A read served whole from the tail started nothing on the drive: nothing to pause.
            if (*core::ptr::addr_of_mut!(FROM_TAIL)).take().is_none() {
                let _ = psx_core_pause();
            }
            if ATTACHED {
                ATTACHED = false;
                psx_core_client_detach();
            }
            crate::loadmark::cd_stop();
        }
        unsafe fn find_entry(
            &mut self,
            pack_lba: u32,
            id: u32,
            scratch: &mut [u32; SECTOR_WORDS],
        ) -> Option<PackEntry> {
            use super::table::Lookup;
            let answer = |lookup| match lookup {
                Lookup::Found(sector_offset, byte_size) => Some(Some(PackEntry {
                    chunk_id: id,
                    sector_offset,
                    sector_count: byte_size.div_ceil(SECTOR_BYTES as u32),
                    byte_size,
                    checksum: 0,
                })),
                Lookup::Absent => Some(None),
                Lookup::Unknown => None,
            };
            if let Some(entry) = answer(table().lookup(id)) {
                return entry;
            }
            // The table cannot tell: scan the pack's own table on the disc. Its first sector
            // fills the game's table when it was not filled (`fill_table`), which may answer.
            let mut loaded = u32::MAX;
            if !self.header_sector(pack_lba, scratch, &mut loaded, 0) {
                return None;
            }
            if let Some(entry) = answer(table().lookup(id)) {
                return entry;
            }
            if table().filled() {
                // A fill read on past the first sector: only its header words were put back.
                loaded = u32::MAX;
                if !self.header_sector(pack_lba, scratch, &mut loaded, 0) {
                    return None;
                }
            }
            let header = parse_header(bytes(scratch))?;
            let mut index = 0;
            while index < header.chunk_count {
                let (sector, within) = entry_location(index);
                if sector >= header.header_sectors
                    || !self.header_sector(pack_lba, scratch, &mut loaded, sector)
                {
                    return None;
                }
                let entry = if within + ENTRY_BYTES <= SECTOR_BYTES {
                    parse_entry_at(bytes(scratch), within)?
                } else {
                    let first = SECTOR_BYTES - within;
                    let mut stitched = [0u8; ENTRY_BYTES];
                    stitched[..first].copy_from_slice(&bytes(scratch)[within..]);
                    if !self.header_sector(pack_lba, scratch, &mut loaded, sector + 1) {
                        return None;
                    }
                    stitched[first..].copy_from_slice(&bytes(scratch)[..ENTRY_BYTES - first]);
                    parse_entry_at(&stitched, 0)?
                };
                if entry.chunk_id == id {
                    return Some(entry);
                }
                index += 1;
            }
            None
        }
        unsafe fn drain_start(
            &mut self,
            dst: *mut u32,
            sectors: u32,
            byte_len: u32,
            timeout_vblanks: u32,
        ) -> bool {
            if psx_core_client_attach() != 0 {
                return false;
            }
            ATTACHED = true;
            // SAFETY: the trait's contract is the drain's.
            psx_cdstream::drain::start(dst, sectors, byte_len, timeout_vblanks)
        }
        fn drain_poll(&mut self) -> DrainPoll {
            use psx_cdstream::drain::{poll, DrainState};
            match poll() {
                DrainState::Running { .. } => DrainPoll::Running,
                DrainState::Done => DrainPoll::Done,
                _ => DrainPoll::Failed,
            }
        }
        fn drain_cancel(&mut self) {
            psx_cdstream::drain::cancel();
        }
    }
}
#[cfg(target_arch = "mips")]
pub use self::core::set_idle_hook;

// Host logic tests have no disc transport; retain the original inert boundary.
#[cfg(not(target_arch = "mips"))]
mod host {
    pub unsafe fn invalidate_cache() {}
    pub fn prime_persistent_entries(_: u32, _: usize) {}
    pub fn load_chunk(_: u32, _: &mut [u32]) -> Option<usize> {
        None
    }
    pub fn load_chunk_decompressed(_: u32, _: &mut [u32]) -> Option<super::ChunkLoad> {
        None
    }
    pub fn load_chunk_split(
        _: u32,
        _: &mut [u32],
        _: fn(&[u32], usize) -> usize,
    ) -> Option<super::ChunkLoad> {
        None
    }
    pub unsafe fn stream_begin(_: u32, _: *mut u32, _: usize) -> bool {
        false
    }
    #[optimize(size)]
    #[inline(never)]
    pub unsafe fn stream_pump() -> super::StreamPump {
        super::StreamPump::Idle
    }
    pub unsafe fn seek_begin(_: u32) -> bool {
        false
    }
    pub unsafe fn seek_done() -> bool {
        true
    }
    pub fn stream_active() -> bool {
        false
    }
    #[optimize(size)]
    #[inline(never)]
    pub fn stream_abort() {}
}
#[cfg(not(target_arch = "mips"))]
pub use host::*;
