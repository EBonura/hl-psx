//! Code kits (`shared/kits.rs`): late-game monster and set-piece code that no early map runs,
//! linked as fixed-address overlays (`.text.kit.<name>.*`, each kit at its own place in the
//! overlay host) and read during the load of a map that needs some. A map's kits arrive as one
//! image the cook composed for it, a WORLD.PAK chunk (`kits::CHUNK_BASE`) copied into its room
//! cluster, so the map load reads it in the same sweep as the room's other chunks. It runs at
//! the overlay host's start (`__overlay_vma`: the world arena's head on a console build), and
//! the map is staged after the image's reserve (`base_words`), so the kits cost RAM only on the
//! maps that load them.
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
/// Bytes from the host's start to the loading map's kit image (`kits::start_bytes`).
static mut START_BYTES: usize = 0;

/// Whether `kit`'s code (a [`kits::Set`] of one kit) is in RAM.
#[inline(always)]
pub fn loaded(kit: kits::Set) -> bool {
    // SAFETY: single-threaded; written only by the load path below.
    unsafe { LOADED & kit != 0 }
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
        START_BYTES = KIT_START_SECTORS[set] as usize * 2048;
        // A development build hosts its overlays apart from the arena (main.rs), so its map
        // stays at the arena's start.
        BASE_WORDS = if cfg!(feature = "devkit-ram") {
            0
        } else {
            reserve_words
        };
    }
}

/// Read the loading map's kit image (if it has kits) into the overlay host with `read`, the
/// load's chunk reader (it takes the room cluster's copy). A failed or short read leaves the kits
/// unloaded and their monsters inert; the reserve stays, as the cook's audit sized the map with it.
pub fn load(read: impl FnOnce(u32, &mut [u32]) -> Option<usize>) {
    // SAFETY: single-threaded, inside a map load; the host's first reserve words belong to the
    // kits (the map is staged after them, the title menu is not running).
    unsafe {
        let set = WANTED;
        if set == kits::NONE {
            return;
        }
        // The image runs to the end of its last kit (hl-build composes it so).
        let ends = kit_ends();
        let mut linked = 0;
        let mut index = 0;
        while index < ends.len() {
            if set & (1 << index) != 0 && ends[index] > linked {
                linked = ends[index];
            }
            index += 1;
        }
        // The image runs from the sector of its first kit (hl-build composes it so).
        let start = START_BYTES;
        let host = core::ptr::addr_of!(__overlay_vma) as *mut u32;
        // The image's whole sectors: inside the map's reserve (the link keeps each kit in its slot).
        let dst = core::slice::from_raw_parts_mut(
            host.add(start / 4),
            (linked - start).next_multiple_of(2048) / 4,
        );
        if read(kits::CHUNK_BASE, dst) == Some(linked - start) {
            // The words were written as data: the CPU must fetch them as code.
            psx_rt::cache::flush_instruction_cache();
            LOADED = set;
        }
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
