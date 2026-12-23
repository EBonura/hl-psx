//! What the monsters can tell about the world: who counts as a friend or an
//! enemy, how wide each one sees, how fast each one turns, and what noises
//! carry to them.
//!
//! Pure integer rules with no hardware, included by the host runner
//! (`hl-logic-tests`). The numbers are the retail game's rules: the class of
//! each creature and the table of how the classes feel about one another, the
//! field of view and yaw speed each species is spawned with, and the loudness
//! of the sounds a fight makes.

// ---- classes and the relationship table ----

pub const CLASS_NONE: u8 = 0;
pub const CLASS_MACHINE: u8 = 1;
pub const CLASS_PLAYER: u8 = 2;
pub const CLASS_HUMAN_PASSIVE: u8 = 3;
pub const CLASS_HUMAN_MILITARY: u8 = 4;
pub const CLASS_ALIEN_MILITARY: u8 = 5;
pub const CLASS_ALIEN_PASSIVE: u8 = 6;
pub const CLASS_ALIEN_MONSTER: u8 = 7;
pub const CLASS_ALIEN_PREY: u8 = 8;
pub const CLASS_ALIEN_PREDATOR: u8 = 9;
pub const CLASS_INSECT: u8 = 10;
pub const CLASS_PLAYER_ALLY: u8 = 11;
pub const CLASS_PLAYER_BIOWEAPON: u8 = 12;
pub const CLASS_ALIEN_BIOWEAPON: u8 = 13;
const N_CLASSES: usize = 14;

/// How one creature feels about another (`IRelationship`): the higher, the
/// more it wants to hurt it. Only a feeling above `R_NO` makes a target.
pub const R_AL: i8 = -1; // ally
pub const R_FR: i8 = 0; // afraid of
pub const R_NO: i8 = 1; // no feeling
pub const R_DL: i8 = 2; // dislikes
pub const R_HT: i8 = 3; // hates
pub const R_NM: i8 = 4; // nemesis

const T_NO: i8 = R_NO;
const T_AL: i8 = R_AL;
const T_FR: i8 = R_FR;
const T_DL: i8 = R_DL;
const T_HT: i8 = R_HT;

/// `FEELING[from][to]` over the 14 classes, in class order.
#[rustfmt::skip]
const FEELING: [[i8; N_CLASSES]; N_CLASSES] = [
    /* none          */ [T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO],
    /* machine       */ [T_NO, T_NO, T_DL, T_DL, T_NO, T_DL, T_DL, T_DL, T_DL, T_DL, T_NO, T_DL, T_DL, T_DL],
    /* player        */ [T_NO, T_DL, T_NO, T_NO, T_DL, T_DL, T_DL, T_DL, T_DL, T_DL, T_NO, T_NO, T_DL, T_DL],
    /* human passive */ [T_NO, T_NO, T_AL, T_AL, T_HT, T_FR, T_NO, T_HT, T_DL, T_FR, T_NO, T_AL, T_NO, T_NO],
    /* human mil.    */ [T_NO, T_NO, T_HT, T_DL, T_NO, T_HT, T_DL, T_DL, T_DL, T_DL, T_NO, T_HT, T_NO, T_NO],
    /* alien mil.    */ [T_NO, T_DL, T_HT, T_DL, T_HT, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_DL, T_NO, T_NO],
    /* alien passive */ [T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO],
    /* alien monster */ [T_NO, T_DL, T_DL, T_DL, T_DL, T_NO, T_NO, T_NO, T_NO, T_NO, T_NO, T_DL, T_NO, T_NO],
    /* alien prey    */ [T_NO, T_NO, T_DL, T_DL, T_DL, T_NO, T_NO, T_NO, T_NO, T_FR, T_NO, T_DL, T_NO, T_NO],
    /* alien predator*/ [T_NO, T_NO, T_DL, T_DL, T_DL, T_NO, T_NO, T_NO, T_HT, T_DL, T_NO, T_DL, T_NO, T_NO],
    /* insect        */ [T_FR, T_FR, T_FR, T_FR, T_FR, T_NO, T_FR, T_FR, T_FR, T_FR, T_NO, T_FR, T_NO, T_NO],
    /* player ally   */ [T_NO, T_DL, T_AL, T_AL, T_DL, T_DL, T_DL, T_DL, T_DL, T_DL, T_NO, T_NO, T_NO, T_NO],
    /* player bioweap*/ [T_NO, T_NO, T_DL, T_DL, T_DL, T_DL, T_DL, T_DL, T_DL, T_DL, T_NO, T_DL, T_NO, T_DL],
    /* alien bioweap */ [T_NO, T_NO, T_DL, T_DL, T_DL, T_AL, T_NO, T_DL, T_DL, T_NO, T_NO, T_DL, T_DL, T_NO],
];

/// Who the player is, as a "kind" in the actor tables.
pub const KIND_PLAYER: u8 = 255;

/// The class of an actor kind (the port's model type id); 0 for props and
/// scenery that nobody reacts to.
pub const fn class_of(kind: u8) -> u8 {
    match kind {
        KIND_PLAYER => CLASS_PLAYER,
        0 | 25 | 54 => CLASS_HUMAN_PASSIVE, // scientists
        1 => CLASS_PLAYER_ALLY,             // Barney
        2 | 59 => CLASS_ALIEN_PREY,         // headcrabs
        5 | 55 | 6 | 12 | 16 | 18 | 19 | 50 => CLASS_ALIEN_MONSTER,
        7 => CLASS_ALIEN_PREDATOR,           // bullsquid
        8 | 23 | 51 => CLASS_HUMAN_MILITARY, // grunts, assassins, the apache
        9 | 10 | 11 | 17 | 58 => CLASS_ALIEN_MILITARY,
        13 | 14 => CLASS_INSECT,            // leech, cockroach
        20 | 21 | 22 | 61 => CLASS_MACHINE, // sentries, turrets, the osprey
        _ => CLASS_NONE,
    }
}

/// How `from` feels about `to`, with the individual overrides on top of the
/// class table: marines and alien grunts are each other's nemesis, and marines
/// have the same for the gargantua.
#[optimize(size)]
pub const fn relation(from: u8, to: u8) -> i8 {
    if from == 8 && (to == 10 || to == 16) {
        return R_NM;
    }
    if from == 10 && to == 8 {
        return R_NM;
    }
    FEELING[class_of(from) as usize][class_of(to) as usize]
}

/// A feeling that makes the other a target.
pub const fn is_enemy(feeling: i8) -> bool {
    feeling > R_NO
}

pub const SQUID_CRAB_TICKS: u16 = 5 * 20;

#[inline(always)]
pub fn squid_threat_display(kind: u8) -> bool {
    matches!(kind, 2 | 59)
}

/// CBullsquid::IRelationship checks the exact classname monster_headcrab.
/// The baby subclass and every other enemy keep their normal ranking.
#[inline(always)]
pub fn hunting_relation(from: u8, to: u8, guard: bool) -> i8 {
    if from == 7 && to == 2 && guard {
        R_NO
    } else {
        relation(from, to)
    }
}

// ---- eyes ----

/// CHeadCrab::Spawn sets view_ofs to +20, including for its baby subclass.
/// MonsterInit loads zombie, houndeye and bullsquid eye positions from
/// their model headers. Keep separate body targets for aiming and collision.
#[inline(always)]
pub const fn sight_height(kind: u8, target_height: i32) -> i32 {
    match kind {
        2 | 59 => 20,
        5 | 55 => 55,
        6 => 27,
        7 => 28,
        20 => 48,      // CSentry::Spawn view_ofs
        21 | 22 => 13, // turret and mini: view_ofs 12.75, negated on a ceiling
        _ => target_height,
    }
}

/// CBaseEntity::FVisible tests water levels asymmetrically. A submerged
/// observer can still see a wading target, but not one on dry land.
#[inline(always)]
pub const fn water_visibility(observer: u8, target: u8) -> bool {
    if observer == 3 {
        target != 0
    } else {
        target != 3
    }
}

/// The cosine (q12) of the half-angle of each species' view cone
/// (`m_flFieldOfView`): the zombie and headcrabs 0.5, grunts and bullsquids
/// 0.2, the wide-eyed (scientists, Barney, vortigaunts) -0.7, the turrets and
/// controllers all around.
pub const fn fov_cos_q12(kind: u8) -> i16 {
    match kind {
        2 | 59 | 5 | 55 | 6 | 12 | 14 => 2048,  // 0.5
        7 | 8 | 10 => 819,                      // 0.2
        18 => 1229,                             // 0.3
        58 => 0,                                // 0.0
        23 | 61 => -2896,                       // -0.707
        0 | 1 | 9 | 19 | 25 | 51 | 54 => -2867, // -0.7
        13 => -2048,                            // -0.5
        16 => -819,                             // -0.2
        11 | 17 | 20 | 21 | 22 => -4096,        // all around
        _ => -4096,
    }
}

// ---- squads ----

/// The kinds that are CSquadMonsters (MySquadMonsterPointer): houndeye, marine,
/// vortigaunt, alien grunt, controller.
pub const fn squad_member(kind: u8) -> bool {
    matches!(kind, 6 | 8 | 9 | 10 | 11)
}

/// bits_CAP_SQUAD: the kinds whose StartMonster forms a squad (houndeye, marine, alien
/// grunt). CISlave::Spawn and CController leave it out: they only join one.
pub const fn squad_leads(kind: u8) -> bool {
    matches!(kind, 6 | 8 | 10)
}

/// SquadRecruit's test (a squad without a netname): a squad monster of the leader's class,
/// and of the leader's own kind when that class is CLASS_ALIEN_MONSTER.
pub const fn squad_recruits(leader: u8, kind: u8) -> bool {
    let class = class_of(leader);
    squad_member(kind)
        && class_of(kind) == class
        && (class != CLASS_ALIEN_MONSTER || kind == leader)
}

/// How far monsters look (`m_flDistLook`).
pub const LOOK_DISTANCE: i32 = 2048;

/// Whether a point lies inside the view cone of an actor looking along the
/// unit vector (`fx`, `fz`) (q12): the retail test is the flat dot product of
/// the direction to the point against the facing.
#[optimize(size)]
pub fn in_view_cone(kind: u8, fx: i32, fz: i32, dx: i32, dz: i32) -> bool {
    within_cone(fov_cos_q12(kind) as i32, fx, fz, dx, dz)
}

/// Whether the offset (`dx`, `dz`) lies within `cos` (q12) of the facing: the
/// flat dot product against the facing, without a division.
#[optimize(size)]
pub fn within_cone(cos: i32, fx: i32, fz: i32, dx: i32, dz: i32) -> bool {
    if cos <= -4096 {
        return true;
    }
    // Scale the offset down to 11 bits a side so every product stays in 32 bits.
    let (mut dx, mut dz) = (dx, dz);
    while dx.abs() > 2048 || dz.abs() > 2048 {
        dx >>= 1;
        dz >>= 1;
    }
    if dx == 0 && dz == 0 {
        return true;
    }
    let len = psx_math::int32::isqrt_i32(dx * dx + dz * dz) as i32;
    // dot / (len * 4096) >= cos / 4096   <=>   dot >= cos * len
    dx * fx + dz * fz >= cos * len
}

// ---- turning ----

/// Yaw per 20 Hz tick in q12 units for each species: the retail yaw speed in
/// degrees a second, doubled by `ChangeYaw`, over 20, in 4096ths of a turn.
/// Species with no entry keep the generic quick turn. `prop_face_point` applies the
/// table only to an actor that has an enemy: idle and scripted facing stay quick,
/// because the c1a0e cascade (tests/chain-new-game) does not complete when idle
/// actors turn at their retail rate. The talking allies have no entry either.
pub const fn turn_rate_q12(kind: u8) -> u16 {
    if (kind as usize) < TURN_Q12.len() {
        TURN_Q12[kind as usize]
    } else {
        250
    }
}

const TURN_Q12: [u16; 60] = {
    let mut t = [250u16; 60];
    t[2] = 34; // headcrab: 30
    t[59] = 137; // baby crab, zombie, controller, roach: 120
    t[5] = 137;
    t[55] = 137;
    t[11] = 137;
    t[14] = 137;
    t[58] = 137;
    t[6] = 102; // houndeye, bullsquid, Gonarch: 90
    t[7] = 102;
    t[18] = 102;
    t[8] = 171; // marine: 150
    t[9] = 80; // vortigaunt: 70
    t[10] = 114; // alien grunt, ichthyosaur: 100
    t[19] = 114;
    t[16] = 68; // gargantua: 60
    t[51] = 410; // assassin: 360
    t[20] = 17; // turrets: the gun swings 30 degrees a second
    t[21] = 17;
    t[22] = 17;
    t[50] = 20; // tentacle: 18
    t
};

// ---- ears ----

/// Loudness (hearing radius in units) of the noises a fight makes.
pub const VOL_QUIET_GUN: u16 = 200;
pub const VOL_NORMAL_GUN: u16 = 600;
pub const VOL_LOUD_GUN: u16 = 1000;
pub const VOL_EXPLOSION: u16 = 1024;
pub const VOL_MONSTER_BURST: u16 = 384;

/// How loud the player's weapon is (`m_iWeaponVolume`) by weapon id: the
/// pistols/MP5 normal, the heavy guns loud, the crossbow and the hive hand
/// quiet. The crowbar's depends on what it strikes (`crowbar_volume`).
pub const fn weapon_volume(id: usize) -> u16 {
    match id {
        0 => 0,
        1 | 3 => VOL_NORMAL_GUN,
        2 | 4 | 6 | 7 => VOL_LOUD_GUN,
        5 | 9 => VOL_QUIET_GUN,
        8 => 450,
        _ => 0,
    }
}

/// What a crowbar swing struck, for `crowbar_volume`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CrowbarStrike {
    Nothing,
    /// The world, a brush, or an actor of CLASS_NONE or CLASS_MACHINE.
    Wall,
    /// A body that is dead after the hit.
    Dead,
    /// A body still alive after the hit.
    Alive,
}

/// CCrowbar::Swing's m_iWeaponVolume: a miss sets none; a body CROWBAR_BODYHIT_VOLUME (128)
/// when the hit leaves it dead, else a tenth of CROWBAR_WALLHIT_VOLUME; the world 512.
pub const fn crowbar_volume(strike: CrowbarStrike) -> u16 {
    match strike {
        CrowbarStrike::Nothing => 0,
        CrowbarStrike::Wall => 512,
        CrowbarStrike::Dead => 128,
        CrowbarStrike::Alive => 51,
    }
}

/// CCrowbar::Swing returns immediately for a dead non-machine body,
/// before changing next primary attack. A second miss also leaves the
/// timer from the first miss running. Times are in 20 Hz ticks.
#[inline]
pub const fn crowbar_wait(strike: CrowbarStrike, retry: bool) -> Option<u8> {
    match strike {
        CrowbarStrike::Nothing if !retry => Some(10),
        CrowbarStrike::Nothing | CrowbarStrike::Dead => None,
        CrowbarStrike::Wall | CrowbarStrike::Alive => Some(5),
    }
}

const SLOTS: usize = 6;

// ---- sound kinds (bits_SOUND_*), one per noise as CSoundEnt keeps them ----
pub const SND_COMBAT: u8 = 1 << 0;
pub const SND_WORLD: u8 = 1 << 1;
pub const SND_PLAYER: u8 = 1 << 2;
pub const SND_CARCASS: u8 = 1 << 3;
pub const SND_MEAT: u8 = 1 << 4;
pub const SND_DANGER: u8 = 1 << 5;
pub const SND_GARBAGE: u8 = 1 << 6;
pub const SND_ALL: u8 = 0x7f;

/// The few noises still carrying: where each came from, how far it reaches,
/// how many ticks are left and its kind.
pub struct Sounds {
    pos: [[i32; 3]; SLOTS],
    vol: [u16; SLOTS],
    ttl: [u8; SLOTS],
    kind: [u8; SLOTS],
}

impl Sounds {
    /// CBasePlayer::PostThink inserts a 0.2 s player sound above 64 u/s.
    /// FlPlayerFallDamage has already subtracted the safe speed on dry
    /// falls. Test the fractional speed before truncating the sound radius.
    pub fn landing(&mut self, pos: [i32; 3], impact_q6: u16, dry: bool) {
        let mut speed = impact_q6 as u32 * 20;
        if dry && speed > 580 * 64 {
            speed -= 580 * 64;
        }
        if speed > 64 * 64 {
            self.insert_kind(pos, (speed >> 6) as u16, 4, SND_PLAYER);
        }
    }

    pub const EMPTY: Sounds = Sounds {
        pos: [[0; 3]; SLOTS],
        vol: [0; SLOTS],
        ttl: [0; SLOTS],
        kind: [0; SLOTS],
    };

    /// CBarney::BarneyFirePistol inserts a combat sound at the actor's
    /// feet for 0.3 seconds, independently of whether the bullet hits.
    #[inline]
    pub fn guard_shot(&mut self, pos: [i32; 3]) {
        self.insert(pos, VOL_MONSTER_BURST, 6);
    }

    /// A combat noise (insert_kind with SND_COMBAT).
    #[inline]
    pub fn insert(&mut self, pos: [i32; 3], vol: u16, ticks: u8) {
        self.insert_kind(pos, vol, ticks, SND_COMBAT)
    }

    /// A noise of `kind` at `pos` that carries `vol` units for `ticks`. The
    /// quietest slot (or an expired one) takes it.
    #[optimize(size)]
    pub fn insert_kind(&mut self, pos: [i32; 3], vol: u16, ticks: u8, kind: u8) {
        if vol == 0 {
            return;
        }
        let mut slot = 0;
        let mut weakest = u32::MAX;
        for i in 0..SLOTS {
            let strength = if self.ttl[i] == 0 {
                0
            } else {
                self.vol[i] as u32 + 1
            };
            if strength < weakest {
                weakest = strength;
                slot = i;
            }
        }
        self.pos[slot] = pos;
        self.vol[slot] = vol;
        self.ttl[slot] = ticks;
        self.kind[slot] = kind;
    }

    /// One tick passes.
    #[optimize(size)]
    pub fn tick(&mut self) {
        for i in 0..SLOTS {
            if self.ttl[i] != 0 {
                self.ttl[i] -= 1;
            }
        }
    }

    /// The nearest noise whose reach covers `ear`, if any (`Listen`: heard
    /// when the distance is within the loudness).
    #[inline]
    pub fn heard(&self, ear: [i32; 3]) -> Option<[i32; 3]> {
        self.heard_by(ear, 1)
    }

    /// `heard` for an ear `sensitivity` times as keen (`HearingSensitivity`):
    /// a noise carries its loudness times the sensitivity.
    #[inline]
    pub fn heard_by(&self, ear: [i32; 3], sensitivity: i32) -> Option<[i32; 3]> {
        self.heard_with(ear, sensitivity, [0; 3], 0)
    }

    /// `heard_by` with one more noise, `first` of loudness `first_vol`,
    /// weighed before the slots: it wins a tie of distance.
    #[inline]
    pub fn heard_with(
        &self,
        ear: [i32; 3],
        sensitivity: i32,
        first: [i32; 3],
        first_vol: u16,
    ) -> Option<[i32; 3]> {
        self.best(ear, sensitivity, first, first_vol, SND_ALL)
            .map(|b| b.0)
    }

    /// The nearest noise of a kind in `mask` that reaches `ear` (`PBestSound`
    /// over the monster's `ISoundMask`), with its kind.
    #[inline]
    pub fn heard_kind(&self, ear: [i32; 3], mask: u8) -> Option<([i32; 3], u8)> {
        self.best(ear, 1, [0; 3], 0, mask).map(|b| (b.0, b.1))
    }

    /// `heard_kind` with the noise's loudness and its distance squared from `ear` (what
    /// `FLSoundVolume` takes: m_iVolume less the distance).
    #[inline]
    pub fn heard_loudness(&self, ear: [i32; 3], mask: u8) -> Option<([i32; 3], i32, i32)> {
        self.best(ear, 1, [0; 3], 0, mask).map(|b| (b.0, b.2, b.3))
    }

    #[optimize(size)]
    fn best(
        &self,
        ear: [i32; 3],
        sensitivity: i32,
        first: [i32; 3],
        first_vol: u16,
        mask: u8,
    ) -> Option<([i32; 3], u8, i32, i32)> {
        let mut best: Option<([i32; 3], i32, u8, i32)> = None;
        for i in 0..SLOTS + 1 {
            let (pos, vol, kind) = if i == 0 {
                (first, first_vol, SND_PLAYER)
            } else if self.ttl[i - 1] != 0 && self.kind[i - 1] & mask != 0 {
                (self.pos[i - 1], self.vol[i - 1], self.kind[i - 1])
            } else {
                continue;
            };
            // A slot never holds a silent noise (`insert` drops it).
            if vol == 0 {
                continue;
            }
            let r = vol as i32 * sensitivity;
            let d = [pos[0] - ear[0], pos[1] - ear[1], pos[2] - ear[2]];
            if d[0].abs() > r || d[1].abs() > r || d[2].abs() > r {
                continue;
            }
            let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if d2 <= r * r && best.map_or(true, |b| d2 < b.1) {
                best = Some((pos, d2, kind, vol as i32));
            }
        }
        best.map(|b| (b.0, b.2, b.3, b.1))
    }
}

/// Ticks a noise a trigger inserts with `CSoundEnt::InsertSound(..., 1.0)` lasts.
pub const WORLD_NOISE_TICKS: u8 = 20;

/// The player's own sound slot (`CBasePlayer::UpdatePlayerSound`): how loud
/// his movement and his last shot are, heard from where he stands. Volumes
/// are kept doubled so the retail decay of 250 a second is exact at 20 Hz
/// (12.5 a tick).
pub struct PlayerNoise {
    vol2: u16,
    weapon2: u16,
}

/// 250 units a second over 20 ticks, doubled.
const NOISE_DECAY2: u16 = 25;

impl PlayerNoise {
    pub const SILENT: PlayerNoise = PlayerNoise {
        vol2: 0,
        weapon2: 0,
    };

    /// A shot of `volume` (`m_iWeaponVolume`).
    pub fn fired(&mut self, volume: u16) {
        self.weapon2 = volume.saturating_mul(2);
    }

    /// One tick: the body makes its speed on the ground (at most 512, plus
    /// 100 while jump is held); the louder of body and gun is the target, a
    /// louder target is taken at once and a quieter one is decayed toward.
    /// The retail decay drops straight to silence once it passes below the
    /// target, and so does this.
    #[optimize(size)]
    pub fn tick(&mut self, speed_per_tick: i32, on_ground: bool, jump_held: bool) {
        let mut body = if on_ground {
            (speed_per_tick * 20).clamp(0, 512)
        } else {
            0
        };
        if jump_held {
            body += 100;
        }
        let body2 = (body * 2) as u16;
        let target2 = self.weapon2.max(body2);
        self.weapon2 = self.weapon2.saturating_sub(NOISE_DECAY2);
        if target2 > self.vol2 {
            self.vol2 = target2;
        } else if self.vol2 > target2 {
            self.vol2 -= NOISE_DECAY2.min(self.vol2);
            if self.vol2 < target2 {
                self.vol2 = 0;
            }
        }
    }

    /// The loudness now, in units of reach.
    pub fn volume(&self) -> u16 {
        self.vol2 / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_floor_gun_looks_from_its_eye_instead_of_the_body_target() {
        assert_eq!(sight_height(20, 40), 48);
        assert_eq!(sight_height(21, 40), 13);
        assert_eq!(sight_height(22, 30), 13);
    }

    #[test]
    fn marines_and_aliens_are_enemies_and_marines_ignore_each_other() {
        assert!(is_enemy(relation(8, 10))); // marine vs alien grunt
        assert_eq!(relation(8, 10), R_NM);
        assert_eq!(relation(10, 8), R_NM);
        assert!(is_enemy(relation(8, 9))); // marine vs vortigaunt
        assert!(is_enemy(relation(9, 8)));
        assert!(!is_enemy(relation(8, 8)));
        assert!(!is_enemy(relation(9, 10))); // aliens leave each other alone
        assert!(is_enemy(relation(5, 8))); // zombie vs marine
        assert!(!is_enemy(relation(5, 9))); // zombie vs vortigaunt
    }

    #[test]
    fn water_hides_a_diver_from_the_bank_until_the_eyes_surface() {
        for observer in 0..=3 {
            let visible = |target| water_visibility(observer, target);
            assert_eq!(
                [visible(0), visible(1), visible(2), visible(3)],
                if observer == 3 {
                    [false, true, true, true]
                } else {
                    [true, true, true, false]
                }
            );
        }
    }

    #[test]
    fn wounded_bullsquid_can_target_the_player_past_an_adult_headcrab() {
        for elapsed in 0..=100 {
            let left = elapsed < SQUID_CRAB_TICKS;
            assert_eq!(is_enemy(hunting_relation(7, 2, left)), elapsed == 100);
            assert!(is_enemy(hunting_relation(7, KIND_PLAYER, left)));
            assert_eq!(hunting_relation(7, 59, left), relation(7, 59));
            assert_eq!(hunting_relation(5, 2, left), relation(5, 2));
        }
    }

    #[test]
    fn bullsquids_hunt_headcrabs_and_headcrabs_fear_them() {
        for kind in 0..=u8::MAX {
            assert_eq!(squid_threat_display(kind), relation(7, kind) == R_HT);
        }
        assert_eq!(relation(7, 2), R_HT);
        assert_eq!(relation(2, 7), R_FR);
        assert!(is_enemy(relation(7, KIND_PLAYER)));
        assert!(is_enemy(relation(2, KIND_PLAYER)));
    }

    #[test]
    fn friends_and_machines() {
        assert_eq!(relation(0, KIND_PLAYER), R_AL);
        assert_eq!(relation(1, 0), R_AL);
        assert!(is_enemy(relation(1, 8))); // Barney vs a marine
        assert!(is_enemy(relation(8, 1)));
        assert!(is_enemy(relation(20, KIND_PLAYER))); // a sentry
        assert!(!is_enemy(relation(20, 8))); // machines ignore marines
        assert!(is_enemy(relation(20, 10)));
        assert_eq!(relation(14, KIND_PLAYER), R_FR); // roaches flee
        assert_eq!(relation(100, 8), R_NO);
    }

    #[test]
    fn view_cones() {
        // looking along +z (fx 0, fz 4096)
        assert!(in_view_cone(5, 0, 4096, 0, 100)); // zombie, straight ahead
        assert!(in_view_cone(5, 0, 4096, 80, 100)); // 38 degrees off
        assert!(!in_view_cone(5, 0, 4096, 100, 10)); // nearly sideways
        assert!(!in_view_cone(5, 0, 4096, 0, -100)); // behind
        assert!(in_view_cone(8, 0, 4096, 100, 30)); // marine: 0.2 sees 78 degrees
        assert!(!in_view_cone(8, 0, 4096, 100, -50));
        assert!(in_view_cone(0, 0, 4096, 100, -50)); // scientists are wide eyed
        assert!(!in_view_cone(0, 0, 4096, 0, -100)); // not straight behind
        assert!(in_view_cone(11, 0, 4096, 0, -100)); // controllers see all around
    }

    #[test]
    fn yaw_speeds_follow_the_retail_table() {
        // 120 deg/s doubled is 12 degrees a tick: 137 of 4096
        assert_eq!(turn_rate_q12(5), 137);
        assert!(turn_rate_q12(2) < turn_rate_q12(5));
        assert!(turn_rate_q12(16) < turn_rate_q12(8));
        assert_eq!(turn_rate_q12(60), 250);
    }

    #[test]
    fn a_landing_is_a_player_noise_at_the_impact_for_four_ticks() {
        let mut sounds = Sounds::EMPTY;
        let p = [-3368, -308, 799];
        sounds.landing(p, 12 * 64, true);
        for _ in 0..4 {
            assert_eq!(
                sounds.heard_kind([-3128, -308, 799], SND_PLAYER),
                Some((p, SND_PLAYER))
            );
            assert_eq!(sounds.heard_kind([-3127, -308, 799], SND_PLAYER), None);
            assert_eq!(
                sounds.heard_kind(p, SND_COMBAT | SND_WORLD | SND_DANGER),
                None
            );
            sounds.tick();
        }
        assert_eq!(sounds.heard_kind(p, SND_PLAYER), None);
    }

    #[test]
    fn landing_noise_uses_post_damage_speed_and_the_strict_hearing_threshold() {
        let heard = |speed, dry| {
            let mut sounds = Sounds::EMPTY;
            sounds.landing([0; 3], speed, dry);
            sounds
                .heard_loudness([0; 3], SND_PLAYER)
                .map(|(_, volume, _)| volume)
        };
        assert_eq!(heard(0, true), None);
        assert_eq!(heard(204, true), None); // 63.75 u/s
        assert_eq!(heard(205, true), Some(64)); // 64.0625, then truncated
        assert_eq!(heard(29 * 64, true), Some(580));
        assert_eq!(heard(29 * 64 + 1, true), None);
        assert_eq!(heard(31 * 64, true), None);
        assert_eq!(heard(31 * 64, false), Some(620));
        assert_eq!(heard(33 * 64, true), Some(80));
    }

    #[test]
    fn the_guard_alerts_nearby_listeners_for_six_ticks() {
        let mut sounds = Sounds::EMPTY;
        let pos = [1168, 728, 1968];
        sounds.guard_shot(pos);
        for _ in 0..6 {
            assert_eq!(
                sounds.heard_kind([1552, 728, 1968], SND_COMBAT),
                Some((pos, SND_COMBAT))
            );
            assert_eq!(sounds.heard_kind([1553, 728, 1968], SND_COMBAT), None);
            assert_eq!(sounds.heard_kind(pos, SND_PLAYER | SND_DANGER), None);
            sounds.tick();
        }
        assert_eq!(sounds.heard_kind(pos, SND_COMBAT), None);
    }

    #[test]
    fn a_noise_carries_exactly_its_loudness() {
        let mut s = Sounds::EMPTY;
        s.insert([1000, 0, 0], VOL_NORMAL_GUN, 4);
        assert!(s.heard([1000 + 600, 0, 0]).is_some());
        assert!(s.heard([1000 + 601, 0, 0]).is_none());
        s.tick();
        s.tick();
        s.tick();
        assert!(s.heard([1000, 0, 0]).is_some());
        s.tick();
        assert!(s.heard([1000, 0, 0]).is_none());
    }

    #[test]
    fn a_louder_noise_displaces_the_quietest() {
        let mut s = Sounds::EMPTY;
        for i in 0..SLOTS {
            s.insert([i as i32 * 5000, 0, 0], VOL_QUIET_GUN + i as u16, 10);
        }
        s.insert([-100, 0, 0], VOL_LOUD_GUN, 10);
        assert!(s.heard([-100, 0, 0]).is_some());
        // the quietest (index 0, at x = 0) is the one that went
        assert!(s.heard([0, 0, 0]) == Some([-100, 0, 0]) || s.heard([0, 0, 0]).is_none());
        assert!(s.heard([5000, 0, 0]).is_some());
    }

    #[test]
    fn a_keen_ear_hears_twice_as_far() {
        let mut s = Sounds::EMPTY;
        s.insert([0, 0, 0], VOL_NORMAL_GUN, 4);
        assert!(s.heard([1200, 0, 0]).is_none());
        assert!(s.heard_by([1200, 0, 0], 2).is_some());
        assert!(s.heard_by([1201, 0, 0], 2).is_none());
    }

    #[test]
    fn the_first_noise_wins_a_tie_and_a_nearer_slot_beats_it() {
        let mut s = Sounds::EMPTY;
        s.insert([300, 0, 0], VOL_NORMAL_GUN, 4);
        // the extra noise as near as the slot: it is the one heard
        assert_eq!(
            s.heard_with([0; 3], 2, [-300, 0, 0], 200),
            Some([-300, 0, 0])
        );
        // the slot nearer: the slot
        assert_eq!(
            s.heard_with([0; 3], 2, [-301, 0, 0], 200),
            Some([300, 0, 0])
        );
        // a silent extra noise is not heard, even where the ear is
        assert_eq!(s.heard_with([0; 3], 2, [0; 3], 0), Some([300, 0, 0]));
        let quiet = Sounds::EMPTY;
        assert_eq!(quiet.heard_with([0; 3], 2, [0; 3], 0), None);
        // beyond twice its loudness the extra noise is not heard
        assert_eq!(quiet.heard_with([0; 3], 2, [401, 0, 0], 200), None);
        assert_eq!(
            quiet.heard_with([0; 3], 2, [400, 0, 0], 200),
            Some([400, 0, 0])
        );
    }

    #[test]
    fn the_player_is_as_loud_as_he_is_fast_and_his_gun_fades() {
        let mut n = PlayerNoise::SILENT;
        n.tick(16, true, false); // 320 u/s on the ground
        assert_eq!(n.volume(), 320);
        n.tick(16, false, false); // airborne: the body is silent, decay starts
        assert_eq!(n.volume(), 307); // 320 less 12.5
        n.tick(40, true, false); // clamp
        assert_eq!(n.volume(), 512);
        let mut g = PlayerNoise::SILENT;
        g.fired(VOL_NORMAL_GUN);
        g.tick(0, true, false);
        assert_eq!(g.volume(), 600);
        for _ in 0..20 {
            g.tick(0, true, false);
        }
        // one second later the gun has faded by 250
        assert!((330..=360).contains(&g.volume()));
        let mut j = PlayerNoise::SILENT;
        j.tick(0, true, true);
        assert_eq!(j.volume(), 100);
    }

    #[test]
    fn a_listener_hears_only_the_kinds_it_listens_for() {
        let mut s = Sounds::EMPTY;
        s.insert([100, 0, 0], VOL_NORMAL_GUN, 4);
        s.insert_kind([50, 0, 0], 400, 2, SND_DANGER);
        assert_eq!(
            s.heard_kind([0; 3], SND_ALL),
            Some(([50, 0, 0], SND_DANGER))
        );
        assert_eq!(
            s.heard_kind([0; 3], SND_COMBAT | SND_WORLD),
            Some(([100, 0, 0], SND_COMBAT))
        );
        assert_eq!(s.heard_kind([0; 3], SND_CARCASS), None);
        // The untyped queries hear every kind, as before.
        assert_eq!(s.heard([0; 3]), Some([50, 0, 0]));
    }

    #[test]
    fn squads() {
        // A houndeye leads houndeyes only (CLASS_ALIEN_MONSTER keeps to its classname).
        assert!(squad_recruits(6, 6));
        assert!(!squad_recruits(6, 9));
        // Vortigaunts never lead; an alien grunt (same class) recruits them.
        assert!(!squad_leads(9));
        assert!(squad_recruits(10, 9));
        assert!(squad_recruits(10, 11));
        assert!(squad_recruits(8, 8));
        assert!(!squad_recruits(8, 9));
        assert!(!squad_member(5));
    }

    #[test]
    fn crowbar_kills_and_second_misses_preserve_both_attack_timers() {
        use CrowbarStrike::*;
        let swing = |prior, strike, retry| {
            crowbar_wait(strike, retry).map_or(prior, |wait| (wait, wait + 20))
        };
        assert_eq!(swing((0, 0), Dead, false), (0, 0));
        assert_eq!(swing((0, 16), Dead, false), (0, 16));
        assert_eq!(swing((0, 0), Nothing, false), (10, 30));
        for strike in [Dead, Nothing] {
            assert_eq!(swing((8, 28), strike, true), (8, 28));
        }
        for strike in [Alive, Wall] {
            assert_eq!(swing((0, 0), strike, false), (5, 25));
            assert_eq!(swing((8, 28), strike, true), (5, 25));
        }
    }

    #[test]
    fn weapon_volumes() {
        assert_eq!(weapon_volume(1), 600);
        assert_eq!(weapon_volume(4), 1000);
        assert_eq!(weapon_volume(5), 200);
        assert_eq!(weapon_volume(10), 0);
        assert_eq!(weapon_volume(0), 0);
        assert_eq!(crowbar_volume(CrowbarStrike::Nothing), 0);
        assert_eq!(crowbar_volume(CrowbarStrike::Wall), 512);
        assert_eq!(crowbar_volume(CrowbarStrike::Dead), 128);
        assert_eq!(crowbar_volume(CrowbarStrike::Alive), 51);
    }
}
