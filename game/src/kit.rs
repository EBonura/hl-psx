//! Code kits (`shared/kits.rs`): late-game monster and set-piece code that no early map runs,
//! linked as fixed-address overlays (`.text.kit.<name>.*`, each kit at its own place in the
//! overlay host) and read during the load of a map that needs some. A map's kits arrive as one
//! image the cook composed for it, uncompressed at the end of the room's stored texture chunk, so
//! the map load reads them in the same command as the textures and copies them into place before
//! the textures decode. It runs at the overlay host's start (`__overlay_vma`: the world arena's
//! head on a console build), and the map is staged after the image's reserve (`base_words`), so
//! the kits cost RAM only on the maps that load them.
//!
//! Every call into a kit goes through a resident wrapper in its module that calls in only while
//! [`loaded`] says the kit is in RAM: on any other map the wrapper does what the module would do
//! with none of its monsters placed, so a map never jumps into code that is not there.

#[allow(dead_code)] // the table parsers are the build's
#[path = "../../shared/kits.rs"]
pub mod kits;

include!(concat!(env!("OUT_DIR"), "/kits.rs"));

extern "C" {
    /// Where every overlay runs (psoxide-overlay.ld): only its address is taken.
    static __overlay_vma: u32;
}

/// The kits in the overlay host, or `kits::NONE`.
static mut LOADED: kits::Set = kits::NONE;
/// Arena words before the staged map: the current map's kit reserve.
static mut BASE_WORDS: usize = 0;
/// The kits the map being loaded needs (`begin_map`), read by `load`.
static mut WANTED: kits::Set = kits::NONE;

/// Whether `kit`'s code (a [`kits::Set`] of one kit) is in RAM.
#[inline(always)]
pub fn loaded(kit: kits::Set) -> bool {
    // SAFETY: single-threaded; written only by the load path below.
    unsafe { LOADED & kit != 0 }
}

/// Whether this link keeps the kits and the load overlay in its resident image (the profile
/// collecting build): nothing is read for them.
#[inline(always)]
pub fn resident() -> bool {
    KITS_RESIDENT
}

/// Arena words the current map's kit reserves ahead of the staged map.
#[inline(always)]
pub fn base_words() -> usize {
    // SAFETY: single-threaded; written only by the load path below.
    unsafe { BASE_WORDS }
}

/// At the start of map `index`'s load, before its first write to the arena: forget the last
/// map's kits and stage the map after this map's kit reserve.
pub fn begin_map(index: usize) {
    let set = KIT_SET_OF_MAP.get(index).copied().unwrap_or(0) as usize;
    let kit = KIT_SETS[set];
    let reserve_words = KIT_RESERVE_SECTORS[set] as usize * 2048 / 4;
    // SAFETY: single-threaded, between maps: nothing runs kit code during a load.
    unsafe {
        if KITS_RESIDENT {
            // The profile-collecting build links every kit into the resident image.
            LOADED = kit;
            WANTED = kits::NONE;
            BASE_WORDS = 0;
            return;
        }
        LOADED = kits::NONE;
        WANTED = kit;
        // A development build hosts its overlays apart from the arena (main.rs), so its map
        // stays at the arena's start.
        BASE_WORDS = if cfg!(feature = "devkit-ram") {
            0
        } else {
            reserve_words
        };
    }
}

/// Take the loading map's kit image (if it has kits) from the end of its texture chunk, `chunk`
/// (its own `len` bytes as the load read them, still stored), into the overlay host, and return
/// the stored textures' length, which then decode. A chunk without the image
/// (`kits::TAIL_MAGIC`) leaves the kits unloaded and their monsters inert; the reserve stays, as
/// the cook's audit sized the map with it.
/// Caller must verify the freshly loaded overlay before this call.
#[inline(never)]
#[link_section = ".text.overlay.load.take_kits"]
#[optimize(size)]
pub fn take(chunk: &[u32], len: usize) -> usize {
    // SAFETY: single-threaded, inside a map load; the host's first reserve words belong to the
    // kits (the map and its texture chunk are staged after them, the title menu is not running).
    unsafe {
        let set = WANTED;
        if set == kits::NONE {
            return len;
        }
        // The image is the set's kits back to back (`kits::piece_bytes`), each copied to its place.
        let ends = kit_ends();
        let mut image = 0;
        let mut index = 0;
        while index < ends.len() {
            if set & (1 << index) != 0 {
                image += kits::piece_bytes(KIT_OFFSETS[index] as usize, ends[index]);
            }
            index += 1;
        }
        let magic = u32::from_le_bytes(kits::TAIL_MAGIC);
        if len % 4 != 0 || len < image + 8 || chunk.len() * 4 < len {
            return len;
        }
        let end = len / 4;
        let at = end - 2 - image / 4;
        let texture = chunk[end - 2] as usize;
        if chunk[end - 1] != magic || texture > at * 4 || at * 4 - texture >= 4 {
            return len;
        }
        let host = core::ptr::addr_of!(__overlay_vma) as *mut u32;
        let mut from = at;
        let mut index = 0;
        while index < ends.len() {
            if set & (1 << index) != 0 {
                let offset = KIT_OFFSETS[index] as usize;
                let words = kits::piece_bytes(offset, ends[index]) / 4;
                let place = host.add(offset / 4);
                core::ptr::copy_nonoverlapping(chunk.as_ptr().add(from), place, words);
                from += words;
            }
            index += 1;
        }
        // The words were written as data: the CPU must fetch them as code.
        psx_rt::cache::flush_instruction_cache();
        LOADED = set;
        texture
    }
}

/// The overlay host is about to hold something else (the title menu and its art).
pub fn leave() {
    // SAFETY: single-threaded; called before the menu overlay is read.
    unsafe {
        LOADED = kits::NONE;
        WANTED = kits::NONE;
        BASE_WORDS = 0;
    }
}
