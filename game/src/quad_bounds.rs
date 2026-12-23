//! Packed screen tests for native world quads. X occupies the low half,
//! Y the high half. No instruction depends on the machine's byte order.

// The low half carries exactly once when x is in -352..=671. Subtract
// that carry from the y bias. If x is out of range the low mask already
// rejects the point, regardless of the carry. This is a sufficient bound
// for GPU extent, never a reason to discard an off-box primitive.
#[inline(always)]
pub fn extent_code(xy: u32) -> u32 {
    const BIAS: u32 = ((136 - 1) << 16) | (0x8000 + 352);
    (xy ^ 0x8000).wrapping_add(BIAS) & 0xfe00_fc00
}

/// Called only after the projection clamp guard, so each coordinate is
/// between -1022 and 1022. Rebiasing puts X between 31746 and 33790.
/// Adding the two-pixel margin cannot carry into Y and subtracting 322
/// cannot borrow from it. Thus both sign bits are exact comparisons.
#[inline(always)]
pub fn outside(words: [u32; 4]) -> bool {
    const SIGN: u32 = 0x8000_8000;
    const LOW: u32 = (2 << 16) | 2;
    const HIGH: u32 = (242 << 16) | 322;
    let [a, b, c, d] = words.map(|v| v ^ SIGN);
    let any_inside_min =
        a.wrapping_add(LOW) | b.wrapping_add(LOW) | c.wrapping_add(LOW) | d.wrapping_add(LOW);
    let all_past_max =
        a.wrapping_sub(HIGH) & b.wrapping_sub(HIGH) & c.wrapping_sub(HIGH) & d.wrapping_sub(HIGH);
    (!any_inside_min | all_past_max) & SIGN != 0
}

/// A coordinate the GTE may have saturated: 1023 or more from the centre on either axis.
#[inline(always)]
pub fn clamped(xy: u32) -> bool {
    let (x, y) = (xy as i16, (xy >> 16) as i16);
    x <= -1023 || x >= 1023 || y <= -1023 || y >= 1023
}

/// [`outside`] for a triangle drawn exactly at its own corners: no margin.
#[inline(always)]
pub fn tri_outside(a: u32, b: u32, c: u32) -> bool {
    const SIGN: u32 = 0x8000_8000;
    const HIGH: u32 = (240 << 16) | 320;
    let (a, b, c) = (a ^ SIGN, b ^ SIGN, c ^ SIGN);
    let all_past_max = a.wrapping_sub(HIGH) & b.wrapping_sub(HIGH) & c.wrapping_sub(HIGH);
    (!(a | b | c) | all_past_max) & SIGN != 0
}

/// The same for a model triangle, whose screen bounds are -1..=320 and -1..=240.
#[inline(always)]
pub fn model_tri_outside(a: u32, b: u32, c: u32) -> bool {
    const SIGN: u32 = 0x8000_8000;
    const LOW: u32 = (1 << 16) | 1;
    const HIGH: u32 = (242 << 16) | 322;
    let (a, b, c) = (
        (a ^ SIGN).wrapping_add(LOW),
        (b ^ SIGN).wrapping_add(LOW),
        (c ^ SIGN).wrapping_add(LOW),
    );
    let all_past_max = a.wrapping_sub(HIGH) & b.wrapping_sub(HIGH) & c.wrapping_sub(HIGH);
    (!(a | b | c) | all_past_max) & SIGN != 0
}

/// A packed subtraction can borrow or carry one unit from X into Y.
/// On GTE screen coordinates (each in -1024..=1023), both biased lanes
/// fitting in 7 bits proves |dx| <= 64 and |dy| <= 65. The tessellator
/// measures length as max + floor(3 * min / 8), at most 89 here.
/// Since |za-zb| <= za+zb, its level-zero displacement is <= 4 * 89.
#[inline(always)]
pub fn small_patch([a, b, c, d]: [u32; 4], budget_q3: u32) -> bool {
    let delta = |x: u32, y: u32| x.wrapping_sub(y).wrapping_add(0x0040_0040);
    budget_q3 >= 4 * 89
        && (delta(a, b) | delta(b, d) | delta(d, c) | delta(c, a)) & 0xff80_ff80 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pack(x: i32, y: i32) -> u32 {
        (x as u16 as u32) | ((y as u32) << 16)
    }

    #[test]
    fn packed_edges_never_certify_an_over_budget_projection() {
        assert!(!small_patch([0; 4], 355));
        assert!(small_patch([0; 4], 356));
        for dx in -2047_i32..=2047 {
            for dy in -2047_i32..=2047 {
                // Each possible edge fits by assigning the endpoints on
                // opposite sides of the screen origin.
                let x = dx >> 1;
                let y = dy >> 1;
                let a = pack(x, y);
                let b = pack(x - dx, y - dy);
                if small_patch([a, b, a, b], 356) {
                    let hi = dx.abs().max(dy.abs());
                    let lo = dx.abs().min(dy.abs());
                    assert!(4 * (hi + lo * 3 / 8) <= 356);
                }
            }
        }
        for corner in 0..4 {
            let mut xy = [0; 4];
            xy[corner] = pack(128, 0);
            assert!(!small_patch(xy, 512));
        }
    }

    #[test]
    fn a_triangle_is_outside_only_when_every_corner_is_past_one_edge() {
        let xs = [-1024, -2, -1, 0, 160, 319, 320, 321, 1023];
        let ys = [-1024, -2, -1, 0, 120, 239, 240, 241, 1023];
        let points: Vec<_> = xs
            .iter()
            .flat_map(|&x| ys.iter().map(move |&y| (x, y)))
            .collect();
        for &a in &points {
            for &b in &points {
                for &c in &points {
                    let t = [a, b, c];
                    let expected = t.iter().all(|p| p.0 < 0)
                        || t.iter().all(|p| p.0 >= 320)
                        || t.iter().all(|p| p.1 < 0)
                        || t.iter().all(|p| p.1 >= 240);
                    let model = t.iter().all(|p| p.0 < -1)
                        || t.iter().all(|p| p.0 > 320)
                        || t.iter().all(|p| p.1 < -1)
                        || t.iter().all(|p| p.1 > 240);
                    let [a, b, c] = t.map(|(x, y)| pack(x, y));
                    assert_eq!(tri_outside(a, b, c), expected);
                    assert_eq!(model_tri_outside(a, b, c), model);
                }
            }
        }
    }

    #[test]
    fn extent_pass_implies_safe_coordinates() {
        for x in -32768..=32767 {
            for y in [-32768, -137, -136, 0, 375, 376, 32767] {
                let ok = (-352..=671).contains(&x) && (-136..=375).contains(&y);
                assert_eq!(extent_code(pack(x, y)) == 0, ok);
            }
            assert_eq!(extent_code(pack(0, x)) == 0, (-136..=375).contains(&x));
        }
    }

    #[test]
    fn every_unclamped_coordinate_and_each_combination_of_boundary_corners() {
        for x in -1022..=1022 {
            for y in -1022..=1022 {
                let visible = (-2..=321).contains(&x) && (-2..=241).contains(&y);
                assert_eq!(outside([pack(x, y); 4]), !visible);
            }
        }
        let corners = [
            (-3, -3),
            (-3, 0),
            (-3, 242),
            (0, -3),
            (0, 242),
            (322, -3),
            (322, 0),
            (322, 242),
            (-2, -2),
            (321, 241),
        ];
        for a in corners {
            for b in corners {
                for c in corners {
                    for d in corners {
                        let quad = [a, b, c, d];
                        let expected = quad.iter().all(|&(x, _)| x < -2)
                            || quad.iter().all(|&(x, _)| x > 321)
                            || quad.iter().all(|&(_, y)| y < -2)
                            || quad.iter().all(|&(_, y)| y > 241);
                        assert_eq!(outside(quad.map(|(x, y)| pack(x, y))), expected);
                    }
                }
            }
        }
    }
}
