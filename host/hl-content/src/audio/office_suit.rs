//! Restore HEV_DMG5 in the three resident Office suit banks. A greeting's
//! scripted duration lives in the talker table, independent of ADPCM length.
use super::*;
use crate::hev::Cooked;
use hl_format::hev::*;
use sha2::{Digest, Sha256};

const ROOMS: [(usize, &str, usize, &str, &str); 3] = [
    (
        18,
        "c1a2",
        2,
        "SC_HELLO3",
        "4212d0ff74ff5274044bd6f340b323dab4de4df41580f1dd1811c5a3b7584d50",
    ),
    (
        19,
        "c1a2a",
        5,
        "SC_HELLO4",
        "d88bcda245220b68cce10ed799ecb270954c5dfa0c9f24beb5ec76a9455c3b18",
    ),
    (
        20,
        "c1a2b",
        6,
        "SC_HELLO5",
        "e2a4cee85efc1086109c147172b532be6a8b3c66126ee7c2d06fff4495a510b4",
    ),
];

fn field(data: &[u8], pos: usize) -> usize {
    u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize
}

// Only called for the exact verified native input. Preserve the compact
// core references, including their packed duration and pitch.
fn insert(words: &Cooked, data: &[u8], map: usize, id: usize) -> Result<Vec<u8>> {
    let at = field(data, data.len() - 4);
    let mut lines = vec![
        S_HLTH3,
        S_HLTH2,
        if map == 20 { S_DMG1 } else { S_DMG6 },
        S_DMG0,
        S_DMG4,
        S_MED1,
        S_HEAL7,
        S_AMO0,
    ];
    let (before, charge) = words.block(&lines);
    if before != data[at..data.len() - 4] || !words.sentence_ready(S_DMG5) {
        return Err("unexpected Office HEV bank".into());
    }
    lines.push(S_DMG5);
    let (after, next) = if map == 19 {
        words.block(&lines)
    } else {
        words
            .shared_tone_block(&lines)
            .ok_or("unexpected HEV tone")?
    };
    let take = after.len() - before.len();
    if next > charge + take as u32 {
        return Err("Office suit would displace an effect".into());
    }
    let pos = 8 + 8 * id;
    let start = field(data, pos);
    let end = start + field(data, pos + 4);
    let shorter =
        smell::end_in_silence(&data[start..end], take).ok_or("greeting tail contains audio")?;
    let mut out = data[..at].to_vec();
    out.splice(start..end, shorter.iter().copied());
    out[pos + 4..pos + 8].copy_from_slice(&(shorter.len() as u32).to_le_bytes());
    for j in 0..field(data, 4) {
        let p = 8 + 8 * j;
        let off = field(data, p);
        if off >= end && off < at && field(data, p + 4) != 0 {
            out[p..p + 4].copy_from_slice(&((off - take) as u32).to_le_bytes());
        }
    }
    let new_at = out.len() as u32;
    out.extend_from_slice(&after);
    out.extend_from_slice(&new_at.to_le_bytes());
    assert_eq!(out.len(), data.len());
    Ok(out)
}

pub(super) fn restore(
    valve: &Path,
    maps: &str,
    output: &Path,
    words: &Cooked,
    manifest: &[String],
    rates: &mut [String],
) -> Result<()> {
    if !airlock::audited_maps(valve, maps)? {
        return Ok(());
    }
    for (map, name, id, key, digest) in ROOMS {
        let path = output.join(format!("chunk_{}.psxa", 3100 + map));
        let data = fs::read(&path)?;
        if !manifest.contains(&format!("{map}|{id}|{key}"))
            || format!("{:x}", Sha256::digest(&data)) != digest
        {
            continue;
        }
        let out = insert(words, &data, map, id)?;
        let prefix = format!("{name}|{id}|{key}|");
        let row = rates
            .iter_mut()
            .find(|r| r.starts_with(&prefix))
            .ok_or("missing greeting rate")?;
        let mut fields: Vec<_> = row.split('|').map(str::to_owned).collect();
        let start = field(&out, 8 + 8 * id);
        fields[5] = field(&out, 12 + 8 * id).to_string();
        fields[6] = format!(
            "{:.2}",
            field(&out, start + 20) as f64 / field(&out, start + 16) as f64
        );
        *row = fields.join("|");
        fs::write(path, out)?;
        println!("  {name}: HEV_DMG5 restored using silence after {key}");
    }
    Ok(())
}

#[test]
#[ignore = "requires native recordings and the pre-upgrade Office banks"]
fn original_three_office_banks() -> Result<()> {
    let base = std::path::PathBuf::from(std::env::var("HL_HEV_BEFORE")?);
    let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
    let words = Cooked::new(&valve)?;
    for (map, _, id, _, digest) in ROOMS {
        let data = fs::read(base.join(format!("chunk_{}.psxa", 3100 + map)))?;
        assert_eq!(format!("{:x}", Sha256::digest(&data)), digest);
        let out = insert(&words, &data, map, id)?;
        for j in 0..field(&data, 4) {
            let p = 8 + 8 * j;
            if j == id {
                continue;
            }
            let chunk = |b: &[u8]| {
                let a = field(b, p);
                let n = field(b, p + 4);
                if n == 0 || a >= b.len() {
                    b[p..p + 8].to_vec()
                } else {
                    b[a..a + n].to_vec()
                }
            };
            assert_eq!(chunk(&data), chunk(&out));
        }
        let at = field(&out, out.len() - 4);
        let old = field(&data, data.len() - 4);
        let offset = at + HEADER_BYTES + ENTRY_BYTES * W_MAJOR_FRACTURE as usize;
        assert!(field(&out, offset + 4) & 0xffffff > 0);
        assert_eq!(out[at + HEADER_BYTES + 7], data[old + HEADER_BYTES + 7]);
        assert_eq!(
            field(&out, at + HEADER_BYTES) & 0xffffff == BOOP_FROM_140 as usize,
            map != 19
        );
        println!("map {map}: {} bytes reclaimed", old - at);
    }
    Ok(())
}
