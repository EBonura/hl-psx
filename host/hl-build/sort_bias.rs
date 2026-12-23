//! A small draw-order offset for each world face, worked out by drawing the room as the game does.
//!
//! The game draws a world face at the mean depth of its corners, so a long wall can draw over
//! something in front of it. Which faces do that depends on the room. This draws the cooked world
//! from many eyes with the game's own keys, compares every pixel with the nearest face there, and
//! gives the faces on either side of a wrong pixel the offset that leaves the fewest wrong. Eyes
//! stand over floors all over the map, and ride in the inbound car on its maps. No movers or models
//! are drawn, but at a sample of pixels the wall must still leave a model in front of it whole and
//! hide one behind it. The result depends only on the cooked room, so every host writes the same
//! bytes.

use crate::room_world::{dot, parse, sub, Vector, World};
use crate::Result;
use hl_format::map;
use std::collections::BTreeMap;

const WIDTH: usize = 80;
const HEIGHT: usize = 60;
const FOCAL: f64 = 40.0;
const NEAR: f64 = 8.0;
/// Eyes a map is learned from, and how far over a floor they are.
const EYES: usize = 6000;
const EYE_HEIGHT: f64 = 64.0;
/// A pixel is wrong when what it shows is this much farther than the nearest face there.
const SLACK: f64 = 8.0;
/// Rounds of choosing offsets, and the faces looked at in each.
const ROUNDS: usize = 4;
const FACES: usize = 200;
/// Wrong pixels an offset must save, over all eyes, to be worth having: only the walls that are
/// often wrong are moved.
const WORTH: usize = 100;
/// What a wrong pixel counts for when the game gets it right without offsets: mending one place is
/// no reason to break another.
const GUARD: usize = 16;
/// What a model wrongly cut or shown counts for, against a wrong pixel of wall.
const MODEL: usize = 4;
/// Where the models of the sampled pixels are: so far in front of the nearest face, or so far
/// behind it, with the game's own offset (`MODEL_KEY_BIAS`).
const IN_FRONT: f64 = 16.0;
const BEHIND: f64 = 64.0;
const MODEL_KEY: i32 = 4;
/// Offsets tried, in buckets of the ordering table, smallest first. A wall is only ever moved back:
/// one brought nearer can cut into a model or show through another wall.
const OFFSETS: [i32; 9] = [0, 2, 4, 6, 8, 12, 16, 20, 24];

/// The game's own offsets (`KEY_BIAS_PATCH`, `KEY_BIAS_LOOP`, `KEY_BIAS_LOOP_MAX_RADIUS`).
const PATCH_KEY: i32 = 2;
const LOOP_KEY: i32 = -3;
const LOOP_RADIUS: usize = 128;

/// One face at one pixel, in the order the game links them.
#[derive(Clone, Copy)]
struct Entry {
    face: u32,
    key: i32,
    depth: f64,
}

/// A pixel where the order matters: its entries, and whether showing each would be wrong.
struct Pixel {
    entries: Vec<(u32, i32, bool)>,
    /// The keys of a model in front of the nearest face, which must show, and of one behind it,
    /// which must not. Pixels outside the sample have the extremes.
    in_front: i32,
    behind: i32,
}

/// What the game would show at a pixel.
struct Shown {
    face: u32,
    wrong: bool,
    model_wrong: bool,
}

impl Pixel {
    /// The entry the game would show. Of equal keys the one linked last is drawn last.
    fn shown(&self, offsets: &[i32], face: u32, offset: i32) -> Shown {
        let mut best = (i32::MAX, 0, false);
        for &(other, key, wrong) in &self.entries {
            let key = key
                + if other == face {
                    offset
                } else {
                    offsets[other as usize]
                };
            if key <= best.0 {
                best = (key, other, wrong);
            }
        }
        Shown {
            face: best.1,
            wrong: best.2,
            model_wrong: best.0 < self.in_front || best.0 > self.behind,
        }
    }
}

/// xorshift64*: the same sequence on every host.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
}

/// A unit heading from a point in the square, without the host's trigonometry.
fn heading(random: &mut Random) -> (f64, f64) {
    loop {
        let (x, z) = (random.between(-1.0, 1.0), random.between(-1.0, 1.0));
        let length = (x * x + z * z).sqrt();
        if (0.1..=1.0).contains(&length) {
            return (x / length, z / length);
        }
    }
}

fn eyes(world: &World, random: &mut Random) -> Vec<Vector> {
    let inside = |eye: Vector| (1..world.marks.len()).contains(&world.leaf_at(eye));
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for face in world.faces.iter().filter(|f| f.listed) {
        for k in 0..3 {
            low[k] = low[k].min(face.bounds.0[k]);
            high[k] = high[k].max(face.bounds.1[k]);
        }
    }
    let mut out = Vec::new();
    for _ in 0..EYES * 400 {
        if out.len() == EYES {
            break;
        }
        let at = [0, 1, 2].map(|k| random.between(low[k], high[k]));
        if !inside(at) {
            continue;
        }
        let drop = (0..75).map(|i| f64::from(i) * 8.0).find(|d| {
            let below = [at[0], at[1] - d, at[2]];
            world.leaf_at(below) == 0
        });
        let Some(drop) = drop else { continue };
        let eye = [at[0], at[1] - drop + EYE_HEIGHT, at[2]];
        if inside(eye) {
            out.push(eye);
        }
    }
    out
}

/// Eyes in and about the inbound car, on the maps it rides through.
fn ride_eyes(world: &World, random: &mut Random) -> Vec<Vector> {
    let mut out = Vec::new();
    if world.track.len() < 2 {
        return out;
    }
    for _ in 0..EYES {
        // Waypoints are close together on bends, where the view changes most.
        let at = random.between(0.0, (world.track.len() - 1) as f64);
        let (from, t) = (at as usize, at.fract());
        let (a, b) = (world.track[from], world.track[from + 1]);
        let eye = [
            a[0] + t * (b[0] - a[0]) + random.between(-100.0, 100.0),
            a[1] + t * (b[1] - a[1]) + random.between(36.0, 112.0),
            a[2] + t * (b[2] - a[2]) + random.between(-100.0, 100.0),
        ];
        if (1..world.marks.len()).contains(&world.leaf_at(eye)) {
            out.push(eye);
        }
    }
    out
}

/// Keep the part of a camera-space polygon beyond the near plane.
fn clip_near(points: &[Vector]) -> Vec<Vector> {
    let mut out = Vec::with_capacity(points.len() + 1);
    for (i, a) in points.iter().enumerate() {
        let b = &points[(i + 1) % points.len()];
        if a[2] >= NEAR {
            out.push(*a);
        }
        if (a[2] >= NEAR) != (b[2] >= NEAR) {
            let t = (NEAR - a[2]) / (b[2] - a[2]);
            out.push([0, 1, 2].map(|k| a[k] + t * (b[k] - a[k])));
        }
    }
    out
}

/// The game quarters a patch that crosses the near plane.
fn quarters(p: &[Vector]) -> Vec<Vec<Vector>> {
    let crosses = p.iter().any(|v| v[2] < NEAR) && p.iter().any(|v| v[2] >= NEAR);
    if p.len() != 4 || !crosses {
        return vec![p.to_vec()];
    }
    let middle = |a: Vector, b: Vector| [0, 1, 2].map(|k| (a[k] + b[k]) / 2.0);
    let edge = [0, 1, 2, 3].map(|i| middle(p[i], p[(i + 1) % 4]));
    let centre = middle(edge[0], edge[2]);
    vec![
        vec![p[0], edge[0], centre, edge[3]],
        vec![edge[0], p[1], edge[1], centre],
        vec![centre, edge[1], p[2], edge[2]],
        vec![edge[3], centre, edge[2], p[3]],
    ]
}

/// Draw the world from `eye` and add the pixels where the order matters.
fn draw(
    world: &World,
    listed: &[usize],
    (eye, ahead, right): (Vector, Vector, Vector),
    frame: &mut [Vec<Entry>],
    out: &mut Vec<Pixel>,
) {
    // Camera space is x right, y down, z ahead.
    let up = [
        right[1] * ahead[2] - right[2] * ahead[1],
        right[2] * ahead[0] - right[0] * ahead[2],
        right[0] * ahead[1] - right[1] * ahead[0],
    ];
    let sign = if up[1] > 0.0 { -1.0 } else { 1.0 };
    let turn = |v: Vector| [dot(right, v), sign * dot(up, v), dot(ahead, v)];
    frame.iter_mut().for_each(Vec::clear);
    let mut points: Vec<Vector> = Vec::new();
    for &face in listed {
        let record = &world.faces[face];
        let distance = record.plane.side(eye);
        // Water shows what is behind it and is never in the way.
        if distance <= 0.0 || record.flags & 2 != 0 {
            continue;
        }
        let normal = turn(record.plane.normal);
        let patch = record.flags & 0x10 != 0;
        let base = if patch {
            PATCH_KEY
        } else if record.flags & 1 != 0 && record.radius < LOOP_RADIUS {
            LOOP_KEY
        } else {
            0
        };
        for polygon in &record.polygons {
            points.clear();
            points.extend(polygon.points().iter().map(|v| turn(sub(*v, eye))));
            // All of it past one side of the view, or behind the eye.
            let wide = WIDTH as f64 / 2.0 / FOCAL;
            let tall = HEIGHT as f64 / 2.0 / FOCAL;
            if points.iter().all(|p| p[2] < NEAR)
                || points.iter().all(|p| p[0] > p[2] * wide)
                || points.iter().all(|p| p[0] < -p[2] * wide)
                || points.iter().all(|p| p[1] > p[2] * tall)
                || points.iter().all(|p| p[1] < -p[2] * tall)
            {
                continue;
            }
            for part in if patch {
                quarters(&points)
            } else {
                vec![points.clone()]
            } {
                let mean = part.iter().map(|v| v[2].max(0.0)).sum::<f64>() / part.len() as f64;
                let key = (mean as i32 >> 2) + base;
                let shape: Vec<(f64, f64)> = clip_near(&part)
                    .iter()
                    .map(|v| {
                        (
                            WIDTH as f64 / 2.0 + FOCAL * v[0] / v[2],
                            HEIGHT as f64 / 2.0 + FOCAL * v[1] / v[2],
                        )
                    })
                    .collect();
                if shape.len() < 3 {
                    continue;
                }
                let bound = |pick: fn(&(f64, f64)) -> f64, limit: usize| {
                    let low = shape.iter().map(pick).fold(f64::MAX, f64::min);
                    let high = shape.iter().map(pick).fold(f64::MIN, f64::max);
                    (low.ceil().max(0.0), high.floor().min(limit as f64 - 1.0))
                };
                let ((x0, x1), (y0, y1)) = (bound(|p| p.0, WIDTH), bound(|p| p.1, HEIGHT));
                if x0 > x1 || y0 > y1 {
                    continue;
                }
                // Each edge as a line function: a x + b y + c.
                let edges: Vec<[f64; 3]> = (0..shape.len())
                    .map(|i| {
                        let (p, q) = (shape[i], shape[(i + 1) % shape.len()]);
                        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                        [-dy, dx, dy * p.0 - dx * p.1]
                    })
                    .collect();
                for y in y0 as usize..=y1 as usize {
                    for x in x0 as usize..=x1 as usize {
                        let (px, py) = (x as f64, y as f64);
                        let side = |e: &[f64; 3]| e[0] * px + e[1] * py + e[2];
                        if !edges.iter().all(|e| side(e) >= -1e-6)
                            && !edges.iter().all(|e| side(e) <= 1e-6)
                        {
                            continue;
                        }
                        let ray = [
                            (px - WIDTH as f64 / 2.0) / FOCAL,
                            (py - HEIGHT as f64 / 2.0) / FOCAL,
                            1.0,
                        ];
                        let slope = -dot(normal, ray);
                        if slope > 1e-9 {
                            frame[y * WIDTH + x].push(Entry {
                                face: face as u32,
                                key,
                                depth: distance / slope,
                            });
                        }
                    }
                }
            }
        }
    }
    for (at, entries) in frame.iter().enumerate() {
        let Some(front) = entries.iter().min_by(|a, b| a.depth.total_cmp(&b.depth)) else {
            continue;
        };
        let nearest = front.depth;
        // One pixel in sixteen.
        let (x, y) = (at % WIDTH, at / WIDTH);
        let sampled = y % 4 == 0 && x % 4 == y / 4 % 4;
        if !sampled && !entries.iter().any(|e| e.depth > nearest + SLACK) {
            continue;
        }
        let model = |depth: f64| (depth.max(0.0) as i32 >> 2) - MODEL_KEY;
        // Nothing is seen past a floor or a ceiling.
        let wall = world.faces[front.face as usize].plane.normal[1].abs() < 0.7;
        let in_front = if sampled {
            model(nearest - IN_FRONT)
        } else {
            i32::MIN
        };
        let behind = if sampled && wall {
            model(nearest + BEHIND)
        } else {
            i32::MAX
        };
        let entries: Vec<_> = entries
            .iter()
            .map(|e| (e.face, e.key, e.depth > nearest + SLACK))
            .collect();
        out.push(Pixel {
            entries,
            in_front,
            behind,
        });
    }
}

/// Choose the offsets. Returns them with the wrong pixels before and after.
fn choose(pixels: &[Pixel], faces: usize) -> (Vec<i32>, usize, usize) {
    const NONE: u32 = u32::MAX;
    let mut offsets = vec![0i32; faces];
    let mut at: Vec<Vec<u32>> = vec![Vec::new(); faces];
    for (index, pixel) in pixels.iter().enumerate() {
        for &(face, ..) in &pixel.entries {
            if at[face as usize].last() != Some(&(index as u32)) {
                at[face as usize].push(index as u32);
            }
        }
    }
    let wrong = |offsets: &[i32]| {
        pixels
            .iter()
            .filter(|p| p.shown(offsets, NONE, 0).wrong)
            .count()
    };
    let before = wrong(&offsets);
    // What each pixel counts for when its face, or its model, comes out wrong.
    let weights: Vec<(usize, usize)> = pixels
        .iter()
        .map(|p| {
            let today = p.shown(&offsets, NONE, 0);
            let guard = |wrong| if wrong { 1 } else { GUARD };
            (guard(today.wrong), MODEL * guard(today.model_wrong))
        })
        .collect();
    for _ in 0..ROUNDS {
        let mut blame = vec![0usize; faces];
        for pixel in pixels {
            let shown = pixel.shown(&offsets, NONE, 0);
            if shown.wrong {
                blame[shown.face as usize] += 1;
                for &(other, ..) in pixel.entries.iter().filter(|e| !e.2) {
                    blame[other as usize] += 1;
                }
            }
        }
        let mut order: Vec<usize> = (0..faces).filter(|&f| blame[f] != 0).collect();
        order.sort_by_key(|&f| (std::cmp::Reverse(blame[f]), f));
        for face in order.into_iter().take(FACES) {
            let cost = |offset: i32| {
                let left = at[face]
                    .iter()
                    .map(|&p| {
                        let shown = pixels[p as usize].shown(&offsets, face as u32, offset);
                        let (wall, model) = weights[p as usize];
                        usize::from(shown.wrong) * wall + usize::from(shown.model_wrong) * model
                    })
                    .sum::<usize>();
                left + if offset != 0 { WORTH } else { 0 }
            };
            // The first of equals: the smallest offset.
            let best = OFFSETS.into_iter().min_by_key(|&o| cost(o)).unwrap();
            offsets[face] = best;
        }
    }
    let after = wrong(&offsets);
    (offsets, before, after)
}

/// Write each face's offset into the spare bits of its count. Returns the faces given one and the
/// wrong pixels before and after, in thousandths of a percent of what was drawn.
pub(crate) fn settle(room: &mut [u8]) -> Result<(usize, usize, usize)> {
    let world = parse(room)?;
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut views: Vec<(Vector, Vector, Vector)> = Vec::new();
    for eye in eyes(&world, &mut random)
        .into_iter()
        .chain(ride_eyes(&world, &mut random))
    {
        let (x, z) = heading(&mut random);
        // A look up or down of at most about 17 degrees.
        let pitch = random.between(-0.3, 0.3);
        let flat = (1.0 - pitch * pitch).sqrt();
        views.push((eye, [x * flat, pitch, z * flat], [z, 0.0, -x]));
    }
    // Views are split among threads and joined in order, so the result does not depend on them.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    let pixels: Vec<Pixel> = std::thread::scope(|scope| {
        let parts: Vec<_> = views
            .chunks(views.len().div_ceil(workers).max(1))
            .map(|part| {
                let world = &world;
                scope.spawn(move || {
                    let mut pixels = Vec::new();
                    let mut lists = BTreeMap::new();
                    let mut frame = vec![Vec::new(); WIDTH * HEIGHT];
                    for (eye, ahead, right) in part {
                        let leaf = world.leaf_at(*eye);
                        let listed = lists.entry(leaf).or_insert_with(|| world.listed(leaf));
                        draw(
                            world,
                            listed,
                            (*eye, *ahead, *right),
                            &mut frame,
                            &mut pixels,
                        );
                    }
                    pixels
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("draw order worker"))
            .collect()
    });
    let (offsets, before, after) = choose(&pixels, world.faces.len());
    let share = |n: usize| n * 100_000 / (views.len() * WIDTH * HEIGHT).max(1);
    for (face, &offset) in offsets.iter().enumerate() {
        let at = world.records + face * map::FACE_RECORD_SIZE + 2;
        let count = u16::from_le_bytes([room[at], room[at + 1]]);
        let field = map::face_order_field(offset).ok_or("draw order offset out of range")?;
        let kept = count & !(map::FACE_ORDER_MASK << map::FACE_ORDER_SHIFT);
        if count & map::FACE_COUNT_MASK > 0xff {
            return Err("a world face has too many corners for its record".into());
        }
        room[at..at + 2].copy_from_slice(&(kept | field).to_le_bytes());
    }
    Ok((
        offsets.iter().filter(|&&o| o != 0).count(),
        share(before),
        share(after),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A face shown wrongly is pushed back by the smallest offset that settles it.
    #[test]
    fn a_far_face_in_front_is_moved_behind() {
        let pixels: Vec<Pixel> = (0..200)
            .map(|_| Pixel {
                entries: vec![(0, 100, false), (1, 97, true)],
                in_front: i32::MIN,
                behind: i32::MAX,
            })
            .collect();
        let (offsets, before, after) = choose(&pixels, 2);
        assert_eq!((before, after), (200, 0));
        assert_eq!(offsets.iter().map(|o| o.abs()).sum::<i32>(), 4);
    }

    /// An offset that would break as much as it mends is not taken.
    #[test]
    fn an_even_trade_is_left_alone() {
        let pixels: Vec<Pixel> = [(false, true), (true, false)]
            .iter()
            .cycle()
            .take(20)
            .map(|&(a, b)| Pixel {
                entries: vec![(0, 100, a), (1, 99, b)],
                in_front: i32::MIN,
                behind: i32::MAX,
            })
            .collect();
        let (offsets, before, after) = choose(&pixels, 2);
        assert_eq!((offsets, before, after), (vec![0, 0], 10, 10));
    }

    /// A wall is not brought in front of a model that stands before it.
    #[test]
    fn a_model_in_front_stays_whole() {
        let pixels: Vec<Pixel> = (0..200)
            .map(|_| Pixel {
                entries: vec![(0, 100, false), (1, 97, true)],
                in_front: 97,
                behind: i32::MAX,
            })
            .collect();
        let (offsets, _, after) = choose(&pixels, 2);
        assert_eq!((offsets, after), (vec![0, 4], 0));
    }
}
