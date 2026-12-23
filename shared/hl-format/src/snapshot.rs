//! Map identity for saved map progress.
//!
//! The runtime keeps a map's progress (`game/src/mapsnap.rs`) by position: the
//! n-th logic record's state, the n-th brush entity's active bit and slide,
//! the n-th placed monster's health. A cook that adds, drops or reorders any of
//! those lists moves every later position, and an older capture laid over the
//! new map hands one door's state to another (the c1a1c cards after the
//! bit-32 fans became live logic, 11-30).
//!
//! The cook therefore digests the shape and order of everything a capture is
//! indexed by and stores it beside the logic section, in the reserved half of
//! the texture-animation section header (`ID_OFFSET`). A capture carries the
//! identity of the map it was taken on, and the runtime lays it over a map
//! only when the two agree. What goes in: the logic count and each record's
//! kind and brush entity; the brush entity count and each entity's submodel
//! and kind; the placed prop count and each prop's type word (monstermaker
//! stock included); the sprite count. What stays out: positions, names,
//! timings and tuning, so a cook that only retunes a map keeps its saves.
//!
//! FNV-1a over 16-bit words, folded to 16 bits: one multiply per word on the
//! host, and the runtime only compares two u16s.

use crate::map as cooked;

/// Offset of the identity word inside the texture-animation section header
/// (`u16 n_chains | u16 identity`), which the runtime finds at
/// `align4(logic names end)`.
pub const ID_OFFSET: usize = 2;

/// No identity: a map cooked before the tag. Nothing is laid over such a map.
pub const ID_NONE: u16 = 0;

const SEED: u32 = 0x811c_9dc5;
const PRIME: u32 = 0x0100_0193;

#[inline(always)]
const fn step(h: u32, v: u16) -> u32 {
    let h = (h ^ (v & 0xff) as u32).wrapping_mul(PRIME);
    (h ^ (v >> 8) as u32).wrapping_mul(PRIME)
}

#[inline(always)]
const fn finish(h: u32) -> u16 {
    let v = (h ^ (h >> 16)) as u16;
    if v == ID_NONE {
        1
    } else {
        v
    }
}

/// Whether a capture taken on a map with identity `saved` may be laid over
/// the running map, whose identity is `map`.
#[inline(always)]
pub const fn applies(saved: u16, map: u16) -> bool {
    map != ID_NONE && saved == map
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]))
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *d.get(o)?,
        *d.get(o + 1)?,
        *d.get(o + 2)?,
        *d.get(o + 3)?,
    ]))
}

/// What of a placed prop's type word says which actor holds the slot. Bits 10 and 11 are
/// Look flags (WAIT_TILL_SEEN, a talk prisoner) and bit 9 is SF_MONSTER_GAG: a capture stays
/// valid across them. The scientist's and Barney's (kinds 0 and 1) gag bit was cooked before
/// any other monster's and is part of the identity saved cards hold, so theirs counts.
const fn actor_word(ty: u16) -> u16 {
    if ty as u8 <= 1 {
        ty & !0x0c00
    } else {
        ty & !0x0e00
    }
}

/// The identity of a cooked map whose entity, prop and logic sections are
/// written (the header offsets patched). None when a section runs past the
/// end of `d`.
pub fn identity(d: &[u8]) -> Option<u16> {
    let mut h = SEED;

    let logic_off = u32_at(d, cooked::HEADER_LOGIC_OFFSET)? as usize;
    let n_logic = u16_at(d, logic_off)?;
    h = step(h, n_logic);
    let recs = logic_off + cooked::LOGIC_SECTION_HEADER_SIZE;
    for i in 0..n_logic as usize {
        let o = recs + i * cooked::LOGIC_RECORD_SIZE;
        // The wide-vectors flag says how the record is stored, not what it is.
        h = step(h, (*d.get(o)? & !cooked::LOGIC_KIND_WIDE) as u16);
        h = step(h, u16_at(d, o + 10)?);
    }

    let ent_off = u32_at(d, cooked::HEADER_ENTITY_OFFSET)? as usize;
    let n_models = u32_at(d, ent_off)? as usize;
    let n_ents_off = ent_off + 4 + n_models * 8;
    // The count word carries the wide move count in its high half.
    let n_ents = u16_at(d, n_ents_off)? as usize;
    h = step(h, n_ents as u16);
    for i in 0..n_ents {
        let o = n_ents_off + 4 + i * cooked::ENTITY_RECORD_SIZE;
        h = step(h, u16_at(d, o)?);
        h = step(h, u16_at(d, o + 2)? & 0xff & !cooked::ENTITY_KIND_WIDE_MOVE);
    }

    let prop_off = u32_at(d, cooked::HEADER_PROP_OFFSET)? as usize;
    let counts = u32_at(d, prop_off)?;
    let (n_props, n_sprites) = if counts & cooked::PROP_SPLIT_FORMAT != 0 {
        ((counts & 0xffff) as usize, ((counts >> 16) & 0x7fff) as u16)
    } else {
        (counts as usize, 0)
    };
    h = step(h, n_props as u16);
    for i in 0..n_props {
        h = step(
            h,
            actor_word(u16_at(d, prop_off + 4 + i * cooked::PROP_RECORD_SIZE)?),
        );
    }
    h = step(h, n_sprites);
    Some(finish(h))
}

// ---- Capture size ----
//
// The runtime keeps a map's progress in a fixed buffer of `CAPACITY` bytes.
// A capture's length depends on the map (how many records, brushes, monsters
// and trains it has) and on what is pending when it is taken (queued events,
// changed sprites), so the cook bounds every map's worst case here and
// refuses a map that could outgrow the buffer: a save is then never refused
// for size. The runtime checks its own tables against these numbers
// (game/src/mapsnap.rs), so the two cannot drift.

/// The most bytes one capture may take. Captures share the runtime's 16 KiB
/// store of visited maps. The cook checks each map with every event slot queued.
pub const CAPACITY: usize = 4096;

/// Broken `globalname` breakables a capture lists (the runtime's ring).
pub const DEAD_SLOTS: usize = 16;
/// Pending delayed events, and the bytes each takes (deadline, target,
/// killtarget, meta).
pub const EVENT_SLOTS: usize = 64;
pub const EVENT_BYTES: usize = 8;
/// Sprite-removed bitmap words (u32), and light style mask bytes.
pub const SPRITE_WORDS: usize = 5;
pub const LIGHT_BYTES: usize = 4;
/// Sprites an env_render changed (sprite, draw word).
pub const RENDER_SLOTS: usize = 8;
pub const RENDER_BYTES: usize = 6;
/// Brush trains (func_train, func_tracktrain, func_guntarget).
pub const TRAIN_SLOTS: usize = 64;
pub const TRAIN_BYTES: usize = 12;
/// Placed monsters, and the most one takes: flags, what follows, the maker
/// stock, health, position, yaw and outstanding heal and speech durations.
pub const PROP_SLOTS: usize = 113;
pub const PROP_BYTES: usize = 16;
/// The player's train (the one func_tracktrain a map rides on its curved
/// path): its path state, the rider and the turn controller.
pub const TRAM_BYTES: usize = 46;

/// What a capture keeps of a logic kind: nothing for static records, sound
/// and music and the machinery kept elsewhere or restarted with the level
/// (`SKIP`); a counter too for what is left to make or give (`COUNTED`) and
/// for a breakable's health (`HP`). Format 8 kept no scripted sequence, nor
/// the weaponbox (kind 64, which it mistook for the scripted-sequence flag of
/// that value).
pub const SKIP: u8 = 1;
pub const COUNTED: u8 = 2;
pub const HP: u8 = 4;

#[inline(always)]
pub const fn class(kind: u8, v8: bool) -> u8 {
    use crate::logic as l;
    match kind {
        l::LOGIC_MAP_FLAGS
        | l::LOGIC_MAP_SOUND
        | l::LOGIC_AMBIENT
        | l::LOGIC_SPEAKER
        | l::LOGIC_CDTRACK
        | l::LOGIC_ENV_SOUND
        | l::LOGIC_MONSTER_TRIGGER
        | l::LOGIC_BIGMOMMA_NODE
        | l::LOGIC_FUNC_TRAIN
        | l::LOGIC_FUNC_TRACKTRAIN
        | l::LOGIC_MONSTERCLIP
        | l::LOGIC_INFO_LANDMARK
        | l::LOGIC_TRIGGER_CHANGELEVEL
        | l::LOGIC_TRIGGER_TRANSITION
        | l::LOGIC_GLOBAL_PUSHABLE
        | l::LOGIC_GLOBAL_BREAKABLE => SKIP,
        l::LOGIC_SCRIPTED | l::LOGIC_WEAPONBOX if v8 => SKIP,
        l::LOGIC_FUNC_BREAKABLE | l::LOGIC_FUNC_GUNTARGET => COUNTED | HP,
        l::LOGIC_TRIGGER_COUNTER
        | l::LOGIC_MONSTERMAKER
        | l::LOGIC_HEALTH_CHARGER
        | l::LOGIC_HEV_CHARGER => COUNTED,
        _ => 0,
    }
}

/// Version 15 keeps the return or search tick while one of these entities waits.
#[inline(always)]
pub const fn has_return_clock(kind: u8) -> bool {
    use crate::logic as l;
    matches!(
        kind,
        l::LOGIC_FUNC_BUTTON | l::LOGIC_FUNC_DOOR | l::LOGIC_TRIGGER_MULTIPLE | l::LOGIC_SCRIPTED
    )
}

/// The entity kind of a func_pushable (the runtime's `ENT_KIND_PUSHABLE`).
pub const ENTITY_KIND_PUSHABLE: u16 = 9;

/// The most bytes a capture of this cooked map can take, whatever is pending
/// when it is taken. None when a section runs past the end of `d`.
pub fn capture_bound(d: &[u8]) -> Option<usize> {
    use crate::logic as l;
    let ent_off = u32_at(d, cooked::HEADER_ENTITY_OFFSET)? as usize;
    let n_models = u32_at(d, ent_off)? as usize;
    let n_ents_off = ent_off + 4 + n_models * 8;
    let n_ents = u16_at(d, n_ents_off)? as usize;
    let mut pushables = 0;
    for i in 0..n_ents {
        let o = n_ents_off + 4 + i * cooked::ENTITY_RECORD_SIZE;
        let kind = u16_at(d, o + 2)? & 0xff & !cooked::ENTITY_KIND_WIDE_MOVE;
        pushables += (kind == ENTITY_KIND_PUSHABLE) as usize;
    }

    let logic_off = u32_at(d, cooked::HEADER_LOGIC_OFFSET)? as usize;
    let n_logic = u16_at(d, logic_off)? as usize;
    let recs = logic_off + cooked::LOGIC_SECTION_HEADER_SIZE;
    let (mut states, mut counters, mut slides, mut trains) = (0, 0, 0, 0);
    for i in 0..n_logic {
        let o = recs + i * cooked::LOGIC_RECORD_SIZE;
        let kind = *d.get(o)? & !cooked::LOGIC_KIND_WIDE;
        let brush = u16_at(d, o + 10)? as usize;
        let c = class(kind, false);
        states += (c & SKIP == 0) as usize;
        counters += 2 * ((c & COUNTED != 0) as usize + (c & HP != 0) as usize);
        // Version 11 stores all 32 multisource inputs, including partial gates.
        counters += 4 * (kind == l::LOGIC_MULTISOURCE) as usize;
        // Version 13 keeps a waiting scripted_sentence's ticks left.
        counters += 2 * (kind == l::LOGIC_SENTENCE) as usize;
        // Version 14 keeps env_beverage's remaining stock.
        counters += 2 * (kind == l::LOGIC_ENV_BEVERAGE) as usize;
        counters += 2 * has_return_clock(kind) as usize;
        // A door or button brush keeps its slide; one brush has one owner.
        slides +=
            (matches!(kind, l::LOGIC_FUNC_DOOR | l::LOGIC_FUNC_BUTTON) && brush < n_ents) as usize;
        trains += matches!(
            kind,
            l::LOGIC_FUNC_TRAIN | l::LOGIC_FUNC_TRACKTRAIN | l::LOGIC_FUNC_GUNTARGET
        ) as usize;
    }

    let prop_off = u32_at(d, cooked::HEADER_PROP_OFFSET)? as usize;
    let counts = u32_at(d, prop_off)?;
    let n_props = if counts & cooked::PROP_SPLIT_FORMAT != 0 {
        (counts & 0xffff) as usize
    } else {
        counts as usize
    };

    Some(
        // version, identity, the broken globals
        1 + 2 + 1 + 2 * DEAD_SLOTS
            // logic states, a zero run marker at worst for every other one
            + states + 1
            + counters
            + n_ents.div_ceil(8)
            + 2 * slides.min(n_ents)
            + 7 * pushables
            + 4 * SPRITE_WORDS
            + LIGHT_BYTES
            + 1 + EVENT_SLOTS * EVENT_BYTES
            + 1 + RENDER_SLOTS * RENDER_BYTES
            + 1 + trains.min(TRAIN_SLOTS) * TRAIN_BYTES
            + 1 + TRAM_BYTES
            + 1 + n_props.min(PROP_SLOTS) * PROP_BYTES,
    )
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A cooked map reduced to the three sections the identity reads.
    /// `logic` is (kind, brush, origin x), `ents` (submodel, kind, origin x),
    /// `props` the type words.
    fn blob(logic: &[(u8, u16, i32)], ents: &[(u16, u16, i32)], props: &[u16]) -> Vec<u8> {
        let mut d = std::vec![0u8; cooked::HEADER_SIZE];
        let put =
            |d: &mut Vec<u8>, at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());

        let ent_off = d.len() as u32;
        put(&mut d, cooked::HEADER_ENTITY_OFFSET, ent_off);
        d.extend_from_slice(&1u32.to_le_bytes()); // one model
        d.extend_from_slice(&[0; 8]);
        d.extend_from_slice(&(ents.len() as u32).to_le_bytes());
        for &(sub, kind, x) in ents {
            let mut r = [0u8; cooked::ENTITY_RECORD_SIZE];
            r[..2].copy_from_slice(&sub.to_le_bytes());
            r[2..4].copy_from_slice(&kind.to_le_bytes());
            r[4..8].copy_from_slice(&x.to_le_bytes());
            d.extend_from_slice(&r);
        }

        let prop_off = d.len() as u32;
        put(&mut d, cooked::HEADER_PROP_OFFSET, prop_off);
        d.extend_from_slice(
            &(cooked::PROP_SPLIT_FORMAT | (2 << 16) | props.len() as u32).to_le_bytes(),
        );
        for &ty in props {
            let mut r = [0u8; cooked::PROP_RECORD_SIZE];
            r[..2].copy_from_slice(&ty.to_le_bytes());
            d.extend_from_slice(&r);
        }

        let logic_off = d.len() as u32;
        put(&mut d, cooked::HEADER_LOGIC_OFFSET, logic_off);
        d.extend_from_slice(&(logic.len() as u16).to_le_bytes());
        d.extend_from_slice(&[0; cooked::LOGIC_SECTION_HEADER_SIZE - 2]);
        for &(kind, brush, x) in logic {
            let mut r = [0u8; cooked::LOGIC_RECORD_SIZE];
            r[0] = kind;
            r[10..12].copy_from_slice(&brush.to_le_bytes());
            r[28..32].copy_from_slice(&x.to_le_bytes());
            d.extend_from_slice(&r);
        }
        d
    }

    const LOGIC: [(u8, u16, i32); 4] = [(3, 1, 0), (7, 0xffff, 10), (3, 2, 20), (12, 3, 30)];
    const ENTS: [(u16, u16, i32); 3] = [(1, 2, 0), (2, 0x0102, 5), (3, 4, 9)];
    const PROPS: [u16; 3] = [5, 9, 0x4000 | 5];

    #[test]
    fn same_lists_same_identity_and_never_none() {
        let a = identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap();
        assert_eq!(a, identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap());
        assert_ne!(a, ID_NONE);
        assert!(applies(a, a));
    }

    #[test]
    fn positions_names_and_blend_do_not_change_it() {
        let a = identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap();
        let mut logic = LOGIC;
        logic[2].2 = 999;
        let mut ents = ENTS;
        ents[0].2 = -77;
        ents[1].1 = 0x7f02; // blend byte only
        assert_eq!(a, identity(&blob(&logic, &ents, &PROPS)).unwrap());
        // Nor do the flags that say a record's vectors live in a wide table.
        logic[1].0 |= cooked::LOGIC_KIND_WIDE;
        ents[2].1 |= cooked::ENTITY_KIND_WIDE_MOVE;
        assert_eq!(a, identity(&blob(&logic, &ents, &PROPS)).unwrap());
    }

    #[test]
    fn a_monsters_gag_flag_does_not_change_it() {
        let a = identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap();
        let mut props = PROPS;
        props[1] |= 0x0200;
        assert_eq!(a, identity(&blob(&LOGIC, &ENTS, &props)).unwrap());
        // A talker's always counted.
        let quiet = identity(&blob(&LOGIC, &ENTS, &[0x0201, 9])).unwrap();
        assert_ne!(quiet, identity(&blob(&LOGIC, &ENTS, &[1, 9])).unwrap());
    }

    #[test]
    fn an_inserted_dropped_or_reordered_record_changes_it() {
        let a = identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap();
        let mut inserted = LOGIC.to_vec();
        inserted.insert(1, (32, 5, 0)); // a fan that became live logic
        let mut swapped = LOGIC;
        swapped.swap(0, 1);
        let mut rebrushed = LOGIC;
        rebrushed[3].1 = 4;
        let others = [
            identity(&blob(&inserted, &ENTS, &PROPS)).unwrap(),
            identity(&blob(&LOGIC[..3], &ENTS, &PROPS)).unwrap(),
            identity(&blob(&swapped, &ENTS, &PROPS)).unwrap(),
            identity(&blob(&rebrushed, &ENTS, &PROPS)).unwrap(),
            identity(&blob(&LOGIC, &ENTS[..2], &PROPS)).unwrap(),
            identity(&blob(&LOGIC, &[(1, 2, 0), (2, 3, 5), (3, 4, 9)], &PROPS)).unwrap(),
            identity(&blob(&LOGIC, &ENTS, &[5, 9, 5])).unwrap(),
            identity(&blob(&LOGIC, &ENTS, &PROPS[..2])).unwrap(),
        ];
        for (i, b) in others.iter().enumerate() {
            assert_ne!(a, *b, "case {i}");
            assert!(!applies(*b, a), "case {i}");
        }
    }

    #[test]
    fn a_capture_without_an_identity_or_onto_an_untagged_map_never_applies() {
        let a = identity(&blob(&LOGIC, &ENTS, &PROPS)).unwrap();
        assert!(!applies(ID_NONE, a));
        assert!(!applies(ID_NONE, ID_NONE));
        assert!(!applies(a, ID_NONE));
    }

    #[test]
    fn timed_returns_fit_even_without_a_sliding_brush() {
        use crate::logic as l;
        let empty = blob(&[], &[], &[]);
        for kind in [
            l::LOGIC_FUNC_BUTTON,
            l::LOGIC_FUNC_DOOR,
            l::LOGIC_TRIGGER_MULTIPLE,
            l::LOGIC_SCRIPTED,
        ] {
            let record = blob(&[(kind, 0xffff, 0)], &[], &[]);
            assert_eq!(
                capture_bound(&record).unwrap(),
                capture_bound(&empty).unwrap() + 3
            );
        }
        let once = blob(&[(l::LOGIC_TRIGGER_ONCE, 0xffff, 0)], &[], &[]);
        assert_eq!(
            capture_bound(&once).unwrap(),
            capture_bound(&empty).unwrap() + 1
        );
    }

    #[test]
    fn each_dispenser_needs_its_state_and_a_stock_word() {
        let empty = blob(&[], &[], &[]);
        let machine = blob(&[(crate::logic::LOGIC_ENV_BEVERAGE, 0xffff, 0)], &[], &[]);
        assert_eq!(
            capture_bound(&machine).unwrap(),
            capture_bound(&empty).unwrap() + 3
        );
    }

    #[test]
    fn multisource_keeps_both_input_words_in_addition_to_state() {
        let d = blob(&[(crate::logic::LOGIC_MULTISOURCE, 0xffff, 0)], &[], &[]);
        let empty = blob(&[], &[], &[]);
        assert_eq!(
            capture_bound(&d).unwrap(),
            capture_bound(&empty).unwrap() + 5
        );
    }

    #[test]
    fn the_capture_bound_counts_what_a_capture_can_hold() {
        let d = blob(&LOGIC, &ENTS, &PROPS);
        // Every record keeps a state (two trigger_onces, a trigger_auto and
        // an item); none counts, slides or is a train. Three entities, three
        // monsters.
        let fixed = 1
            + 2
            + 1
            + 2 * DEAD_SLOTS
            + 4 * SPRITE_WORDS
            + LIGHT_BYTES
            + 1
            + EVENT_SLOTS * EVENT_BYTES
            + 1
            + RENDER_SLOTS * RENDER_BYTES
            + 1
            + 1
            + TRAM_BYTES
            + 1;
        let states = LOGIC
            .iter()
            .filter(|r| class(r.0, false) & SKIP == 0)
            .count();
        let bound = capture_bound(&d).unwrap();
        assert_eq!(bound, fixed + states + 1 + 1 + PROPS.len() * PROP_BYTES);
        // Cut inside the last logic record's brush word.
        let cut = d.len() - cooked::LOGIC_RECORD_SIZE + 11;
        assert!(capture_bound(&d[..cut]).is_none());
    }

    /// Every cooked map's bound against the runtime buffer: with
    /// `HLPSX_ROOMS=<repo>/data/rooms` set, prints each map's bound and fails
    /// when one does not fit.
    #[test]
    fn cooked_maps_fit_the_capture_buffer() {
        let Some(dir) = std::env::var_os("HLPSX_ROOMS") else {
            return;
        };
        let mut worst = 0;
        let mut rows = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let e = entry.unwrap();
            let d = std::fs::read(e.path()).unwrap();
            if d.len() < 4 || &d[..3] != b"HLM" {
                continue;
            }
            let bound = capture_bound(&d).unwrap();
            worst = worst.max(bound);
            rows.push((bound, e.file_name().to_string_lossy().into_owned()));
        }
        assert!(!rows.is_empty(), "no cooked maps found in {dir:?}");
        rows.sort();
        for (bound, name) in &rows {
            std::println!("capture bound {bound:5} {name}");
        }
        assert!(
            worst <= CAPACITY,
            "worst capture bound {worst} > {CAPACITY}"
        );
    }

    #[test]
    fn a_short_blob_has_no_identity() {
        let d = blob(&LOGIC, &ENTS, &PROPS);
        // Cut inside the last logic record's brush word.
        let cut = d.len() - cooked::LOGIC_RECORD_SIZE + 11;
        assert!(identity(&d[..cut]).is_none());
        assert!(identity(&d[..cut + 1]).is_some());
    }
}
