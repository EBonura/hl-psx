//! GoldSrc's water samples for a SOLID_BBOX func_pushable. The game cooks
//! the visible half height, while SET_MODEL pads by one unit on either side
//! and SetObjectCollisionBox adds a second unit to the linked bounds.

/// SV_CheckWater checks one unit above absmin. Its centre test chooses
/// which half SV_Submerged searches. A pushable has zero eye offset.
/// Keep the five bisections in Q6 so that narrowing a short box does not
/// keep rounding the same midpoint down. The BSP query takes whole units.
#[inline(always)]
pub fn depth(
    half: i32,
    mut liquid: impl FnMut(i32) -> bool,
    mut water: impl FnMut(i32) -> bool,
) -> Option<i32> {
    let linked = half + 2;
    if !liquid(1 - linked) {
        return None;
    }
    let mut base = 0;
    if liquid(0) {
        if water(linked) {
            // Fully immersed: maxs - mins is the model size, not the
            // linked size. Only the SET_MODEL padding contributes here.
            return Some(2 * (half + 1));
        }
        base = linked << 6;
    }
    let mut stride = linked << 5;
    let mut i = 0;
    while i < 5 {
        let mid = base + stride;
        if water((mid >> 6) - linked) {
            base = mid;
        }
        stride >>= 1;
        i += 1;
    }
    Some((base + stride + 32) >> 6)
}

#[cfg(test)]
mod tests {
    use super::depth;

    #[test]
    fn dry_spawn_only_samples_the_bottom() {
        assert_eq!(
            depth(
                32,
                |y| {
                    assert_eq!(y, -33);
                    false
                },
                |_| panic!()
            ),
            None
        );
    }

    #[test]
    fn waterline_and_full_immersion_use_different_bounds() {
        // A thin layer wets absmin + 1 even with the model bottom dry.
        assert_eq!(depth(32, |y| y < -32, |y| y < -32), Some(2));
        assert_eq!(depth(32, |_| true, |_| true), Some(66));
        // Water level is based on any liquid. The top and recursive
        // samples require water, not static BSP slime or lava.
        assert_eq!(depth(32, |_| true, |_| false), Some(35));
    }

    #[test]
    fn matches_fractional_reference_for_flat_water_surfaces() {
        // Independent SV_RecursiveWaterLevel with floating point inputs.
        for half in 1..=128 {
            let linked = half + 2;
            for surface in -linked - 1..=linked + 1 {
                let wet = |y: i32| y < surface;
                let expected = if !wet(1 - linked) {
                    None
                } else if wet(linked) {
                    Some(2 * (half + 1))
                } else {
                    let h = linked as f32;
                    let (mut lo, mut hi) = if wet(0) { (0.0, h) } else { (-h, 0.0) };
                    for _ in 0..5 {
                        let y = (hi + lo) * 0.5;
                        if y < surface as f32 {
                            lo = y;
                        } else {
                            hi = y;
                        }
                    }
                    Some((h + (hi + lo) * 0.5).round() as i32)
                };
                assert_eq!(
                    depth(half, wet, wet),
                    expected,
                    "half={half}, surface={surface}"
                );
            }
        }
    }
}
