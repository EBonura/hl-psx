//! CTalkMonster::TrySmellTalk. The greeting schedules keep their own
//! speech timers. Their recordings have long digital zero tails. End playback
//! after two complete silent blocks and put another independent clip in the gap.
//! No room, slot, table, link address or existing audible sample moves.
use super::*;
use hl_format::voice_window::{self, talk};

fn share_tail(data: &mut [u8], map: u16, old: u8, new: u8, clip: &[u8]) -> Option<()> {
    let (_, window) = voice_window::split(data, map)?;
    let src = window?.clip(old)?;
    let field = usize::from(new) * 4;
    let pos = usize::from(old) * 4;
    let start = u32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?) as usize;
    let end = start + src.len();
    let at = end.checked_sub(clip.len())?;
    if data.get(field..field + 4)? != [0; 4] {
        return None;
    }
    let shorter = end_in_silence(src, clip.len())?;
    data[start..at].copy_from_slice(&shorter);
    data[field..field + 4].copy_from_slice(&(at as u32).to_le_bytes());
    data[at..end].copy_from_slice(clip);
    Some(())
}

/// Retain two completely silent blocks before the new end marker.
pub(super) fn end_in_silence(src: &[u8], bytes: usize) -> Option<Vec<u8>> {
    let keep = src.len().checked_sub(32)?.checked_sub(bytes)?;
    let end = src.len();
    if src.get(..8)? != b"PSAU\x01\x00\x03\x00"
        || keep < 32
        || keep % 16 != 0
        || bytes % 16 != 0
        || src[end - 15] != 1
        || src[keep..end - 16].iter().any(|&v| v != 0)
        || src[end - 16] != 0
        || src[end - 14..].iter().any(|&v| v != 0)
    {
        return None;
    }
    let hz = u32::from_le_bytes(src[16..20].try_into().ok()?);
    let mut blocks = src[32..32 + keep].to_vec();
    blocks[keep - 15] = 1;
    Some(psx_audio_cook::psau(hz, keep / 16 * 28, &blocks))
}

pub(super) fn stage(
    valve: &Path,
    sentences: &HashMap<String, Vec<String>>,
    map: u16,
    data: &mut [u8],
    slot: usize,
) -> Result<()> {
    // Only native ungagged post-disaster guards in the maps using staged
    // speech. CScientist::ISoundMask omits all scent types.
    let (old, key, hz) = match map {
        9 => (4, "BA_SMELL2", 6000),
        12 => (6, "BA_SMELL1", 4600),
        _ => return Ok(()),
    };
    let new = talk::BA_SMELL;
    let source = concat_sources(valve, sentences.get(key).ok_or("missing smell sentence")?)?
        .ok_or("missing smell recording")?;
    let clip = cook_psau(&source, hz, false);
    if clip.len() > slot + 16 || share_tail(data, map, old, new, &clip).is_none() {
        return Err(format!("room {map}: {key} does not fit a silent tail").into());
    }
    println!(
        "  room {map}: {key} as {new} at {hz} Hz, {} B in silence after {old}",
        clip.len()
    );
    Ok(())
}

#[test]
fn only_complete_zero_blocks_can_be_shared() {
    use hl_format::voice_window::TABLE;
    let mut data = vec![0; TABLE];
    let mut blocks = vec![0; 96];
    blocks[2] = 0x1f;
    blocks[81] = 1;
    let new = psx_audio_cook::psau(4000, 28, &blocks[80..]);
    data[..4].copy_from_slice(&(TABLE as u32).to_le_bytes());
    data.extend_from_slice(&psx_audio_cook::psau(4000, 168, &blocks));
    data.extend_from_slice(&[0; 10]);
    data.extend_from_slice(&9_u16.to_le_bytes());
    data.extend_from_slice(b"HVW1");
    for byte in [
        TABLE + 48,
        TABLE + 66,
        TABLE + 116,
        TABLE + 113,
        4 * talk::BA_SMELL as usize,
    ] {
        let mut bad = data.clone();
        bad[byte] ^= 1;
        let before = bad.clone();
        assert!(share_tail(&mut bad, 9, 0, talk::BA_SMELL, &new).is_none());
        assert_eq!(bad, before);
    }
    share_tail(&mut data, 9, 0, talk::BA_SMELL, &new).unwrap();
    let window = voice_window::split(&data, 9).unwrap().1.unwrap();
    assert_eq!(&window.clip(0).unwrap()[32..48], &blocks[..16]);
    assert_eq!(window.clip(talk::BA_SMELL).unwrap(), new);
}

#[test]
#[ignore = "requires original speech and the pre-smell windows"]
fn post_disaster_smell_windows() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("HL_SMELL_BEFORE")?);
    let valve = std::path::PathBuf::from(std::env::var("HL_VALVE")?);
    let sentences = load_sentences(&valve)?;
    for (map, hello, slot) in [
        (9, 4, 10048),
        (12, 6, 10048),
        (14, 3, 10688),
        (17, 4, 10688),
    ] {
        let bytes = fs::read(dir.join(format!("window_{map}.hvw")))?;
        let mut after = bytes.clone();
        stage(&valve, &sentences, map, &mut after, slot)?;
        let old = voice_window::split(&bytes, map).unwrap().1.unwrap();
        let new = voice_window::split(&after, map).unwrap().1.unwrap();
        assert_eq!(old.slots, new.slots);
        assert_eq!(old.hev(), new.hev());
        for id in 0..=u8::MAX {
            let (a, b) = (old.clip(id), new.clip(id));
            if id == hello && matches!(map, 9 | 12) {
                let (a, b) = (a.unwrap(), b.unwrap());
                assert_eq!(&a[32..b.len() - 16], &b[32..b.len() - 16]);
                assert_eq!(b[b.len() - 15], 1);
                assert!(a[b.len() - 16..a.len() - 16].iter().all(|&x| x == 0));
            } else if id == talk::BA_SMELL && matches!(map, 9 | 12) {
                assert!(a.is_none() && b.is_some());
            } else {
                assert_eq!(a, b);
            }
        }
    }
    Ok(())
}
