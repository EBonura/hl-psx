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
        // Bits 10 and 11 of the type word are Look flags (WAIT_TILL_SEEN, a talk prisoner), not
        // which actor holds the slot: a capture stays valid across them.
        h = step(h, u16_at(d, prop_off + 4 + i * cooked::PROP_RECORD_SIZE)? & !0x0c00);
    }
    h = step(h, n_sprites);
    Some(finish(h))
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
        let put = |d: &mut Vec<u8>, at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());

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
        d.extend_from_slice(&(cooked::PROP_SPLIT_FORMAT | (2 << 16) | props.len() as u32).to_le_bytes());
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
    fn a_short_blob_has_no_identity() {
        let d = blob(&LOGIC, &ENTS, &PROPS);
        // Cut inside the last logic record's brush word.
        let cut = d.len() - cooked::LOGIC_RECORD_SIZE + 11;
        assert!(identity(&d[..cut]).is_none());
        assert!(identity(&d[..cut + 1]).is_some());
    }
}
