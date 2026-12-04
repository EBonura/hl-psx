//! How a titles.txt message looks over time (CHudMessage::MessageScanStart,
//! MessageScanNextChar, FadeBlend and the end time in CHudMessage::Draw).
//!
//! The cooker keeps each message's `$fadein`, `$fxtime`, `$color` and
//! `$color2` in three record words ([`Style::pack`]); the hold and fade-out
//! travel in the record's older title fields. The runtime asks [`char_rgb`]
//! for the colour of every character at the message's age.
//!
//! Effect 0 fades the whole text in from black over `fadein`, holds and fades
//! out. Effect 1 is effect 0 plus a flicker that redraws a character in
//! `color2`; every stock credit has `color2` black, which HUD text (additive)
//! cannot show, so it draws as effect 0. Effect 2 scans out one character per
//! `fadein`; each one starts in `color2` and turns to `color` over `fxtime`;
//! the hold starts after the last one and the whole text then fades out.

/// A message's timing and colours. Times in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub fadein_ms: u16,
    pub fxtime_ms: u16,
    pub color1: [u8; 3],
    pub color2: [u8; 3],
}

/// The message UTIL_ShowMessage sends for text that is not a titles.txt name
/// (CHudMessage::MessageAdd's custom message): effect 2, grey 100 with the
/// orange highlight, 0.01 s per character, 0.25 s highlight; it holds 5 s,
/// fades out over 1.5 s and sits at y = 0.7.
pub const CUSTOM: Style = Style {
    fadein_ms: 10,
    fxtime_ms: 250,
    color1: [100, 100, 100],
    color2: [240, 110, 0],
};
pub const CUSTOM_EFFECT: u8 = 2;
pub const CUSTOM_HOLD_MS: u32 = 5000;
pub const CUSTOM_FADEOUT_MS: u32 = 1500;
pub const CUSTOM_Y: f32 = 0.7;

const fn rgb_word(c: [u8; 3]) -> i32 {
    (c[0] as i32) | (c[1] as i32) << 8 | (c[2] as i32) << 16
}

const fn word_rgb(w: i32) -> [u8; 3] {
    [w as u8, (w >> 8) as u8, (w >> 16) as u8]
}

impl Style {
    /// Three record words: fadein | fxtime << 16, colour, highlight colour.
    pub const fn pack(&self) -> [i32; 3] {
        [
            (self.fadein_ms as u32 | (self.fxtime_ms as u32) << 16) as i32,
            rgb_word(self.color1),
            rgb_word(self.color2),
        ]
    }

    pub const fn unpack(w: [i32; 3]) -> Style {
        Style {
            fadein_ms: w[0] as u16,
            fxtime_ms: (w[0] as u32 >> 16) as u16,
            color1: word_rgb(w[1]),
            color2: word_rgb(w[2]),
        }
    }
}

/// How long the message shows, in ms; `chars` is the whole text's length,
/// line breaks included (strlen).
pub const fn end_ms(effect: u8, s: &Style, chars: u32, hold_ms: u32, fadeout_ms: u32) -> u32 {
    let lead = if effect == 2 {
        s.fadein_ms as u32 * chars
    } else {
        s.fadein_ms as u32
    };
    lead + hold_ms + fadeout_ms
}

/// Blend (0 = `from`, 255 = `to`) as MessageScanNextChar mixes it.
const fn mix(from: [u8; 3], to: [u8; 3], blend: i32) -> [u8; 3] {
    let b = if blend < 0 {
        0
    } else if blend > 255 {
        255
    } else {
        blend
    };
    let mut out = [0u8; 3];
    let mut i = 0;
    while i < 3 {
        out[i] = ((from[i] as i32 * (255 - b) + to[i] as i32 * b) >> 8) as u8;
        i += 1;
    }
    out
}

/// Colour of drawn character `index` (0-based, line breaks not counted) at
/// `t_ms` into the message; black is not drawn. `chars` is strlen, as in
/// [`end_ms`].
pub const fn char_rgb(
    effect: u8,
    s: &Style,
    chars: u32,
    hold_ms: u32,
    fadeout_ms: u32,
    index: u32,
    t_ms: u32,
) -> [u8; 3] {
    const BLACK: [u8; 3] = [0, 0, 0];
    let fadein = s.fadein_ms as u32;
    if effect == 2 {
        let fade_at = fadein * chars + hold_ms;
        let char_at = fadein * (index + 1);
        if char_at > t_ms {
            return BLACK;
        }
        if t_ms > fade_at {
            return fade_out(s.color1, t_ms - fade_at, fadeout_ms);
        }
        let dt = t_ms - char_at;
        if dt > s.fxtime_ms as u32 || s.fxtime_ms == 0 {
            return s.color1;
        }
        let blend = 255 - ((dt * 255 * 2 / s.fxtime_ms as u32 + 1) / 2) as i32;
        return mix(s.color1, s.color2, blend);
    }
    let fade_at = fadein + hold_ms;
    if t_ms < fadein {
        let blend = ((fadein - t_ms) * 255 / fadein) as i32;
        mix(s.color1, BLACK, blend)
    } else if t_ms > fade_at {
        fade_out(s.color1, t_ms - fade_at, fadeout_ms)
    } else {
        s.color1
    }
}

const fn fade_out(c: [u8; 3], dt: u32, fadeout_ms: u32) -> [u8; 3] {
    if fadeout_ms == 0 {
        return [0, 0, 0];
    }
    mix(c, [0, 0, 0], (dt * 255 / fadeout_ms) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAPTER: Style = Style {
        fadein_ms: 10,
        fxtime_ms: 250,
        color1: [100, 100, 100],
        color2: [240, 110, 0],
    };

    #[test]
    fn style_round_trips_through_the_record_words() {
        assert_eq!(Style::unpack(CHAPTER.pack()), CHAPTER);
        let s = Style {
            fadein_ms: 1500,
            fxtime_ms: 0,
            color1: [255, 0, 128],
            color2: [1, 2, 3],
        };
        assert_eq!(Style::unpack(s.pack()), s);
    }

    #[test]
    fn scan_out_starts_orange_and_settles_to_grey() {
        // "UNFORESEEN CONSEQUENCES": 23 chars, hold 2.0 s, fade 0.5 s.
        let at = |i, t| char_rgb(2, &CHAPTER, 23, 2000, 500, i, t);
        assert_eq!(at(0, 9), [0, 0, 0]); // not yet
        assert_eq!(at(0, 10), [239, 109, 0]); // just appeared: the highlight (>> 8 as retail)
        assert_eq!(at(22, 229), [0, 0, 0]);
        assert_eq!(at(22, 230), [239, 109, 0]);
        let mid = at(0, 135);
        assert!(mid[0] > 100 && mid[0] < 240 && mid[2] < 100);
        assert_eq!(at(0, 261), [100, 100, 100]);
        // The fade starts after 23 x 10 ms + 2 s and ends 0.5 s later.
        assert_eq!(at(5, 2230), [100, 100, 100]);
        assert!(at(5, 2480)[0] < 55 && at(5, 2700)[0] < 10);
        assert_eq!(end_ms(2, &CHAPTER, 23, 2000, 500), 2730);
    }

    #[test]
    fn credits_fade_in_hold_and_out() {
        let credit = Style {
            fadein_ms: 1500,
            fxtime_ms: 0,
            color1: [128, 128, 128],
            color2: [0, 0, 0],
        };
        let at = |t| char_rgb(1, &credit, 12, 1200, 500, 3, t);
        assert_eq!(at(0), [0, 0, 0]);
        assert!(at(750)[0] > 60 && at(750)[0] < 68);
        assert_eq!(at(1500), [128, 128, 128]);
        assert_eq!(at(2700), [128, 128, 128]);
        assert!(at(2950)[0] < 70);
        assert_eq!(end_ms(1, &credit, 12, 1200, 500), 3200);
    }
}
