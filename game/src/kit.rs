//! Code kits (`shared/kits.rs`): late-game monster and set-piece code that no early map runs,
//! linked as fixed-address overlays (`.text.overlay.2.*` for AIR, `.text.overlay.3.*` for XEN,
//! `.text.overlay.4.*` for BROOD) and read during the load of a map that needs one. A kit is a
//! WORLD.PAK chunk (`kits::CHUNK_BASE + kit`) with a copy in each of its maps' room clusters, so
//! the map load reads it in the same sweep as the room's other chunks. It runs at the overlay
//! host's start (`__overlay_vma`: the world arena's head on a console build), and the map is
//! staged after the kit's reserve (`base_words`), so the kit costs RAM only on the maps that load
//! it.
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
    /// The kits' linked sizes in bytes (psoxide-overlay.ld): only their addresses are taken.
    static __overlay_2_bytes: u32;
    static __overlay_3_bytes: u32;
    static __overlay_4_bytes: u32;
}

/// The kit in the overlay host, or `kits::NONE`.
static mut LOADED: u8 = kits::NONE;
/// Arena words before the staged map: the current map's kit reserve.
static mut BASE_WORDS: usize = 0;
/// The kit the map being loaded needs (`begin_map`), read by `load`.
static mut WANTED: u8 = kits::NONE;

/// Whether `kit`'s code is in RAM.
#[inline(always)]
pub fn loaded(kit: u8) -> bool {
    // SAFETY: single-threaded; written only by the load path below.
    unsafe { LOADED == kit }
}

/// Arena words the current map's kit reserves ahead of the staged map.
#[inline(always)]
pub fn base_words() -> usize {
    // SAFETY: single-threaded; written only by the load path below.
    unsafe { BASE_WORDS }
}

/// At the start of map `index`'s load, before its first write to the arena: forget the last
/// map's kit and stage the map after this map's kit reserve.
pub fn begin_map(index: usize) {
    let kit = KIT_OF_MAP.get(index).copied().unwrap_or(kits::NONE);
    // SAFETY: single-threaded, between maps: nothing runs kit code during a load.
    unsafe {
        LOADED = kits::NONE;
        WANTED = kit;
        // A development build hosts its overlays apart from the arena (main.rs), so its map
        // stays at the arena's start.
        BASE_WORDS = if cfg!(feature = "devkit-ram") {
            0
        } else {
            kits::reserve_bytes(kit) / 4
        };
    }
}

/// Read the loading map's kit (if it has one) into the overlay host with `read`, the load's
/// chunk reader (it takes the room cluster's copy first). A failed or short read leaves the kit
/// unloaded and its monsters inert; the reserve stays, as the cook's audit sized the map with it.
pub fn load(read: impl FnOnce(u32, &mut [u32]) -> Option<usize>) {
    // SAFETY: single-threaded, inside a map load; the host's first reserve words belong to the
    // kit (the map is staged after them, the title menu is not running).
    unsafe {
        let kit = WANTED;
        if kit == kits::NONE {
            return;
        }
        let linked = match kit {
            kits::AIR => core::ptr::addr_of!(__overlay_2_bytes) as usize,
            kits::XEN => core::ptr::addr_of!(__overlay_3_bytes) as usize,
            _ => core::ptr::addr_of!(__overlay_4_bytes) as usize,
        };
        let host = core::ptr::addr_of!(__overlay_vma) as *mut u32;
        let dst = core::slice::from_raw_parts_mut(host, kits::reserve_bytes(kit) / 4);
        if read(kits::CHUNK_BASE + kit as u32, dst) == Some(linked) {
            // The words were written as data: the CPU must fetch them as code.
            psx_rt::cache::flush_instruction_cache();
            LOADED = kit;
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
