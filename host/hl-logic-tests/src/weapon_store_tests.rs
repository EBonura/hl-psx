//! The weapon store against a plain model of it, with the actor stream writing over the space.
use crate::weapon_store::Store;

const BANK: u16 = hl_format::weapon_audio::BANK_CHUNK_BASE as u16;
const IDS: [u16; 9] = [
    1000,
    1001,
    1002,
    1003,
    1004,
    1005,
    BANK,
    BANK + 7,
    BANK + 12,
];
const EDGE: usize = 16;
const GUARD: u32 = 0xdead_beef;

struct Kept {
    id: u16,
    words: Vec<u32>,
    bytes: usize,
}

fn total(kept: &[Kept]) -> usize {
    kept.iter().map(|k| k.words.len()).sum()
}

/// What `keep` must do: weapons give way first, a bank only to a bank, `spare` never.
fn keep(kept: &mut Vec<Kept>, new: Kept, room: usize, spare: u16) {
    let stays = |k: u16| k == spare || (k >= BANK && new.id < BANK);
    let held: Vec<_> = kept.iter().filter(|k| stays(k.id)).collect();
    let held_words: usize = held.iter().map(|k| k.words.len()).sum();
    if kept.iter().any(|k| k.id == new.id) || held_words + new.words.len() > room || held.len() == 6
    {
        return;
    }
    while kept.len() == 6 || total(kept) + new.words.len() > room {
        let i = kept
            .iter()
            .position(|k| k.id < BANK && !stays(k.id))
            .or_else(|| kept.iter().position(|k| !stays(k.id)))
            .unwrap();
        kept.remove(i);
    }
    kept.push(new);
}

fn check(store: &Store, base: *mut u32, kept: &[Kept], reached: usize, space: usize) {
    for id in IDS {
        let want = kept.iter().find(|k| k.id == id);
        let found = store.find(id);
        assert_eq!(found.is_some(), want.is_some(), "chunk {id}");
        if let (Some((at, bytes)), Some(want)) = (found, want) {
            assert_eq!(bytes, want.bytes);
            assert!(at >= reached && at + want.words.len() <= space);
            let held = unsafe { core::slice::from_raw_parts(base.add(at), want.words.len()) };
            assert_eq!(held, want.words, "chunk {id} is damaged");
        }
    }
}

#[test]
fn random_use_matches_the_model() {
    let mut seed = 0x2545_f491u32;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % n
    };
    for _ in 0..1500 {
        let space = 64 + next(3000);
        let mut memory = vec![GUARD; space + 2 * EDGE];
        let base = unsafe { memory.as_mut_ptr().add(EDGE) };
        let mut store = Store::EMPTY;
        store.reset(space);
        let mut kept: Vec<Kept> = Vec::new();
        let mut reached = 0;
        for step in 0..60u32 {
            let id = IDS[next(IDS.len())];
            match next(8) {
                0 => {
                    // The actors write first and tell afterwards, as a frame does.
                    let word = next(space / 3);
                    for k in 0..word {
                        unsafe { base.add(k).write(0x00ac_7012) };
                    }
                    store.reach(word);
                    reached = reached.max(word);
                    while !kept.is_empty() && space - total(&kept) < reached {
                        kept.pop();
                    }
                }
                1 => {
                    unsafe { store.remove(base, id) };
                    kept.retain(|k| k.id != id);
                }
                2..=5 => {
                    let bytes = 1 + next(space * 3);
                    let words: Vec<u32> = (0..bytes.div_ceil(4) as u32)
                        .map(|k| step << 26 ^ (id as u32) << 12 ^ k)
                        .collect();
                    let spare = IDS[next(IDS.len())];
                    unsafe { store.keep(base, id, words.as_ptr(), bytes, spare) };
                    keep(&mut kept, Kept { id, words, bytes }, space - reached, spare);
                }
                _ => {}
            }
            check(&store, base, &kept, reached, space);
        }
        let edges = memory[..EDGE].iter().chain(&memory[EDGE + space..]);
        assert!(
            edges.copied().all(|w| w == GUARD),
            "wrote outside the space"
        );
    }
}

#[test]
fn the_actors_take_the_whole_space_at_once() {
    let space = 20_000;
    let mut memory = vec![0u32; space];
    let base = memory.as_mut_ptr();
    let mut store = Store::EMPTY;
    store.reset(space);
    let chunk = vec![7u32; 5000];
    for id in [1000, 1007, BANK + 12] {
        unsafe { store.keep(base, id, chunk.as_ptr(), 20_000, 0) };
        assert!(store.find(id).is_some());
    }
    // One word into the newest chunk drops that one alone; the full space drops them all.
    store.reach(5001);
    assert!(store.find(BANK + 12).is_none() && store.find(1007).is_some());
    store.reach(space);
    assert!(IDS.iter().all(|&id| store.find(id).is_none()));
    // And nothing comes back into it on this map.
    unsafe { store.keep(base, 1000, chunk.as_ptr(), 20_000, 0) };
    assert!(store.find(1000).is_none());
    store.reset(space);
    unsafe { store.keep(base, 1000, chunk.as_ptr(), 20_000, 0) };
    assert!(store.find(1000).is_some());
}
