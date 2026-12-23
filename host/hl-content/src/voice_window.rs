//! Budget speech copied from the room arena on demand. Count one ADPCM
//! parking block for each live SPU slot, and keep each full PSAU in RAM.
use hl_format::voice_window::{reply, COUNT, FOOTER, HEV, MAGIC, NO_SLOT, REPLIES, TABLE};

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
    let arena = TABLE + FOOTER + lengths.clone().sum::<usize>();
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
        // A displaced ID not used as a slot still needs a silent ADPCM
        // block plus its parking block to preserve every subsequent ID.
        let mut credit = released - base.len() * 32;
        let mut ram = arena;
        let mut moved = Vec::new();
        let mut slots = actors.min(2);
        for &(id, bytes) in &eligible {
            if base.len() + moved.len() >= slots && credit >= slots * (slot_bytes - 32) {
                break;
            }
            if bytes - 16 <= slot_bytes {
                // Once shared with chatter we must support both speech voices.
                slots = 2;
                moved.push(id);
                ram += bytes;
                credit += bytes - 48;
            }
        }
        let freed = credit + slots * 32;
        if base.len() + moved.len() >= slots && ram <= margin && freed >= slots * slot_bytes {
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

/// Keep the HSFX directory order and place the original payloads in a
/// separate block. The map builder fills in the first two footer words.
pub fn pack(
    map: u16,
    pool: &Plan,
    resident: &mut [Vec<u8>],
    base: &[usize],
    extra: &[(usize, Vec<u8>)],
    reserve: impl Fn(usize) -> Vec<u8>,
) -> Vec<u8> {
    let mut data = vec![0; TABLE];
    let mut insert = |id: usize, clip: &[u8]| {
        assert!(id < COUNT && clip.len() <= pool.slot_bytes + 16);
        assert_eq!(&data[id * 4..id * 4 + 4], &[0; 4]);
        let offset = (data.len() as u32).to_le_bytes();
        data[id * 4..id * 4 + 4].copy_from_slice(&offset);
        data.extend_from_slice(clip);
    };
    let mut slots = [0u8; 2];
    for (i, &id) in base.iter().chain(&pool.moved).enumerate() {
        insert(id, &resident[id]);
        let bytes = if i < pool.slots {
            // The SDK bounds each DMA against the following resident ID.
            assert!(id + 1 < resident.len());
            slots[i] = id as u8;
            pool.slot_bytes
        } else {
            32
        };
        resident[id] = reserve(bytes - 16);
        assert_eq!(resident[id].len(), bytes + 16);
    }
    if pool.slots == 1 {
        slots[1] = slots[0];
    }
    for (id, clip) in extra {
        insert(*id, clip);
    }
    data.extend_from_slice(&[0; 8]);
    data.extend_from_slice(&slots);
    data.extend_from_slice(&map.to_le_bytes());
    data.extend_from_slice(MAGIC);
    assert_eq!(data.len(), pool.arena);
    data
}

/// The bytes `append_replies` adds for these clips.
#[cfg(test)]
fn replies_len(clips: &[usize]) -> usize {
    if clips.is_empty() {
        0
    } else {
        reply::HEADER + clips.iter().sum::<usize>()
    }
}

/// Add the further members of the reply groups to a talk window, before the suit's
/// words: `groups[g]` holds group `g`'s complete PSAU clips in the order the game
/// counts them (`hl_format::voice_window::reply`).
pub fn append_replies(mut data: Vec<u8>, groups: &[Vec<Vec<u8>>; reply::GROUPS]) -> Vec<u8> {
    if groups.iter().all(Vec::is_empty) {
        return data;
    }
    assert!(data.len() >= TABLE + FOOTER && data.len() % 16 == 0);
    assert_eq!(
        &data[HEV * 4..HEV * 4 + 4],
        &[0; 4],
        "the suit's words go last"
    );
    assert_eq!(
        &data[REPLIES * 4..REPLIES * 4 + 4],
        &[0; 4],
        "the window already has replies"
    );
    let footer = data.split_off(data.len() - FOOTER);
    let offset = data.len() as u32;
    data[REPLIES * 4..REPLIES * 4 + 4].copy_from_slice(&offset.to_le_bytes());
    let mut header = [0u8; reply::HEADER];
    let mut at = data.len() + reply::HEADER;
    for (g, group) in groups.iter().enumerate() {
        assert!(group.len() <= usize::from(reply::MOST));
        header[g] = group.len() as u8;
        for (n, clip) in group.iter().enumerate() {
            assert!(clip.len() >= 48 && clip.len() % 16 == 0);
            let entry = reply::COUNTS + (g * usize::from(reply::MOST) + n) * 4;
            header[entry..entry + 4].copy_from_slice(&(at as u32).to_le_bytes());
            at += clip.len();
        }
    }
    data.extend_from_slice(&header);
    for clip in groups.iter().flatten() {
        data.extend_from_slice(clip);
    }
    data.extend_from_slice(&footer);
    data
}

#[test]
fn further_replies_ride_before_the_suit_words_and_answer_to_their_group() {
    use hl_format::voice_window::split;
    fn sample(bytes: usize, mark: u8) -> Vec<u8> {
        let mut blob = vec![mark; bytes + 32];
        blob[..4].copy_from_slice(b"PSAU");
        blob[8..12].copy_from_slice(&((bytes + 20) as u32).to_le_bytes());
        blob
    }
    let room_of = |window: &[u8]| {
        let mut window = window.to_vec();
        let end = window.len() - FOOTER;
        window[end..end + 4].copy_from_slice(&16u32.to_le_bytes());
        window[end + 4..end + 8].copy_from_slice(&5u32.to_le_bytes());
        let mut room = b"world".to_vec();
        room.resize(16, 0);
        room.extend_from_slice(&window);
        room
    };
    let mut bank = vec![sample(64, 0), sample(16, 0)];
    let pool = plan(1, &[96], &[64], &[], TABLE + FOOTER + 160).unwrap();
    let talk = pack(7, &pool, &mut bank, &[0], &[(96, sample(32, 0))], |b| {
        sample(b, 0)
    });
    // No further member: the window is the bytes it was.
    assert_eq!(append_replies(talk.clone(), &Default::default()), talk);
    let plain = room_of(&talk);
    let window = split(&plain, 7).unwrap().1.unwrap();
    assert_eq!(
        (0..5).map(|g| window.replies(g)).collect::<Vec<_>>(),
        [0; 5]
    );
    assert!(window.clip(reply::id(0, 0)).is_none());
    // Barney's stay has one, the scientist's follow two and stay one.
    let groups = [
        vec![],
        vec![sample(16, 1)],
        vec![sample(48, 2), sample(16, 3)],
        vec![sample(32, 4)],
    ];
    let sizes: Vec<_> = groups.iter().flatten().map(Vec::len).collect();
    let with = append_replies(talk.clone(), &groups);
    assert_eq!(with.len(), talk.len() + replies_len(&sizes));
    let with = append_hev(Some(with), 7, b"HEVB-suit-words-17");
    let room = room_of(&with);
    let window = split(&room, 7).unwrap().1.unwrap();
    assert_eq!(
        (0..5).map(|g| window.replies(g)).collect::<Vec<_>>(),
        [0, 1, 2, 1, 0]
    );
    for (g, group) in groups.iter().enumerate() {
        for n in 0..reply::MOST {
            assert_eq!(
                window.clip(reply::id(g as u8, n)),
                group.get(usize::from(n)).map(Vec::as_slice),
                "group {g} member {n}"
            );
        }
    }
    // The lines the window had answer as before, and the suit's words are still last.
    assert!(window.clip(0).is_some() && window.clip(96).is_some() && window.clip(1).is_none());
    assert_eq!(&window.hev().unwrap()[..18], b"HEVB-suit-words-17");
    assert!(window.clip(u8::MAX).is_none());
}

/// Add the suit's staged words (`hl_format::hev` block) to the map's window, last,
/// or make a window that carries only them. The map builder fills in the first two
/// footer words, as for any window.
pub fn append_hev(window: Option<Vec<u8>>, map: u16, block: &[u8]) -> Vec<u8> {
    let mut data = window.unwrap_or_else(|| {
        let mut data = vec![0; TABLE];
        data.extend_from_slice(&[0; 8]);
        data.extend_from_slice(&[NO_SLOT; 2]);
        data.extend_from_slice(&map.to_le_bytes());
        data.extend_from_slice(MAGIC);
        data
    });
    assert!(data.len() >= TABLE + FOOTER && data.len() % 16 == 0);
    assert_eq!(
        &data[HEV * 4..HEV * 4 + 4],
        &[0; 4],
        "the window already has suit words"
    );
    let footer = data.split_off(data.len() - FOOTER);
    let offset = data.len() as u32;
    data[HEV * 4..HEV * 4 + 4].copy_from_slice(&offset.to_le_bytes());
    data.extend_from_slice(block);
    data.resize(data.len().next_multiple_of(16), 0);
    data.extend_from_slice(&footer);
    data
}

#[test]
fn suit_words_ride_in_a_window_with_or_without_talk() {
    use hl_format::voice_window::split;
    let block = b"HEVB-suit-words-17".to_vec();
    let mut room = b"world".to_vec();
    room.resize(16, 0);
    let mut window = append_hev(None, 9, &block);
    let end = window.len() - FOOTER;
    window[end..end + 4].copy_from_slice(&16u32.to_le_bytes());
    window[end + 4..end + 8].copy_from_slice(&5u32.to_le_bytes());
    room.extend_from_slice(&window);
    let (body, window) = split(&room, 9).unwrap();
    assert_eq!(body, b"world");
    let window = window.unwrap();
    assert!(!window.talks());
    assert_eq!(&window.hev().unwrap()[..block.len()], block.as_slice());
    assert!(window.clip(0).is_none());
    // A window with talk lines keeps them and gains the words.
    fn sample(bytes: usize) -> Vec<u8> {
        let mut blob = vec![0; bytes + 32];
        blob[..4].copy_from_slice(b"PSAU");
        blob[8..12].copy_from_slice(&((bytes + 20) as u32).to_le_bytes());
        blob
    }
    let mut bank = vec![sample(64), sample(16)];
    let pool = plan(1, &[96], &[64], &[], TABLE + FOOTER + 160).unwrap();
    let talk = pack(7, &pool, &mut bank, &[0], &[(96, sample(32))], sample);
    let mut window = append_hev(Some(talk), 7, &block);
    let end = window.len() - FOOTER;
    window[end..end + 4].copy_from_slice(&16u32.to_le_bytes());
    window[end + 4..end + 8].copy_from_slice(&5u32.to_le_bytes());
    let mut room = b"world".to_vec();
    room.resize(16, 0);
    room.extend_from_slice(&window);
    let window = split(&room, 7).unwrap().1.unwrap();
    assert!(window.talks());
    assert!(window.clip(96).is_some());
    assert_eq!(&window.hev().unwrap()[..block.len()], block.as_slice());
}

#[test]
fn reserve_a_second_slot_before_sharing_a_single_speakers_storage() {
    let single = plan(1, &[6400], &[6400], &[], TABLE + FOOTER + 12800).unwrap();
    assert_eq!(
        (single.slots, single.slot_bytes, single.freed),
        (1, 6384, 6384)
    );
    assert!(plan(2, &[6400], &[6400], &[], 50000).is_none());
    assert!(plan(1, &[6400], &[8000], &[(2, 8000)], 50000).is_none());
    let pool = plan(
        1,
        &[6400],
        &[8000],
        &[(2, 8000), (3, 1648)],
        TABLE + FOOTER + 24048,
    )
    .unwrap();
    assert_eq!(
        (pool.slots, pool.arena, pool.moved),
        (2, TABLE + FOOTER + 24048, vec![2, 3])
    );
    assert_eq!(pool.freed, 2 * pool.slot_bytes);
    assert!(plan(
        1,
        &[6400],
        &[8000],
        &[(2, 8000), (3, 1648)],
        TABLE + FOOTER + 24047
    )
    .is_none());
    assert!(plan(1, &[6400], &[8000], &[(2, 8000), (3, 1632)], 50000).is_none());
}

#[test]
fn room_speech_keeps_end_relative_world_data_and_rejects_bad_offsets() {
    use hl_format::voice_window::split;
    fn sample(bytes: usize) -> Vec<u8> {
        let mut blob = vec![0; bytes + 32];
        blob[..4].copy_from_slice(b"PSAU");
        blob[8..12].copy_from_slice(&((bytes + 20) as u32).to_le_bytes());
        blob
    }
    let original = sample(64);
    let extra = sample(32);
    let mut bank = vec![original.clone(), sample(16)];
    let pool = plan(1, &[96], &[64], &[], TABLE + FOOTER + 160).unwrap();
    let mut appendix = pack(7, &pool, &mut bank, &[0], &[(96, extra.clone())], sample);
    let world = b"world-SKB2-DSL1";
    let mut room = world.to_vec();
    room.resize(16, 0);
    let end = appendix.len() - FOOTER;
    appendix[end..end + 4].copy_from_slice(&16u32.to_le_bytes());
    appendix[end + 4..end + 8].copy_from_slice(&(world.len() as u32).to_le_bytes());
    room.extend_from_slice(&appendix);
    let (body, window) = split(&room, 7).unwrap();
    assert_eq!(body, world);
    let window = window.unwrap();
    assert_eq!(window.clip(0), Some(original.as_slice()));
    assert_eq!(window.clip(96), Some(extra.as_slice()));
    assert!(window.clip(1).is_none());
    assert!(window.clip(COUNT as u8).is_none());
    assert!(split(&room, 8).is_none());
    assert_eq!(split(world, 7).unwrap().0, world);
    room[16 + TABLE + 8] = 0;
    assert!(split(&room, 7).is_none());
    room[16 + TABLE + 8] = 84;
    room[16] += 1;
    assert!(split(&room, 7).is_none());
}
