//! The HEV suit voice block of each map's voice chunk (see
//! `hl_format::hev` for the layout and the sentence table).
//!
//! The words are cooked once, at the lowest rate that still keeps the energy
//! of the recording (the fvox clips are band-limited radio voice), and every
//! map takes the sentences its entities can make the game ask for, in
//! priority order, until the block reaches its byte cap. The block's SPU RAM
//! comes off the map's dialogue budget before the rate allocator runs, and the
//! resident core no longer carries the three suit lines this replaces.

use crate::audio::{
    canonical_word, concat_sources, cook_psau, level_kept_db, original_sentences,
    CORE_LEVEL_LIMIT_DB, HEV_RATE_FLOOR, HEV_RATE_TOP,
};
use crate::generators::Entity;
use crate::Result;
use hl_format::hev::{self, NO_WORD, PARK_BYTES, SENTENCES, SENTENCE_COUNT, WORDS, WORD_COUNT};
use std::collections::HashSet;
use std::path::Path;

/// SPU RAM one map's suit block may take. The resident core gave back about
/// the same when it dropped the suit's own bell, "health critical" and "near
/// death" clips, so a map's dialogue budget is left as the previous cooker had
/// it.
pub const BLOCK_CAP: u32 = 44 * 1024;

pub struct WordCook {
    pub rate: u32,
    pub blob: Vec<u8>,
    /// SPU RAM the uploaded word takes, parking block included.
    pub spu: u32,
    /// Ticks (1/20 s) of silence before the stored sample.
    pub lead: u8,
    /// Ticks from the stored sample's start to the next word: the sample and the
    /// silence after it.
    pub ticks: u8,
}

pub struct Cooked {
    pub words: Vec<Option<WordCook>>,
}

/// SPU bytes of a cooked PSAU: its ADPCM rounded to a block, plus the parking
/// block. The 32 byte header is not uploaded.
fn spu_bytes(blob: &[u8]) -> u32 {
    let blocks = u32::from_le_bytes(blob[24..28].try_into().expect("PSAU block count"));
    blocks * 16 + PARK_BYTES
}

/// A sample at or under this (16-bit scale) is silence: the fvox words are 8-bit
/// recordings, whose step is 256, so this is their last two steps of noise.
const WORD_QUIET: f64 = 512.0;

/// The word's silence in ticks, and the source cut to what is heard: `(lead,
/// ticks)` where `lead` whole ticks of leading silence are cut and `ticks` is
/// the rest of the original length (rounded up, as the game times a word),
/// trailing silence included. Only whole ticks are cut at the start, so the
/// word still starts when the original's audio does.
fn trim_word(source: &mut crate::audio::Source) -> (u8, u8) {
    let rate = source.wav.rate.max(1) as usize;
    let x = &source.wav.samples;
    let n = x.len();
    let total = (n * 20).div_ceil(rate);
    let Some(first) = x.iter().position(|v| v.abs() > WORD_QUIET) else {
        return (0, total.min(255) as u8);
    };
    let last = x
        .iter()
        .rposition(|v| v.abs() > WORD_QUIET)
        .unwrap_or(first);
    let lead = (first * 20 / rate).min(255);
    let cut = lead * rate / 20;
    source.wav.samples = x[cut..=last].to_vec();
    let ticks = total - lead;
    debug_assert!((source.wav.samples.len() * 20).div_ceil(rate) <= ticks);
    (lead as u8, ticks.min(255) as u8)
}

/// Every sentence of the table must be the original's (sentences.txt): the
/// same words, pauses and VOX parameters in the same order once its words are
/// laid end to end. A table that disagrees stops the cook.
fn check_against_original(valve: &Path) -> Result<()> {
    let Some(original) = original_sentences(valve)? else {
        return Ok(());
    };
    for id in 0..SENTENCE_COUNT as u8 {
        let name = format!("HEV_{}", sentence_name(id));
        let Some(theirs) = original.get(&name) else {
            return Err(format!("suit sentence {name} is not in sentences.txt").into());
        };
        let theirs: Vec<String> = theirs.iter().map(|w| canonical_word(w)).collect();
        let ours: Vec<String> = SENTENCES[id as usize]
            .iter()
            .filter(|&&w| w != NO_WORD)
            .flat_map(|&w| WORDS[w as usize].iter().map(|p| canonical_word(p)))
            .collect();
        if theirs != ours {
            return Err(format!(
                "suit sentence {name}: the table says {ours:?}, sentences.txt {theirs:?}"
            )
            .into());
        }
    }
    Ok(())
}

impl Cooked {
    /// Cook every word of the table once. A word whose recordings are missing
    /// from this install is absent, and so is every sentence that needs it.
    pub fn new(valve: &Path) -> Result<Self> {
        check_against_original(valve)?;
        let mut words = Vec::with_capacity(WORD_COUNT);
        for wavs in WORDS {
            let wavs: Vec<String> = wavs.iter().map(|w| w.to_string()).collect();
            let Some(mut source) = concat_sources(valve, &wavs)? else {
                words.push(None);
                continue;
            };
            let (lead, ticks) = trim_word(&mut source);
            // Lowest rate that keeps CORE_LEVEL_LIMIT_DB of the energy.
            let rate = [
                HEV_RATE_TOP,
                7_000,
                6_000,
                5_500,
                5_000,
                4_500,
                4_000,
                3_600,
                3_200,
                2_800,
                HEV_RATE_FLOOR,
            ]
            .into_iter()
            .filter(|&r| r <= HEV_RATE_TOP.min(source.wav.rate) && r >= HEV_RATE_FLOOR)
            .rev()
            .find(|&r| level_kept_db(&source, r) >= CORE_LEVEL_LIMIT_DB)
            .unwrap_or(HEV_RATE_TOP.min(source.wav.rate));
            let blob = cook_psau(&source, rate, false);
            let spu = spu_bytes(&blob);
            words.push(Some(WordCook {
                rate,
                blob,
                spu,
                lead,
                ticks,
            }));
        }
        Ok(Self { words })
    }

    pub fn sentence_ready(&self, id: u8) -> bool {
        SENTENCES[id as usize]
            .iter()
            .filter(|&&w| w != NO_WORD)
            .all(|&w| self.words[w as usize].is_some())
    }

    /// Words the sentences need, each once.
    fn word_set(&self, sentences: &[u8]) -> Vec<bool> {
        let mut used = vec![false; WORD_COUNT];
        for &s in sentences {
            for &w in SENTENCES[s as usize].iter().filter(|&&w| w != NO_WORD) {
                used[w as usize] = true;
            }
        }
        used
    }

    pub fn spu_cost(&self, sentences: &[u8]) -> u32 {
        self.word_set(sentences)
            .iter()
            .zip(&self.words)
            .map(|(used, word)| match (used, word) {
                (true, Some(w)) => w.spu,
                _ => 0,
            })
            .sum()
    }

    /// The prefix of `wanted` (priority order) that fits `cap` SPU bytes, with
    /// sentences whose words are missing skipped.
    pub fn fit(&self, wanted: &[u8], cap: u32) -> Vec<u8> {
        let mut kept: Vec<u8> = Vec::new();
        for &s in wanted {
            if !self.sentence_ready(s) {
                continue;
            }
            kept.push(s);
            if self.spu_cost(&kept) > cap {
                kept.pop();
            }
        }
        kept
    }

    /// The block for `sentences`: header, directory, words. Returns the bytes
    /// and the SPU RAM they take.
    pub fn block(&self, sentences: &[u8]) -> (Vec<u8>, u32) {
        self.encode(&self.word_set(sentences), 0)
    }

    /// Two pitches of boop.wav and its comma can share one resident sample.
    /// Keep the original p160 timing and include complete ADPCM blocks in the
    /// duration check, since the hardware plays through the final block.
    pub fn shared_tone_block(&self, sentences: &[u8]) -> Option<(Vec<u8>, u32)> {
        let mut used = self.word_set(sentences);
        let fast = hev::W_BOOP160 as usize;
        let slow = hev::W_BOOP140 as usize;
        let a = self.words[fast].as_ref()?;
        let b = self.words[slow].as_ref()?;
        if !used[fast]
            || !used[slow]
            || b.rate != u32::from(hev::BOOP_RATE)
            || a.lead != b.lead
            || (b.spu - PARK_BYTES) / 16 * 28 * 20
                > u32::from(hev::FAST_BOOP_RATE) * u32::from(a.ticks)
        {
            return None;
        }
        used[fast] = false;
        let (mut bytes, charge) = self.encode(&used, 0);
        let at = hev::HEADER_BYTES + fast * hev::ENTRY_BYTES;
        let offset = hev::BOOP_FROM_140 | (u32::from(a.lead) << 24);
        bytes[at..at + 4].copy_from_slice(&offset.to_le_bytes());
        bytes[at + 7] = a.ticks;
        Some((bytes, charge))
    }

    /// Room arena bytes the words of `sentences` take when staged (each PSAU whole,
    /// plus the block's header and directory).
    pub fn ram_cost(&self, sentences: &[u8]) -> usize {
        hev::directory_bytes(WORD_COUNT)
            + self
                .word_set(sentences)
                .iter()
                .zip(&self.words)
                .map(|(used, word)| match (used, word) {
                    (true, Some(w)) => w.blob.len(),
                    _ => 0,
                })
                .sum::<usize>()
    }

    /// The prefix of `wanted` (priority order) whose words fit `cap` bytes of room
    /// arena, with sentences whose words are missing skipped.
    pub fn ram_fit(&self, wanted: &[u8], cap: usize) -> Vec<u8> {
        let mut kept: Vec<u8> = Vec::new();
        for &s in wanted {
            if !self.sentence_ready(s) {
                continue;
            }
            kept.push(s);
            if self.ram_cost(&kept) > cap {
                kept.pop();
            }
        }
        kept
    }

    /// SPU RAM of the slot staged words are copied into: the most any one
    /// sentence's words take together, each once (a repeated tone is copied once).
    pub fn slot_bytes(&self, sentences: &[u8]) -> u32 {
        sentences
            .iter()
            .map(|&s| self.spu_cost(&[s]))
            .max()
            .unwrap_or(0)
    }

    /// Every word of `sentences` staged from the room: the voice chunk's block
    /// keeps no word, only the slot (its SPU bytes, and the slot size in 16 byte
    /// units in the header's second half-word), and the room block carries the
    /// words. Returns (chunk block, SPU bytes, room block).
    pub fn staged(&self, sentences: &[u8]) -> (Vec<u8>, u32, Vec<u8>) {
        let slot = self.slot_bytes(sentences);
        let (chunk, spu) = self.encode(&[false; WORD_COUNT], slot);
        let (room, _) = self.encode(&self.word_set(sentences), 0);
        // The game keeps a staged word's offset in 4 byte units in a u16.
        assert!(room.len() < 1 << 18, "staged suit words over 256 KiB");
        (chunk, spu, room)
    }

    /// Room arena bytes of the words of `sentences` that `resident` does not keep
    /// in SPU RAM (each PSAU whole, plus the block's header and directory).
    fn room_cost(&self, resident: &[u8], sentences: &[u8]) -> usize {
        let keep = self.word_set(resident);
        hev::directory_bytes(WORD_COUNT)
            + self
                .word_set(sentences)
                .iter()
                .zip(&keep)
                .zip(&self.words)
                .map(|((used, kept), word)| match (used & !kept, word) {
                    (true, Some(w)) => w.blob.len(),
                    _ => 0,
                })
                .sum::<usize>()
    }

    /// Both stores at once: `resident` keeps its words in SPU RAM as an unstaged
    /// block does, and the sentences of `wanted` after it (priority order) whose
    /// other words fit `cap` bytes of room arena join from the room. Returns every
    /// kept sentence, `resident` first.
    pub fn split_fit(&self, wanted: &[u8], resident: &[u8], cap: usize) -> Vec<u8> {
        let mut kept: Vec<u8> = resident.to_vec();
        for &s in wanted {
            if kept.contains(&s) || !self.sentence_ready(s) {
                continue;
            }
            kept.push(s);
            if self.room_cost(resident, &kept) > cap {
                kept.pop();
            }
        }
        kept
    }

    /// The words of `resident` stay in the voice chunk's block (SPU RAM); the other
    /// words of `sentences` are staged from the room and copied into a slot sized
    /// for the most any one sentence needs copied. Returns (chunk block, SPU bytes,
    /// room block), as `staged`.
    pub fn split(&self, resident: &[u8], sentences: &[u8]) -> (Vec<u8>, u32, Vec<u8>) {
        let keep = self.word_set(resident);
        let staged_words = |set: &[u8]| -> Vec<bool> {
            self.word_set(set)
                .iter()
                .zip(&keep)
                .map(|(u, k)| *u && !k)
                .collect()
        };
        let slot = sentences
            .iter()
            .map(|&s| {
                staged_words(&[s])
                    .iter()
                    .zip(&self.words)
                    .map(|(used, word)| match (used, word) {
                        (true, Some(w)) => w.spu,
                        _ => 0,
                    })
                    .sum::<u32>()
            })
            .max()
            .unwrap_or(0);
        let (chunk, spu) = self.encode(&keep, slot);
        let (room, _) = self.encode(&staged_words(sentences), 0);
        assert!(room.len() < 1 << 18, "staged suit words over 256 KiB");
        (chunk, spu, room)
    }

    /// Header, directory and the words marked in `used`, then `slot` SPU bytes
    /// for staged words after them.
    fn encode(&self, used: &[bool], slot: u32) -> (Vec<u8>, u32) {
        assert!(
            slot % 16 == 0 && slot / 16 <= u16::MAX as u32,
            "suit slot size"
        );
        let mut spu = 0u32;
        let mut offset = hev::directory_bytes(WORD_COUNT);
        let mut directory = Vec::with_capacity(WORD_COUNT * hev::ENTRY_BYTES);
        let mut payload = Vec::new();
        for (index, word) in self.words.iter().enumerate() {
            match (used[index], word) {
                (true, Some(w)) => {
                    assert!(
                        offset < 1 << 24 && w.blob.len() < 1 << 24,
                        "suit block over 16 MiB"
                    );
                    directory
                        .extend_from_slice(&(offset as u32 | (w.lead as u32) << 24).to_le_bytes());
                    directory.extend_from_slice(
                        &(w.blob.len() as u32 | (w.ticks as u32) << 24).to_le_bytes(),
                    );
                    payload.extend_from_slice(&w.blob);
                    offset += w.blob.len();
                    spu += w.spu;
                }
                _ => directory.extend_from_slice(&[0; hev::ENTRY_BYTES]),
            }
        }
        spu += slot;
        let mut block = Vec::with_capacity(offset);
        block.extend_from_slice(&hev::MAGIC);
        block.extend_from_slice(&(WORD_COUNT as u16).to_le_bytes());
        block.extend_from_slice(&((slot / 16) as u16).to_le_bytes());
        block.extend_from_slice(&spu.to_le_bytes());
        block.extend_from_slice(&directory);
        block.extend_from_slice(&payload);
        (block, spu)
    }
}

// What the game reports by kind (game/src/hev.rs `actor_kind` and the
// `pend` sites), so a map carries only what it can be told.
const BULLET: &[&str] = &[
    "monster_human_grunt",
    "monster_human_assassin",
    "monster_alien_grunt",
    "monster_turret",
    "monster_miniturret",
    "monster_sentry",
    "monster_apache",
    "func_tank",
];
const SLASH: &[&str] = &[
    "monster_headcrab",
    "monster_babycrab",
    "monster_zombie",
    "monster_bullchicken",
    "monster_snark",
    "monster_leech",
    "monster_ichthyosaur",
    "monster_bigmomma",
    "monster_gargantua",
];
// The Gonarch's mortar (CBMortar is DMG_ACID; the bullsquid's spit is not).
const ACID: &[&str] = &["monster_bigmomma"];
// The houndeye's wave and the gargantua's stomp.
const SONIC: &[&str] = &["monster_houndeye", "monster_gargantua"];

const DMG_PARALYZE: u32 = 1 << 15;
const DMG_NERVEGAS: u32 = 1 << 16;
const DMG_POISON: u32 = 1 << 17;
const DMG_RADIATION: u32 = 1 << 18;
const DMG_ACID: u32 = 1 << 20;

/// The retail sentence name (`HEV_<name>` in sentences.txt) of a table id,
/// for the cook log.
pub fn sentence_name(id: u8) -> String {
    const NAMES: [&str; hev::S_POWER as usize] = [
        "DMG4", "DMG5", "HLTH3", "HLTH2", "MED1", "HEAL7", "DMG6", "DMG0", "DMG1", "AMO0", "DMG7",
        "HLTH1", "DET1", "DMG3", "DET0", "DET2", "DMG2",
    ];
    match id {
        hev::S_A1 => "A1".into(),
        _ if id < hev::S_POWER => NAMES[id as usize].into(),
        _ => format!("{}P", id - hev::S_POWER),
    }
}

/// The cook log's account of a map's suit block: what it carries and what
/// did not fit the cap.
pub fn describe(wanted: &[u8], chosen: &[u8]) -> String {
    let names = |list: Vec<u8>| -> String {
        let names: Vec<String> = list.into_iter().map(sentence_name).collect();
        names.join(" ")
    };
    let dropped = wanted.iter().copied().filter(|s| !chosen.contains(s));
    format!(
        "kept [{}] dropped [{}]",
        names(chosen.to_vec()),
        names(dropped.collect())
    )
}

/// Maps before the suit exists: the tram ride and the first Black Mesa map.
pub fn map_has_suit_voice(map_name: &str) -> bool {
    !(map_name.starts_with("c0a0") || map_name == "c1a0")
}

/// The sentences a map's entities can make the suit speak, in priority order.
pub fn wanted(map_name: &str, entities: &[Entity], classes: &HashSet<String>) -> Vec<u8> {
    if !map_has_suit_voice(map_name) {
        return Vec::new();
    }
    let has = |list: &[&str]| list.iter().any(|class| classes.contains(*class));
    let mut hurt_bits = 0u32;
    let mut battery = false;
    let mut long_jump = false;
    for entity in entities {
        let class = entity.get("classname").map(String::as_str).unwrap_or("");
        match class {
            "trigger_hurt" => {
                hurt_bits |= entity
                    .get("damagetype")
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(0) as u32
            }
            "item_battery" => battery = true,
            "item_longjump" => long_jump = true,
            "world_items" => match entity.get("type").map(String::as_str) {
                Some("44") => battery = true,
                _ => {}
            },
            _ => {}
        }
    }
    let acid = has(ACID) || hurt_bits & DMG_ACID != 0;
    let poison = hurt_bits & (DMG_POISON | DMG_PARALYZE) != 0;
    // What this map can hurt the player with comes first (a bullet map has
    // no use for "internal bleeding"), then the lines every map can need.
    // The two health warnings stand where the resident core used to keep them.
    let mut out = vec![hev::S_HLTH3, hev::S_HLTH2];
    if has(BULLET) {
        out.push(hev::S_DMG6);
    }
    if has(SLASH) {
        out.push(hev::S_DMG0);
    }
    if acid {
        out.push(hev::S_DET1);
    }
    if poison {
        out.push(hev::S_DMG3);
    }
    if hurt_bits & DMG_NERVEGAS != 0 {
        out.push(hev::S_DET0);
    }
    if hurt_bits & DMG_RADIATION != 0 {
        out.push(hev::S_DET2);
    }
    if has(SONIC) {
        out.push(hev::S_DMG2);
    }
    out.extend([hev::S_DMG4, hev::S_MED1, hev::S_HEAL7, hev::S_AMO0]);
    if battery {
        // A battery adds 15, so the levels it can leave behind are multiples
        // of 15 first; the rest follow.
        for level in [
            2u8, 5, 8, 11, 14, 17, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16, 18, 1, 19,
        ] {
            out.push(hev::S_POWER + level);
        }
    }
    if has(SLASH) {
        out.push(hev::S_DMG1);
    }
    out.extend([hev::S_DMG5, hev::S_DMG7, hev::S_HLTH1]);
    if long_jump {
        out.push(hev::S_A1);
    }
    debug_assert!(out.iter().all(|&s| (s as usize) < SENTENCE_COUNT));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every word present, word `w` a 32 byte header and `16 * (w + 1)` bytes of body.
    fn synthetic() -> Cooked {
        let words = (0..WORD_COUNT)
            .map(|w| {
                Some(WordCook {
                    rate: 3200,
                    blob: vec![w as u8; 32 + 16 * (w + 1)],
                    spu: 16 * (w as u32 + 1) + 16,
                    lead: 0,
                    ticks: 1,
                })
            })
            .collect();
        Cooked { words }
    }

    fn directory_has(block: &[u8], word: usize) -> bool {
        let entry = hev::directory_bytes(0) + word * hev::ENTRY_BYTES + 4;
        u32::from_le_bytes(block[entry..entry + 4].try_into().unwrap()) & 0xFF_FFFF != 0
    }

    #[test]
    fn a_split_keeps_resident_words_in_spu_and_stages_the_rest() {
        let cooked = synthetic();
        let resident = [hev::S_HLTH3];
        let both = [hev::S_HLTH3, hev::S_HLTH2];
        let (chunk, spu, room) = cooked.split(&resident, &both);
        let keep = cooked.word_set(&resident);
        let all = cooked.word_set(&both);
        let mut slot = 0;
        for w in 0..WORD_COUNT {
            assert_eq!(directory_has(&chunk, w), keep[w], "word {w} resident");
            assert_eq!(
                directory_has(&room, w),
                all[w] && !keep[w],
                "word {w} staged"
            );
            if all[w] && !keep[w] {
                slot += cooked.words[w].as_ref().unwrap().spu;
            }
        }
        assert!(slot > 0, "HLTH2 has a word HLTH3 lacks");
        assert_eq!(u16::from_le_bytes([chunk[6], chunk[7]]) as u32 * 16, slot);
        assert_eq!(spu, cooked.spu_cost(&resident) + slot);
        // The room takes a sentence only while its staged words fit.
        let cost = cooked.room_cost(&resident, &both);
        assert_eq!(cooked.split_fit(&both, &resident, cost), both.to_vec());
        assert_eq!(
            cooked.split_fit(&both, &resident, cost - 1),
            resident.to_vec()
        );
    }

    #[test]
    fn a_word_keeps_its_time_without_its_silence() {
        // 1 s at 2000 Hz: 0.12 s of silence, 0.5 s of sound, 0.38 s of silence.
        let mut samples = vec![0.0f64; 2000];
        for v in &mut samples[240..1240] {
            *v = 8000.0;
        }
        let mut source = crate::audio::Source {
            wav: psx_audio_cook::Wav {
                rate: 2000,
                samples,
                loop_start: None,
                loop_end: None,
                bits: 16,
            },
            has_loop_metadata: false,
        };
        let (lead, ticks) = trim_word(&mut source);
        // Two whole ticks (0.1 s) are cut at the start, the 0.02 s left of the
        // silence stays, so the sound starts when it did; the word still ends
        // the second after it began.
        assert_eq!((lead, ticks), (2, 18));
        assert_eq!(source.wav.samples.len(), 1240 - 200);
        assert_eq!(source.wav.samples[40], 8000.0);
        // A word of silence keeps all of its time and loses nothing.
        let mut quiet = crate::audio::Source {
            wav: psx_audio_cook::Wav {
                rate: 2000,
                samples: vec![100.0; 300],
                loop_start: None,
                loop_end: None,
                bits: 16,
            },
            has_loop_metadata: false,
        };
        assert_eq!(trim_word(&mut quiet), (0, 3));
        assert_eq!(quiet.wav.samples.len(), 300);
    }

    fn classes(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn early_maps_have_no_suit_voice() {
        assert!(!map_has_suit_voice("c0a0c"));
        assert!(!map_has_suit_voice("c1a0"));
        assert!(map_has_suit_voice("c1a0d"));
        assert!(map_has_suit_voice("t0a0"));
        assert!(wanted("c0a0", &[], &classes(&[])).is_empty());
    }

    #[test]
    fn a_map_asks_only_for_what_it_can_cause() {
        let hurt = Entity::from([
            ("classname".to_string(), "trigger_hurt".to_string()),
            ("damagetype".to_string(), (1u32 << 18).to_string()),
        ]);
        let battery = Entity::from([("classname".to_string(), "item_battery".to_string())]);
        let w = wanted("c1a1", &[hurt, battery], &classes(&["monster_zombie"]));
        assert!(w.contains(&hev::S_DMG4) && w.contains(&hev::S_AMO0));
        assert!(w.contains(&hev::S_DMG0) && w.contains(&hev::S_DMG1));
        assert!(w.contains(&hev::S_DET2));
        assert!(!w.contains(&hev::S_DMG6) && !w.contains(&hev::S_DET1));
        assert!(w.contains(&(hev::S_POWER + 19)));
        assert!(!w.contains(&hev::S_A1));
    }

    #[test]
    fn a_map_carries_the_reports_its_monsters_can_cause() {
        // The Gonarch's mortar is acid; the bullsquid's spit is not.
        let w = wanted("c4a1", &[], &classes(&["monster_bigmomma"]));
        assert!(w.contains(&hev::S_DET1) && w.contains(&hev::S_DMG0));
        let w = wanted("c1a3", &[], &classes(&["monster_bullchicken"]));
        assert!(!w.contains(&hev::S_DET1) && w.contains(&hev::S_DMG0));
        // The gargantua claws and stomps; alien grunts fire hornets.
        let w = wanted("c3a1", &[], &classes(&["monster_gargantua"]));
        assert!(w.contains(&hev::S_DMG0) && w.contains(&hev::S_DMG2));
        let w = wanted("c3a1", &[], &classes(&["monster_alien_grunt"]));
        assert!(w.contains(&hev::S_DMG6) && !w.contains(&hev::S_DMG0));
        assert_eq!(sentence_name(hev::S_POWER + 3), "3P");
        assert_eq!(sentence_name(hev::S_DMG4), "DMG4");
    }
}

/// Print what each word costs and what every sentence of the table needs, for
/// choosing the block cap.
pub fn report(valve: &Path) -> Result<()> {
    let cooked = Cooked::new(valve)?;
    for (index, word) in cooked.words.iter().enumerate() {
        match word {
            Some(w) => println!(
                "word {index:2} {:>5} Hz {:>6} SPU bytes  lead {:>2} ticks {:>3}  {}",
                w.rate,
                w.spu,
                w.lead,
                w.ticks,
                WORDS[index].join(" ")
            ),
            None => println!("word {index:2} missing {}", WORDS[index][0]),
        }
    }
    let all: Vec<u8> = (0..SENTENCE_COUNT as u8).collect();
    println!(
        "whole table: {} SPU bytes; cap {}",
        cooked.spu_cost(&all),
        BLOCK_CAP
    );
    let mut running = Vec::new();
    for id in 0..SENTENCE_COUNT as u8 {
        running.push(id);
        println!(
            "through sentence {id:2}: {} SPU bytes",
            cooked.spu_cost(&running)
        );
    }
    Ok(())
}

/// Scratch: how much of each word is speech (20 ms RMS above 12% of the
/// loudest window), as first and last active second.
pub fn activity(valve: &Path) -> Result<()> {
    for (index, wavs) in WORDS.iter().enumerate() {
        let wavs: Vec<String> = wavs.iter().map(|w| w.to_string()).collect();
        let Some(source) = concat_sources(valve, &wavs)? else {
            continue;
        };
        let rate = source.wav.rate as f64;
        let win = (rate * 0.02) as usize;
        let rms: Vec<f64> = source
            .wav
            .samples
            .chunks(win.max(1))
            .map(|c| {
                (c.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / c.len() as f64).sqrt()
            })
            .collect();
        let peak = rms.iter().cloned().fold(0.0, f64::max);
        let active: Vec<usize> = rms
            .iter()
            .enumerate()
            .filter(|(_, v)| **v > peak * 0.12)
            .map(|(i, _)| i)
            .collect();
        let (first, last) = (
            active.first().copied().unwrap_or(0),
            active.last().copied().unwrap_or(0),
        );
        println!(
            "word {index:2} total {:.2}s speech {:.2}..{:.2}s ({:.0}% kept)  {}",
            source.wav.samples.len() as f64 / rate,
            first as f64 * 0.02,
            (last + 1) as f64 * 0.02,
            100.0 * (last + 1 - first) as f64 * 0.02 / (source.wav.samples.len() as f64 / rate),
            WORDS[index][0]
        );
    }
    Ok(())
}
