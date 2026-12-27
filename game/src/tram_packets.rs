//! Projected depths occupy the front of the buffer. Cache the tram's mixed
//! GT3/GT4 stream backwards from its word-aligned end. A smaller map can
//! use more entries, a full map never writes a packet into a live depth.
use core::mem::size_of;
use psx_gpu::prim::{QuadTexturedGouraud, TriTexturedGouraud};

pub const QUADS: usize = 8;

#[repr(C)]
pub struct Triangle {
    pub packet: TriTexturedGouraud,
    pub otz: u16,
    _pad: u16,
}

#[repr(C)]
pub struct Quad {
    pub packet: QuadTexturedGouraud,
    pub otz: u16,
    pub after_tris: u16,
}

const _: () = assert!(core::mem::align_of::<Triangle>() == 4 && core::mem::align_of::<Quad>() == 4);

#[repr(C, align(4))]
pub struct Depth<const N: usize>(pub [u16; N]);

impl<const N: usize> Depth<N> {
    /// Zero disables all capture, including the floor quads.
    pub const fn triangle_capacity(vertices: usize) -> usize {
        let unused = (N & !1).saturating_sub(vertices) * 2;
        unused.saturating_sub(size_of::<Quad>() * QUADS) / size_of::<Triangle>()
    }

    /// The map must allow capture, and i must be below QUADS.
    #[inline(always)]
    pub const unsafe fn quad(depth: *mut Self, i: usize) -> *mut Quad {
        depth
            .cast::<u16>()
            .add(N & !1)
            .cast::<Quad>()
            .sub(QUADS)
            .add(i)
    }

    /// The caller checks i against this map's triangle_capacity.
    #[inline(always)]
    pub unsafe fn triangle(depth: *mut Self, i: usize) -> *mut Triangle {
        Self::quad(depth, 0).cast::<Triangle>().sub(i + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disjoint_even_when_capacity_is_odd() {
        type Odd = Depth<501>;
        let mut depth = Depth([0xbeef; 501]);
        for vertices in 0..=502 {
            let count = Odd::triangle_capacity(vertices);
            if count != 0 {
                let end = depth.0.as_ptr() as usize + 2 * 500;
                let quad = unsafe { Odd::quad(&mut depth, QUADS - 1) };
                let tri = unsafe { Odd::triangle(&mut depth, count - 1) };
                assert_eq!(quad as usize + size_of::<Quad>(), end);
                assert_eq!(tri as usize % 4, 0);
                let gap = tri as usize - depth.0.as_ptr() as usize - vertices * 2;
                assert!(gap < size_of::<Triangle>());
            } else {
                assert!(vertices * 2 + size_of::<Quad>() * QUADS + size_of::<Triangle>() > 1000);
            }
        }
    }
    #[test]
    #[ignore = "requires all cooked rooms in HLPSX_ROOMS"]
    fn tram_depth_tail_is_unused_by_raw_triangles_and_loops() {
        let rooms = std::path::PathBuf::from(std::env::var_os("HLPSX_ROOMS").unwrap());
        let mut capacity = 0;
        let mut trams = Vec::new();
        for map in 0..103 {
            let bytes = std::fs::read(rooms.join(format!("room_{}.psxc", 2 * map))).unwrap();
            let words = bytes
                .chunks(4)
                .map(|b| {
                    let mut w = [0; 4];
                    w[..b.len()].copy_from_slice(b);
                    u32::from_le_bytes(w)
                })
                .collect::<Vec<_>>()
                .leak();
            let m = crate::map::Map::load(unsafe {
                core::slice::from_raw_parts(words.as_ptr().cast(), bytes.len())
            });
            let vertices = m.vertex_count();
            capacity = capacity.max(vertices);
            if m.tram_submodel == 0 || m.tram_submodel >= m.n_models {
                continue;
            }
            for t in 0..m.n_tris {
                for i in m.tri_idx(t) {
                    assert!((i as usize) < vertices, "room {map}, tri {t}");
                }
            }
            for f in 0..m.n_faces {
                if m.face_is_loop(f) {
                    let (first, count) = m.face_tris(f);
                    for v in first..first + count {
                        assert!(
                            (m.loop_vert_idx(v) as usize) < vertices,
                            "room {map}, face {f}"
                        );
                    }
                }
            }
            trams.push((map, vertices));
        }
        eprintln!("depth capacity {capacity}, tram rooms {trams:?}");
        assert!(trams.len() >= 5);
        for (map, vertices) in trams {
            let bytes = (capacity & !1).saturating_sub(vertices) * 2;
            let count = bytes.saturating_sub(size_of::<Quad>() * QUADS) / size_of::<Triangle>();
            assert!(count > 0, "room {map}");
            if map <= 5 {
                assert!(count >= 128, "inbound room {map}");
            }
        }
    }
}
