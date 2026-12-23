//! Pure rules of lane L5's two world effects, kept free of statics so the host
//! test runner can check them: the direction table a painted decal's axes are
//! cooked into, and how a light style's level becomes a colour change.
//!
//! GoldSrc references: `CLight::Spawn`/`Use` (lights.cpp: a targeted light of
//! style 32 or more switches between "a" and its pattern or "m"),
//! `CWorld::Precache` (styles 1 to 12), and `R_AnimateLight` (the engine steps
//! a pattern at 10 Hz and scales by `(letter - 'a') * 22`).

/// A cooked decal axis: one of the 26 neighbours of a cube as a unit Q12
/// vector, from Q6 components (host/hl-bsp l5.rs `decode_dir`; the code is
/// the ternary digits `(x + 1) + 3 (y + 1) + 9 (z + 1)`, 13 unused).
pub const DIR26: [[i8; 3]; 32] = {
    let mut t = [[0i8; 3]; 32];
    let mut c: i32 = 0;
    while c < 27 {
        let d: [i32; 3] = [c % 3 - 1, c / 3 % 3 - 1, c / 9 - 1];
        let k = d[0].abs() + d[1].abs() + d[2].abs();
        // 64 / sqrt(k), rounded
        let len = [0, 64, 45, 37][k as usize] as i8;
        t[c as usize] = [d[0] as i8 * len, d[1] as i8 * len, d[2] as i8 * len];
        c += 1;
    }
    t
};

#[inline(always)]
pub fn dir26(code: u16) -> [i32; 3] {
    let t = DIR26[(code & 31) as usize];
    [(t[0] as i32) << 6, (t[1] as i32) << 6, (t[2] as i32) << 6]
}

/// The level of one pattern letter, with "m" (the engine's 12 * 22 = 264)
/// normalised to 256, the unit the cooked lighting uses throughout.
#[inline(always)]
pub fn pattern_level(letter: u8) -> i32 {
    (letter.wrapping_sub(b'a') as i32) * 64 / 3
}

/// A light style's level at pattern `step` (10 Hz): dark when it is switched
/// off, steady "m" without a pattern, else the pattern letter for the step.
#[inline(always)]
pub fn style_level(off: bool, pattern: &[u8], step: u32) -> i32 {
    if off {
        0
    } else if pattern.is_empty() {
        256
    } else {
        pattern_level(pattern[(step % pattern.len() as u32) as usize])
    }
}

/// A style's gain: how far its `level` has moved from the `start` level the
/// baked lighting holds, in 1/256 of the stored plane delta. A style that
/// starts lit dims by `(level - start) / start` (negative when dimmer; the
/// cooker stored what the plane contributed at `start`), and one that starts
/// dark brightens by `level / 256`.
#[inline(always)]
pub fn style_gain(level: i32, start: i32) -> i32 {
    if start > 0 {
        (level - start) * 256 / start
    } else {
        level
    }
}

/// `base` (0x00BBGGRR) moved by `delta` (a palette magnitude, per channel)
/// times `gain` / 256, clamped to the channel range.
#[inline(always)]
pub fn shift_light(base: u32, delta: u32, gain: i32) -> u32 {
    let mut out = 0u32;
    let mut sh = 0;
    while sh < 24 {
        let b = ((base >> sh) & 0xff) as i32;
        let d = ((delta >> sh) & 0xff) as i32;
        out |= ((b + ((d * gain) >> 8)).clamp(0, 255) as u32) << sh;
        sh += 8;
    }
    out
}

/// A decal's clip window, packed in one u32: the rectangle of its square
/// that is drawn, as signed bytes `[left, right, top, bottom]`, each an edge's
/// position from the centre along the decal's right or down axis in 127ths of
/// the half extent. GoldSrc clips every decal to the surface polygons it lies
/// on (`R_DecalCreate`); the window is the rectangle of the square those
/// polygons fill. The centre need not be inside it: an origin a little past
/// its surface draws only the part of the decal that lies on it.
pub const CLIP_FULL: u32 = 0x7f81_7f81;

/// Pack a window given as edge positions in world units (`[left, right, top,
/// bottom]`, from the centre) of a decal with half extents `half` (`[across,
/// down]`), rounding inward so a clipped edge never overhangs.
#[inline(always)]
pub fn clip_word(edges: [i32; 4], half: [i32; 2]) -> u32 {
    let mut w = 0u32;
    let mut k = 0;
    while k < 4 {
        let h = half[k / 2].max(1);
        let e = edges[k].clamp(-h, h) * 127;
        // Left and top round up, right and bottom down: inward.
        let q = if k & 1 == 0 {
            -((-e).div_euclid(h))
        } else {
            e.div_euclid(h)
        };
        w |= (q as i8 as u8 as u32) << (8 * k);
        k += 1;
    }
    w
}

/// The four edges of `clip_word`, in 127ths: `[left, right, top, bottom]`.
#[inline(always)]
pub fn clip_edges(w: u32) -> [i32; 4] {
    [
        w as i8 as i32,
        (w >> 8) as i8 as i32,
        (w >> 16) as i8 as i32,
        (w >> 24) as i8 as i32,
    ]
}

/// How far a surface continues from the start of a probe line: `on(d)` says
/// whether the point `d` units along it still lies on the surface. Four
/// coarse steps up to `half`, then two halvings of the step that left it.
pub fn surface_reach(half: i32, mut on: impl FnMut(i32) -> bool) -> i32 {
    let step = ((half + 3) / 4).max(1);
    let mut good = 0;
    loop {
        let d = (good + step).min(half);
        if d <= good {
            return good;
        }
        if !on(d) {
            let (mut lo, mut hi) = (good, d);
            let mut k = 0;
            while k < 2 {
                let mid = (lo + hi) / 2;
                if mid == lo {
                    break;
                }
                if on(mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
                k += 1;
            }
            return lo;
        }
        good = d;
    }
}

/// A view-space corner of a decal piece with its texel coordinate.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ClipVert {
    pub v: [i32; 3],
    pub uv: [i32; 2],
}

/// Projected corner coordinates a piece may use; past them the piece is not drawn.
#[inline(always)]
fn on_canvas(x: i32, y: i32) -> bool {
    ((x + 1000) as u32) <= 2320 && ((y + 1000) as u32) <= 2240
}

/// A corner's screen position and texel as packet words.
#[inline(always)]
fn corner_words(x: i32, y: i32, [u, v]: [i32; 2]) -> (u32, u32) {
    (
        x as u16 as u32 | ((y as u32) << 16),
        u as u8 as u32 | ((v as u8 as u32) << 8),
    )
}

/// A projected grid corner as the packets take it. `z` is negative for a corner off the canvas.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct ScreenCorner {
    pub xy: u32,
    pub uv: u32,
    pub z: i32,
}

/// Project a corner of a grid `uncut_grid` accepted, so `v[2]` is positive.
#[inline(always)]
pub fn screen_corner(v: [i32; 3], uv: [i32; 2], h: i32) -> ScreenCorner {
    let [x, y, z] = v;
    debug_assert!(z > 0);
    // SAFETY: the caller's grid lies at or beyond the near plane, which is positive.
    unsafe { core::hint::assert_unchecked(z > 0) };
    let (x, y) = (160 + x * h / z, 120 + y * h / z);
    let (xy, uv) = corner_words(x, y, uv);
    let z = if on_canvas(x, y) { z } else { i32::MIN };
    ScreenCorner { xy, uv, z }
}

/// The four corners of the piece at `origin` in winding order, and its nearest depth. None when
/// a corner is off the canvas.
#[inline(always)]
pub fn screen_piece(
    grid: &[ScreenCorner; 25],
    origin: usize,
    stride: usize,
) -> Option<([u32; 4], [u32; 4], i32)> {
    let c = [
        &grid[origin],
        &grid[origin + 1],
        &grid[origin + stride + 1],
        &grid[origin + stride],
    ];
    let nearest = c[0].z.min(c[1].z).min(c[2].z).min(c[3].z);
    (nearest >= 0).then(|| (c.map(|c| c.xy), c.map(|c| c.uv), nearest))
}

/// A piece of a grid near either clipping plane, still in view space. Discard it when it
/// extends beyond the far plane, else clip and project it. Returns its corner count and
/// nearest depth.
#[cold]
#[inline(never)]
#[optimize(size)]
pub fn clipped_piece(
    quad: &[ClipVert; 4],
    near: i32,
    far: i32,
    h: i32,
    xy: &mut [u32; 6],
    uv: &mut [u32; 6],
) -> Option<(usize, i32)> {
    if quad.iter().any(|c| c.v[2] > far) {
        return None;
    }
    let mut scratch = [ClipVert::default(); 6];
    let cut = visible_piece(quad, near, &mut scratch);
    if cut.is_empty() {
        return None;
    }
    let mut nearest = i32::MAX;
    for (k, c) in cut.iter().enumerate() {
        let [x, y, z] = c.v;
        let (x, y) = (160 + x * h / z, 120 + y * h / z);
        if !on_canvas(x, y) {
            return None;
        }
        (xy[k], uv[k]) = corner_words(x, y, c.uv);
        nearest = nearest.min(z);
    }
    Some((cut.len(), nearest))
}

/// An intact piece is already in winding order. Only cut through edges
/// when a corner is behind the near plane. The caller reuses the scratch
/// array, whose unused tail may still hold vertices from an earlier piece.
#[inline]
pub fn visible_piece<'a>(
    quad: &'a [ClipVert; 4],
    near: i32,
    scratch: &'a mut [ClipVert; 6],
) -> &'a [ClipVert] {
    if quad.iter().all(|p| p.v[2] >= near) {
        return quad;
    }
    let count = clip_near(quad, near, scratch);
    &scratch[..count]
}

/// Cut a convex polygon (`n` corners, in order) at the plane `z = near`,
/// keeping the part at or beyond it, with the texel coordinates carried along
/// the cut edges. Returns the corner count (0 when nothing is left); `out`
/// holds up to `n + 1` corners.
#[cold]
#[inline(never)]
#[optimize(size)]
pub fn clip_near(inp: &[ClipVert], near: i32, out: &mut [ClipVert; 6]) -> usize {
    let n = inp.len();
    let mut k = 0usize;
    let mut i = 0usize;
    while i < n {
        let a = inp[i];
        let b = inp[(i + 1) % n];
        let (ina, inb) = (a.v[2] >= near, b.v[2] >= near);
        if ina && k < 6 {
            out[k] = a;
            k += 1;
        }
        if ina != inb && k < 6 {
            // Q12 fraction of the way from a to b where z reaches near.
            use psx_math::int32::{mul_div_i32, mul_q12_i32_wide};
            let t = mul_div_i32(near - a.v[2], 4096, b.v[2] - a.v[2]);
            let lerp = |x: i32, y: i32| x + mul_q12_i32_wide(y - x, t);
            out[k] = ClipVert {
                v: [lerp(a.v[0], b.v[0]), lerp(a.v[1], b.v[1]), near],
                uv: [lerp(a.uv[0], b.uv[0]), lerp(a.uv[1], b.uv[1])],
            };
            k += 1;
        }
        i += 1;
    }
    if k < 3 {
        0
    } else {
        k
    }
}

/// Signed division by 127 for a decal grid corner. The two coefficients
/// are signed bytes and each scaled half-axis is an i32 product shifted
/// right twelve places twice, with a byte-sized half extent in between.
/// Thus each axis has magnitude <= 32768, and the sum <= 2^23.
///
/// Bias negatives by 126 to turn truncation into floor. With q = 129*x,
/// q + floor(q/16384) equals floor(16384*x/127 - x/(127*16384)).
/// Adding 5 covers the worst error (< 4.04), far below the 129-unit
/// distance to the next integer quotient when x % 127 is nonzero.
#[inline(always)]
pub fn corner_offset(n: i32) -> i32 {
    debug_assert!(n.unsigned_abs() <= 1 << 23);
    let x = n + ((n >> 31) & 126);
    let q = x + (x << 7);
    (q + (q >> 14) + 5) >> 14
}

/// Ceil the whole half-reach (in 254ths) to twelve-unit cells, capped at four.
/// The next cell starts at reaches 13, 25 and 37, not at 12 plus a fraction.
#[inline(always)]
pub fn grid_cells(reach_254: i32) -> i32 {
    1 + (reach_254 >= 13 * 254) as i32
        + (reach_254 >= 25 * 254) as i32
        + (reach_254 >= 37 * 254) as i32
}

/// Texture span and clipping coefficient both come from bytes. Truncating
/// division by 127 then 2 preserves the sign even at the -128 edge.
#[inline(always)]
pub fn grid_texel(span: i32, coefficient: i32) -> i32 {
    corner_offset(span * (coefficient + 127)) / 2
}

/// A signed byte contributes at most 128 / 127 of a half-axis. A
/// conservative depth bound lets an intact grid share projected corners.
/// Any possible near cut keeps view coordinates for clip_near instead.
#[inline(always)]
pub fn uncut_grid(z: i32, right: i32, down: i32, near: i32, far: i32) -> bool {
    let extent = 2 * (right.abs() + down.abs());
    z - extent >= near && z + extent <= far
}

/// Q11 step for one to four decal subdivisions. For n=3 the upward
/// error is (width*g)/6144, at most 765/6144, below the smallest gap
/// to the next integer. The other three steps are exact.
#[inline(always)]
pub fn grid_step(n: usize) -> i32 {
    [0, 2048, 1024, 683, 512][n]
}

/// One grid line's texel coordinate and its corners' offset term, before `corner_offset`.
pub type GridLine = (i32, [i32; 3]);

/// The `n + 1` lines across one axis of a decal: `start` and `width` are its clip window in
/// 127ths, `texel` and `span` its texel range. A corner adds a column term and a row term.
#[inline(never)]
#[optimize(size)]
pub fn grid_lines(
    n: usize,
    [start, width]: [i32; 2],
    [texel, span]: [i32; 2],
    axis: &[i32; 3],
    lines: &mut [GridLine; 5],
) {
    let step = grid_step(n);
    let mut phase = 0;
    for line in &mut lines[..=n] {
        let at = start + ((width * phase) >> 11);
        *line = (texel + grid_texel(span, at), axis.map(|a| a * at));
        phase += step;
    }
}

/// The view-space corner where a column and a row line meet.
#[inline(always)]
pub fn grid_corner(centre: [i32; 3], col: &GridLine, row: &GridLine) -> ClipVert {
    ClipVert {
        v: [
            centre[0] + corner_offset(col.1[0] + row.1[0]),
            centre[1] + corner_offset(col.1[1] + row.1[1]),
            centre[2] + corner_offset(col.1[2] + row.1[2]),
        ],
        uv: [col.0, row.0],
    }
}

/// Bound the full clipped quad before subdividing. The largest absolute
/// clip coefficient is 128, so the most a corner can move on one axis
/// is floor((|right| + |down|) * 128 / 127). Round outward cheaply.
/// Keep near-plane cuts and any possible signed GPU coordinate wrap.
#[inline(always)]
pub fn outside_grid(centre: [i32; 3], axes: [[i32; 3]; 2], h: i32, near: i32, far: i32) -> bool {
    let extent = |i: usize| {
        let span = axes[0][i].abs() + axes[1][i].abs();
        span + (span >> 6)
    };
    let dz = extent(2);
    let lo = centre[2] - dz;
    let hi = centre[2] + dz;
    if hi < near || lo > far {
        return true;
    }
    if lo < near {
        return false;
    }
    let misses = |axis: usize, edge: i32, limit: i32| {
        let mid = centre[axis].abs();
        let margin = extent(axis);
        (mid - margin) * h > (edge + 1) * hi && (mid + margin) * h < limit * lo
    };
    // 320 x 240 with a possible 240-line page offset.
    misses(0, 160, 1024 - 160) || misses(1, 120, 1024 - 120 - 240)
}

/// Visit each piece in row order, skipping the final vertex of each row.
/// Returns the top-left corner's flat index. Adjacent pieces still
/// share their projected vertices.
#[inline(always)]
pub fn piece_origins(n: usize) -> impl Iterator<Item = usize> {
    let stride = n + 1;
    let end = n * stride;
    let mut edge = n;
    let mut index = 0;
    core::iter::from_fn(move || {
        if index >= end {
            return None;
        }
        let start = index;
        index += 1;
        if index == edge {
            index += 1;
            edge += stride;
        }
        Some(start)
    })
}

/// A GT4 replaces the same two triangles only while both sides stay
/// disjoint. Preserve two GT3 packets when rounding folds a piece back
/// over its diagonal (blend order), or a long span could make either
/// the signed screen coordinate or the primitive size test ambiguous.
#[inline(always)]
pub fn can_pair(xy: &[u32; 4]) -> bool {
    use crate::quad_bounds::extent_code;
    if (extent_code(xy[0]) | extent_code(xy[1]) | extent_code(xy[2]) | extent_code(xy[3])) != 0 {
        return false;
    }
    let (sx, sy) = (
        |i: usize| xy[i] as i16 as i32,
        |i: usize| xy[i] as i32 >> 16,
    );
    let (x, y) = (sx(0), sy(0));
    let (dx, dy) = (sx(2) - x, sy(2) - y);
    let side = |i: usize| (sx(i) - x) * dy - (sy(i) - y) * dx;
    let (a, b) = (side(1), side(3));
    (a ^ b) < 0 || a == 0 || b == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn grid_cells_and_texels_match_all_byte_inputs() {
        for reach in 0..=255 * 255 {
            assert_eq!(
                super::grid_cells(reach),
                ((reach / 254 + 11) / 12).clamp(1, 4)
            );
        }
        for span in -1..=254 {
            for c in -128..=127 {
                assert_eq!(super::grid_texel(span, c), span * (c + 127) / 254);
            }
        }
    }

    #[test]
    fn pairs_keep_the_diagonal_and_reject_folded_or_oversized_pieces() {
        let mut s = [(0, 0), (32, 0), (32, 32), (0, 32)];
        let can_pair = |s: &[(i16, i16); 4]| {
            super::can_pair(&s.map(|(x, y)| x as u16 as u32 | ((y as u16 as u32) << 16)))
        };
        assert!(can_pair(&s));
        s.swap(1, 3);
        assert!(can_pair(&s));
        s[3] = (2, 10);
        assert!(!can_pair(&s));
        s[3] = (672, 0);
        assert!(!can_pair(&s));
        s[3] = (671, -136);
        assert!(can_pair(&s));
        s[3] = (671, -137);
        assert!(!can_pair(&s));
        s[3] = (32, 0);
        s[1] = (-352, 375);
        assert!(can_pair(&s));
        s[1] = (-352, 376);
        assert!(!can_pair(&s));
    }

    #[test]
    fn culled_grids_have_no_visible_piece_in_normal_or_zoom_views() {
        let mut seed = 42u32;
        let mut sample = |range: i32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 9) as i32 % (2 * range + 1) - range
        };
        let mut culled = 0;
        for h in [160, 908] {
            for _ in 0..20_000 {
                let c = [sample(3000), sample(3000), sample(3000) + 1900];
                let axes = [
                    [sample(220), sample(180), sample(140)],
                    [sample(150), sample(200), sample(215)],
                ];
                if !super::outside_grid(c, axes, h, 12, 4096) {
                    continue;
                }
                culled += 1;
                let mut behind = true;
                let mut far = true;
                let mut sides = 15;
                for a in [-128, -127, -64, -1, 0, 1, 63, 127] {
                    for b in [-128, -127, -64, -1, 0, 1, 63, 127] {
                        let v = |i: usize| c[i] + (axes[0][i] * a + axes[1][i] * b) / 127;
                        let z = v(2);
                        behind &= z < 12;
                        far &= z > 4096;
                        if z < 12 {
                            continue;
                        }
                        let x = 160 + v(0) * h / z;
                        let y = 120 + v(1) * h / z;
                        sides &= (x < 0) as u8
                            | ((x >= 320) as u8) << 1
                            | ((y < 0) as u8) << 2
                            | ((y >= 240) as u8) << 3;
                    }
                }
                assert!(behind || far || sides != 0);
            }
        }
        assert!(culled > 10_000);
    }

    #[test]
    fn exact_grid_cuts_and_piece_order() {
        for n in 1..=4usize {
            let step = super::grid_step(n);
            for width in 0..=255 {
                for g in 0..=n as i32 {
                    assert_eq!((width * (g * step)) >> 11, width * g / n as i32);
                }
            }
            let mut count = 0;
            for (i, origin) in super::piece_origins(n).enumerate() {
                assert_eq!(origin, (i / n) * (n + 1) + i % n);
                count += 1;
            }
            assert_eq!(count, n * n);
        }
    }

    #[test]
    fn preproject_only_when_every_grid_depth_is_in_range() {
        for right in [-32768, -100, -1, 0, 1, 17, 300, 32768] {
            for down in [-100, -1, 0, 5, 128] {
                let near = 8;
                let far = 200_000;
                let r = 2 * (i32::abs(right) + i32::abs(down));
                assert!(!super::uncut_grid(near + r - 1, right, down, near, far));
                assert!(!super::uncut_grid(far - r + 1, right, down, near, far));
                for z in [near + r, far - r] {
                    assert!(super::uncut_grid(z, right, down, near, far));
                    // Affine on the rectangle, so extremes are at corners.
                    for a in [-128, 127] {
                        for b in [-128, 127] {
                            let d = z + super::corner_offset(a * right + b * down);
                            assert!((near..=far).contains(&d));
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn every_decal_corner_matches_signed_division() {
        for n in -(1 << 23)..=1 << 23 {
            assert_eq!(super::corner_offset(n), n / 127);
        }
    }
    use super::*;

    #[test]
    fn visible_pieces_match_full_clipping_with_reused_storage() {
        let mut scratch = [ClipVert {
            v: [1, 2, 3],
            uv: [4, 5],
        }; 6];
        for mut mask in 0..81 {
            let mut input = [ClipVert::default(); 4];
            for (i, p) in input.iter_mut().enumerate() {
                let (x, y) = ((i ^ (i >> 1)) as i32 & 1, (i >> 1) as i32);
                p.v = [x * 23 - 9, y * 23 - 8, 5 + mask % 3 * 7];
                p.uv = [x * 24, y * 47];
                mask /= 3;
            }
            let mut reference = [ClipVert::default(); 6];
            let n = clip_near(&input, 12, &mut reference);
            let result = visible_piece(&input, 12, &mut scratch);
            assert_eq!(result, &reference[..n]);
            if input.iter().all(|p| p.v[2] >= 12) {
                assert_eq!(result.as_ptr(), input.as_ptr());
            }
        }
    }

    #[test]
    fn directions_are_unit_and_axial_ones_are_exact() {
        for code in (0..27u16).filter(|&c| c != 13) {
            let v = dir26(code);
            let len2 = (v[0] as i64).pow(2) + (v[1] as i64).pow(2) + (v[2] as i64).pow(2);
            let len = (len2 as f64).sqrt();
            assert!((len - 4096.0).abs() < 60.0, "code {code} length {len}");
        }
        assert_eq!(dir26(1 + 3 * 1 + 9 * 2), [0, 0, 4096]); // +z
        assert_eq!(dir26(3 * 2 + 9 + 1), [0, 4096, 0]); // +y
        assert_eq!(dir26(0 + 3 + 9), [-4096, 0, 0]); // -x
        assert_eq!(dir26(13), [0, 0, 0]);
    }

    #[test]
    fn pattern_levels_put_m_at_256() {
        assert_eq!(pattern_level(b'm'), 256);
        assert_eq!(pattern_level(b'a'), 0);
        assert_eq!(pattern_level(b'z'), 533);
    }

    #[test]
    fn a_switched_off_style_is_dark_and_a_steady_one_is_m() {
        assert_eq!(style_level(true, b"mmaa", 3), 0);
        assert_eq!(style_level(false, b"", 9), 256);
        assert_eq!(style_level(false, b"ma", 0), 256);
        assert_eq!(style_level(false, b"ma", 1), 0);
        assert_eq!(style_level(false, b"ma", 2), 256, "the pattern wraps");
    }

    #[test]
    fn gain_is_zero_at_the_start_level_and_full_at_the_other_end() {
        // Starts lit at "m": off removes the whole stored contribution.
        assert_eq!(style_gain(256, 256), 0);
        assert_eq!(style_gain(0, 256), -256);
        // Starts at an animated pattern's average: dips below it dim, peaks add.
        assert!(style_gain(100, 170) < 0);
        assert!(style_gain(300, 170) > 0);
        // Starts dark: on is the full stored delta.
        assert_eq!(style_gain(0, 0), 0);
        assert_eq!(style_gain(256, 0), 256);
        assert_eq!(style_gain(128, 0), 128);
    }

    #[test]
    fn shifting_a_colour_scales_each_channel_and_clamps() {
        let base = 0x0050_6070; // b 0x50, g 0x60, r 0x70
        let delta = 0x0020_2020;
        assert_eq!(shift_light(base, delta, 0), base);
        assert_eq!(shift_light(base, delta, 256), 0x0070_8090);
        assert_eq!(shift_light(base, delta, -256), 0x0030_4050);
        // Clamped at both ends.
        assert_eq!(shift_light(0x0000_0010, 0x0000_0040, -256), 0);
        assert_eq!(shift_light(0x0000_00f0, 0x0000_0040, 256), 0xff);
        // Half a gain moves half the delta.
        assert_eq!(shift_light(base, delta, 128), 0x0060_7080);
    }

    #[test]
    fn clip_words_round_inward_and_unpack() {
        assert_eq!(clip_word([-48, 48, -48, 48], [48, 48]), CLIP_FULL);
        assert_eq!(clip_edges(CLIP_FULL), [-127, 127, -127, 127]);
        // 10 of 48 is 26.5 127ths: the right edge keeps 26, the left -26.
        let w = clip_word([-10, 10, 0, 47], [48, 48]);
        assert_eq!(clip_edges(w), [-26, 26, 0, 124]);
        // A window off the centre, and clamping to the square.
        assert_eq!(
            clip_edges(clip_word([3, 99, -99, -2], [8, 8])),
            [48, 127, -127, -32]
        );
    }

    #[test]
    fn surface_reach_finds_the_edge_within_a_sixteenth() {
        for edge in [0, 1, 5, 11, 12, 13, 30, 47, 48, 60] {
            let mut calls = 0;
            let r = surface_reach(48, |d| {
                calls += 1;
                d <= edge
            });
            assert!(r <= edge.min(48), "edge {edge}: reach {r} overhangs");
            assert!(edge.min(48) - r <= 3, "edge {edge}: reach {r} too short");
            assert!(calls <= 6, "edge {edge}: {calls} probes");
        }
        assert_eq!(surface_reach(2, |_| true), 2);
        assert_eq!(surface_reach(0, |_| true), 0);
    }

    #[test]
    fn steep_edges_keep_fractional_negative_interpolation() {
        let c = |x, z, u| ClipVert {
            v: [x, 0, z],
            uv: [u, 0],
        };
        let tri = [
            c(0, -900_000, 9),
            c(-2_000_001, 900_000, 0),
            c(10, 900_000, 9),
        ];
        let mut out = [ClipVert::default(); 6];
        assert_eq!(clip_near(&tri, 0, &mut out), 4);
        // Both the z fraction and x product exceed 32 bits before scaling.
        assert_eq!(out[0], c(-1_000_001, 0, 4));
        assert_eq!(out[3], c(5, 0, 9));
    }

    #[test]
    fn a_piece_crossing_the_near_plane_is_cut_not_dropped() {
        let c = |x: i32, z: i32, u: i32| ClipVert {
            v: [x, 0, z],
            uv: [u, 0],
        };
        let quad = [c(0, 4, 0), c(10, 4, 10), c(10, 24, 10), c(0, 24, 0)];
        let mut out = [ClipVert::default(); 6];
        assert_eq!(clip_near(&quad, 2, &mut out), 4, "wholly beyond: unchanged");
        assert_eq!(&out[..4], &quad);
        let tilted = [c(0, 0, 0), c(20, 20, 20), c(20, 40, 20), c(0, 20, 0)];
        let k = clip_near(&tilted, 10, &mut out);
        assert_eq!(k, 5);
        assert!(out[..k].iter().all(|p| p.v[2] >= 10));
        // The cut on the first edge lands half way, texel and all.
        assert!(out[..k].contains(&c(10, 10, 10)));
        assert_eq!(clip_near(&quad, 30, &mut out), 0, "wholly in front: gone");
    }
}

#[cfg(test)]
mod grid_packet_tests {
    use super::*;

    #[test]
    fn projected_and_clipped_packets_agree_at_both_focal_lengths() {
        let mut state = 0x9301_0264u32;
        let mut rnd = |bound| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as i32 % bound
        };
        for h in [160, 908] {
            for n in 1..=4 {
                for _ in 0..500 {
                    let mut view = [ClipVert::default(); 25];
                    let mut screen = [ScreenCorner::default(); 25];
                    for k in 0..(n + 1) * (n + 1) {
                        let v = [rnd(8193) - 4096, rnd(8193) - 4096, 8 + rnd(4089)];
                        let uv = [rnd(256), rnd(256)];
                        view[k] = ClipVert { v, uv };
                        screen[k] = screen_corner(v, uv, h);
                    }
                    for o in piece_origins(n) {
                        let quad = [o, o + 1, o + n + 2, o + n + 1].map(|k| view[k]);
                        let (mut xy, mut uv) = ([0; 6], [0; 6]);
                        let slow = clipped_piece(&quad, 8, 4096, h, &mut xy, &mut uv);
                        let fast = screen_piece(&screen, o, n + 1);
                        assert_eq!(fast.map(|(_, _, z)| (4, z)), slow);
                        if let Some((a, b, _)) = fast {
                            assert_eq!((&a[..], &b[..]), (&xy[..4], &uv[..4]));
                        }
                    }
                }
            }
        }
    }
}
