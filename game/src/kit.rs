//! Code kits (`shared/kits.rs`): late-game monster and set-piece code that no early map runs,
//! linked as fixed-address overlays (`.text.overlay.2.*` for AIR, `.text.overlay.3.*` for XEN) and
//! read from the disc with the map that needs it, during the load. A kit runs at the world arena's
//! head (the overlay host); the map is staged after the kit's reserve (`base_words`), so the kit
//! costs RAM only on the maps that load it.
//!
//! Every call into a kit goes through a resident wrapper in its module that calls in only while
//! [`loaded`] says the kit is in RAM: on any other map the wrapper does what the module would do
//! with none of its monsters placed, so a map never jumps into code that is not there.

#[allow(dead_code)] // the table parsers are the build's
#[path = "../../shared/kits.rs"]
pub mod kits;

include!(concat!(env!("OUT_DIR"), "/kits.rs"));

/// The kit in the arena's head, or `kits::NONE`.
static mut LOADED: u8 = kits::NONE;
/// Arena words before the staged map: the current map's kit reserve.
static mut BASE_WORDS: usize = 0;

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

/// At the start of map `index`'s load, before its first write to the arena: read the map's
/// kit into the arena's head (a disc read only on maps with a kit) and stage the map after the
/// kit's reserve. A failed read leaves the reserve (the cook's audit sized the map with it) and
/// the kit's monsters inert.
pub fn enter_map(index: usize) {
    let kit = KIT_OF_MAP.get(index).copied().unwrap_or(kits::NONE);
    // SAFETY: single-threaded, between maps: nothing runs kit code during a load.
    unsafe {
        LOADED = kits::NONE;
        // A development build hosts its overlays apart from the arena (main.rs), so its map
        // stays at the arena's start.
        BASE_WORDS = if cfg!(feature = "devkit-ram") {
            0
        } else {
            kits::reserve_bytes(kit) / 4
        };
        if kit != kits::NONE && crate::cdstream::core::load_kit(kit) {
            LOADED = kit;
        }
    }
}

/// The arena's head is about to hold something else (the title menu and its art).
pub fn leave() {
    // SAFETY: single-threaded; called before the menu overlay is read.
    unsafe {
        LOADED = kits::NONE;
        BASE_WORDS = 0;
    }
}
