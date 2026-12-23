//! Which world faces an eye inside the inbound tram can see, by camera cell.
//!
//! A leaf's visibility row covers every eye in the leaf, and the tram's leaves are long. For each
//! (leaf, 64-unit cell) the riding eye can be in, this follows the portals of the cooked BSP out of
//! that cell with exact separating planes, as a visibility compiler does for a whole leaf, and
//! lists the faces of the leaf's row that no eye in the cell can see. Only the world tree blocks:
//! movers, doors, glass and models never hide anything here. Every shortcut keeps a face rather
//! than dropping it. The result depends only on the cooked room (IEEE add, multiply, divide and
//! square root, no thread order), so every host writes the same bytes.
//!
//! The section goes at the end of the room, before any speech window:
//! `u32 keys[n] | (u16 leaf words, u16 cell words)[n] | words | u32 n | u32 bytes | "TVC1"`.
//! Keys ascend. A leaf's words are its listed face count, then for every 32 listed faces a word of
//! those that vary between its cells and a word of those they all hide; a cell's words are its
//! varying bits in order, one for hidden. Faces are in the order the game lists them for the leaf.

#[path = "../../shared/tram_cells.rs"]
mod format;

use crate::room_world::{
    dot, empty_box, grow, parse, sub, Face, Plane, Polygon, Vector, World, POLYGON_CAP,
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Maps the inbound ride moves through. The car is parked when c0a0e loads.
pub(crate) const RIDE: [&str; 5] = ["c0a0", "c0a0a", "c0a0b", "c0a0c", "c0a0d"];

/// Portal steps a cell may take. A branch that runs out keeps all it could still reach.
const STEP_LIMIT: u64 = 1_000_000;
/// Where an eye can be about the car's pivot: along, across, and from crouched to jumping.
const ALONG: i32 = 140;
const ACROSS: i32 = 54;
const HEIGHT: (i32, i32) = (36, 112);

/// Slack for windows, for exact separating planes, and for faces, in units.
const WINDOW: f64 = 0.05;
const EXACT: f64 = 1e-5;
const FACE: f64 = 1.0;
/// How far past an opening another leaf still counts as beside it. Rounding can close a leaf thinner
/// than this, and sight then passes straight to the next.
const THIN: f64 = 1.0;

fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Whether the whole box is farther than `slack` behind the plane.
fn hides_box(plane: &Plane, (low, high): &(Vector, Vector), slack: f64) -> bool {
    let mut side = -plane.distance;
    for k in 0..3 {
        side += plane.normal[k]
            * if plane.normal[k] > 0.0 {
                high[k]
            } else {
                low[k]
            };
    }
    side < -slack
}

impl Polygon {
    /// A square far larger than any map, on `plane`.
    fn on_plane(plane: &Plane) -> Polygon {
        const REACH: f64 = 70_000.0;
        let up = if plane.normal[2].abs() < 0.7 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let u = cross(up, plane.normal);
        let length = dot(u, u).sqrt();
        let u = u.map(|c| c / length);
        let v = cross(plane.normal, u);
        let corner = |a: f64, b: f64| {
            [0, 1, 2].map(|k| plane.normal[k] * plane.distance + REACH * (a * u[k] + b * v[k]))
        };
        Polygon::new(&[
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ])
    }

    /// Keep the part no farther than `slack` behind `plane`. A polygon that would outgrow its
    /// storage stays whole.
    fn clip(&mut self, plane: &Plane, slack: f64) {
        let n = self.len;
        if n == 0 {
            return;
        }
        let mut sides = [0.0; POLYGON_CAP];
        let (mut behind, mut front) = (false, false);
        for (side, point) in sides.iter_mut().zip(self.points()) {
            *side = plane.side(*point) + slack;
            behind |= *side < 0.0;
            front |= *side >= 0.0;
        }
        if !behind || (front && n + 1 >= POLYGON_CAP) {
            return;
        }
        let mut kept = [[0.0; 3]; POLYGON_CAP];
        let mut len = 0;
        for i in 0..n {
            let j = if i + 1 == n { 0 } else { i + 1 };
            if sides[i] >= 0.0 {
                kept[len] = self.points[i];
                len += 1;
            }
            if (sides[i] >= 0.0) != (sides[j] >= 0.0) {
                let t = sides[i] / (sides[i] - sides[j]);
                let along = sub(self.points[j], self.points[i]);
                kept[len] = [0, 1, 2].map(|k| self.points[i][k] + t * along[k]);
                len += 1;
            }
        }
        self.len = if len < 3 { 0 } else { len };
        self.points[..len].copy_from_slice(&kept[..len]);
    }
}

/// An opening from one leaf into `to`; the plane faces `to`.
struct Portal {
    plane: Plane,
    window: Polygon,
    to: usize,
}

/// The room with its openings.
struct Openings {
    room: World,
    /// Per leaf, from 1: its openings, bounding planes and the box around the faces near it.
    portals: Vec<Vec<Portal>>,
    volumes: Vec<Vec<Plane>>,
    boxes: Vec<(Vector, Vector)>,
    /// Per leaf, the faces that touch it, and per face those leaves. A face can be on file only for
    /// a leaf so thin that rounding closed its openings, and is then seen from the leaves beside it.
    near: Vec<Vec<usize>>,
    face_leaves: Vec<Vec<usize>>,
}

impl Openings {
    fn new(room: World) -> Openings {
        let leaves = room.marks.len();
        let mut world = Openings {
            room,
            portals: (0..leaves).map(|_| Vec::new()).collect(),
            volumes: vec![Vec::new(); leaves],
            boxes: Vec::new(),
            near: Vec::new(),
            face_leaves: Vec::new(),
        };
        world.place_faces();
        world.open_portals(0, &mut Vec::new());
        world
    }

    /// The parts of `window`, a polygon on an ancestor's plane, in each leaf under `node`.
    fn spread(&self, node: i32, window: Polygon, out: &mut Vec<(usize, Polygon)>) {
        if window.len == 0 {
            return;
        }
        if node < 0 {
            out.push(((-node - 1) as usize, window));
            return;
        }
        let node = &self.room.nodes[node as usize];
        let (mut front, mut back) = (window, window);
        front.clip(&node.plane, THIN);
        back.clip(&node.plane.flipped(), THIN);
        self.spread(node.children[0], front, out);
        self.spread(node.children[1], back, out);
    }

    /// Find the leaves each face touches, those it is on file for among them.
    fn place_faces(&mut self) {
        let leaves = self.room.marks.len();
        let mut near: Vec<BTreeSet<usize>> = self
            .room
            .marks
            .iter()
            .map(|m| m.iter().copied().collect())
            .collect();
        for (index, face) in self.room.faces.iter().enumerate() {
            for polygon in &face.polygons {
                let mut left = vec![(0, *polygon)];
                while let Some((node, polygon)) = left.pop() {
                    if polygon.len == 0 {
                        continue;
                    }
                    if node < 0 {
                        let leaf = (-node - 1) as usize;
                        if (1..leaves).contains(&leaf) {
                            near[leaf].insert(index);
                        }
                        continue;
                    }
                    let node = &self.room.nodes[node as usize];
                    let (mut front, mut back) = (polygon, polygon);
                    front.clip(&node.plane, FACE);
                    back.clip(&node.plane.flipped(), FACE);
                    left.push((node.children[0], front));
                    left.push((node.children[1], back));
                }
            }
        }
        self.boxes = vec![empty_box(); leaves];
        self.face_leaves = vec![Vec::new(); self.room.faces.len()];
        for (leaf, faces) in near.iter().enumerate() {
            for &face in faces {
                self.face_leaves[face].push(leaf);
                let bounds = self.room.faces[face].bounds;
                if bounds.0[0] <= bounds.1[0] {
                    grow(&mut self.boxes[leaf], bounds.0);
                    grow(&mut self.boxes[leaf], bounds.1);
                }
            }
        }
        self.near = near.into_iter().map(|n| n.into_iter().collect()).collect();
    }

    fn open_portals(&mut self, node: usize, above: &mut Vec<Plane>) {
        let plane = self.room.nodes[node].plane;
        let children = self.room.nodes[node].children;
        let mut window = Polygon::on_plane(&plane);
        for ancestor in above.iter() {
            window.clip(ancestor, THIN);
        }
        let in_world = 1..self.portals.len();
        let mut fronts = Vec::new();
        self.spread(children[0], window, &mut fronts);
        for (front, window) in fronts {
            let mut backs = Vec::new();
            if in_world.contains(&front) {
                self.spread(children[1], window, &mut backs);
            }
            for (back, window) in backs {
                if in_world.contains(&back) && back != front {
                    self.portals[front].push(Portal {
                        plane: plane.flipped(),
                        window,
                        to: back,
                    });
                    self.portals[back].push(Portal {
                        plane,
                        window,
                        to: front,
                    });
                }
            }
        }
        for (side, child) in children.into_iter().enumerate() {
            above.push(if side == 0 { plane } else { plane.flipped() });
            if child >= 0 {
                self.open_portals(child as usize, above);
            } else if in_world.contains(&((-child - 1) as usize)) {
                self.volumes[(-child - 1) as usize] = above.clone();
            }
            above.pop();
        }
    }

    /// Every (leaf, cell) an eye in the car can be in along the track.
    fn cells(&self) -> Vec<(usize, [i32; 3])> {
        const STEP: f64 = 24.0;
        const HALF_CAR: f64 = 64.0;
        let mut at = vec![0.0];
        for pair in self.room.track.windows(2) {
            let along = sub(pair[1], pair[0]);
            at.push(at[at.len() - 1] + dot(along, along).sqrt());
        }
        let length = at[at.len() - 1];
        let position = |distance: f64| {
            let distance = distance.clamp(0.0, length);
            let i = at
                .partition_point(|&a| a <= distance)
                .clamp(1, self.room.track.len() - 1);
            let span = (at[i] - at[i - 1]).max(1e-9);
            let t = (distance - at[i - 1]) / span;
            let along = sub(self.room.track[i], self.room.track[i - 1]);
            [0, 1, 2].map(|k| self.room.track[i - 1][k] + t * along[k])
        };
        let mut cells = BTreeSet::new();
        for step in 0..=(length / STEP) as usize {
            let distance = step as f64 * STEP;
            let car = position(distance);
            let chord = sub(position(distance + HALF_CAR), position(distance - HALF_CAR));
            let flat = (chord[0] * chord[0] + chord[2] * chord[2]).sqrt();
            if flat < 1.0 {
                continue;
            }
            let (fx, fz) = (chord[0] / flat, chord[2] / flat);
            for along in (-ALONG..=ALONG).step_by(20) {
                for across in (-ACROSS..=ACROSS).step_by(18) {
                    for height in (HEIGHT.0..=HEIGHT.1).step_by(19) {
                        let (a, c) = (along as f64, across as f64);
                        let eye = [
                            (car[0] + a * fx - c * fz).round(),
                            (car[1] + height as f64).round(),
                            (car[2] + a * fz + c * fx).round(),
                        ];
                        let leaf = self.room.leaf_at(eye);
                        if (1..self.room.marks.len()).contains(&leaf) {
                            let cell = eye.map(|v| v as i32 >> format::CELL_SHIFT);
                            cells.insert((leaf, cell));
                        }
                    }
                }
            }
        }
        cells.into_iter().collect()
    }
}

/// Planes with all of `source` behind and all of `pass` in front, or the reverse when `flip`:
/// what a line leaving `source` through `pass` can reach is in front of every one.
fn separating(source: &Polygon, pass: &Polygon, flip: bool, out: &mut Vec<Plane>) {
    let n = source.len;
    for i in 0..n {
        let next = if i + 1 == n { 0 } else { i + 1 };
        let edge = sub(source.points[next], source.points[i]);
        let edge_length = dot(edge, edge).sqrt().max(1.0);
        for &point in pass.points() {
            let normal = cross(edge, sub(point, source.points[i]));
            let length = dot(normal, normal).sqrt();
            if length < 1e-3 * edge_length {
                continue;
            }
            let normal = normal.map(|c| c / length);
            let mut plane = Plane {
                normal,
                distance: dot(normal, point),
            };
            let others = (0..n).filter(|&k| k != i && k != next);
            let Some(side) = others
                .map(|k| plane.side(source.points[k]))
                .find(|side| side.abs() > EXACT)
            else {
                continue;
            };
            if side > 0.0 {
                plane = plane.flipped();
            }
            if source.points().iter().any(|&p| plane.side(p) > EXACT)
                || pass.points().iter().any(|&p| plane.side(p) < -EXACT)
                || !pass.points().iter().any(|&p| plane.side(p) > EXACT)
            {
                continue;
            }
            out.push(if flip { plane.flipped() } else { plane });
            break;
        }
    }
}

struct Flow<'a> {
    world: &'a Openings,
    seen: Vec<bool>,
    /// Per leaf, how many of its faces are still unseen, and the leaves with any.
    unseen: Vec<usize>,
    open: Vec<u64>,
    path: Vec<usize>,
    steps: u64,
}

fn leaves_of(set: &[u64]) -> impl Iterator<Item = usize> + '_ {
    set.iter().enumerate().flat_map(|(word, &bits)| {
        (0..64)
            .filter(move |bit| bits >> bit & 1 != 0)
            .map(move |bit| word * 64 + bit)
    })
}

impl Flow<'_> {
    fn see(&mut self, face: usize) {
        if !std::mem::replace(&mut self.seen[face], true) {
            for &leaf in &self.world.face_leaves[face] {
                self.unseen[leaf] -= 1;
                if self.unseen[leaf] == 0 {
                    self.open[leaf >> 6] &= !(1 << (leaf & 63));
                }
            }
        }
    }

    /// What `source`, on `source_plane`, sees through `pass` from `leaf` on. `reach` holds the
    /// leaves still possible; past step `end` they are kept whole instead of being followed.
    fn follow(
        &mut self,
        leaf: usize,
        source: &Polygon,
        source_plane: &Plane,
        pass: Option<(&Polygon, &Plane)>,
        reach: &[u64],
        end: u64,
    ) {
        self.steps += 1;
        let world = self.world;
        let mut planes = Vec::new();
        if let Some((window, plane)) = pass {
            separating(source, window, false, &mut planes);
            separating(window, source, true, &mut planes);
            planes.push(*plane);
        }
        planes.push(*source_plane);
        let mut reach: Vec<u64> = reach.iter().zip(&self.open).map(|(a, b)| a & b).collect();
        for other in leaves_of(&reach.clone()) {
            if planes
                .iter()
                .any(|p| hides_box(p, &world.boxes[other], FACE))
            {
                reach[other >> 6] &= !(1 << (other & 63));
            }
        }
        let faces_away = |face: &Face| source.points().iter().all(|&p| face.plane.side(p) <= -1.0);
        if self.steps > end {
            for other in leaves_of(&reach) {
                for &index in &world.near[other] {
                    let face = &world.room.faces[index];
                    if !self.seen[index]
                        && !faces_away(face)
                        && !planes.iter().any(|p| hides_box(p, &face.bounds, FACE))
                    {
                        self.see(index);
                    }
                }
            }
            return;
        }
        if reach[leaf >> 6] >> (leaf & 63) & 1 != 0 {
            for &index in &world.near[leaf] {
                let face = &world.room.faces[index];
                if self.seen[index] || faces_away(face) {
                    continue;
                }
                let visible = face.polygons.iter().any(|polygon| {
                    let mut part = *polygon;
                    for plane in &planes {
                        part.clip(plane, FACE);
                        if part.len == 0 {
                            return false;
                        }
                    }
                    true
                });
                if visible {
                    self.see(index);
                }
            }
        }
        self.path.push(leaf);
        let portals = &world.portals[leaf];
        for (i, portal) in portals.iter().enumerate() {
            if self.path.contains(&portal.to) {
                continue;
            }
            // Not narrowed by the next leaf's own list: the game goes by the eye's, and the lists of
            // some thin leaves lack their neighbours.
            let onward: Vec<u64> = reach.iter().zip(&self.open).map(|(a, b)| a & b).collect();
            if onward.iter().all(|&bits| bits == 0) {
                continue;
            }
            let mut window = portal.window;
            for plane in &planes {
                window.clip(plane, WINDOW);
            }
            let mut rest = *source;
            rest.clip(&portal.plane.flipped(), WINDOW);
            if window.len == 0 || rest.len == 0 {
                continue;
            }
            let share = end.saturating_sub(self.steps) / (portals.len() - i) as u64;
            self.follow(
                portal.to,
                &rest,
                source_plane,
                Some((&window, &portal.plane)),
                &onward,
                self.steps + share,
            );
        }
        self.path.pop();
    }
}

/// The faces some eye in `cell` of `leaf` can see.
fn seen_from(world: &Openings, leaf: usize, cell: [i32; 3]) -> Vec<bool> {
    seen_within(world, leaf, cell, STEP_LIMIT)
}

fn seen_within(world: &Openings, leaf: usize, cell: [i32; 3], limit: u64) -> Vec<bool> {
    let unseen: Vec<usize> = world.near.iter().map(Vec::len).collect();
    let mut open = vec![0u64; world.room.rows[0].len()];
    for (other, _) in unseen.iter().enumerate().filter(|(_, &count)| count != 0) {
        open[other >> 6] |= 1 << (other & 63);
    }
    let mut flow = Flow {
        world,
        seen: vec![false; world.room.faces.len()],
        unseen,
        open,
        path: Vec::new(),
        steps: 0,
    };
    for &face in &world.near[leaf] {
        flow.see(face);
    }
    // The cell's box, a unit larger each way, with outward planes.
    let size = f64::from(1 << format::CELL_SHIFT);
    let mut sides = Vec::new();
    for k in 0..3 {
        let mut normal = [0.0; 3];
        normal[k] = 1.0;
        let low = f64::from(cell[k]) * size;
        sides.push(Plane {
            normal,
            distance: low + size + 1.0,
        });
        sides.push(
            Plane {
                normal,
                distance: low - 1.0,
            }
            .flipped(),
        );
    }
    let row = &world.room.rows[leaf];
    let portals = &world.portals[leaf];
    let mut sources = (sides.len() + portals.len()) as u64;
    let mut share = |steps: u64| {
        let end = steps + limit.saturating_sub(steps) / sources;
        sources -= 1;
        end
    };
    // Every line of sight leaves the cell through a side of the box, still inside the leaf, or
    // through one of the leaf's own openings.
    for side in &sides {
        let end = share(flow.steps);
        let mut source = Polygon::on_plane(side);
        for plane in &world.volumes[leaf] {
            source.clip(plane, 0.5);
        }
        for other in &sides {
            source.clip(&other.flipped(), 0.01);
        }
        if source.len != 0 {
            flow.path.clear();
            flow.follow(leaf, &source, side, None, row, end);
        }
    }
    for portal in portals {
        let end = share(flow.steps);
        let mut source = portal.window;
        for side in &sides {
            source.clip(&side.flipped(), 0.01);
        }
        if source.len != 0 {
            flow.path = vec![leaf];
            flow.follow(portal.to, &source, &portal.plane, None, row, end);
        }
    }
    flow.seen
}

/// Append the table for `room`, the cooked world of a ride map without its speech window.
/// Returns the cells and the bytes added.
pub(crate) fn append(room: &mut Vec<u8>) -> Result<(usize, usize)> {
    let world = Openings::new(parse(room)?);
    // The key holds 11 bits of leaf.
    if world.room.marks.len() > 1 << 11 {
        return Err("tram cells: too many leaves for the key".into());
    }
    if world.room.track.len() < 2 {
        return Err("tram cells: the map has no track".into());
    }
    let cells = world.cells();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut hidden: Vec<(usize, Vec<u32>, usize)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&(leaf, cell)) = cells.get(index) else {
                            return done;
                        };
                        let seen = seen_from(&world, leaf, cell);
                        let list = world.room.listed(leaf);
                        let mut bits = vec![0u32; list.len().div_ceil(32)];
                        for (entry, _) in list.iter().enumerate().filter(|(_, &f)| !seen[f]) {
                            bits[entry >> 5] |= 1 << (entry & 31);
                        }
                        done.push((index, bits, list.len()));
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("tram cell worker"))
            .collect()
    });
    hidden.sort_by_key(|(index, ..)| *index);

    let mut records: Vec<(u32, usize)> = (0..cells.len())
        .map(|i| {
            (
                format::key(cells[i].0, cells[i].1.map(|c| c << format::CELL_SHIFT)),
                i,
            )
        })
        .collect();
    records.sort_unstable();
    if records.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err("tram cells: two cells share a key".into());
    }
    // Keys sort by leaf first. A leaf states which of its entries vary from cell to cell and
    // whether the others are hidden; a cell then only holds its varying bits.
    let mut words: Vec<u32> = Vec::new();
    let mut offsets: Vec<[u16; 2]> = Vec::new();
    for group in records.chunk_by(|a, b| cells[a.1].0 == cells[b.1].0) {
        let sets: Vec<&[u32]> = group.iter().map(|&(_, i)| &hidden[i].1[..]).collect();
        let listed = hidden[group[0].1].2;
        let every = (0..sets[0].len()).map(|w| sets.iter().fold(u32::MAX, |a, s| a & s[w]));
        let some = (0..sets[0].len()).map(|w| sets.iter().fold(0, |a, s| a | s[w]));
        let every: Vec<u32> = every.collect();
        let vary: Vec<u32> = some
            .zip(&every)
            .map(|(some, every)| some & !every)
            .collect();
        let leaf_at = u16::try_from(words.len())?;
        words.push(u32::try_from(listed)?);
        words.extend(
            vary.iter()
                .zip(&every)
                .flat_map(|(&vary, &every)| [vary, every]),
        );
        let mut written: BTreeMap<Vec<u32>, u16> = BTreeMap::new();
        for set in sets {
            let varying = (0..listed).filter(|e| vary[e >> 5] >> (e & 31) & 1 != 0);
            let mut bits = Vec::new();
            for (n, entry) in varying.enumerate() {
                if n & 31 == 0 {
                    bits.push(0);
                }
                bits[n >> 5] |= (set[entry >> 5] >> (entry & 31) & 1) << (n & 31);
            }
            // Neighbouring cells often hide the same faces.
            let at = match written.get(&bits) {
                Some(&at) => at,
                None => {
                    let at = u16::try_from(words.len())?;
                    words.extend_from_slice(&bits);
                    written.insert(bits, at);
                    at
                }
            };
            offsets.push([leaf_at, at]);
        }
    }
    room.resize(room.len().next_multiple_of(4), 0);
    let start = room.len();
    for (key, _) in &records {
        room.extend_from_slice(&key.to_le_bytes());
    }
    for half in offsets.iter().flatten() {
        room.extend_from_slice(&half.to_le_bytes());
    }
    for word in words {
        room.extend_from_slice(&word.to_le_bytes());
    }
    room.extend_from_slice(&u32::try_from(records.len())?.to_le_bytes());
    let bytes = room.len() + format::FOOTER - 4 - start;
    room.extend_from_slice(&u32::try_from(bytes)?.to_le_bytes());
    room.extend_from_slice(&format::TAG);
    Ok((records.len(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room_world::Node;

    fn axis(k: usize, distance: f64) -> Plane {
        let mut normal = [0.0; 3];
        normal[k] = 1.0;
        Plane { normal, distance }
    }

    /// Two rooms, x 0..64 and 128..192 with z -64..64, joined by a passage with z 0..16, all
    /// 64 high. The far room has its end wall in strips 16 wide and both side walls.
    fn two_rooms() -> Openings {
        const SOLID: i32 = -1;
        let node = |plane, front, back| Node {
            plane,
            children: [front, back],
        };
        let nodes = vec![
            node(axis(1, 0.0), 1, SOLID),
            node(axis(1, 64.0), SOLID, 2),
            node(axis(0, 0.0), 3, SOLID),
            node(axis(0, 192.0), SOLID, 4),
            node(axis(0, 64.0), 5, 8),
            node(axis(0, 128.0), 10, 6),
            node(axis(2, 0.0), 7, SOLID),
            node(axis(2, 16.0), SOLID, -3),
            node(axis(2, -64.0), 9, SOLID),
            node(axis(2, 64.0), SOLID, -2),
            node(axis(2, -64.0), 11, SOLID),
            node(axis(2, 64.0), SOLID, -4),
        ];
        let face = |plane: Plane, points: [Vector; 4]| {
            let mut bounds = empty_box();
            points.iter().for_each(|&p| grow(&mut bounds, p));
            Face {
                plane,
                polygons: vec![Polygon::new(&points)],
                bounds,
                flags: 0,
                radius: 0,
                listed: true,
            }
        };
        let mut faces: Vec<Face> = (-4..4)
            .map(|strip| {
                let (a, b) = (strip as f64 * 16.0, strip as f64 * 16.0 + 16.0);
                let (x, h) = (192.0, 64.0);
                let points = [[x, 0.0, a], [x, 0.0, b], [x, h, b], [x, h, a]];
                face(axis(0, x).flipped(), points)
            })
            .collect();
        for z in [-64.0, 64.0] {
            let plane = if z < 0.0 {
                axis(2, z)
            } else {
                axis(2, z).flipped()
            };
            let (a, b, h) = (128.0, 192.0, 64.0);
            faces.push(face(
                plane,
                [[a, 0.0, z], [b, 0.0, z], [b, h, z], [a, h, z]],
            ));
        }
        let count = faces.len();
        Openings::new(World {
            nodes,
            faces,
            records: 0,
            marks: vec![vec![], vec![], vec![], (0..count).collect()],
            rows: vec![vec![0], vec![0b1110], vec![0b1110], vec![0b1110]],
            track: Vec::new(),
        })
    }

    #[test]
    fn a_face_with_a_clear_line_to_the_cell_is_never_hidden() {
        let world = two_rooms();
        for cell in [[0, 0, 0], [0, 0, -1]] {
            let seen = seen_from(&world, 1, cell);
            assert!(seen.iter().any(|&s| s), "{cell:?} sees the far room");
            assert!(seen.iter().any(|&s| !s), "{cell:?} hides part of it");
            for (index, face) in world.room.faces.iter().enumerate() {
                let corners = face.polygons[0].points();
                for i in 0..9 * 9 * 9 * 9 {
                    let [a, b, c, d] = [i / 729, i / 81 % 9, i / 9 % 9, i % 9]
                        .map(|step| step as f64 / 9.0 + 1.0 / 18.0);
                    let eye = [a * 64.0, 32.0, (f64::from(cell[2]) + b) * 64.0];
                    let target = [0, 1, 2].map(|k| {
                        corners[0][k]
                            + c * (corners[1][k] - corners[0][k])
                            + d * (corners[3][k] - corners[0][k])
                    });
                    let line = sub(target, eye);
                    let clear = (0..128).all(|step| {
                        let t = f64::from(step) / 128.0;
                        world.room.leaf_at([0, 1, 2].map(|k| eye[k] + t * line[k])) != 0
                    });
                    assert!(!clear || seen[index], "{cell:?} hid face {index}");
                }
            }
        }
    }

    /// A face on file only for a leaf nothing opens into is seen from the leaf it touches.
    #[test]
    fn a_face_filed_under_a_closed_leaf_is_seen_from_the_next() {
        let mut room = two_rooms().room;
        let far = std::mem::take(&mut room.marks[3]);
        room.marks.push(far);
        room.rows.push(Vec::new());
        room.rows.iter_mut().for_each(|row| *row = vec![0b11110]);
        let world = Openings::new(room);
        assert_eq!(
            seen_from(&world, 1, [0, 0, 0]),
            seen_from(&two_rooms(), 1, [0, 0, 0])
        );
    }

    #[test]
    fn a_branch_out_of_steps_keeps_what_it_could_reach() {
        let world = two_rooms();
        let full = seen_from(&world, 1, [0, 0, 0]);
        let cut = seen_within(&world, 1, [0, 0, 0], 0);
        assert!(full.iter().zip(&cut).all(|(full, cut)| !full || *cut));
    }
}
