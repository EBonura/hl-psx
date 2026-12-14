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

/// Cut a convex polygon (`n` corners, in order) at the plane `z = near`,
/// keeping the part at or beyond it, with the texel coordinates carried along
/// the cut edges. Returns the corner count (0 when nothing is left); `out`
/// holds up to `n + 1` corners.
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let c = |x, z, u| ClipVert { v: [x, 0, z], uv: [u, 0] };
        let tri = [c(0, -900_000, 9), c(-2_000_001, 900_000, 0), c(10, 900_000, 9)];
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
