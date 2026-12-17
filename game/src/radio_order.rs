//! GoldSrc creates a group in numeric sentence order, swaps two random
//! entries four times per line and then consumes that queue from the front.
#[inline(always)]
pub fn take(
    order: &mut [u8; 23],
    remaining: &mut u8,
    n: usize,
    mut below: impl FnMut(usize) -> usize,
) -> usize {
    if n != 12 && n != 23 {
        return 0;
    }
    if *remaining == 0 || *remaining as usize > n {
        for (i, value) in order.iter_mut().take(n).enumerate() {
            *value = i as u8;
        }
        for _ in 0..4 * n {
            order.swap(below(n), below(n));
        }
        *remaining = n as u8;
    }
    let next = n - *remaining as usize;
    *remaining -= 1;
    order[next] as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_original_cycles_without_replacement() {
        for n in [23, 12] {
            for seed in 0..256u32 {
                let mut state = seed;
                let mut calls = 0;
                let mut order = [0; 23];
                let mut left = 0;
                for cycle in 1..=2 {
                    let mut seen = 0u32;
                    for _ in 0..n {
                        let i = take(&mut order, &mut left, n, |range| {
                            calls += 1;
                            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                            (state >> 8) as usize % range
                        });
                        assert!(i < n && seen & (1 << i) == 0);
                        seen |= 1 << i;
                        assert_eq!(calls, cycle * n * 8);
                    }
                    assert_eq!(seen, (1 << n) - 1);
                }
            }
        }
    }
}
