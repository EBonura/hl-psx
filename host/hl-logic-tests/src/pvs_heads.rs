//! Compare packed PVS heads with the independent two-table walk. Keep both
//! buffers live across row and map changes to exercise stale group clearing.
use crate::{map::Map, pvs_compile::compile_faces_capped};
use psx_goldsrc::pvs_faces::{
    FaceBuffers, FaceSummary, EMPTY_PVS_FACE_REC, PVS_GROUP_LIQUID, PVS_LINK_END,
};
use std::collections::HashSet;

fn buffers(packed: bool) -> FaceBuffers<'static> {
    FaceBuffers {
        indices: vec![0; 3744].leak(),
        next: vec![0; 3744].leak(),
        records: vec![EMPTY_PVS_FACE_REC; 1024].leak(),
        marks: vec![0; 272].leak(),
        group_first: vec![PVS_LINK_END; 2816].leak(),
        group_face: vec![PVS_LINK_END; if packed { 0 } else { 2816 }].leak(),
        active_groups: vec![0; 1344].leak(),
        animated_textures: vec![0; 8].leak(),
    }
}

fn borrow<'a>(f: &'a mut FaceBuffers<'_>) -> FaceBuffers<'a> {
    FaceBuffers {
        indices: f.indices,
        next: f.next,
        records: f.records,
        marks: f.marks,
        group_first: f.group_first,
        group_face: f.group_face,
        active_groups: f.active_groups,
        animated_textures: f.animated_textures,
    }
}

fn check(
    m: &Map,
    row: &[u8],
    prev: usize,
    a: &mut FaceBuffers<'_>,
    b: &mut FaceBuffers<'_>,
) -> FaceSummary {
    let anim = [0x55555555; 8];
    let s = m.compile_visible_faces(row, &anim, prev, borrow(a));
    let reference = compile_faces_capped(m, row, &anim, prev, borrow(b));
    assert_eq!(s, reference);
    let n = s.face_count;
    let r = n.min(a.records.len());
    assert_eq!(a.indices[..n], b.indices[..n]);
    assert_eq!(a.next[..n], b.next[..n]);
    assert_eq!(a.records[..r], b.records[..r]);
    assert_eq!(a.animated_textures, b.animated_textures);
    assert_eq!(a.marks, b.marks);
    assert_eq!(
        a.active_groups[..s.group_count],
        b.active_groups[..s.group_count]
    );
    for (g, &head) in a.group_first.iter().enumerate() {
        let face = b.group_face[g];
        let expected = if face == PVS_LINK_END {
            PVS_LINK_END
        } else {
            b.group_first[g] | (face & PVS_GROUP_LIQUID)
        };
        assert_eq!(head, expected, "group {g}");
    }
    s
}

#[test]
#[ignore = "requires all cooked rooms in HLPSX_ROOMS"]
fn packed_heads_match_every_visible_row() {
    let rooms = std::path::PathBuf::from(std::env::var_os("HLPSX_ROOMS").unwrap());
    let (mut a, mut b) = (buffers(true), buffers(false));
    let (mut rows, mut wet, mut prev) = (0, 0, 0);
    for map in 0..103 {
        let bytes = std::fs::read(rooms.join(format!("room_{}.psxc", 2 * map))).unwrap();
        let words = bytes
            .chunks(4)
            .map(|c| {
                let mut w = [0; 4];
                w[..c.len()].copy_from_slice(c);
                u32::from_le_bytes(w)
            })
            .collect::<Vec<_>>()
            .leak();
        // Map mirrors the game's permanently resident, word-aligned room.
        let m =
            Map::load(unsafe { core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len()) });
        let w = m.n_visleaves.div_ceil(8);
        let mut last = vec![0; w];
        let mut seen = HashSet::new();
        let mut compare = |row: &[u8]| {
            if !seen.insert(row.to_vec()) {
                return;
            }
            let s = check(&m, row, prev, &mut a, &mut b);
            prev = s.group_count;
            rows += 1;
            wet += usize::from(s.has_translucent);
        };
        for leaf in 1..=m.n_visleaves {
            let mut row = vec![0; w];
            if m.paired_pvs() {
                assert!(m.decode_paired_pvs(leaf, &mut row, false));
            } else {
                let (off, _, _) = m.leaf(leaf);
                if off < 0 {
                    row.fill(255);
                } else {
                    psx_pack::visibility::decode_clamped(m.vis(), off as usize, &mut row);
                }
            }
            compare(&row);
            if m.leaf_liquid(leaf) != 0 {
                for (d, &s) in last.iter_mut().zip(&row) {
                    *d |= s;
                }
                compare(&last);
            }
            last = row;
        }
        compare(&vec![0; w]);
        compare(&vec![255; w]);
    }
    assert!(wet > 0);
    eprintln!("103 rooms, {rows} unique rows including {wet} liquid rows");
}
