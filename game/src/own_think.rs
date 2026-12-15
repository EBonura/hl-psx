//! The state of the kinds that keep their own think, held in the schedule engine's
//! per-actor fields their kind never uses, so no kind reserves room for every actor.
//! None of it is in a save: a load, like a map's start, spawns the actor afresh.
use crate::squid_meal::{Meal, Phase};

/// One actor's fields, by the engine's names for them.
pub struct Fields<'a> {
    /// `WAIT_UNTIL`. Left alone by `fresh`: a monstermaker's child takes its weapons from
    /// the stock grunt's clock there.
    pub wait: &'a mut u16,
    /// `MOVE_GOAL`.
    pub goal: &'a mut [i16; 3],
    /// `LAST_POS`.
    pub last: &'a mut [i16; 3],
    /// `FEAR_TIME`.
    pub fear: &'a mut u16,
    /// `TALK_UNTIL`.
    pub talk: &'a mut u16,
}

/// A roach whose first think is still to come, and a seated scientist with no sequence yet.
pub const FRESH: u8 = 0xFF;

/// A new actor of any kind in the slot.
#[inline(always)]
pub fn fresh(f: Fields) {
    *f.goal = [FRESH as i16, 0, FRESH as i16];
    *f.fear = 0;
    *f.talk = 0;
}

/// The seated scientist: its sequence and when it began.
#[inline(always)]
pub fn seat(f: &Fields) -> (u8, u16) {
    (f.goal[0] as u8, *f.wait)
}
#[inline(always)]
pub fn set_seat(f: Fields, seq: u8, start: u16) {
    f.goal[0] = seq as i16;
    *f.wait = start;
}

/// The cockroach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Roach {
    /// m_iMode, `FRESH` before the first think.
    pub mode: u8,
    /// The first think has taken the light (m_fLightHacked).
    pub lit: bool,
    /// The walk's remainder in twentieths of a unit.
    pub rem: u8,
    /// The light here as last sampled, and where (x, z): taken again after a move or every
    /// eighth think, for switched lights.
    pub light: u8,
    pub light_at: [i16; 2],
    /// m_flLastLightLevel.
    pub settled: u8,
    /// m_Route[0] (x, z).
    pub goal: [i16; 2],
    /// The tick of the next think, and of the last (the walk covers the time between).
    pub next: u16,
    pub last: u16,
}

impl Roach {
    #[inline(always)]
    pub fn load(f: &Fields) -> Roach {
        let [gx, gz, m] = *f.goal;
        Roach {
            mode: m as u8,
            lit: m & 1 << 13 != 0,
            rem: (m >> 8) as u8 & 31,
            light: *f.talk as u8,
            light_at: [f.last[0], f.last[1]],
            settled: (*f.talk >> 8) as u8,
            goal: [gx, gz],
            next: *f.wait,
            last: *f.fear,
        }
    }

    #[inline(always)]
    pub fn store(&self, f: Fields) {
        let m = self.mode as i16 | (self.rem as i16 & 31) << 8 | (self.lit as i16) << 13;
        *f.goal = [self.goal[0], self.goal[1], m];
        f.last[0] = self.light_at[0];
        f.last[1] = self.light_at[1];
        *f.talk = self.light as u16 | (self.settled as u16) << 8;
        *f.wait = self.next;
        *f.fear = self.last;
    }
}

/// The bullsquid's meal. It runs schedules, so only the talkers' fields are free and its
/// `food` is kept apart.
#[inline(always)]
pub fn meal(f: &Fields, food: [i16; 3]) -> Meal {
    Meal {
        phase: match *f.fear & 3 {
            1 => Phase::Sniff,
            2 => Phase::Walk,
            3 => Phase::Eat,
            _ => Phase::None,
        },
        ticks: *f.fear >> 2,
        hungry_at: *f.talk,
        food,
    }
}
#[inline(always)]
pub fn set_meal(f: Fields, m: &Meal) {
    // A phase lasts 200 ticks at most.
    *f.fear = m.phase as u16 | m.ticks << 2;
    *f.talk = m.hungry_at;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Slot(u16, [i16; 3], [i16; 3], u16, u16);
    impl Slot {
        fn f(&mut self) -> Fields<'_> {
            Fields {
                wait: &mut self.0,
                goal: &mut self.1,
                last: &mut self.2,
                fear: &mut self.3,
                talk: &mut self.4,
            }
        }
    }
    fn used() -> Slot {
        Slot(0x3fff, [-4096, 4095, -1], [77, -5, 9], 0xffff, 0xffff)
    }

    #[test]
    fn a_reused_slot_starts_clean_for_every_kind() {
        let mut s = used();
        fresh(s.f());
        let r = Roach::load(&s.f());
        assert_eq!((r.mode, r.lit, r.rem), (FRESH, false, 0));
        assert_eq!(seat(&s.f()).0, FRESH);
        assert_eq!(meal(&s.f(), [0; 3]), Meal::NONE);
        // The stock grunt's weapons outlive the spawn of its copy.
        assert_eq!(s.0, 0x3fff);
    }

    #[test]
    fn each_kind_reads_back_what_it_wrote() {
        for mode in [0, 1, 4, FRESH] {
            for (lit, rem) in [(false, 0), (true, 19), (true, 31)] {
                let r = Roach {
                    mode,
                    lit,
                    rem,
                    light: 255,
                    light_at: [i16::MIN, 3],
                    settled: 129,
                    goal: [-4096, 4095],
                    next: 65_535,
                    last: 1,
                };
                let mut s = used();
                r.store(s.f());
                assert_eq!(Roach::load(&s.f()), r);
            }
        }
        for phase in [Phase::None, Phase::Sniff, Phase::Walk, Phase::Eat] {
            let m = Meal { phase, ticks: 200, hungry_at: 65_000, food: [-9, 8, 7] };
            let mut s = used();
            set_meal(s.f(), &m);
            assert_eq!(meal(&s.f(), m.food), m);
        }
        let mut s = used();
        set_seat(s.f(), 4, 65_535);
        assert_eq!(seat(&s.f()), (4, 65_535));
    }
}
