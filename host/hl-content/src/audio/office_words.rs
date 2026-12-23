use super::*;
use crate::hev::Cooked;
use hl_format::hev::*;

fn field(data: &[u8], p: usize) -> usize {
    u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) as usize
}

fn pack(words: &Cooked, map: usize, data: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut lines = vec![
        S_HLTH3,
        S_HLTH2,
        if map == 20 { S_DMG1 } else { S_DMG6 },
        S_DMG0,
        S_DMG4,
        S_MED1,
        S_HEAL7,
        S_AMO0,
        S_DMG5,
    ];
    if map == 22 {
        lines = vec![
            S_HLTH3, S_HLTH2, S_DMG0, S_DMG4, S_MED1, S_HEAL7, S_AMO0, S_DMG1, S_DMG5, S_DMG7,
            S_HLTH1,
        ];
    }
    if map == 8 {
        lines = vec![
            S_HLTH3, S_HLTH2, S_DMG4, S_MED1, S_HEAL7, S_AMO0, S_DMG5, S_DMG7, S_HLTH1,
        ];
    } else if matches!(map, 9 | 17) {
        lines = vec![
            S_HLTH3, S_HLTH2, S_DMG0, S_DMG4, S_MED1, S_HEAL7, S_AMO0, S_DMG1, S_DMG5,
        ];
    } else if map == 14 {
        lines = vec![
            S_HLTH3, S_HLTH2, S_DMG0, S_DMG2, S_DMG4, S_MED1, S_HEAL7, S_AMO0, S_DMG1,
        ];
    }
    let at = field(data, data.len() - 4);
    let (old, cost) = if map == 12 {
        // The original appendix only admitted fourteen percentages.
        // Its entire word set is a subset of this new bank.
        lines = vec![
            S_HLTH3, S_HLTH2, S_DMG0, S_DMG4, S_MED1, S_HEAL7, S_AMO0, S_DMG1, S_DMG5, S_DMG7,
            S_HLTH1,
        ];
        let block = &data[at..data.len() - 4];
        (block.to_vec(), field(block, 8) as u32)
    } else if !matches!(map, 18 | 20) {
        words.block(&lines)
    } else {
        words.shared_tone_block(&lines).ok_or("tone mismatch")?
    };
    if old != data[at..data.len() - 4] {
        return Err("different HEV bank".into());
    }
    // c1a2d brush *2 drops a battery even though no loose battery is visible.
    if matches!(map, 12 | 18 | 19 | 22) {
        lines.extend((1..=19).map(|i| S_POWER + i));
    }
    if !lines.iter().all(|&id| words.sentence_ready(id)) {
        return Err("missing word".into());
    }
    let (mut block, charge, room) = if map == 12 {
        words.split(&[S_HLTH3, S_HLTH2, S_DMG0, S_DMG4, S_DMG5], &lines)
    } else {
        if map < 18 {
            words.split(&lines[..4], &lines)
        } else {
            words.staged(&lines)
        }
    };
    let mut strips = Vec::new();
    let mut x = if map == 17 { 448 } else { 0 };
    for i in 0..WORD_COUNT {
        let p = HEADER_BYTES + i * ENTRY_BYTES;
        let a = field(&room, p) & 0xffffff;
        let n = field(&room, p + 4) & 0xffffff;
        if n == 0 {
            continue;
        }
        let w = n.div_ceil(512);
        let clip = &room[a..a + n];
        let rate = field(clip, 16);
        if w > 40 || x + w > 640 || rate > 65535 || field(clip, 8) + 12 != n {
            return Err(format!("invalid clip {i} {x} {w} {rate} {n} {}", field(clip, 8)).into());
        }
        block[p..p + 8].copy_from_slice(&room[p..p + 8]);
        block[p..p + 3].copy_from_slice(&((VIDEO_WORD | x | (w << 10)) as u32).to_le_bytes()[..3]);
        block[p + 4..p + 7].copy_from_slice(&(rate as u32).to_le_bytes()[..3]);
        strips.push((x, w, clip));
        x += w;
    }
    let stride = x.div_ceil(64) * 128;
    if stride != speech_pages(map as u16) * 128 || charge > cost {
        return Err(
            format!("map {map} staging needs {x} columns, {charge}/{cost} sound bytes").into(),
        );
    }
    let mut bank = vec![0; stride * 256];
    for (x, w, clip) in strips {
        for (row, bytes) in clip.chunks(w * 2).enumerate() {
            let p = row * stride + 2 * x;
            bank[p..p + bytes.len()].copy_from_slice(bytes);
        }
    }
    // Verify the cooked GPU readback, including every ADPCM block.
    for i in 0..WORD_COUNT {
        let p = HEADER_BYTES + i * ENTRY_BYTES;
        let a = field(&room, p) & 0xffffff;
        let n = field(&room, p + 4) & 0xffffff;
        if n == 0 {
            continue;
        }
        let addr = field(&block, p) & 65535;
        let x = addr & 1023;
        let w = addr >> 10;
        let bytes = bank
            .chunks_exact(stride)
            .flat_map(|row| row[x * 2..(x + w) * 2].iter().copied())
            .take(n);
        if !bytes.eq(room[a..a + n].iter().copied())
            || block[p + 3] != room[p + 3]
            || block[p + 7] != room[p + 7]
            || field(&block, p + 4) & 0xffffff != field(&room, a + 16)
        {
            return Err("Office word readback mismatch".into());
        }
    }
    println!(
        "map {map} cost {cost} new {charge} columns {x} pages {}",
        stride / 128
    );
    let mut out = data[..at].to_vec();
    out.extend(block);
    out.extend((at as u32).to_le_bytes());
    Ok((out, bank))
}

#[test]
#[ignore = "requires original recordings and Office banks"]
fn office_words() -> Result<()> {
    let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
    let dir = std::path::PathBuf::from(std::env::var("HL_BASE")?);
    let words = Cooked::new(&valve)?;
    let scratch = std::path::PathBuf::from(std::env::var("HL_WORD_SCRATCH")?);
    fs::create_dir_all(&scratch)?;
    let original = dir.join("voices");
    fs::copy(original.join("radio_17.hpa"), scratch.join("radio_17.hpa"))?;
    fs::copy(
        original.join("window_12.hvw"),
        scratch.join("window_12.hvw"),
    )?;
    for map in [8, 9, 12, 14, 17, 18, 19, 20, 22] {
        let name = format!("chunk_{}.psxa", 3100 + map);
        fs::copy(original.join(&name), scratch.join(&name))?;
    }
    let mut manifest = fs::read_to_string(original.join("manifest.txt"))?
        .lines()
        .map(str::to_owned)
        .collect();
    restore(
        &valve,
        include_str!("../../map-list.txt"),
        &dir.join("sfx"),
        &scratch,
        &words,
        &mut manifest,
        &mut Vec::new(),
    )?;
    for map in [8, 9, 12, 14, 17, 18, 19, 20, 22] {
        let name = format!("chunk_{}.psxa", 3100 + map);
        let a = fs::read(original.join(&name))?;
        let b = fs::read(scratch.join(&name))?;
        assert_eq!(
            field(&b, 4),
            field(&a, 4)
                + match map {
                    8 | 9 | 12 | 14 | 17 | 18 => 3,
                    22 => 1,
                    _ => 4,
                }
        );
        for i in 0..field(&a, 4) {
            let p = 8 + i * 8;
            let n = field(&a, p + 4);
            if n == 0 {
                assert_eq!(a[p..p + 8], b[p..p + 8]);
                continue;
            }
            let (x, y) = (field(&a, p), field(&b, p));
            assert_eq!(n, field(&b, p + 4));
            assert_eq!(a[x..x + n], b[y..y + n]);
        }
    }
    Ok(())
}

fn extend(bank: &[u8], clips: &[Vec<u8>]) -> Result<Vec<u8>> {
    let n = field(bank, 4);
    let old = field(bank, bank.len() - 4);
    let header = 8 + n * 8;
    if n + clips.len() > 96 || bank.get(old..old + 4) != Some(b"HEVB") || header > old {
        return Err("invalid voice bank".into());
    }
    let shift = clips.len() * 8;
    let mut out = bank[..header].to_vec();
    out[4..8].copy_from_slice(&((n + clips.len()) as u32).to_le_bytes());
    for i in 0..n {
        let p = 8 + i * 8;
        let a = field(bank, p);
        let len = field(bank, p + 4);
        if len != 0 {
            if a < header || a + len > old {
                return Err("invalid original clip".into());
            }
            out[p..p + 4].copy_from_slice(&((a + shift) as u32).to_le_bytes());
        }
    }
    let mut next = old + shift;
    for clip in clips {
        out.extend((next as u32).to_le_bytes());
        out.extend((clip.len() as u32).to_le_bytes());
        next += clip.len();
    }
    out.extend_from_slice(&bank[header..old]);
    for clip in clips {
        out.extend(clip)
    }
    out.extend_from_slice(&bank[old..bank.len() - 4]);
    out.extend((next as u32).to_le_bytes());
    Ok(out)
}

pub(super) fn restore(
    valve: &Path,
    maps: &str,
    sfx: &Path,
    dir: &Path,
    words: &Cooked,
    manifest: &mut Vec<String>,
    rates: &mut Vec<String>,
) -> Result<()> {
    if !airlock::audited_maps(valve, maps)? {
        return Ok(());
    }
    let table = fs::read(sfx.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")))?;
    for map in [8, 9, 12, 14, 17, 18, 19, 20, 22] {
        let name = maps
            .split_whitespace()
            .nth(map)
            .ok_or("missing Office map")?;
        if map >= 18 && dir.join(format!("window_{map}.hvw")).try_exists()? {
            return Err("unexpected window".into());
        }
        let path = dir.join(format!("chunk_{}.psxa", 3100 + map));
        let data = fs::read(&path)?;
        if map == 12 {
            use hl_format::voice_window::{split, FOOTER, HEV};
            use sha2::{Digest, Sha256};
            let path = dir.join("window_12.hvw");
            let original = fs::read(&path)?;
            let mut bytes = original.clone();
            if format!("{:x}", Sha256::digest(&data))
                != "abe2989d9a7a55b2688ed2cef45a14855ad69b4791b1a9570f7dba275e2260f9"
                || format!("{:x}", Sha256::digest(&bytes))
                    != "931b75427b823c124c3820f23064dc945fbb29195c8f0431546613b127a29585"
            {
                return Err("unexpected split HEV source".into());
            }
            let tail = field(&bytes, HEV * 4);
            let end = bytes.len() - FOOTER;
            if !bytes[tail..end].starts_with(b"HEVB") {
                return Err("invalid HEV appendix".into());
            }
            bytes.drain(tail..end);
            bytes[HEV * 4..HEV * 4 + 4].fill(0);
            let (_, Some(win)) = split(&bytes, 12).ok_or("invalid speaker window")? else {
                return Err("lost replies".into());
            };
            let before = split(&original, 12).unwrap().1.unwrap();
            if before.slots != win.slots || (0..=u8::MAX).any(|id| before.clip(id) != win.clip(id))
            {
                return Err("speech changed when removing suit appendix".into());
            }
            if win.hev().is_some() {
                return Err("double staging".into());
            }
            fs::write(path, bytes)?;
        }
        let (voice, mut bank) = pack(words, map, &data)?;
        if map == 17 {
            // The seven PA pages keep their original x positions.
            let old = fs::read(dir.join("radio_17.hpa"))?;
            if old.len() != 7 * 32768 {
                return Err("unexpected PA dimensions".into());
            }
            for (dst, src) in bank.chunks_exact_mut(1024).zip(old.chunks_exact(896)) {
                dst[..896].copy_from_slice(src);
            }
        }
        let mut files = Vec::new();
        if matches!(map, 19 | 20 | 22) {
            files.push("barney/stench.wav")
        }
        if map != 22 {
            files.extend([
                "buttons/spark2.wav",
                "buttons/spark3.wav",
                "buttons/spark4.wav",
            ])
        }
        let mut clips = Vec::new();
        for wav in files {
            let id = field(&voice, 4) + clips.len();
            let key = format!("sfx:shot:{wav}");
            if manifest.iter().any(|row| {
                row.starts_with(&format!("{map}|{id}|"))
                    || row.starts_with(&format!("{map}|")) && row.ends_with(&key)
            }) {
                return Err("duplicate Office sample".into());
            }
            let src = read_source(&valve.join("sound").join(wav))?;
            let rate = 11025;
            let clip = cook_psau(&src, rate, false);
            let loss = psx_audio_cook::rate::band_loss(&src.wav.samples, src.wav.rate, &[rate]);
            manifest.push(format!("{map}|{id}|{key}"));
            rates.push(format!(
                "{name}|{id}|{key}|shot|{rate}|{}|{:.2}|{:.2}|{wav}",
                clip.len(),
                src.seconds(),
                loss[0]
            ));
            clips.push(clip);
        }
        let out = extend(&voice, &clips)?;
        let at = 8 + 2 * map;
        let id = u16::from_le_bytes(table[at..at + 2].try_into()?);
        let id = if id == 0 { 3000 } else { id };
        for profile in [id, weapon_audio::choose_core(id, || true)] {
            let core = fs::read(sfx.join(format!("chunk_{profile}.psxa")))?;
            let before = impacts::office_end(&core, &data)?;
            let end = impacts::office_end(&core, &out)?;
            println!(
                "{name} core {profile}: {before} -> {end}, spare {}",
                impacts::spare(before)?
            );
            if end > before + impacts::spare(before)? as u32 {
                return Err("Office effects no longer fit".into());
            }
        }
        if !bank.is_empty() {
            fs::write(dir.join(format!("radio_{map}.hpa")), bank)?;
        }
        fs::write(path, out)?;
    }
    Ok(())
}
