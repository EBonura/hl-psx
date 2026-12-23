//! The HEV suit's voice: which sentences the suit speaks in single player and
//! how each one is spoken as a sequence of recorded words.
//!
//! `sentences.txt` defines each sentence as a list of `fvox/` words; this
//! table keeps the ones the game logic (player.cpp `TakeDamage`,
//! `CItemBattery`, the weapons' `HEV_AMO0`, `CItemLongJump`) asks for. Words
//! are stored once and played one after the other, so a tone ("boop,") is
//! stored once and played three times and the battery's number words are
//! shared by every sentence that uses them instead of being repeated in each.
//!
//! A map that can use the suit carries a block after its dialogue pack (the
//! same chunk, past the last HSFX sample); the chunk's last word is the
//! block's offset from the chunk start:
//!
//! ```text
//! "HEVB"  u16 word_count  u16 slot/16    u32 spu_bytes
//! word_count x (u32 offset, u32 length)   bits 0..23 of each: offset from the
//!                                         block start and length (0 = word not
//!                                         in this map); bits 24..31: the ticks
//!                                         (1/20 s) of silence before the word
//!                                         and the ticks the word lasts with the
//!                                         silence after it
//! PSAU samples
//! ```
//!
//! A map with room arena to spare stages its words instead: the chunk's block
//! then lists no word and only reserves a slot (`slot` bytes, the most one
//! sentence's words take together), and a second block of the same layout,
//! in the room's speech window (`voice_window::HEV`), carries the words. Each
//! sentence's words are copied from it into the slot when it starts.
//!
//! `spu_bytes` is the SPU RAM the words take once uploaded one after the
//! other from the end of the dialogue pack, each rounded to a 16 byte block
//! and followed by the 16 byte parking block every other sample has. A
//! word's silence is not stored: the sample starts at its first and ends at its
//! last audible sample, and the ticks keep the time the original gives it.

pub const MAGIC: [u8; 4] = *b"HEVB";
pub const HEADER_BYTES: usize = 12;
pub const ENTRY_BYTES: usize = 8;
/// SPU RAM taken by a word's parking block.
pub const PARK_BYTES: u32 = 16;
/// Words a sentence can have.
pub const MAX_PARTS: usize = 4;
/// Marks an unused part slot.
pub const NO_WORD: u8 = u8::MAX;

/// Paths below `sound/`, concatenated in order to make one word. A path may
/// carry VOX parameters after a `#` (`p` pitch, `v` volume, `s`/`e` start and
/// end percent, `t` time compression, as sentences.txt writes them in brackets).
pub type Word = &'static [&'static str];

// The words are the sentences of sentences.txt cut at the points where they
// are shared, with each word's own pause (`_comma`) kept at its end: the cook
// stores no silence at either end of a word (the directory carries its lead and
// its length in ticks instead), so "boop, boop, boop," is one boop played three
// times and "fuzz fuzz, power," is stored once for every battery level.
pub const W_BOOP160: u8 = 0;
pub const W_BOOP140: u8 = 1;

/// Reserved resident directory offset for a zero-length W_BOOP160.
/// Play W_BOOP140 (same WAVs at p140) at p160, using the fast word's
/// own lead and pause. No payload can start inside the header.
pub const BOOP_FROM_140: u32 = 1;
pub const BOOP_RATE: u16 = 3200;
pub const FAST_BOOP_RATE: u16 = (BOOP_RATE * 8 + 3) / 7;
pub const W_BEEP120: u8 = 2;
pub const W_BLIP: u8 = 3;
pub const W_BLIP_COMMA: u8 = 4;
pub const W_BLIP130: u8 = 5;
pub const W_HISS_MORPHINE: u8 = 6;
pub const W_MINOR_LACERATIONS: u8 = 7;
pub const W_MAJOR_LACERATIONS: u8 = 8;
pub const W_INTERNAL_BLEEDING: u8 = 9;
pub const W_BLOOD_TOXINS: u8 = 10;
pub const W_MINOR_FRACTURE: u8 = 11;
pub const W_MAJOR_FRACTURE: u8 = 12;
pub const W_BLOOD_LOSS: u8 = 13;
pub const W_SEEK_MEDIC: u8 = 14;
pub const W_BIOHAZARD: u8 = 15;
pub const W_CHEMICAL: u8 = 16;
pub const W_RADIATION: u8 = 17;
pub const W_AUTOMEDIC: u8 = 18;
pub const W_HEALTH_DROPPING: u8 = 19;
pub const W_HEALTH_CRITICAL: u8 = 20;
pub const W_NEAR_DEATH: u8 = 21;
pub const W_AMMO_DEPLETED: u8 = 22;
pub const W_POWERMOVE: u8 = 23;
pub const W_POWER: u8 = 24;
pub const W_LEVEL: u8 = 25;
pub const W_TEN: u8 = 26;
pub const W_FIFTEEN: u8 = 27;
pub const W_TWENTY: u8 = 28;
pub const W_THIRTY: u8 = 29;
pub const W_FOURTY: u8 = 30;
pub const W_FIFTY: u8 = 31;
pub const W_SIXTY: u8 = 32;
pub const W_SEVENTY: u8 = 33;
pub const W_EIGHTY: u8 = 34;
pub const W_NINETY: u8 = 35;
pub const W_FIVE: u8 = 36;
pub const W_ONEHUNDRED: u8 = 37;
pub const W_PERCENT: u8 = 38;
pub const WORD_COUNT: usize = 39;

pub const WORDS: [Word; WORD_COUNT] = [
    // HEV_DMG0..6: "fvox/(p160) boop, boop, boop, (p100) ..."
    &["fvox/boop.wav#p160", "fvox/_comma.wav#p160"],
    // HEV_DMG7, HEV_MED1, HEV_HEAL7: "(p140) boop, boop, boop, (p100) ..."
    &["fvox/boop.wav#p140", "fvox/_comma.wav#p140"],
    // HEV_HLTH1..3: "(p120) beep, beep, (beep,) (p100) ..."
    &["fvox/beep.wav#p120", "fvox/_comma.wav#p120"],
    &["fvox/blip.wav"],
    &["fvox/blip.wav", "fvox/_comma.wav"],
    // HEV_A1: "blip blip(p130) powermove_on"
    &["fvox/blip.wav#p130"],
    // HEV_HEAL7: "... hiss, morphine_shot"
    &["fvox/hiss.wav", "fvox/_comma.wav", "fvox/morphine_shot.wav"],
    &["fvox/minor_lacerations.wav"],
    &["fvox/major_lacerations.wav"],
    &["fvox/internal_bleeding.wav"],
    &["fvox/blood_toxins.wav"],
    &["fvox/minor_fracture.wav"],
    &["fvox/major_fracture.wav"],
    &["fvox/blood_loss.wav"],
    &["fvox/seek_medic.wav"],
    &["fvox/biohazard_detected.wav"],
    &["fvox/chemical_detected.wav"],
    &["fvox/radiation_detected.wav"],
    &["fvox/automedic_on.wav"],
    &["fvox/health_dropping2.wav"],
    &["fvox/health_critical.wav"],
    &["fvox/near_death.wav"],
    &["fvox/ammo_depleted.wav"],
    &["fvox/powermove_on.wav"],
    // HEV_1P..18P: "fvox/fuzz fuzz, power_restored(e30), ..." (the first 30 % is "power")
    &[
        "fvox/fuzz.wav",
        "fvox/fuzz.wav",
        "fvox/_comma.wav",
        "fvox/power_restored.wav#e30",
        "fvox/_comma.wav",
    ],
    // HEV_19P: "fvox/fuzz fuzz, power_level_is onehundred percent"
    &[
        "fvox/fuzz.wav",
        "fvox/fuzz.wav",
        "fvox/_comma.wav",
        "fvox/power_level_is.wav",
    ],
    &["fvox/ten.wav"],
    &["fvox/fifteen.wav"],
    &["fvox/twenty.wav"],
    &["fvox/thirty.wav"],
    &["fvox/fourty.wav"],
    &["fvox/fifty.wav"],
    &["fvox/sixty.wav"],
    &["fvox/seventy.wav"],
    &["fvox/eighty.wav"],
    &["fvox/ninety.wav"],
    &["fvox/five.wav"],
    &["fvox/onehundred.wav"],
    &["fvox/percent.wav"],
];

// Sentence ids, in the order a map's byte budget keeps them: the ones the
// fall, combat and low-health logic reach most often come first.
pub const S_DMG4: u8 = 0; // minor fracture
pub const S_DMG5: u8 = 1; // major fracture
pub const S_HLTH3: u8 = 2; // near death
pub const S_HLTH2: u8 = 3; // health critical
pub const S_MED1: u8 = 4; // automedic on
pub const S_HEAL7: u8 = 5; // morphine shot
pub const S_DMG6: u8 = 6; // blood loss
pub const S_DMG0: u8 = 7; // minor lacerations
pub const S_DMG1: u8 = 8; // major lacerations
pub const S_AMO0: u8 = 9; // ammunition depleted
pub const S_DMG7: u8 = 10; // seek medical attention
pub const S_HLTH1: u8 = 11; // health dropping
pub const S_DET1: u8 = 12; // hazardous chemicals detected
pub const S_DMG3: u8 = 13; // blood toxins detected
pub const S_DET0: u8 = 14; // biohazard detected
pub const S_DET2: u8 = 15; // radiation detected
pub const S_DMG2: u8 = 16; // internal bleeding
pub const S_A1: u8 = 17; // long jump module
/// Battery levels 1..=19 follow: `S_POWER + n` is HEV_nP.
pub const S_POWER: u8 = 17;
pub const SENTENCE_COUNT: usize = 37;

const fn tones(tone: u8, count: usize, word: u8) -> [u8; MAX_PARTS] {
    if count == 3 {
        [tone, tone, tone, word]
    } else {
        [tone, tone, word, NO_WORD]
    }
}

const fn detected(word: u8) -> [u8; MAX_PARTS] {
    [W_BLIP, W_BLIP, W_BLIP_COMMA, word]
}

const fn power(tens: u8, five: bool) -> [u8; MAX_PARTS] {
    if five {
        [W_POWER, tens, W_FIVE, W_PERCENT]
    } else {
        [W_POWER, tens, W_PERCENT, NO_WORD]
    }
}

pub const SENTENCES: [[u8; MAX_PARTS]; SENTENCE_COUNT] = [
    tones(W_BOOP160, 3, W_MINOR_FRACTURE),
    tones(W_BOOP160, 3, W_MAJOR_FRACTURE),
    tones(W_BEEP120, 3, W_NEAR_DEATH),
    tones(W_BEEP120, 3, W_HEALTH_CRITICAL),
    tones(W_BOOP140, 3, W_AUTOMEDIC),
    tones(W_BOOP140, 3, W_HISS_MORPHINE),
    tones(W_BOOP160, 3, W_BLOOD_LOSS),
    tones(W_BOOP160, 3, W_MINOR_LACERATIONS),
    tones(W_BOOP160, 3, W_MAJOR_LACERATIONS),
    [W_BLIP, W_AMMO_DEPLETED, NO_WORD, NO_WORD],
    tones(W_BOOP140, 3, W_SEEK_MEDIC),
    tones(W_BEEP120, 2, W_HEALTH_DROPPING),
    detected(W_CHEMICAL),
    tones(W_BOOP160, 3, W_BLOOD_TOXINS),
    detected(W_BIOHAZARD),
    detected(W_RADIATION),
    tones(W_BOOP160, 3, W_INTERNAL_BLEEDING),
    [W_BLIP, W_BLIP130, W_POWERMOVE, NO_WORD],
    // HEV_1P .. HEV_19P
    power(W_TEN, false),
    power(W_FIFTEEN, false),
    power(W_TWENTY, false),
    power(W_TWENTY, true),
    power(W_THIRTY, false),
    power(W_THIRTY, true),
    power(W_FOURTY, false),
    power(W_FOURTY, true),
    power(W_FIFTY, false),
    power(W_FIFTY, true),
    power(W_SIXTY, false),
    power(W_SIXTY, true),
    power(W_SEVENTY, false),
    power(W_SEVENTY, true),
    power(W_EIGHTY, false),
    power(W_EIGHTY, true),
    power(W_NINETY, false),
    power(W_NINETY, true),
    [W_LEVEL, W_ONEHUNDRED, W_PERCENT, NO_WORD],
];

/// How long (seconds) a sentence stays out of the queue after it was asked
/// for (the `SUIT_NEXT_IN_*` constants of player.h).
pub const NEXT_IN_30SEC: u16 = 30;
pub const NEXT_IN_1MIN: u16 = 60;
pub const NEXT_IN_5MIN: u16 = 300;
pub const NEXT_IN_10MIN: u16 = 600;
pub const NEXT_IN_30MIN: u16 = 1800;

/// `HEV_nP` for a battery that now holds `armor` points
/// (items.cpp CItemBattery::MyTouch): the percentage in steps of five, minus
/// one. 0 is "power below five percent", which a pickup never
/// leaves (the smallest battery is 10 points).
pub const fn battery_level(armor: u16) -> u8 {
    // MAX_NORMAL_BATTERY is 100, so the percentage is the armour value.
    let pct = armor as u32 / 5;
    let n = if pct > 0 { pct - 1 } else { 0 };
    if n > 19 {
        19
    } else {
        n as u8
    }
}

/// Sentence id of `HEV_nP`, if it is one this table speaks.
pub const fn battery_sentence(level: u8) -> Option<u8> {
    if level >= 1 && level <= 19 {
        Some(S_POWER + level)
    } else {
        None
    }
}

// ---- trigger_hurt damage kinds ----
//
// A `trigger_hurt` record keeps its damage type in bits 4..6 of the record
// flags (bits 0..3 are the Geiger, healing, armour-bypass and poison flags), so the
// suit can name what hurt the player and the HUD can show its icon. 0 is every
// type it has nothing for (generic, blast...).
pub const HURT_KIND_SHIFT: u8 = 4;
pub const HURT_KIND_MASK: u8 = 0x70;
pub const HURT_CRUSH: u8 = 1;
pub const HURT_FALL: u8 = 2;
pub const HURT_POISON: u8 = 3;
pub const HURT_ACID: u8 = 4;
pub const HURT_NERVEGAS: u8 = 5;
pub const HURT_SHOCK: u8 = 6;
pub const HURT_BURN: u8 = 7;

/// The record-flag bits for a map's `damagetype` (the DMG_* mask, in the order
/// the SDK's `TakeDamage` handles them). Radiation has its own flag.
pub const fn hurt_kind_bits(damage_type: u32) -> u8 {
    const DMG_CRUSH: u32 = 1 << 0;
    const DMG_FALL: u32 = 1 << 5;
    const DMG_PARALYZE: u32 = 1 << 15;
    const DMG_NERVEGAS: u32 = 1 << 16;
    const DMG_POISON: u32 = 1 << 17;
    const DMG_ACID: u32 = 1 << 20;
    const DMG_BURN: u32 = 1 << 3;
    const DMG_SHOCK: u32 = 1 << 8;
    const DMG_SLOWBURN: u32 = 1 << 21;
    let code = if damage_type & (DMG_FALL | DMG_CRUSH) != 0 {
        if damage_type & DMG_FALL != 0 {
            HURT_FALL
        } else {
            HURT_CRUSH
        }
    } else if damage_type & (DMG_POISON | DMG_PARALYZE) != 0 {
        HURT_POISON
    } else if damage_type & DMG_ACID != 0 {
        HURT_ACID
    } else if damage_type & DMG_NERVEGAS != 0 {
        HURT_NERVEGAS
    } else if damage_type & DMG_SHOCK != 0 {
        HURT_SHOCK
    } else if damage_type & (DMG_BURN | DMG_SLOWBURN) != 0 {
        HURT_BURN
    } else {
        0
    };
    code << HURT_KIND_SHIFT
}

/// Sizes of the block header and directory for `words` entries.
pub const fn directory_bytes(words: usize) -> usize {
    HEADER_BYTES + words * ENTRY_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sentence_names_real_words() {
        assert_eq!(SENTENCES.len(), SENTENCE_COUNT);
        for parts in SENTENCES {
            assert_ne!(parts[0], NO_WORD);
            let mut ended = false;
            for part in parts {
                if part == NO_WORD {
                    ended = true;
                } else {
                    assert!(!ended, "a hole inside a sentence");
                    assert!((part as usize) < WORD_COUNT);
                }
            }
        }
    }

    #[test]
    fn hurt_kinds_pack_into_the_record_flags() {
        assert_eq!(hurt_kind_bits(0), 0);
        assert_eq!(hurt_kind_bits(1 << 17) >> HURT_KIND_SHIFT, HURT_POISON);
        assert_eq!(hurt_kind_bits(1 << 5) >> HURT_KIND_SHIFT, HURT_FALL);
        assert_eq!(
            hurt_kind_bits(1 << 20 | 1 << 18) >> HURT_KIND_SHIFT,
            HURT_ACID
        );
        assert_eq!(hurt_kind_bits(1 << 16) & !HURT_KIND_MASK, 0);
        assert_eq!(hurt_kind_bits(1 << 8) >> HURT_KIND_SHIFT, HURT_SHOCK);
        assert_eq!(hurt_kind_bits(1 << 21) >> HURT_KIND_SHIFT, HURT_BURN);
        assert_eq!(hurt_kind_bits(1 << 3) >> HURT_KIND_SHIFT, HURT_BURN);
    }

    #[test]
    fn battery_levels_follow_the_sdk_rounding() {
        // HEV_1P is "ten percent", HEV_19P "power level is one hundred percent".
        assert_eq!(battery_level(10), 1);
        assert_eq!(battery_level(14), 1);
        assert_eq!(battery_level(15), 2);
        assert_eq!(battery_level(55), 10);
        assert_eq!(battery_level(100), 19);
        assert_eq!(battery_level(4), 0);
        assert_eq!(battery_sentence(1), Some(S_POWER + 1));
        assert_eq!(battery_sentence(0), None);
        let p = SENTENCES[(S_POWER + 4) as usize];
        assert_eq!(p, [W_POWER, W_TWENTY, W_FIVE, W_PERCENT]);
        let last = SENTENCES[(S_POWER + 19) as usize];
        assert_eq!(last[0], W_LEVEL);
    }
}

/// HEVB offsets below bit 23 address the bank directly. A video-backed
/// entry stores width and column in the low 16 bits and rate in the
/// length field. Lead and duration remain in their original high bytes.
pub const VIDEO_WORD: usize = 1 << 23;

pub const fn speech_pages(map: u16) -> usize {
    match map {
        7 => 10,
        17 => 8,
        8 | 9 | 14 => 1,
        18 | 19 | 22 => 3,
        12 | 20 => 2,
        _ => 0,
    }
}
