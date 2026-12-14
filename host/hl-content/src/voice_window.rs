//! Budget speech copied from the room arena on demand. Count one ADPCM
//! parking block for each live SPU slot, and keep each full PSAU in RAM.
//! This is a feasibility check against a retained bank, before guest DMA.

#[derive(Debug)]
pub struct Plan {
    pub slots: usize,
    pub slot_bytes: usize,
    pub freed: usize,
    pub arena: usize,
    pub moved: Vec<usize>,
}

/// Inputs are complete PSAU lengths. Only offer lines actually played by
/// the speech mixer. Other one-shots and map loops need resident samples.
pub fn plan(
    actors: usize,
    base: &[usize],
    new: &[usize],
    optional: &[(usize, usize)],
    margin: usize,
) -> Option<Plan> {
    if actors == 0 || base.is_empty() || new.is_empty() {
        return None;
    }
    let lengths = base.iter().chain(new).copied();
    if lengths
        .clone()
        .chain(optional.iter().map(|&(_, b)| b))
        .any(|b| b < 48 || b % 16 != 0)
    {
        return None;
    }
    // One 32-bit offset per map sample and a 16-byte descriptor.
    let arena = 96 * 4 + 16 + lengths.clone().sum::<usize>();
    let released = base.iter().map(|b| b - 16).sum::<usize>();
    let minimum = lengths.max()? - 16;
    let mut best = None;
    // Try every possible slot size. For a fixed size, the largest
    // eligible lines recover the required SPU bytes with the fewest DMAs.
    let mut eligible = optional.to_vec();
    eligible.sort_unstable_by_key(|&(id, b)| (std::cmp::Reverse(b), id));
    for slot_bytes in std::iter::once(minimum).chain(
        eligible
            .iter()
            .map(|&(_, b)| b - 16)
            .filter(|&b| b > minimum),
    ) {
        let mut freed = released;
        let mut ram = arena;
        let mut moved = Vec::new();
        let mut slots = actors.min(2);
        for &(id, bytes) in &eligible {
            if freed >= slots * slot_bytes {
                break;
            }
            if bytes - 16 <= slot_bytes {
                // Once shared with chatter we must support both speech voices.
                slots = 2;
                moved.push(id);
                ram += bytes;
                freed += bytes - 16;
            }
        }
        if ram <= margin && freed >= slots * slot_bytes {
            let cost = |p: &Plan| (p.slot_bytes, p.moved.len(), p.arena);
            let candidate = Plan {
                slots,
                slot_bytes,
                freed,
                arena: ram,
                moved,
            };
            if best.as_ref().is_none_or(|p| cost(&candidate) < cost(p)) {
                best = Some(candidate);
            }
        }
    }
    best
}

#[test]
fn reserve_a_second_slot_before_sharing_a_single_speakers_storage() {
    let single = plan(1, &[6400], &[6400], &[], 13216).unwrap();
    assert_eq!(
        (single.slots, single.slot_bytes, single.freed),
        (1, 6384, 6384)
    );
    assert!(plan(2, &[6400], &[6400], &[], 50000).is_none());
    assert!(plan(1, &[6400], &[8000], &[(2, 8000)], 50000).is_none());
    let pool = plan(1, &[6400], &[8000], &[(2, 8000), (3, 1648)], 24448).unwrap();
    assert_eq!((pool.slots, pool.arena, pool.moved), (2, 24448, vec![2, 3]));
    assert!(plan(1, &[6400], &[8000], &[(2, 8000), (3, 1648)], 24447).is_none());
}
