//! The world of one cooked room, as the cook's own checks read it: the tree, the visibility rows and
//! the faces, in the game's order and with its rounding.

use crate::Result;
use hl_format::map;
use std::collections::BTreeSet;

pub(crate) type Vector = [f64; 3];

pub(crate) fn sub(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[derive(Clone, Copy)]
pub(crate) struct Plane {
    pub(crate) normal: Vector,
    pub(crate) distance: f64,
}

impl Plane {
    pub(crate) fn side(&self, v: Vector) -> f64 {
        dot(self.normal, v) - self.distance
    }

    pub(crate) fn flipped(&self) -> Plane {
        Plane {
            normal: self.normal.map(|n| -n),
            distance: -self.distance,
        }
    }
}

pub(crate) const POLYGON_CAP: usize = 40;

#[derive(Clone, Copy)]
pub(crate) struct Polygon {
    pub(crate) len: usize,
    pub(crate) points: [Vector; POLYGON_CAP],
}

impl Polygon {
    pub(crate) fn new(points: &[Vector]) -> Polygon {
        let mut polygon = Polygon {
            len: points.len(),
            points: [[0.0; 3]; POLYGON_CAP],
        };
        polygon.points[..points.len()].copy_from_slice(points);
        polygon
    }

    pub(crate) fn points(&self) -> &[Vector] {
        &self.points[..self.len]
    }
}

pub(crate) struct Face {
    pub(crate) plane: Plane,
    pub(crate) polygons: Vec<Polygon>,
    pub(crate) bounds: (Vector, Vector),
    /// The game lists it: it has something to draw.
    pub(crate) listed: bool,
    pub(crate) flags: u8,
    /// Of the sphere the record states.
    pub(crate) radius: usize,
}

pub(crate) struct Node {
    pub(crate) plane: Plane,
    pub(crate) children: [i32; 2],
}

pub(crate) struct World {
    pub(crate) nodes: Vec<Node>,
    pub(crate) faces: Vec<Face>,
    /// Where the face records start in the room.
    pub(crate) records: usize,
    /// Per leaf, from 1: its faces in file order and its visibility row.
    pub(crate) marks: Vec<Vec<usize>>,
    pub(crate) rows: Vec<Vec<u64>>,
    /// The inbound tram's track, on its maps.
    pub(crate) track: Vec<Vector>,
}

pub(crate) fn empty_box() -> (Vector, Vector) {
    ([f64::MAX; 3], [f64::MIN; 3])
}

pub(crate) fn grow(bounds: &mut (Vector, Vector), v: Vector) {
    for k in 0..3 {
        bounds.0[k] = bounds.0[k].min(v[k]);
        bounds.1[k] = bounds.1[k].max(v[k]);
    }
}

/// Little-endian reads over one cooked room; the cook just wrote it, so a bad offset is a bug.
struct Room<'a>(&'a [u8]);

impl Room<'_> {
    fn half(&self, at: usize) -> usize {
        u16::from_le_bytes(self.0[at..at + 2].try_into().unwrap()) as usize
    }
    fn short(&self, at: usize) -> i32 {
        self.half(at) as u16 as i16 as i32
    }
    fn word(&self, at: usize) -> usize {
        self.int(at) as u32 as usize
    }
    fn int(&self, at: usize) -> i32 {
        i32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
    }
}

pub(crate) fn parse(data: &[u8]) -> Result<World> {
    if data.get(..4) != Some(b"HLMK") {
        return Err("not an HLMK room".into());
    }
    let room = Room(data);
    let align = |v: usize| (v + 3) & !3;
    let vertices = map::HEADER_SIZE;
    let loops_head = vertices + room.word(map::HEADER_VERT_COUNT_OFFSET) * 6;
    let loops = align(loops_head + 4);
    let triangles = align(loops + room.word(loops_head) * 5);
    let face_counts = room.word(map::HEADER_FACE_COUNT_OFFSET) as u32;
    let face_count = map::face_count(face_counts);
    let bsp = room.word(map::HEADER_BSP_OFFSET);
    let planes = room.word(bsp);
    let (generic, axial) = (planes & 0xffff, planes >> 16);
    let groups = room.word(bsp + 4);
    let node_count = room.word(bsp + 8);
    let leaf_counts = room.word(bsp + 12);
    let (leaf_count, visible) = (leaf_counts & 0xffff, leaf_counts >> 16);
    let mark_count = room.word(bsp + 16);
    let vis_len = room.word(bsp + 20);
    let axial_at = bsp + 24;
    let generic_at = axial_at + axial * 4;
    let groups_at = generic_at + generic * 10;
    let faces_at = align(groups_at + groups * 2);
    let wide_at = faces_at + face_count * map::FACE_RECORD_SIZE;
    let nodes_at = wide_at + (face_counts >> 16) as usize * 8;
    let leaves_at = nodes_at + node_count * 6;
    let marks_at = align(leaves_at + leaf_count * map::LEAF_RECORD_SIZE);
    let vis_at = align(marks_at + mark_count * 2);

    let plane = |tag: usize, index: usize| {
        if tag != 0 {
            let mut normal = [0.0; 3];
            normal[tag - 1] = 1.0;
            let distance = room.int(axial_at + index * 4) as f64 / 32.0;
            Plane { normal, distance }
        } else {
            let at = generic_at + index * 10;
            Plane {
                normal: [0, 1, 2].map(|k| room.short(at + 2 * k) as f64 / 16384.0),
                distance: room.int(at + 6) as f64 / 32.0,
            }
        }
    };
    let vertex = |index: usize| {
        let at = vertices + (index & 0x3fff) * 6;
        [0, 1, 2].map(|k| room.short(at + 2 * k) as f64)
    };

    let mut faces = Vec::with_capacity(face_count);
    for face in 0..face_count {
        let at = faces_at + face * map::FACE_RECORD_SIZE;
        let first = room.half(at);
        let count = room.half(at + 2) & map::FACE_COUNT_MASK as usize;
        let group = room.half(at + 4) & map::FACE_GROUP_MASK as usize;
        let flags = data[at + 11];
        let packed = room.half(groups_at + group * 2);
        let mut face_plane = plane(packed >> 13 & 3, packed & 0x1fff);
        if packed & 0x8000 != 0 {
            face_plane = face_plane.flipped();
        }
        let corner = |i: usize| vertex(room.half(loops + 4 * i));
        let mut polygons = Vec::new();
        if flags & 0x10 != 0 {
            // Patch records: four corners, the last marked when the patch is a triangle.
            for patch in 0..count {
                let base = first + 4 * patch;
                let corners = if room.half(loops + 4 * (base + 3)) & 0x8000 != 0 {
                    3
                } else {
                    4
                };
                let points: Vec<_> = (base..base + corners).map(corner).collect();
                polygons.push(Polygon::new(&points));
            }
        } else if flags & 1 != 0 {
            // A loop of any length, as a fan.
            for i in 1..count.saturating_sub(1) {
                polygons.push(Polygon::new(&[
                    corner(first),
                    corner(first + i),
                    corner(first + i + 1),
                ]));
            }
        } else {
            for triangle in first..first + count {
                let at = triangles + triangle * 16;
                let points = [0, 1, 2].map(|k| vertex(room.half(at + 2 * k)));
                polygons.push(Polygon::new(&points));
            }
        }
        let mut bounds = empty_box();
        for polygon in &polygons {
            for point in polygon.points() {
                grow(&mut bounds, *point);
            }
        }
        faces.push(Face {
            plane: face_plane,
            polygons,
            bounds,
            listed: count != 0,
            flags,
            radius: match data[at + 9] {
                0 => room.half(wide_at + room.half(at + 6) * 8 + 6),
                radius => radius as usize,
            },
        });
    }

    let nodes = (0..node_count)
        .map(|node| {
            let at = nodes_at + node * 6;
            let reference = room.half(at);
            Node {
                plane: plane(reference >> 14, reference & 0x3fff),
                children: [room.short(at + 2), room.short(at + 4)],
            }
        })
        .collect();

    let row_words = visible / 64 + 1;
    let row_bytes = visible.div_ceil(8);
    let mut marks = vec![Vec::new()];
    let mut rows = vec![vec![0u64; row_words]];
    for leaf in 1..=visible {
        let at = leaves_at + leaf * map::LEAF_RECORD_SIZE;
        let first = room.half(at + 4);
        let count = map::leaf_mark_count(room.half(at + 6) as u16) as usize;
        let mut seen = BTreeSet::new();
        let list: Vec<usize> = (first..(first + count).min(mark_count))
            .map(|mark| room.half(marks_at + mark * 2))
            .filter(|&face| face < face_count && seen.insert(face))
            .collect();
        marks.push(list);
        let mut row = vec![0u8; row_bytes];
        let leaves = &data[leaves_at..leaves_at + (visible + 1) * map::LEAF_RECORD_SIZE];
        let vis = &data[vis_at..vis_at + vis_len];
        if !hl_format::pvs_pair::decode(vis, leaves, leaf, row_bytes, &mut row, false) {
            return Err(format!("leaf {leaf} has no visibility row").into());
        }
        // Row bit 0 is leaf 1; here bit `leaf` is the leaf.
        let mut words = vec![0u64; row_words];
        for other in (0..visible).filter(|i| row[i >> 3] >> (i & 7) & 1 != 0) {
            words[(other + 1) >> 6] |= 1 << ((other + 1) & 63);
        }
        rows.push(words);
    }

    let tram = room.word(map::HEADER_TRAM_OFFSET);
    let way = room.half(tram + 2) & !(map::TRAM_GRAPH_BIT as usize);
    let track = (0..way)
        .map(|i| [0, 1, 2].map(|k| room.int(tram + 24 + i * 12 + k * 4) as f64))
        .collect();

    Ok(World {
        nodes,
        faces,
        records: faces_at,
        marks,
        rows,
        track,
    })
}

impl World {
    /// The game's own walk (`Map::node_side_q5`): an eye on the plane is in front.
    pub(crate) fn leaf_at(&self, eye: Vector) -> usize {
        let mut node = 0;
        while node >= 0 {
            let n = &self.nodes[node as usize];
            node = n.children[usize::from(n.plane.side(eye) < 0.0)];
        }
        (-node - 1) as usize
    }

    /// The faces the game lists for `leaf`, in its order (`Map::compile_visible_faces`).
    pub(crate) fn listed(&self, leaf: usize) -> Vec<usize> {
        let mut seen = vec![false; self.faces.len()];
        let mut list = Vec::new();
        for other in (1..self.marks.len()).filter(|l| self.rows[leaf][l >> 6] >> (l & 63) & 1 != 0)
        {
            for &face in &self.marks[other] {
                if !std::mem::replace(&mut seen[face], true) && self.faces[face].listed {
                    list.push(face);
                }
            }
        }
        list
    }
}
