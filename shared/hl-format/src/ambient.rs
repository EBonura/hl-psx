//! An ambient_generic's pitch, spin up and down, fade in and out
//! (CAmbientGeneric's dynpitchvol_t, InitModulationParms, RampThink and the
//! ramps ToggleUse starts).
//!
//! The cooker packs the authored keys (or the `preset` row of rgdpvpreset,
//! which replaces them all) into a map-sound record's three free words; the
//! runtime unpacks them and runs [`Ramp`] every [`THINK_TICKS`]. The pitch is
//! a percentage of the sample's own rate (one SPU register per voice), the
//! volume a percentage of the record's cooked level.
//!
//! Not carried: the LFO (`lfotype`, `lforate`, `lfomodpitch`, `lfomodvol`) and
//! `cspinup`. No retail map sets either on an ambient_generic that plays a
//! sound file (the one LFO in the campaign is c1a0c's `!na8` sentence through
//! preset 25, a line the voice cook does not bank).

/// A ramp step runs every 0.2 s (RampThink's 5 Hz) at the 20 Hz simulation.
pub const THINK_TICKS: u16 = 4;
/// The first step comes 0.1 s after the sound starts or is told to stop.
pub const FIRST_THINK_TICKS: u16 = 2;

/// The authored modulation of one ambient_generic: keyvalues as the entity
/// stores them before the per-think fixups (0..100 for the ramps, 0..10 for
/// `volstart`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dpv {
    /// `pitch`: the running pitch, percent of the sample's rate (0 = 100).
    pub pitch: u8,
    /// `pitchstart`: where a spin up starts and a spin down ends.
    pub pitch_start: u8,
    pub spin_up: u8,
    pub spin_down: u8,
    /// `volstart`, tenths: where a fade in starts and a fade out ends.
    pub vol_start: u8,
    pub fade_in: u8,
    pub fade_out: u8,
}

/// rgdpvpreset without its LFO and cspinup columns: pitch, pitchstart, spinup,
/// spindown, volstart, fadein, fadeout per preset 1..=27. The volume column
/// (volrun) is the record's level, cooked separately.
const PRESETS: [[u8; 7]; 27] = [
    [255, 75, 95, 95, 1, 50, 95],
    [255, 85, 70, 88, 1, 20, 88],
    [255, 100, 50, 75, 1, 10, 75],
    [100, 100, 0, 0, 1, 90, 90],
    [100, 100, 0, 0, 1, 80, 80],
    [100, 100, 0, 0, 1, 50, 70],
    [100, 100, 0, 0, 1, 40, 50],
    [100, 100, 0, 0, 1, 40, 50],
    [100, 100, 0, 0, 1, 40, 50],
    [128, 100, 50, 75, 1, 30, 40],
    [128, 100, 50, 75, 1, 30, 40],
    [128, 100, 50, 75, 1, 30, 40],
    [50, 50, 0, 0, 1, 20, 50],
    [70, 70, 0, 0, 1, 20, 50],
    [90, 90, 0, 0, 1, 20, 50],
    [120, 120, 0, 0, 1, 20, 50],
    [180, 180, 0, 0, 1, 20, 50],
    [255, 255, 0, 0, 1, 20, 50],
    [200, 75, 90, 90, 1, 50, 90],
    [255, 75, 97, 90, 1, 50, 90],
    [100, 100, 0, 0, 1, 30, 50],
    [160, 160, 0, 0, 1, 50, 50],
    [255, 75, 88, 0, 1, 40, 0],
    [200, 20, 95, 70, 1, 70, 70],
    [180, 100, 50, 60, 1, 40, 60],
    [60, 60, 0, 0, 1, 40, 70],
    [128, 90, 10, 10, 1, 20, 40],
];

impl Dpv {
    /// Preset `n` (1..=27), which replaces every authored key.
    pub const fn preset(n: u8) -> Option<Self> {
        if n == 0 || n as usize > PRESETS.len() {
            return None;
        }
        let row = PRESETS[n as usize - 1];
        Some(Self {
            pitch: row[0],
            pitch_start: row[1],
            spin_up: row[2],
            spin_down: row[3],
            vol_start: row[4],
            fade_in: row[5],
            fade_out: row[6],
        })
    }

    /// True when the sound plays at its own rate and level throughout: the
    /// runtime then leaves it to the plain map-sound path.
    pub const fn is_plain(self) -> bool {
        (self.pitch == 0 || self.pitch == 100)
            && self.spin_up == 0
            && self.spin_down == 0
            && self.fade_in == 0
            && self.fade_out == 0
    }

    /// The record's arg0, arg1 and speed: pitch and pitchstart; fade in, fade
    /// out (7 bits each) and volstart's low two bits; spin up, spin down and
    /// volstart's high two bits.
    pub const fn pack(self) -> [u16; 3] {
        let vol_start = (if self.vol_start > 10 {
            10
        } else {
            self.vol_start
        }) as u16;
        [
            self.pitch as u16 | (self.pitch_start as u16) << 8,
            ramp_bits(self.fade_in) | ramp_bits(self.fade_out) << 7 | (vol_start & 3) << 14,
            ramp_bits(self.spin_up) | ramp_bits(self.spin_down) << 7 | (vol_start >> 2) << 14,
        ]
    }

    pub const fn unpack(words: [u16; 3]) -> Self {
        Self {
            pitch: words[0] as u8,
            pitch_start: (words[0] >> 8) as u8,
            fade_in: (words[1] & 0x7f) as u8,
            fade_out: (words[1] >> 7 & 0x7f) as u8,
            spin_up: (words[2] & 0x7f) as u8,
            spin_down: (words[2] >> 7 & 0x7f) as u8,
            vol_start: ((words[1] >> 14) | (words[2] >> 14) << 2) as u8,
        }
    }
}

/// A ramp speed as the record holds it (KeyValue clamps to 0..100).
const fn ramp_bits(a: u8) -> u16 {
    (if a > 100 { 100 } else { a }) as u16
}

/// KeyValue's fixup of a 0..100 ramp speed into the 8.8 step per think.
const fn step(authored: u8) -> i32 {
    if authored == 0 {
        0
    } else {
        (101 - authored as i32) * 64
    }
}

/// What a think asks of the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Think {
    /// Nothing ramps: stop thinking, the sound plays on as it is.
    Idle,
    /// Pitch and level are [`Ramp::pitch`] and [`Ramp::vol`]; think again.
    Again,
    /// The spin down or fade out ended: shut the sound off.
    Stop,
}

/// The running envelope of one playing ambient_generic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ramp {
    pitch_frac: i32,
    vol_frac: i32,
    spin_up: i32,
    spin_down: i32,
    fade_in: i32,
    fade_out: i32,
    /// Current pitch, percent of the sample's rate.
    pub pitch: u8,
    /// Current level, percent (the record's level is `vol_run`).
    pub vol: u8,
}

impl Ramp {
    /// InitModulationParms: a sound (re)starts. `vol_run` is the record's
    /// cooked level (health * 10, or the preset's).
    pub const fn start(d: Dpv, vol_run: u8) -> Self {
        let fade_in = step(d.fade_in);
        let spin_up = step(d.spin_up);
        let vol = if fade_in != 0 {
            d.vol_start as i32 * 10
        } else {
            vol_run as i32
        };
        let mut pitch = if spin_up != 0 { d.pitch_start } else { d.pitch };
        if pitch == 0 {
            pitch = 100;
        }
        Self {
            pitch_frac: (pitch as i32) << 8,
            vol_frac: vol << 8,
            spin_up,
            spin_down: 0,
            fade_in,
            fade_out: 0,
            pitch,
            vol: vol as u8,
        }
    }

    /// ToggleUse turning a playing loop off: true when it spins down or fades
    /// out first (the sound stops when [`Ramp::think`] says so), false when it
    /// stops now.
    pub fn release(&mut self, d: Dpv) -> bool {
        if step(d.spin_down) == 0 && step(d.fade_out) == 0 {
            return false;
        }
        self.spin_down = step(d.spin_down);
        self.spin_up = 0;
        self.fade_out = step(d.fade_out);
        self.fade_in = 0;
        true
    }

    /// One RampThink.
    pub fn think(&mut self, d: Dpv, vol_run: u8) -> Think {
        if self.spin_up == 0 && self.spin_down == 0 && self.fade_in == 0 && self.fade_out == 0 {
            return Think::Idle;
        }
        if self.spin_up != 0 || self.spin_down != 0 {
            if self.spin_up > 0 {
                self.pitch_frac += self.spin_up;
            } else if self.spin_down > 0 {
                self.pitch_frac -= self.spin_down;
            }
            let mut pitch = self.pitch_frac >> 8;
            if pitch > d.pitch as i32 {
                pitch = d.pitch as i32;
                self.spin_up = 0;
            }
            if pitch < d.pitch_start as i32 {
                self.pitch = d.pitch_start;
                self.spin_down = 0;
                return Think::Stop;
            }
            self.pitch = pitch.clamp(1, 255) as u8;
        }
        if self.fade_in != 0 || self.fade_out != 0 {
            if self.fade_in > 0 {
                self.vol_frac += self.fade_in;
            } else if self.fade_out > 0 {
                self.vol_frac -= self.fade_out;
            }
            let mut vol = self.vol_frac >> 8;
            if vol > vol_run as i32 {
                vol = vol_run as i32;
                self.fade_in = 0;
            }
            if vol < d.vol_start as i32 * 10 {
                self.vol = d.vol_start * 10;
                self.fade_out = 0;
                return Think::Stop;
            }
            self.vol = vol.clamp(1, 100) as u8;
        }
        Think::Again
    }
}

/// CSpeaker::SpeakerThink's sentence group for `preset` 1..=12.
pub const fn speaker_preset_group(preset: u8) -> Option<&'static str> {
    const GROUPS: [&str; 12] = [
        "C1A0_", "C1A1_", "C1A2_", "C1A3_", "C1A4_", "C2A1_", "C2A2_", "C2A3_", "C2A4_", "C2A5_",
        "C3A1_", "C3A2_",
    ];
    if preset == 0 || preset as usize > GROUPS.len() {
        None
    } else {
        Some(GROUPS[preset as usize - 1])
    }
}

/// Map-audio key prefix of a speaker's sentence (`spk:C1A1_3`).
pub const SPEAKER_KEY: &str = "spk:";
/// Sentences of one group a map may bank (SENTENCEG groups run to 32 or so).
pub const SPEAKER_MAX_LINES: usize = 32;
/// SpeakerThink at 20 Hz: the first announcement 5 to 15 s after spawn, then
/// one every 15 s to 2.25 min (ANNOUNCE_MINUTES_MIN, _MAX); behind a talker it
/// waits 5 to 10 s past the talk, and an announcement holds talk for 5 s.
pub const SPEAKER_FIRST_TICKS: (u16, u16) = (100, 300);
pub const SPEAKER_NEXT_TICKS: (u16, u16) = (300, 2700);
pub const SPEAKER_BEHIND_TALK_TICKS: (u16, u16) = (100, 200);
pub const SPEAKER_TALK_HOLD_TICKS: u16 = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_round_trips_every_field() {
        let d = Dpv {
            pitch: 250,
            pitch_start: 25,
            spin_up: 100,
            spin_down: 99,
            vol_start: 10,
            fade_in: 80,
            fade_out: 1,
        };
        assert_eq!(Dpv::unpack(d.pack()), d);
        assert_eq!(Dpv::unpack(Dpv::default().pack()), Dpv::default());
        assert!(Dpv::default().is_plain());
        assert!(!Dpv {
            pitch: 50,
            ..Dpv::default()
        }
        .is_plain());
    }

    #[test]
    fn presets_replace_the_keys() {
        assert_eq!(Dpv::preset(0), None);
        assert_eq!(Dpv::preset(28), None);
        let p15 = Dpv::preset(15).unwrap();
        assert_eq!((p15.pitch, p15.pitch_start, p15.spin_down), (90, 90, 0));
        assert_eq!((p15.fade_in, p15.fade_out, p15.vol_start), (20, 50, 1));
    }

    #[test]
    fn fixed_pitch_never_thinks() {
        let d = Dpv {
            pitch: 50,
            pitch_start: 100,
            ..Dpv::default()
        };
        let mut r = Ramp::start(d, 50);
        assert_eq!((r.pitch, r.vol), (50, 50));
        assert_eq!(r.think(d, 50), Think::Idle);
        assert!(!r.release(d));
    }

    #[test]
    fn fade_in_then_out_like_c1a1f_gizmo() {
        // c1a1f introroomgizmoblip: fadein 80, fadeout 80, health 1, volstart 0.
        let d = Dpv {
            pitch: 100,
            pitch_start: 100,
            fade_in: 80,
            fade_out: 80,
            ..Dpv::default()
        };
        let mut r = Ramp::start(d, 10);
        assert_eq!(r.vol, 0);
        // (101 - 80) * 64 = 1344 per think: 5.25 percent.
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.vol, 5);
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.vol, 10);
        // The fraction runs past the top once more before the fade ends.
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.think(d, 10), Think::Idle);
        assert!(r.release(d));
        // And the fade out starts from that overshoot (15.75 percent).
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.vol, 10);
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.think(d, 10), Think::Again);
        assert_eq!(r.vol, 1);
        assert_eq!(r.think(d, 10), Think::Stop);
    }

    #[test]
    fn spin_up_and_down_end_where_they_should() {
        // 85 -> 255 at (101 - 70) * 64 a think, down at (101 - 88) * 64.
        let d = Dpv {
            pitch: 255,
            pitch_start: 85,
            spin_up: 70,
            spin_down: 88,
            ..Dpv::default()
        };
        let mut r = Ramp::start(d, 100);
        assert_eq!((r.pitch, r.vol), (85, 100));
        let mut thinks = 0;
        while r.pitch < 255 {
            assert_eq!(r.think(d, 100), Think::Again);
            thinks += 1;
        }
        // 170 percent at 7.75 a think: 22 thinks, 4.4 s.
        assert_eq!(thinks, 22);
        assert!(r.release(d));
        let mut down = 0;
        loop {
            down += 1;
            if r.think(d, 100) == Think::Stop {
                break;
            }
        }
        assert_eq!(r.pitch, 85);
        // 170 percent at 3.25 a think, from the 255.5 the spin up reached.
        assert_eq!(down, 53);
    }

    #[test]
    fn a_fade_out_can_end_a_spin_down_early() {
        // Preset 2 fades out (88) beside its spin down; the level reaches
        // volstart first and shuts the sound off.
        let d = Dpv::preset(2).unwrap();
        let mut r = Ramp::start(d, 100);
        for _ in 0..22 {
            assert_eq!(r.think(d, 100), Think::Again);
        }
        assert!(r.release(d));
        let mut down = 0;
        while r.think(d, 100) != Think::Stop {
            down += 1;
        }
        assert_eq!(down, 31);
        assert!(r.pitch > 85);
    }
}
