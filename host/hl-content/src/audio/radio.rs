//! The opening PA banks use 256-high strips in otherwise idle texture pages.
//! The two speech voices retain independent stage addresses including their parking tails.
//! A high-bit window entry carries the relative X and width of one complete PSAU.
use super::*;
const ROWS: usize = 256;
const WORD_COLUMN: usize = 2 * ROWS;
const MAX_STAGE: usize = 20080;
fn insert(
    window: &mut [u8],
    pixels: &mut [u8],
    cursor: &mut usize,
    id: usize,
    blob: &[u8],
    slot: usize,
) -> Result<()> {
    if id >= hl_format::voice_window::EXTRA[0] as usize
        || window.get(id * 4..id * 4 + 4) != Some(&[0; 4])
        || blob.len() < 48
        || blob.len() > slot + 32
        || blob.len() % 16 != 0
        || blob.get(..4) != Some(b"PSAU")
        || u32::from_le_bytes(blob[8..12].try_into()?) as usize + 12 != blob.len()
    {
        return Err(format!("invalid or occupied radio clip {id}").into());
    }
    let width = blob.len().div_ceil(WORD_COLUMN);
    let stride = pixels.len() / ROWS;
    if *cursor + width > stride / 2 {
        return Err("radio exceeds private pages".into());
    }
    let meta = 0x80000000u32 | (*cursor as u32) << 8 | width as u32;
    window[id * 4..id * 4 + 4].copy_from_slice(&meta.to_le_bytes());
    for (y, chunk) in blob.chunks(width * 2).enumerate() {
        let o = y * stride + 2 * (*cursor);
        pixels[o..o + chunk.len()].copy_from_slice(chunk);
    }
    *cursor += width;
    Ok(())
}
pub(super) fn assign(
    map: usize,
    keys: &[&str],
    bank: &mut [Vec<u8>],
    window: &mut [u8],
    extra: &[(String, Vec<u8>)],
) -> Result<Vec<u8>> {
    let (pages, expected, slot) = match map {
        7 if keys.len() == 52 && keys[50..] == ["spk:C1A0_0", "spk:C1A0_1"] => (10, 21, 19392),
        17 if keys.len() == 76
            && keys[5..8] == ["SC_HELLO8", "barney/ba_attack2.wav", "barney/ba_die3.wav"] =>
        {
            (7, 12, 10672)
        }
        _ => return Err("not the approved radio profile".into()),
    };
    if extra.len() != expected
        || window.len() < hl_format::voice_window::TABLE + 16
        || window[window.len() - 8..] != [0, 1, map as u8, 0, b'H', b'V', b'W', b'1']
        || bank.len() != keys.len()
        || bank[0].len() != slot + 32
        || bank[1].len() != slot + 32
    {
        return Err("radio slot profile mismatch".into());
    }
    let mut pixels = vec![0; pages * 64 * WORD_COLUMN];
    let mut cursor = 0;
    let before: usize = bank.iter().map(Vec::len).sum();
    let slot = if map == 17 {
        for i in 5..=7 {
            insert(window, &mut pixels, &mut cursor, i, &bank[i], MAX_STAGE)?;
            bank[i] = region_blob(16);
        }
        bank[0] = region_blob(MAX_STAGE);
        bank[1] = region_blob(MAX_STAGE);
        MAX_STAGE
    } else {
        slot
    };
    if bank.iter().map(Vec::len).sum::<usize>() > before {
        return Err("radio grew original SPU plan".into());
    }
    for (i, (key, b)) in extra.iter().enumerate() {
        let name = if map == 7 {
            format!("spk:C1A0_{}", i + 2)
        } else {
            format!("spk:C1A1_{i}")
        };
        if key != &name
            || b.len() < 48
            || u32::from_le_bytes(b[16..20].try_into()?) < SPEAKER_RATE_FLOOR
        {
            return Err("invalid radio phrase".into());
        }
        insert(window, &mut pixels, &mut cursor, keys.len() + i, b, slot)?;
    }
    Ok(pixels)
}
#[test]
#[ignore = "requires original data, HL_VALVE and frozen HL_ENV_SOUND_COOKED_DATA"]
fn pa_roundtrip() {
    let valve = std::env::var("HL_VALVE").unwrap();
    let valve = Path::new(&valve);
    let data = std::env::var("HL_ENV_SOUND_COOKED_DATA").unwrap();
    let data = Path::new(&data).join("voices");
    let manifest = fs::read_to_string(data.join("manifest.txt")).unwrap();
    let sentences = load_sentences(valve).unwrap();
    for (map, group, first, count, n) in [(7, "C1A0_", 2, 23, 52), (17, "C1A1_", 0, 12, 76)] {
        let pack = fs::read(data.join(format!("chunk_{}.psxa", 3100 + map))).unwrap();
        let old = hsfx_entries(&pack).unwrap();
        let win = fs::read(data.join(format!("window_{map}.hvw"))).unwrap();
        let keys: Vec<_> = (0..n)
            .map(|id| {
                manifest
                    .lines()
                    .find_map(|l| l.strip_prefix(&format!("{map}|{id}|")))
                    .unwrap()
            })
            .collect();
        let mut ext: Vec<_> = (first..count)
            .map(|id| {
                let key = format!("{group}{id}");
                let blob = cook_psau(
                    &concat_sources(valve, &sentences[&key]).unwrap().unwrap(),
                    4000,
                    false,
                );
                (format!("spk:{key}"), blob)
            })
            .collect();
        let mut bank = old.clone();
        let mut new = win.clone();
        let pixels = assign(map, &keys, &mut bank, &mut new, &ext).unwrap();
        let mut restored = 0;
        for i in 0..(n + ext.len()) {
            let meta = u32::from_le_bytes(new[i * 4..i * 4 + 4].try_into().unwrap());
            if meta >> 31 == 0 {
                if i > 1 {
                    assert_eq!(old[i], bank[i]);
                }
                continue;
            }
            let x = ((meta >> 8) & 0x7fffff) as usize;
            let w = (meta & 255) as usize;
            let mut read = Vec::new();
            for row in pixels.chunks_exact(pixels.len() / 256) {
                read.extend_from_slice(&row[x * 2..x * 2 + w * 2]);
            }
            let expected = if i < n { &old[i] } else { &ext[i - n].1 };
            assert_eq!(&read[..expected.len()], expected);
            assert!(read[expected.len()..].iter().all(|&v| v == 0));
            assert!(expected.len() <= bank[0].len().min(bank[1].len()));
            restored += 1;
        }
        assert_eq!(&new[n * 4 + ext.len() * 4..], &win[n * 4 + ext.len() * 4..]);
        assert!(hsfx(&bank).len() <= hsfx(&old).len());
        println!(
            "map {map} stored {restored} exact clips, {} VRAM bytes, saved {} SPU bytes; slot {} B",
            pixels.len(),
            hsfx(&old).len() - hsfx(&bank).len(),
            bank[0].len() - 32
        );
        assert!(assign(map, &keys, &mut old.clone(), &mut win.clone(), &ext[1..]).is_err());
        assert!(assign(map, &keys, &mut old.clone(), &mut new.clone(), &ext).is_err());
        let mut bad = keys.clone();
        bad[if map == 7 { 50 } else { 6 }] = "unknown";
        assert!(assign(map, &bad, &mut old.clone(), &mut win.clone(), &ext).is_err());
        ext.swap(0, 1);
        assert!(assign(map, &keys, &mut old.clone(), &mut win.clone(), &ext).is_err());
    }
}

#[test]
fn radio_bounds_are_checked_before_storing_a_strip() {
    let mut pixels = vec![0u8; 2 * WORD_COLUMN];
    let mut index = vec![0u8; hl_format::voice_window::TABLE];
    let mut cursor = 0;
    let small = region_blob(16);
    let large = region_blob(512);
    let over = region_blob(MAX_STAGE + 16);
    let mut malformed = small.clone();
    malformed[8] ^= 1;
    assert!(insert(&mut index, &mut pixels, &mut cursor, 5, &over, MAX_STAGE).is_err());
    assert!(insert(
        &mut index,
        &mut pixels,
        &mut cursor,
        5,
        &malformed,
        MAX_STAGE
    )
    .is_err());
    assert!(insert(&mut index, &mut pixels, &mut cursor, 96, &small, MAX_STAGE).is_err());
    assert_eq!(cursor, 0);
    insert(&mut index, &mut pixels, &mut cursor, 5, &small, MAX_STAGE).unwrap();
    assert!(insert(&mut index, &mut pixels, &mut cursor, 5, &small, MAX_STAGE).is_err());
    assert!(insert(&mut index, &mut pixels, &mut cursor, 6, &large, MAX_STAGE).is_err());
    assert_eq!(cursor, 1);
    assert_eq!(&index[24..28], &[0; 4]);
    insert(&mut index, &mut pixels, &mut cursor, 6, &small, MAX_STAGE).unwrap();
    assert_eq!(cursor, 2);
}
