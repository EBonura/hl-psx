//! Combat data tables: the actor roster (health fallbacks, speed, range,
//! cadence) and the player's arsenal (ammo pools, clips, damage, cooldowns).
//!
//! Pure `const` data with no hardware, so the host runner (`hl-logic-tests`)
//! includes this very file and audits it against `skill.cfg` and the measured
//! retail behaviour (`parity.rs`). Gameplay code reads these tables directly;
//! nothing here is a copy.

pub const N_MODEL_TYPES: usize = 110;

pub const SCIENTIST_HEALTH: u8 = 20;
pub const BARNEY_HEALTH: u8 = 35;
pub const HEADCRAB_HEALTH: u8 = 16;

// `ceiling_dangle` extends the scientist pose well beyond the standing hull.
// Keep the model sphere large enough for every baked frame or the hanging
// scientist can be frustum/occlusion-culled while part of it is on-screen.
pub const SCIENTIST_RENDER_RADIUS: i32 = 138;
pub const BARNEY_RENDER_RADIUS: i32 = 77;
pub const HEADCRAB_RENDER_RADIUS: i32 = 36;
pub const ITEM_RENDER_RADIUS: i32 = 36;

pub const AI_ITEM: u8 = 0; // static pickup
pub const AI_FLEE: u8 = 1; // scientist
pub const AI_ALLY: u8 = 2; // barney
pub const AI_MELEE: u8 = 3; // approach + bite (headcrab and friends)
pub const AI_IDLE: u8 = 4; // render only (flyers/ceiling/bosses until they get real AI)
pub const AI_RANGED: u8 = 5; // approach to range, then fire (grunts, vorts, agrunt, controller)
pub const AI_TURRET: u8 = 6; // stationary: rotate to face + fire (sentry/turret/miniturret)

pub const GLOCK_RANGE: i32 = 8192; // shared hitscan reach for the ballistic weapons
                                   // CShotgun fires buckshot to 2048, a quarter of every other bullet weapon's
                                   // 8192. Without this the shotgun snipes across a hangar as well as a rifle.
pub const SHOTGUN_RANGE: i32 = 2048;
// Half-Life gives every bullet weapon a cone: FireBullets offsets the shot by
// `spread` along the view right/up axes. Our shot offsets are screen pixels
// against H_PROJ (160 px = the forward axis), so one SDK cone value converts as
// `px = 160 * value` -- the same units the shotgun's pellet rosette already
// used. Single-player branches only (the MP5 and shotgun widen in deathmatch).
pub const GLOCK_SPREAD_PX: i32 = 2; // GlockFire(0.01, 0.3, autoaim) -> 1.6 px
pub const GLOCK_ALT_SPREAD_PX: i32 = 16; // GlockFire(0.1, 0.2, no autoaim)
pub const PYTHON_SPREAD_PX: i32 = 1; // VECTOR_CONE_1DEGREES -> 1.4 px
pub const MP5_SPREAD_PX: i32 = 4; // VECTOR_CONE_3DEGREES -> 4.2 px
pub const BUCKSHOT_SPREAD_PX: i32 = 14; // VECTOR_CONE_10DEGREES -> 13.9 px
                                        // Every Half-Life bullet weapon has a cone; a zero here is a gun that shoots a
                                        // laser from a standstill, which is what these constants were before they were
                                        // wired into the single-bullet path. Buckshot also carries a quarter of the
                                        // reach. Guard both so a future retune cannot silently undo it.
const _: () = assert!(GLOCK_SPREAD_PX > 0 && PYTHON_SPREAD_PX > 0 && MP5_SPREAD_PX > 0);
const _: () = assert!(GLOCK_ALT_SPREAD_PX > GLOCK_SPREAD_PX);
const _: () = assert!(SHOTGUN_RANGE < GLOCK_RANGE);

pub const AMMO_NONE: usize = 0; // melee (crowbar): no ammo
pub const AMMO_9MM: usize = 1;
pub const AMMO_357: usize = 2;
pub const AMMO_BUCK: usize = 3;
pub const AMMO_BOLT: usize = 4;
pub const AMMO_ROCKET: usize = 5;
pub const AMMO_URANIUM: usize = 6;
pub const AMMO_HORNET: usize = 7;
pub const AMMO_GREN: usize = 8;
pub const AMMO_SNARK: usize = 9;
pub const AMMO_SATCHEL: usize = 10;
pub const AMMO_TRIPMINE: usize = 11;
// M203 grenades are their own pool in HL (M203_GRENADE_MAX_CARRY, weapons.h) --
// hand grenades no longer starve the MP5 launcher.
pub const AMMO_ARGREN: usize = 12;
pub const N_AMMO: usize = 13;
pub const ARGREN_MAX_CARRY: u16 = 10; // weapons.h M203_GRENADE_MAX_CARRY

// Fire archetypes.
pub const FIRE_MELEE: u8 = 0; // short-range trace (crowbar)
pub const FIRE_SEMI: u8 = 1; // one hitscan per trigger press (glock, .357, gauss)
pub const FIRE_AUTO: u8 = 2; // hitscan while held (mp5, egon)
pub const FIRE_SPREAD: u8 = 3; // multi-pellet hitscan per press (shotgun)
pub const FIRE_PROJ: u8 = 4; // spawns a projectile (rpg, crossbow, grenade, hornet, ...)

// Projectile kinds (FIRE_PROJ weapons). Explosive kinds do area damage.
pub const PROJ_BOLT: u8 = 0;
pub const PROJ_ROCKET: u8 = 1;
pub const PROJ_GRENADE: u8 = 2;
pub const PROJ_HORNET: u8 = 3;
pub const PROJ_SNARK: u8 = 4;
pub const PROJ_SATCHEL: u8 = 5;
pub const PROJ_SPIT: u8 = 6; // bullsquid acid spit (enemy projectile)
pub const PROJ_TRIPMINE: u8 = 7;
pub const PROJ_M203: u8 = 8;
pub const PROJ_HORNET_FAST: u8 = 9;
pub const PROJ_BOLT_WATER: u8 = 10;
pub const PROJ_BMORTAR: u8 = 11; // Gonarch's acid mortar (enemy projectile)
pub const PROJ_CBALL: u8 = 12; // the controller's energy ball (enemy projectile)
pub const PROJ_HEADBALL: u8 = 13; // the controller's head ball (enemy projectile)
pub const GRENADE_FUSE_TICKS: u32 = 60; // CHandGrenade: three-second fuse at 20 Hz

pub struct WeaponDef {
    pub ammo: usize,      // AMMO_*
    pub clip: u16,        // magazine size (0 = fires straight from the reserve)
    pub reserve_max: u16, // carry cap for this ammo type
    pub damage: u8,       // per hit / per pellet
    pub range: i16,       // hitscan reach
    pub pellets: u8,      // hitscan traces per press (shotgun > 1)
    pub spread: i16,      // per-pellet aim jitter (aim-cone pixels)
    pub cooldown: u8,     // ticks between shots
    pub reload: u8,       // reload ticks (0 = no magazine reload)
    pub fire: u8,         // FIRE_*
    pub proj: u8,         // PROJ_* (FIRE_PROJ only)
    pub wm: u8,           // viewmodel index: geom chunk 1000+wm, tex 2000+wm
}

/// egon.cpp Fire: the beam reaches 2048 units (the Tau Cannon's reaches 8192).
pub const EGON_RANGE: i32 = 2048;

pub const W_CROWBAR: usize = 0;
pub const W_GLOCK: usize = 1;
pub const W_357: usize = 2;
pub const W_MP5: usize = 3;
pub const W_SHOTGUN: usize = 4;
pub const W_CROSSBOW: usize = 5;
pub const W_RPG: usize = 6;
pub const W_GAUSS: usize = 7;
pub const W_EGON: usize = 8;
pub const W_HORNET: usize = 9;
pub const W_GRENADE: usize = 10;
#[allow(dead_code)] // completes the slot table; no code names this slot
pub const W_SNARK: usize = 11;
pub const W_TRIPMINE: usize = 12;
pub const W_SATCHEL: usize = 13;
pub const N_WEAPONS: usize = 14;

impl WeaponDef {
    /// One pull of the shotgun trigger runs FireBulletsPlayer once. Both
    /// barrels share the same damage accumulation and single muzzle report.
    #[inline(always)]
    pub fn pellet_count(&self, secondary: bool) -> u8 {
        if secondary && self.fire == FIRE_SPREAD {
            self.pellets * 2
        } else {
            self.pellets
        }
    }
}

pub const SHOTGUN_RELOAD_START_TAG: u8 = 0x80;
pub const SHOTGUN_RELOAD_INSERT_TAG: u8 = 0x40;
pub const SHOTGUN_RELOAD_COUNT_MASK: u8 = 0x3f;
// DefaultDeploy restarts the idle clock at one second. WeaponIdle uses
// a strict comparison, so the first eligible idle is the 21st tick.
pub const SHOTGUN_DEPLOY_IDLE: u8 = 21;

#[inline(always)]
pub fn shotgun_redeploy(reload: u8) -> u8 {
    if reload == 0 {
        0
    } else {
        (reload & !SHOTGUN_RELOAD_COUNT_MASK) | SHOTGUN_DEPLOY_IDLE
    }
}

#[cfg(test)]
#[test]
fn shotgun_redeployment_preserves_the_insert_phase_and_restarts_idle() {
    assert_eq!(shotgun_redeploy(0), 0);
    for phase in [SHOTGUN_RELOAD_START_TAG, SHOTGUN_RELOAD_INSERT_TAG] {
        for left in 1..=21 {
            assert_eq!(shotgun_redeploy(phase | left), phase | 21);
        }
    }
}

/// CShotgun::ItemPostFrame runs only on the active weapon after deploy.
/// Hold an overdue pump at one tick while holstered. The caller advances
/// the draw clock later in this same tick, so one remaining is ready.
#[inline(always)]
pub fn shotgun_pump_left(left: u8, active: usize, draw: u8) -> u8 {
    if left == 1 && (active != W_SHOTGUN || draw > 1) {
        1
    } else {
        left.saturating_sub(1)
    }
}

#[cfg(test)]
#[test]
fn shotgun_pump_waits_for_redeployment_and_only_plays_once() {
    for delay in [10, 19] {
        let mut left = delay;
        for _ in 0..40 {
            left = shotgun_pump_left(left, W_MP5, 0);
            assert_ne!(left, 0);
        }
        for draw in (2..=10).rev() {
            left = shotgun_pump_left(left, W_SHOTGUN, draw);
            assert_eq!(left, 1);
        }
        assert_eq!(shotgun_pump_left(left, W_SHOTGUN, 1), 0);
        assert_eq!(shotgun_pump_left(0, W_SHOTGUN, 0), 0);
    }
}

#[cfg(test)]
#[test]
fn shotgun_double_fire_is_one_twelve_pellet_volley() {
    let gun = &WEAPON_DEFS[W_SHOTGUN];
    assert_eq!(gun.pellet_count(false), 6);
    assert_eq!(gun.pellet_count(true), 12);
    assert_eq!(WEAPON_DEFS[W_GLOCK].pellet_count(true), 1);
    assert_eq!(gun.range, 2048);
}

#[derive(Clone, Copy)]
pub struct ModelDef {
    pub health: u8,
    pub target_h: i32,
    pub radius: i32,
    pub ai: u8,
    pub speed: u8,        // move speed (world units/tick); 0 = stationary
    pub atk_range: u16,   // attack engage distance (world units)
    pub atk_damage: u8,   // HP per hit
    pub atk_cooldown: u8, // ticks between attacks (20 Hz)
    /// Behaviour archetype (`ARCH_*`, bits 0-5) and how it moves (`MOVE_*`,
    /// bits 6-7): the one table the monster dispatch and the movers read, so
    /// a type no row names stands idle rather than borrowing a species' code.
    /// It sits in the struct's padding (16 bytes either way).
    pub arch: u8,
}
const _: () = assert!(core::mem::size_of::<ModelDef>() == 16);

impl ModelDef {
    pub const fn arch(self, arch: u8) -> Self {
        Self { arch, ..self }
    }
    pub const fn archetype(self) -> u8 {
        self.arch & ARCH_MASK
    }
    pub const fn mobility(self) -> u8 {
        self.arch & MOVE_MASK
    }
}

// Behaviour archetypes: which think a monster runs. The future schedule
// engine replaces these one by one; until then each names one routine.
pub const ARCH_MASK: u8 = 0x3f;
/// No think of its own: stands (idle_think).
pub const ARCH_NONE: u8 = 0;
/// Close in and bite or swipe once in reach; headcrabs leap (tick_headcrab).
pub const ARCH_BITER: u8 = 1;
pub const ARCH_ZOMBIE: u8 = 2;
pub const ARCH_HOUND: u8 = 3;
pub const ARCH_SQUID: u8 = 4;
pub const ARCH_GRUNT: u8 = 5;
pub const ARCH_SLAVE: u8 = 6;
/// Keep range and fire (tick_shooter): alien grunt, controller, assassin.
pub const ARCH_SHOOTER: u8 = 7;
pub const ARCH_GARG: u8 = 8;
// How it moves (CFlyingMonster flies and swims with one mover).
pub const MOVE_MASK: u8 = 0xc0;
pub const MOVE_WALK: u8 = 0;
pub const MOVE_FLY: u8 = 0x40;
/// Flies, but only through water (FL_SWIM).
pub const MOVE_SWIM: u8 = 0x80;
pub const fn mdef(health: u8, target_h: i32, radius: i32, ai: u8) -> ModelDef {
    ModelDef {
        health,
        target_h,
        radius,
        ai,
        speed: 0,
        atk_range: 0,
        atk_damage: 0,
        atk_cooldown: 0,
        arch: ARCH_NONE,
    }
}
pub const fn mdef_atk(
    health: u8,
    target_h: i32,
    radius: i32,
    ai: u8,
    speed: u8,
    atk_range: u16,
    atk_damage: u8,
    atk_cooldown: u8,
) -> ModelDef {
    ModelDef {
        health,
        target_h,
        radius,
        ai,
        speed,
        atk_range,
        atk_damage,
        atk_cooldown,
        arch: ARCH_NONE,
    }
}
// Combat params (speed/range/damage/cooldown) for AI_RANGED + AI_TURRET come from
// the per-enemy MDL/Half-Life survey; melee/idle/passive types ignore them.
pub const MODEL_DEFS: [ModelDef; N_MODEL_TYPES] = [
    mdef(SCIENTIST_HEALTH, 40, SCIENTIST_RENDER_RADIUS, AI_FLEE), // 0 scientist
    mdef(BARNEY_HEALTH, 40, BARNEY_RENDER_RADIUS, AI_ALLY),       // 1 barney
    mdef(HEADCRAB_HEALTH, 12, HEADCRAB_RENDER_RADIUS, AI_MELEE).arch(ARCH_BITER), // 2 headcrab
    mdef(0, 16, 70, AI_ITEM),                                     // 3 item_suit
    mdef(0, 16, ITEM_RENDER_RADIUS, AI_ITEM),                     // 4 item_battery
    // zombie.mdl walk: 194.3717 units over 59 frame intervals at 22 fps =
    // 72.48 units/s (Half-Life's GetSequenceInfo/MoveExecute path).  The
    // integer 20 Hz mover rounds that to 4 units/tick, not the old 2: the old
    // value left c1a1's monstermaker zombie in Gordon's path instead of
    // reaching the scripted Barney fight.
    mdef_atk(50, 40, 94, AI_MELEE, 4, 0, 0, 0).arch(ARCH_ZOMBIE), // 5 zombie (slow shambler)
    mdef_atk(20, 20, 70, AI_RANGED, 7, 300, 15, 45).arch(ARCH_HOUND), // 6 houndeye (skitter in, sonic blast)
    mdef_atk(40, 32, 91, AI_RANGED, 6, 600, 15, 55).arch(ARCH_SQUID), // 7 bullsquid (acid spit at range)
    mdef_atk(50, 40, 90, AI_RANGED, 16, 1000, 5, 8).arch(ARCH_GRUNT), // 8 hgrunt (mp5 bursts)
    mdef_atk(30, 40, 90, AI_RANGED, 15, 800, 10, 24).arch(ARCH_SLAVE), // 9 alien_slave (zap)
    mdef_atk(60, 48, 100, AI_RANGED, 16, 1024, 8, 4).arch(ARCH_SHOOTER), // 10 alien_grunt (hornet volleys inside 1024 units)
    mdef_atk(60, 40, 100, AI_RANGED, 16, 2048, 3, 14).arch(ARCH_SHOOTER | MOVE_FLY), // 11 alien_controller (energy balls out to 2048)
    mdef(25, -16, 170, AI_IDLE), // 12 barnacle (retail spawns it with 25; hangs below its origin)
    mdef(16, 8, 40, AI_IDLE),    // 13 leech (swimmer; species::tick_leech)
    mdef(1, 4, 30, AI_IDLE),     // 14 cockroach (passive; any hit kills it)
    mdef(100, 48, 90, AI_IDLE),  // 15 gman (passive)
    // CGargantua: the melee roster wakes it; garg::tick runs its schedules.
    mdef_atk(200, 90, 360, AI_MELEE, 10, 0, 0, 0).arch(ARCH_GARG), // 16 gargantua
    mdef(200, 90, 1748, AI_IDLE), // 17 nihilanth (boss: render only)
    mdef(150, 70, 200, AI_IDLE),  // 18 bigmomma (boss: render only)
    mdef_atk(40, 20, 223, AI_MELEE, 6, 0, 0, 0).arch(ARCH_BITER | MOVE_SWIM), // 19 ichthyosaur
    // Turrets: TURRET_RANGE 1200 and one bullet per 0.1 s think (a cooldown of 2
    // ticks); the gun swings and aims in tick_shooter (turret_aim.rs).
    mdef_atk(40, 40, 80, AI_TURRET, 0, 1200, 7, 2), // 20 sentry
    mdef_atk(50, 40, 80, AI_TURRET, 0, 1200, 8, 2), // 21 turret
    mdef_atk(30, 30, 60, AI_TURRET, 0, 1200, 5, 2), // 22 miniturret
    mdef(80, 60, 410, AI_IDLE),                     // 23 apache (flyer: render only)
    mdef(10, 20, 60, AI_IDLE),                      // 24 flyer_flock (passive)
    mdef(50, 25, SCIENTIST_RENDER_RADIUS, AI_IDLE), // 25 sitting scientist (50, unlike the standing 20)
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 26 weapon_crowbar
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 27 weapon_9mmhandgun
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 28 weapon_357
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 29 weapon_9mmAR
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 30 weapon_shotgun
    mdef(0, 12, 56, AI_ITEM),                       // 31 weapon_crossbow
    mdef(0, 12, 45, AI_ITEM),                       // 32 weapon_rpg
    mdef(0, 12, 51, AI_ITEM),                       // 33 weapon_gauss
    mdef(0, 12, 40, AI_ITEM),                       // 34 weapon_egon
    mdef(0, 12, 45, AI_ITEM),                       // 35 weapon_hornetgun
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 36 weapon_handgrenade
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 37 weapon_snark
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 38 weapon_tripmine
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 39 weapon_satchel
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 40 ammo_9mmclip
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 41 ammo_9mmAR
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 42 ammo_buckshot
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 43 ammo_357
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 44 ammo_crossbow
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 45 ammo_rpgclip
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 46 ammo_gaussclip
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 47 ammo_ARgrenades
    mdef(0, 12, ITEM_RENDER_RADIUS, AI_ITEM),       // 48 item_healthkit
    mdef(0, 12, 38, AI_ITEM),                       // 49 item_longjump
    mdef(75, 90, 912, AI_IDLE), // 50 tentacle (Blast Pit; killtargeted by the rocket)
    mdef_atk(30, 40, 90, AI_RANGED, 16, 900, 6, 10).arch(ARCH_SHOOTER), // 51 human assassin (silenced 9mm)
    // Script-only monster_generic. Health must stay nonzero so its exact
    // targetname can be possessed by c0a0d's goingdown sequence.
    mdef(8, 48, 1242, AI_IDLE), // 52 construction loader (rampwalk translates ~1,241 units)
    mdef(8, 48, 1930, AI_IDLE), // 53 forklift (path clips translate ~1,929 units)
    // Standing scientist behavior with sitidle/sitstand added in a dedicated
    // stream. Keeping those long poses out of type 0 preserves c4a3's peak RAM.
    mdef(SCIENTIST_HEALTH, 40, SCIENTIST_RENDER_RADIUS, AI_FLEE), // 54 scripted sitter
    mdef_atk(50, 40, 94, AI_MELEE, 4, 0, 0, 0).arch(ARCH_ZOMBIE), // 55 c1a1b vent-script zombies
    mdef(8, 40, 96, AI_IDLE),                                     // 56 Hazard Course Holo
    // Types 57-74 place models the campaign authors but that had no cooked
    // stream at all until the shared map/model arena freed the budget.
    // Health/radius follow the SDK spawns; the scenery props are idle puppets.
    mdef(1, 8, 40, AI_IDLE), // 57 tripmine (laser mine: render only)
    mdef_atk(2, 8, 40, AI_MELEE, 8, 0, 0, 0).arch(ARCH_BITER), // 58 snark (fast skittering biter)
    mdef_atk(10, 12, 40, AI_MELEE, 6, 0, 0, 0).arch(ARCH_BITER), // 59 baby headcrab (Gonarch's brood)
    mdef(8, 8, 40, AI_IDLE),                                     // 60 rat (scenery critter)
    mdef(255, 200, 800, AI_IDLE),                                // 61 osprey (flyer: render only)
    mdef(8, 8, 40, AI_IDLE),                                     // 62 gib legbone
    mdef(8, 8, 40, AI_IDLE),                                     // 63 gib pelvis
    mdef(8, 16, 60, AI_IDLE),                                    // 64 gib ribcage
    mdef(8, 8, 40, AI_IDLE),                                     // 65 gib riblet
    mdef(8, 16, 60, AI_IDLE),                                    // 66 zombie gibs
    mdef(8, 32, 70, AI_IDLE),                                    // 67 file cabinet
    mdef(8, 16, 50, AI_IDLE),                                    // 68 Xen hair
    mdef(8, 24, 70, AI_IDLE),                                    // 69 Xen fungus
    mdef(8, 12, 40, AI_IDLE),                                    // 70 Xen fungus (small)
    mdef(8, 40, 96, AI_IDLE),                                    // 71 Xen fungus (large)
    mdef(8, 16, 50, AI_IDLE),                                    // 72 pipe bubbles
    mdef(8, 24, 60, AI_IDLE),                                    // 73 Xen plant light
    mdef(8, 60, 140, AI_IDLE),                                   // 74 Xen tree
    mdef(0, 8, 16, AI_ITEM),                                     // 75 dispenser can
    mdef(0, 16, ITEM_RENDER_RADIUS, AI_ITEM),                    // 76 authored ammunition box
    // c1a4i's rocket engine (the `rengine` cycler the engine test fires): one 172-unit pose.
    mdef(8, 86, 200, AI_IDLE), // 77 rocket engine
    // Gib models (hl_format::gib_model): dormant, drawn only as flying pieces.
    mdef(0, 8, 24, AI_IDLE), // 78 metal plate gibs
    mdef(0, 8, 24, AI_IDLE), // 79 glass gibs
    mdef(0, 8, 24, AI_IDLE), // 80 computer gibs
    mdef(0, 8, 24, AI_IDLE), // 81 wood gibs
    mdef(0, 8, 24, AI_IDLE), // 82 concrete gibs
    mdef(0, 8, 24, AI_IDLE), // 83 flesh gibs
    mdef(0, 8, 24, AI_IDLE), // 84 cinder block gibs
    mdef(0, 8, 24, AI_IDLE), // 85 ceiling tile gibs
    mdef(0, 8, 24, AI_IDLE), // 86 rock gibs
    mdef(0, 8, 24, AI_IDLE), // 87 human gibs
    mdef(0, 8, 24, AI_IDLE), // 88 alien gibs
    mdef(0, 8, 24, AI_IDLE), // 89 military crate gibs
    mdef(0, 8, 24, AI_IDLE), // 90 tech crate gibs
    mdef(0, 8, 24, AI_IDLE), // 91 vent gibs
    mdef(0, 8, 24, AI_IDLE), // 92 dark metal plate gibs
    mdef(0, 8, 24, AI_IDLE), // 93 office gibs
    mdef(0, 8, 24, AI_IDLE), // 94 exploding barrel gibs
    mdef(0, 8, 24, AI_IDLE), // 95 medical crate gibs
    mdef(0, 8, 24, AI_IDLE), // 96 book gibs
    mdef(0, 8, 24, AI_IDLE), // 97 cactus gibs
    mdef(0, 8, 24, AI_IDLE), // 98 metal gibs
    mdef(0, 8, 24, AI_IDLE), // 99 garbage gibs
    mdef(0, 8, 24, AI_IDLE), // 100 web gibs
    mdef(0, 8, 24, AI_IDLE), // 101 catwalk gibs
    mdef(0, 8, 24, AI_IDLE), // 102 concrete block gibs
    mdef(0, 8, 24, AI_IDLE), // 103 wet floor sign gibs
    mdef(0, 8, 24, AI_IDLE), // 104 green metal plate gibs
    mdef(0, 8, 24, AI_IDLE), // 105 machine gibs
    mdef(0, 8, 24, AI_IDLE), // 106 bone gibs
    mdef(0, 8, 24, AI_IDLE), // 107 bleached bone gibs
    // Cyclers (CCycler): a model looping its first sequence, render only.
    mdef(8, 64, 400, AI_IDLE), // 108 parked Apache (c0a0b)
    mdef(8, 24, 80, AI_IDLE),  // 109 Xen protozoa (c1a0e)
];

// (ammo pool, rounds) per ammo pickup type 40..=47.
pub const AMMO_PICKUPS: [(usize, u16); 8] = [
    (AMMO_9MM, 17),
    (AMMO_9MM, 50),
    (AMMO_BUCK, 12),
    (AMMO_357, 6),
    (AMMO_BOLT, 5),
    (AMMO_ROCKET, 1),
    (AMMO_URANIUM, 20),
    (AMMO_ARGREN, 2),
];

/// The total rounds a weapon pickup grants. A fresh pickup loads its clip from
/// this (the rest goes to the pool); a duplicate adds it to the pool. Clipless
/// weapons arrive usable (grenade 5, snark 5, satchel 1, tripmine 1, hivehand 8,
/// gauss and egon 20).
pub const WEAPON_DEFAULT_GIVE: [u16; N_WEAPONS] = [0, 17, 6, 25, 12, 5, 1, 20, 20, 8, 5, 5, 1, 1];

pub const fn wdef(
    ammo: usize,
    clip: u16,
    reserve_max: u16,
    damage: u8,
    range: i32,
    pellets: u8,
    spread: i32,
    cooldown: u8,
    reload: u8,
    fire: u8,
    proj: u8,
    wm: u8,
) -> WeaponDef {
    // The guest reads signed halfwords. Refuse a lossy weapon definition
    // when this table is evaluated, before building the game.
    assert!(range as i16 as i32 == range && spread as i16 as i32 == spread);
    WeaponDef {
        ammo,
        clip,
        reserve_max,
        damage,
        range: range as i16,
        pellets,
        spread: spread as i16,
        cooldown,
        reload,
        fire,
        proj,
        wm,
    }
}

// Retail HL1 values (cooldown/reload in 20 Hz sim ticks). Weapon-specific
// primary/secondary state machines live below; this table holds their shared
// ammo, damage, cadence, and viewmodel data.
pub static WEAPON_DEFS: [WeaponDef; N_WEAPONS] = [
    // crowbar.cpp Swing: a 32 unit line, then a 32 wide hull sweep: about 48 from the eye.
    wdef(AMMO_NONE, 0, 0, 10, 48, 1, 0, 7, 0, FIRE_MELEE, 0, 4),
    wdef(
        AMMO_9MM,
        17,
        250,
        8,
        GLOCK_RANGE,
        1,
        GLOCK_SPREAD_PX,
        6,
        30,
        FIRE_SEMI,
        0,
        0,
    ),
    wdef(
        AMMO_357,
        6,
        36,
        40,
        GLOCK_RANGE,
        1,
        PYTHON_SPREAD_PX,
        15,
        40,
        FIRE_SEMI,
        0,
        1,
    ),
    wdef(
        AMMO_9MM,
        50,
        250,
        5,
        GLOCK_RANGE,
        1,
        MP5_SPREAD_PX,
        2,
        30,
        FIRE_AUTO,
        0,
        2,
    ),
    wdef(
        AMMO_BUCK,
        8,
        125,
        5,
        SHOTGUN_RANGE,
        6,
        BUCKSHOT_SPREAD_PX,
        15,
        24,
        FIRE_SPREAD,
        0,
        12,
    ),
    wdef(
        AMMO_BOLT,
        5,
        50,
        50,
        GLOCK_RANGE,
        1,
        0,
        15,
        90,
        FIRE_PROJ,
        PROJ_BOLT,
        3,
    ),
    wdef(
        AMMO_ROCKET,
        1,
        5,
        100,
        0,
        1,
        0,
        30,
        40,
        FIRE_PROJ,
        PROJ_ROCKET,
        9,
    ),
    wdef(
        AMMO_URANIUM,
        0,
        100,
        20,
        GLOCK_RANGE,
        1,
        0,
        4,
        0,
        FIRE_SEMI,
        0,
        6,
    ),
    wdef(
        AMMO_URANIUM,
        0,
        100,
        14,
        EGON_RANGE,
        1,
        0,
        2,
        0,
        FIRE_AUTO,
        0,
        5,
    ),
    wdef(
        AMMO_HORNET,
        0,
        8,
        7, // gamerules.cpp plrDmgHornet
        0,
        1,
        0,
        5,
        0,
        FIRE_PROJ,
        PROJ_HORNET,
        8,
    ),
    wdef(
        AMMO_GREN,
        0,
        10,
        100,
        0,
        1,
        0,
        10,
        0,
        FIRE_PROJ,
        PROJ_GRENADE,
        7,
    ),
    wdef(
        AMMO_SNARK, 0, 15, 10, 0, 1, 0, 6, 0, FIRE_PROJ, PROJ_SNARK, 13,
    ),
    wdef(
        AMMO_TRIPMINE,
        0,
        5,
        100,
        0,
        1,
        0,
        6,
        0,
        FIRE_PROJ,
        PROJ_TRIPMINE,
        14,
    ),
    wdef(
        AMMO_SATCHEL,
        0,
        5,
        150,
        0,
        1,
        0,
        20,
        0,
        FIRE_PROJ,
        PROJ_SATCHEL,
        10,
    ),
];

// Secondary-fire cooldowns in ticks (the primary's live in WEAPON_DEFS).
pub const GLOCK_ALT_COOLDOWN: u8 = 4;
pub const M203_COOLDOWN: u8 = 20;
/// Blast radius of an explosion of `dmg`: the retail game spreads every
/// explosion over two and a half units per point of damage (measured: the
/// tripmine, 150 damage, reaches 375 units and falls off linearly).
pub const fn blast_radius(dmg: u8) -> i32 {
    dmg as i32 * 5 / 2
}
/// What a zombie keeps of a hit that is exactly a bullet (the gauss, the hive
/// hand's hornets: 20 -> 6, 5 -> 2 under the Xash3D reference): 30 percent,
/// rounded up from a half. Ordinary gun fire and bolts take full damage.
pub const fn zombie_exact_bullet(dmg: u8) -> u8 {
    ((dmg as u16 * 3 + 9) / 10) as u8
}
/// The MP5 grenade's impact damage (`sk_plr_9mmAR_grenade`).
pub const M203_DAMAGE: u8 = 100;
pub const SHOTGUN_ALT_COOLDOWN: u8 = 30;
pub const HORNET_ALT_COOLDOWN: u8 = 2;

/// How long the actor that has just cried out in pain stays quiet, in ticks, `roll`
/// being any draw. A scientist or a guard keeps his own timer of 0.5 to 0.75 s; no
/// other monster has one, so only the rest of this tick is closed to it (the hits
/// of one shot are one hit to the original).
pub const fn pain_wait(talker: bool, roll: u32) -> u8 {
    if talker {
        10 + (roll % 6) as u8
    } else {
        1
    }
}

/// Each living talker has its own m_painTime. A scientist's DeathSound
/// calls PainSound again, but a guard's death cry is independent.
pub const fn pain_open(left: u8, dying: bool, scientist: bool) -> bool {
    left == 0 || (dying && !scientist)
}

pub fn tick_pain(clocks: &mut [u8]) {
    for left in clocks {
        *left = left.saturating_sub(1);
    }
}

#[cfg(test)]
mod pain_gate_tests {
    use super::{pain_open, pain_wait, tick_pain};

    #[test]
    fn a_talker_waits_half_to_three_quarters_of_a_second_and_nobody_else_waits() {
        for roll in 0..64 {
            assert!((10..=15).contains(&pain_wait(true, roll)), "{roll}");
            assert_eq!(pain_wait(false, roll), 1);
        }
        assert!((0..6).any(|roll| pain_wait(true, roll) == 10));
        assert!((0..6).any(|roll| pain_wait(true, roll) == 15));
    }

    #[test]
    fn alternating_victims_do_not_reopen_each_others_pain_gates() {
        let mut clocks = [0; 3];
        clocks[0] = pain_wait(true, 5);
        tick_pain(&mut clocks);
        assert!(pain_open(clocks[1], false, false));
        clocks[1] = pain_wait(true, 0);
        clocks[2] = pain_wait(false, 1);
        tick_pain(&mut clocks);
        assert_eq!(clocks, [13, 9, 0]);
        assert!(!pain_open(clocks[0], false, true));
        assert!(!pain_open(clocks[1], false, false));
        assert!(pain_open(clocks[2], false, false));
        for _ in 0..9 {
            tick_pain(&mut clocks);
        }
        assert_eq!(clocks, [4, 0, 0]);
        assert!(pain_open(clocks[1], false, false));
    }

    #[test]
    fn scientist_death_reuses_pain_but_barney_has_a_distinct_death_sound() {
        assert!(!pain_open(1, true, true));
        assert!(pain_open(0, true, true));
        assert!(pain_open(15, true, false));
    }
}

pub const VM_ANIM_IDLE: u8 = 0;
pub const VM_ANIM_FIRE: u8 = 1;
pub const VM_ANIM_ALT: u8 = 2;
pub const VM_ANIM_RELOAD: u8 = 3;
pub const VM_ANIM_DRAW: u8 = 4;
pub const VM_ANIM_RELOAD_PUMP: u8 = 5;
pub const VM_ANIM_RELOAD_START: u8 = 6;
pub const VM_ANIM_CHARGE_LOOP: u8 = 7;
pub const VM_ANIM_CHARGED_FIRE: u8 = 8;
// The per-weapon variants the original picks by state (CGlock, CCrowbar,
// CHandGrenade); every other weapon maps them to its base clip.
/// GLOCK_SHOOT_EMPTY: the shot that empties the clip leaves the slide back.
pub const VM_ANIM_FIRE_EMPTY: u8 = 9;
/// GLOCK_RELOAD_NOT_EMPTY: a reload with a round still chambered.
pub const VM_ANIM_RELOAD_PART: u8 = 10;
/// Glock and shotgun idle selections, played once by WeaponIdle.
pub const VM_ANIM_IDLE_A: u8 = 11;
pub const VM_ANIM_IDLE_B: u8 = 12;
pub const VM_ANIM_IDLE_C: u8 = 13;
/// The second and third primary clip: crowbar misses 2 and 3 (EV_Crowbar),
/// grenade throws 2 and 3 (medium, hard).
pub const VM_ANIM_FIRE2: u8 = 14;
pub const VM_ANIM_FIRE3: u8 = 15;
/// The crowbar's two hit clips (CCrowbar::Swing: attack2hit, attack3hit).
pub const VM_ANIM_ALT2: u8 = 16;
pub const VM_ANIM_ALT3: u8 = 17;
pub const VM_ANIM_LAST: u8 = VM_ANIM_ALT3;

/// CShotgun::WeaponIdle rolls 80% deep, 15% small and 5% idle4.
/// The cooked model's three idle slots are sm_idle, idle4, deepidle.
#[inline(always)]
pub const fn shotgun_idle_pick(roll: u32) -> u8 {
    if roll < 16 {
        VM_ANIM_IDLE_C
    } else if roll < 19 {
        VM_ANIM_IDLE_A
    } else {
        VM_ANIM_IDLE_B
    }
}

/// GoldSrc sets m_flTimeWeaponIdle when an attack or deploy starts,
/// independent of the model's duration. CShotgun uses a strict '<'
/// deadline, so a five-second wait transitions on tick 101 at 20 Hz.
#[inline(always)]
pub const fn shotgun_idle_ticks(kind: u8, loaded: bool, duration: u32) -> u32 {
    match kind {
        VM_ANIM_DRAW => 21,
        VM_ANIM_RELOAD_PUMP => 31,
        VM_ANIM_FIRE if loaded => 101,
        VM_ANIM_ALT if loaded => 121,
        VM_ANIM_IDLE_C => 101,
        _ => duration,
    }
}

#[test]
fn shotgun_idle_waits_after_shots_without_delaying_an_empty_reload() {
    assert_eq!(shotgun_idle_ticks(VM_ANIM_FIRE, true, 20), 101);
    assert_eq!(shotgun_idle_ticks(VM_ANIM_ALT, true, 32), 121);
    for tag in [
        VM_ANIM_FIRE,
        VM_ANIM_ALT,
        VM_ANIM_RELOAD_START,
        VM_ANIM_RELOAD,
    ] {
        assert_eq!(shotgun_idle_ticks(tag, false, 12), 12);
    }
    assert_eq!(shotgun_idle_ticks(VM_ANIM_DRAW, true, 10), 21);
    assert_eq!(shotgun_idle_ticks(VM_ANIM_RELOAD_PUMP, true, 16), 31);
    assert_eq!(shotgun_idle_ticks(VM_ANIM_IDLE_C, false, 100), 101);
}

/// CGlock::WeaponIdle times each pose at 16 fps. DefaultDeploy starts
/// a one-second timer, GlockFire and Reload start a 10–15 second timer.
#[inline(always)]
pub const fn glock_idle_ticks(kind: u8, pause: u32) -> u32 {
    match kind {
        VM_ANIM_DRAW => 20,
        VM_ANIM_IDLE_A => 75,
        VM_ANIM_IDLE_B => 50,
        VM_ANIM_IDLE_C => 62,
        _ => pause,
    }
}

#[test]
fn glock_idle_clock_includes_the_cooldown_and_draw() {
    assert_eq!(glock_idle_ticks(VM_ANIM_DRAW, 250), 20);
    for tag in [
        VM_ANIM_FIRE,
        VM_ANIM_ALT,
        VM_ANIM_RELOAD,
        VM_ANIM_RELOAD_PART,
    ] {
        assert_eq!(glock_idle_ticks(tag, 230), 230);
    }
    for (i, frames) in [60u32, 40, 49].into_iter().enumerate() {
        assert_eq!(
            glock_idle_ticks(VM_ANIM_IDLE_A + i as u8, 250),
            (frames * 20).div_ceil(16)
        );
    }
}

#[test]
fn shotgun_idle_keeps_all_three_roles_and_weights() {
    let mut counts = [0; 3];
    for roll in 0..20 {
        counts[(shotgun_idle_pick(roll) - VM_ANIM_IDLE_A) as usize] += 1;
    }
    assert_eq!(counts, [3, 1, 16]);
}

/// CHandGrenade draws a fresh grenade after a throw. Its draw and
/// post-throw draw share the same clip but have different idle delays.
pub const GRENADE_REDRAW: u8 = VM_ANIM_RELOAD;

#[inline(always)]
pub const fn grenade_idle_pick(previous: u8, roll: u32) -> u8 {
    if matches!(previous, VM_ANIM_FIRE | VM_ANIM_FIRE2 | VM_ANIM_FIRE3) {
        GRENADE_REDRAW
    } else if roll < 15 {
        VM_ANIM_IDLE_A
    } else {
        VM_ANIM_IDLE_B
    }
}

#[inline(always)]
pub const fn grenade_idle_ticks(kind: u8, pause: u32) -> u32 {
    match kind {
        VM_ANIM_DRAW => 20,
        GRENADE_REDRAW | VM_ANIM_IDLE_A => pause,
        VM_ANIM_IDLE_B => 50,
        // WeaponIdle interrupts any throw after half a second.
        _ => 10,
    }
}

#[test]
fn grenade_idle_draws_a_replacement_then_uses_the_original_fidget_weight() {
    for throw in [VM_ANIM_FIRE, VM_ANIM_FIRE2, VM_ANIM_FIRE3] {
        assert_eq!(grenade_idle_ticks(throw, 250), 10);
        assert_eq!(grenade_idle_pick(throw, 19), GRENADE_REDRAW);
    }
    assert_eq!(
        (0..20)
            .filter(|&r| grenade_idle_pick(VM_ANIM_IDLE_A, r) == VM_ANIM_IDLE_B)
            .count(),
        5
    );
    assert_eq!(grenade_idle_ticks(VM_ANIM_DRAW, 250), 20);
    assert_eq!(grenade_idle_ticks(GRENADE_REDRAW, 250), 250);
    assert_eq!(grenade_idle_ticks(VM_ANIM_IDLE_A, 250), 250);
    assert_eq!(grenade_idle_ticks(VM_ANIM_IDLE_B, 250), 50);
}

// Clip indices for [idle, primary, secondary/hit, reload, draw, pump,
// start-reload, charge-loop, charged-fire, fire-empty, reload-part, idle a/b/c,
// fire2, fire3, alt2, alt3], keyed by the 15-entry WEAPON_MODELS order in
// host/hl-build. Duplicate states point at one source clip instead of
// retaining duplicate vertex streams.
const VM_ANIM_CLIPS: [[u8; 18]; 15] = [
    [0, 1, 1, 2, 3, 2, 2, 1, 1, 4, 5, 0, 6, 7, 1, 1, 1, 1], // v_9mmhandgun
    [0, 1, 1, 2, 3, 2, 2, 1, 1, 1, 2, 0, 0, 0, 1, 1, 1, 1], // v_357
    [0, 1, 2, 3, 4, 3, 3, 2, 2, 1, 3, 0, 0, 0, 1, 1, 2, 2], // v_9mmar
    [0, 1, 1, 2, 3, 2, 2, 1, 1, 1, 2, 0, 0, 0, 1, 1, 1, 1], // v_crossbow
    [0, 1, 5, 0, 2, 0, 0, 5, 1, 1, 0, 0, 0, 0, 3, 4, 5, 6], // v_crowbar (misses / hits)
    [0, 1, 2, 0, 3, 0, 0, 2, 1, 1, 0, 0, 0, 0, 1, 1, 2, 2], // v_egon
    [0, 3, 1, 0, 5, 0, 0, 2, 4, 3, 0, 0, 0, 0, 3, 3, 1, 1], // v_gauss (spinup/spin/fire/fire2)
    [0, 1, 2, 3, 3, 0, 0, 2, 1, 1, 0, 0, 6, 0, 4, 5, 2, 2], // v_grenade (throws 1..3)
    [0, 1, 1, 0, 2, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1], // v_hgun
    [0, 1, 1, 2, 3, 2, 2, 1, 1, 1, 2, 0, 0, 0, 1, 1, 1, 1], // v_rpg
    [0, 1, 1, 0, 2, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1], // v_satchel
    [0, 1, 1, 0, 2, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1], // v_satchel_radio
    [0, 1, 2, 3, 6, 4, 5, 2, 2, 1, 3, 0, 7, 8, 1, 1, 2, 2], // v_shotgun
    [0, 1, 1, 0, 2, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1, 1, 1, 1], // v_squeak
    [0, 1, 2, 0, 3, 0, 0, 2, 1, 1, 0, 0, 0, 0, 1, 1, 2, 2], // v_tripmine
];

/// The largest source index is eight. The render and schedule paths
/// share one four-bit table, including the two newly cooked idle sets.
const fn pack_clips() -> [u8; 135] {
    let mut packed = [0; 135];
    let mut i = 0;
    while i < 270 {
        let value = VM_ANIM_CLIPS[i / 18][i % 18];
        assert!(value < 16);
        packed[i >> 1] |= value << ((i & 1) * 4);
        i += 1;
    }
    packed
}

#[inline(never)]
pub fn weapon_clip(wm: usize, tag: u8) -> usize {
    const PACKED: [u8; 135] = pack_clips();
    let i = wm.min(14) * 18 + tag.min(VM_ANIM_LAST) as usize;
    ((PACKED[i >> 1] >> ((i & 1) * 4)) & 15) as usize
}

#[test]
fn weapon_clip_preserves_all_tags_and_uses_the_new_slots() {
    for (model, clips) in VM_ANIM_CLIPS.iter().enumerate() {
        for (tag, clip) in clips.iter().enumerate() {
            assert_eq!(weapon_clip(model, tag as u8), *clip as usize);
        }
    }
    assert_eq!(weapon_clip(12, VM_ANIM_IDLE_C), 8);
    assert_eq!(weapon_clip(12, VM_ANIM_IDLE_B), 7);
    assert_eq!(weapon_clip(7, VM_ANIM_IDLE_B), 6);
    assert_eq!(weapon_clip(7, GRENADE_REDRAW), 3);
}

/// Mix both halves. Reusing only the high half on the 101/46 tick
/// schedule can suppress the rare idle for nearly an entire clock cycle.
#[inline(always)]
pub const fn weapon_idle_roll(now: u32) -> u32 {
    let seed = now.wrapping_mul(2_654_435_761);
    (seed ^ (seed >> 16)) % 20
}

#[test]
fn shotgun_idle_clock_does_not_starve_the_rare_variant() {
    let mut now = 0;
    let mut count = [0; 3];
    while now < 65536 {
        let pick = shotgun_idle_pick(weapon_idle_roll(now));
        count[(pick - VM_ANIM_IDLE_A) as usize] += 1;
        now += if pick == VM_ANIM_IDLE_C { 101 } else { 46 };
    }
    let total = count.iter().sum::<i32>();
    for (n, expected) in count.into_iter().zip([15, 5, 80]) {
        assert!((n * 100 - expected * total).abs() < 3 * total);
    }
}

/// How far from its origin, in steps of 8 units, any hit box of actor type `ty` gets in the clips
/// every actor plays (below `HIT_REACH_CLIPS`) of any model cooked for it; 0: no bound kept. A
/// later clip is a scripted sequence, which may carry the body off. `tests/hit_reach.rs` of
/// hl-logic-tests measures every model.
const HIT_REACH: [u8; N_MODEL_TYPES] = [
    10, 11, 5, 10, 4, 11, 9, 11, 11, 14, 13, 11, 19, 3, 2, 10, 46, 0, 34, 26, 0, 0, 0, 47, 7, 7, 4,
    2, 3, 4, 4, 9, 7, 8, 8, 7, 3, 2, 4, 4, 2, 2, 4, 2, 4, 5, 3, 2, 4, 6, 0, 10, 0, 26, 10, 11, 0,
    0, 3, 3, 3, 62, 4, 2, 4, 2, 2, 9, 6, 18, 9, 35, 0, 9, 26, 0, 5, 27, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 47, 22,
];
pub const HIT_REACH_CLIPS: usize = 5;

/// The bound for a pose of `clip`, in units.
#[inline]
pub fn hit_reach(ty: usize, clip: usize) -> Option<i32> {
    let steps = HIT_REACH[ty.min(N_MODEL_TYPES - 1)];
    (steps != 0 && clip < HIT_REACH_CLIPS).then_some(i32::from(steps) * 8)
}
