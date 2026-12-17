//! USENTENCEG_InitLRU creates a group's queue once, when SENTENCEG_Init
//! initializes the session. Each speaker consumes its own group's queue.
//! Crossing a map or toggling the speaker does not discard its unused lines.
#[repr(C)]
pub struct Groups {
    queue: [[u8; 23]; 2],
    left: [u8; 2],
}

impl Groups {
    pub const NEW: Self = Self {
        queue: [[0; 23]; 2],
        left: [0; 2],
    };

    // The two verified maps have one distinct preset each, with distinct
    // group counts. Do not guess a group for any unsupported count.
    #[inline(always)]
    pub fn choose(&mut self, n: usize, below: impl FnMut(usize) -> usize) -> usize {
        let i = usize::from(n == 12);
        take(&mut self.queue[i], &mut self.left[i], n, below)
    }
}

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

    #[test]
    fn returning_to_a_group_does_not_reset_or_steal_its_queue() {
        let mut groups = Groups::NEW;
        let mut calls = [0; 2];
        for round in 0..46 {
            for (i, n) in [23, 12].into_iter().enumerate() {
                let pick = groups.choose(n, |_| {
                    calls[i] += 1;
                    0
                });
                assert_eq!(pick, round % n);
                assert_eq!(calls[i], (round / n + 1) * n * 8);
            }
        }
        assert_eq!(groups.choose(0, |_| panic!()), 0);
        assert_eq!(groups.choose(33, |_| panic!()), 0);
    }
}
