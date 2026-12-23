//! Resident room staging capacity shared by the guest build and host audits.

/// Floor of the shared map/model arena's map window, in words. The window must
/// hold the largest cooked room (c5a1 after the delta-chain PVS rows, 659,004 B
/// staged in 164,768 words), but it is kept higher than that on purpose: the
/// arena tail after the resident map and models feeds the weapon cache and the
/// actor packet stream (`use_model_tail` in the renderer chooses the larger of
/// that tail and the packet arena's remainder), and every word the window gives
/// up comes out of every map's tail. A map whose room shrank by less than the
/// window did would lose actor packet capacity, which can drop actor triangles
/// in dense frames. The floor therefore gives up no more than the smallest room
/// shrink among the maps with a small tail: 20,000 B (c1a2 saved 20,552 B when
/// the PVS rows became delta chains). Lowering it further needs those rooms to
/// shrink again; `cargo hl-build audit` still proves the weapon cache fits.
/// 2026-11-22: 256 words lower for the SDK move's chunk session. Measured on
/// c2a4e, c2a5f and c4a1b (every monster and maker spot, 8 yaws): the actor
/// stream took the shared packet arena in every frame (tails of 2,282 to 5,025
/// words never beat its remainder), no actor triangle dropped, and the weapon
/// cache keeps 24,884 B at c2a4e (hl-fix review/actor-peak/REPORT.md).
/// 2026-12-05: 512 words lower once the compact room records shrank every room.
/// The audit now takes the weapon-cache tail over the whole arena, as the runtime
/// does (a roster larger than the pool's share runs on into the window's spare
/// words), and c1a2b sets the limit: its tail keeps 72 B over the cache. c1a2a
/// is next at 19,716 B, then c2a5f at 28,108 B. (c4a1b's retail tail was
/// already short of the cache before this step.)
/// 2026-12-05: 1,664 words lower once packed animation keys shrank the resident
/// models. c4a1b sets the limit: its weapon-cache tail keeps 40 B. c2a4e is next
/// at 25,560 B, then c1a2b at 39,116 B. Every map whose tail is small grew by
/// more than the cut; the maps whose tail shrank keep at least 192 KB.
/// 2026-12-06: 940 words lower once the viewmodels packed their keys too (every
/// map's weapon cache needs 3,772 B less). c4a1b sets the limit again at 52 B;
/// c1a2b is next at 4,312 B.
/// 2026-12-20: 128 words more. The G-Man and zombie in c1a2b now play
/// idlebrush and pause. With both clips the crate debris model needed
/// another 456 bytes to coexist with the complete weapon cache.
pub const INSTALLED_MAP_WORDS_FLOOR: usize = 169_036;

pub const fn map_staging_words(max_room_bytes: usize) -> usize {
    let cooked_words = max_room_bytes.div_ceil(4);
    if cooked_words > INSTALLED_MAP_WORDS_FLOOR {
        cooked_words
    } else {
        INSTALLED_MAP_WORDS_FLOOR
    }
}

/// Model render faces the arena's face region holds. The faces of the resident
/// actor models (a 4-byte packed-index word, a 6-byte UV payload and a 2-byte
/// face normal each) are
/// baked into blocks at the top of the arena, below the end of the map and
/// model pool, instead of into fixed-size statics sized for the heaviest
/// roster in the campaign (c4a3, 8,027 faces: 80 KB of `.bss` that every other
/// map left mostly idle). The region is the roster of the heaviest map whose
/// weapon-cache tail is short enough for the actor packet stream to depend on
/// it (c4a1b, 7,179 faces): for every map up to that size the face region
/// leaves the tail exactly as the statics did, and a heavier roster (c4a3) takes
/// the rest from its own 200 KB of spare tail. The model-pool audit
/// (`cargo hl-build audit`) proves the fit of every map and transition.
pub const FACE_REGION_FACES: usize = 7_200;

/// Each scientist stream adds at most six runs and two textures for the
/// needle. The archived high-water marks are 192 runs and 176 textures.
/// c1a1b has two streams at 189 runs, c4a3 has two at 182.
pub const POOL_FACE_RUN_CAP: usize = 201;
pub const POOL_TEX_SLOTS: usize = 178;

/// Words one model's render faces take in the face region: one index word per
/// face, then the 6-byte payloads rounded up to a whole word, then a 2-byte packed
/// face normal per face (the directional shade), rounded up to a whole word.
pub const fn face_block_words(faces: usize) -> usize {
    faces + (faces * 6).div_ceil(4) + (faces * 2).div_ceil(4)
}

/// Words the arena adds for the face region.
pub const FACE_REGION_WORDS: usize = face_block_words(FACE_REGION_FACES);

/// Capacity excludes all face blocks, including the candidate's own block.
/// Only the compacted, resident data must coexist with the reserved tail.
#[inline(always)]
pub const fn debris_fits(end: usize, capacity: usize, tail: usize) -> bool {
    end <= capacity && tail <= capacity - end
}

#[cfg(test)]
#[test]
fn debris_at_the_resident_boundary() {
    assert!(debris_fits(7, 10, 3));
    assert!(!debris_fits(8, 10, 3));
    assert!(!debris_fits(11, 10, 0));
    assert!(!debris_fits(0, 10, 11));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_blocks_are_twelve_bytes_a_face_to_the_word() {
        assert_eq!(face_block_words(0), 0);
        assert_eq!(face_block_words(1), 4);
        assert_eq!(face_block_words(2), 6);
        assert_eq!(FACE_REGION_WORDS * 4, FACE_REGION_FACES * 12);
    }

    #[test]
    fn staging_keeps_installed_capacity_and_grows_for_larger_rooms() {
        assert_eq!(map_staging_words(659_072), INSTALLED_MAP_WORDS_FLOOR);
        assert_eq!(map_staging_words(675_632), INSTALLED_MAP_WORDS_FLOOR);
        assert_eq!(map_staging_words(675_636), INSTALLED_MAP_WORDS_FLOOR);
        // The complete c1a2b model kit raised the minimum by 128 words.
        // A single byte beyond the installed arena must claim another word.
        assert_eq!(INSTALLED_MAP_WORDS_FLOOR, 169_036);
        let capacity = 4 * INSTALLED_MAP_WORDS_FLOOR;
        assert_eq!(map_staging_words(capacity), INSTALLED_MAP_WORDS_FLOOR);
        assert_eq!(
            map_staging_words(capacity + 1),
            INSTALLED_MAP_WORDS_FLOOR + 1
        );
        assert_eq!(map_staging_words(800_001), 200_001);
    }
}
