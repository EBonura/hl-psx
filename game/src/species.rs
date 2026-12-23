//! Combat of the individual monster species, written from measurements of the
//! retail game under the Xash3D reference (Medium skill, 20 Hz ticks):
//! the HECU grunt's MP5 bursts with distance-dependent accuracy, and the
//! vortigaunt's long zap cycle and claws.

use crate::*;
use hl_format::setpiece_audio as SP;

/// A cue from the map's monster sound bank (silent when the bank lacks it).
#[inline(always)]
pub(crate) unsafe fn cue(slot: u8, pos: [i32; 3]) {
    setpiece_sfx::play(slot, pos);
}

/// A cue from the monster bank, else the resident core sample.
#[inline]
pub(crate) unsafe fn cue_or(slot: u8, core: u8, pos: [i32; 3]) {
    if setpiece_sfx::has(slot) {
        setpiece_sfx::play(slot, pos);
    } else {
        sfx::play_world(core, pos);
    }
}

/// Keep or find the enemy and face it. Clears the actor's target and returns
/// `None` when there is nothing to fight.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn acquire(
    m: &Map,
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    nprops: usize,
    wake: i32,
) -> Option<(u8, bool, [i32; 3])> {
    acquire_by(m, sight, pi, player_pos, nprops, || {
        find_actor_target(m, sight, pi, player_pos, nprops, wake * wake)
    })
}

/// `acquire` for the headcrab family, which looks out from its low target point
/// (`find_headcrab_target`).
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn acquire_crab(
    m: &Map,
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    nprops: usize,
) -> Option<(u8, bool, [i32; 3])> {
    acquire_by(m, sight, pi, player_pos, nprops, || {
        find_headcrab_target(m, sight, pi, player_pos, nprops)
    })
}

#[inline(always)]
unsafe fn acquire_by(
    m: &Map,
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    nprops: usize,
    find: impl FnOnce() -> (u8, bool),
) -> Option<(u8, bool, [i32; 3])> {
    let (target, visible) = if ai_reacquire(pi) {
        let selected =
            retained_actor_target(m, sight, pi, player_pos, nprops).unwrap_or_else(|| {
                if prop_waits_for_trigger(pi) {
                    (PROP_TARGET_NONE, false)
                } else {
                    find()
                }
            });
        prop_ai_set_target_visible(pi, selected.1);
        selected
    } else {
        (PROP_AI_TARGET[pi], prop_ai_target_visible(pi))
    };
    let aim = if target == PROP_TARGET_NONE {
        None
    } else {
        target_aim_point(target, player_pos, nprops)
    };
    let aim = aim.and_then(|truth| pursue_point(pi, truth, visible));
    let Some(aim) = aim else {
        PROP_STATE[pi] = PROP_STATE_IDLE;
        PROP_AI_TARGET[pi] = PROP_TARGET_NONE;
        prop_ai_set_target_visible(pi, false);
        return None;
    };
    PROP_AI_TARGET[pi] = target;
    prop_face_point(pi, aim);
    Some((target, visible, aim))
}

/// CISlave::ArmBeam, one hand a call (the hands take turns): from the hand (36
/// up, 16 to the side, 32 ahead) toward a random point out to that side, up to
/// 512 units; a beam only when that line meets a wall.
#[inline(never)]
#[optimize(size)]
unsafe fn slave_arm_beam(m: &Map, movers: &[phys::Mover], pi: usize, right: bool) {
    let pos = PROP_POS[pi];
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let (fx, fz) = (sincos::sin_q12(yaw), sincos::sin_q12((yaw + 1024) & 0x0fff));
    let side = if right { 1 } else { -1 };
    let (rx, rz) = (fz * side, -fx * side);
    let src = [
        pos[0] + ((rx * 16 + fx * 32) >> 12),
        pos[1] + 36,
        pos[2] + ((rz * 16 + fz * 32) >> 12),
    ];
    // A hash of the tick and the prop, so the shared RNG streams stay as they were.
    let h = (SIM_NOW as u32 ^ (pi as u32) << 8).wrapping_mul(0x9E37_79B1);
    let out = (h >> 23) as i32;
    let end = [
        src[0] + ((rx * out) >> 12),
        src[1] + ((h >> 7) & 0x3ff) as i32 - 512,
        src[2] + ((rz * out) >> 12),
    ];
    if let Some(hit) = phys::trace_line(m, movers, src, end) {
        push_tracer_styled(src, hit.pos, TRACER_BEAM);
    }
}

/// monster_human_grunt with an MP5: ready stance, then bursts of three volleys
/// (one bullet, sometimes three) every 10 to 14 ticks, and a short pause after
/// five bursts. It holds its ground while it sees the enemy within 1,000 units.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.grunt.tick_grunt"]
unsafe fn tick_grunt_kit(
    m: &Map,
    movers: &[phys::Mover],
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
    nprops: usize,
) {
    // CHGrunt::CheckRangeAttack1 fires out to 2048 units, the distance every
    // monster looks.
    const RANGE: i32 = 2048;
    if advance_grunt_grenade(pi) {
        return;
    }
    let Some((target, visible, aim)) = acquire(m, sight, pi, player_pos, nprops, RANGE) else {
        return;
    };
    let pos = PROP_POS[pi];
    let d2 = dist2_xz(pos, aim);
    // Close-quarters rules (retail Half-Life under Xash3D, profile-ranged.md 9.4): a grunt that
    // finds the enemy within 80 units runs back to 500..600 and shoots from there; the ones
    // that charge (which they are is not cooked yet: every odd actor stands in) fire one burst,
    // run in until the hulls touch (the retail kick reaches 34) and kick once for `sk_hgrunt_kick`. Timer bit 7 flags these modes, bits 5-6 pick
    // one (0 backing away, 1 charging, 2 kicking) and bits 0-4 count: pairs of ticks while
    // backing away or charging, ticks of the kick bout.
    let mut t = PROP_AI_TIMER[pi];
    let charger = pi & 1 != 0;
    // CHGrunt::GetSchedule on light damage: TAKE_COVER_FROM_ENEMY (the 1 in
    // 10 that flinches instead is prop_flinch_ticks'). A hit flash that has
    // not run out and is no flinch is a hit that started none. One search
    // runs per tick, so a burst of hits on a squad spreads over the flash's
    // ticks; a marine whose search found nothing tries again while it lasts.
    if t & 0x80 == 0
        && PROP_HIT_FLASH[pi] != 0
        && PROP_HIT_FLASH[pi] < PROP_HIT_FLASH_TICKS
        && COVER_SEARCH_TICK != SIM_NOW
        && PROP_SCRIPT_MODE[pi] == 0
        && PROP_DORMANT[pi] & PROP_RUNTIME_AIRBORNE == 0
    {
        COVER_SEARCH_TICK = SIM_NOW;
        if let Some(cover) = nav_cover_goal(m, sight, pi, aim) {
            PROP_SCRIPT_GOAL[pi] = [cover[0] as i16, cover[1] as i16, cover[2] as i16];
            t = 0x80 | (3 << 5) | 31;
            PROP_AI_TIMER[pi] = t;
        }
    }
    if t & 0x80 != 0 {
        let mode = (t >> 5) & 3;
        let left = t & 31;
        PROP_STATE[pi] = PROP_STATE_MOVE;
        if mode == 2 {
            PROP_AI_TIMER[pi] = if left > 1 {
                0x80 | (2 << 5) | (left - 1)
            } else {
                0
            };
            // frontkick has one HGRUNT_AE_KICK event, frame 14 at 35 fps: the 8th
            // tick of the sequence, one hit of sk_hgrunt_kick.
            if left == 13 {
                // CHGrunt::Kick checks the first body in the head-hull trace
                // on the animation event. A target can sidestep during windup.
                let yaw = prop_yaw_value(PROP_YAW[pi]);
                let fwd = [
                    sincos::sin_q12(yaw),
                    0,
                    sincos::sin_q12((yaw + 1024) & 0x0fff),
                ];
                let (victim, _) = melee_contact(m, movers, pi, fwd, *health != 0, 36);
                if victim != PROP_TARGET_NONE {
                    if victim == PROP_TARGET_PLAYER {
                        hev::set_kind(hev::Kind::Club);
                        set_view_punch(Some(15), None, None);
                    }
                    actor_hit(victim, skill_hit(Sk::HgruntKick), pos, 36, health, armor);
                    melee_shove(m, victim, ground_logic::grunt_kick_q6(fwd));
                }
            }
        } else if mode == 3 {
            // TASK_RUN_PATH to the cover, then GRUNT_WAIT_FACE_ENEMY there
            // until the count runs out.
            let g = PROP_SCRIPT_GOAL[pi];
            let goal = [g[0] as i32, g[1] as i32, g[2] as i32];
            if left > 0 {
                if MOVE_TICK & 1 == 0 {
                    PROP_AI_TIMER[pi] = 0x80 | (3 << 5) | (left - 1);
                }
                if dist2_xz(pos, goal) > 24 * 24 {
                    prop_move_towards_point(m, movers, pi, goal, 15);
                } else {
                    PROP_STATE[pi] = PROP_STATE_IDLE;
                }
            } else {
                PROP_AI_TIMER[pi] = 0;
            }
        } else if mode == 1 {
            if d2 <= 64 * 64 {
                PROP_AI_TIMER[pi] = 0x80 | (2 << 5) | 20;
            } else if left > 0 {
                if MOVE_TICK & 1 == 0 {
                    PROP_AI_TIMER[pi] = 0x80 | (1 << 5) | (left - 1);
                }
                prop_move_towards_point(m, movers, pi, aim, 15);
            } else {
                // Could not close in (a wall or a crowd): go back to shooting.
                PROP_AI_TIMER[pi] = 0;
            }
        } else {
            let far = 500 + (pi as i32 % 101);
            if left > 0 && d2 < far * far {
                if MOVE_TICK & 1 == 0 {
                    PROP_AI_TIMER[pi] = 0x80 | (left - 1);
                }
                let (dx, dz) = (pos[0] - aim[0], pos[2] - aim[2]);
                let l = isqrt_i32(dx * dx + dz * dz).max(1);
                let goal = [pos[0] + dx * 512 / l, pos[1], pos[2] + dz * 512 / l];
                prop_move_towards_point(m, movers, pi, goal, 8);
            } else {
                PROP_AI_TIMER[pi] = 0;
            }
        }
        return;
    }
    if visible && d2 < 80 * 80 && !charger {
        PROP_AI_TIMER[pi] = 0x80 | 31;
        return;
    }
    if visible && charger && PROP_STATE[pi] == PROP_STATE_ATTACK && t >> 4 != 0 {
        PROP_AI_TIMER[pi] = 0x80 | (1 << 5) | 31;
        return;
    }
    if d2 > RANGE * RANGE || !visible {
        PROP_STATE[pi] = PROP_STATE_MOVE;
        PROP_AI_TIMER[pi] = 0;
        prop_move_towards_point(m, movers, pi, aim, 15);
        return;
    }
    if PROP_STATE[pi] != PROP_STATE_ATTACK {
        // Ready stance before the first shot.
        PROP_STATE[pi] = PROP_STATE_ATTACK;
        PROP_AI_TIMER[pi] = 0;
        prop_attack_cooldown_set(pi, prop_attack_cooldown(pi).max(ATTACK_WINDUP + 1));
        return;
    }
    if try_grunt_grenade(m, sight, pi, aim, nprops) {
        return;
    }
    let weapons = hecu_grenades::weapons(sched::WAIT_UNTIL[pi]);
    if weapons & 1 == 0 && weapons & 8 != 0 {
        // A shotgun marine (`weapons` bit 8 with no MP5): one blast of
        // `sk_hgrunt_pellets` pellets, each drawn in a 15 degree cone and worth
        // `sk_9mm_bullet` (5, 5, 8 in the Xash3D trace), every 0.7 s.
        if prop_attack_cooldown(pi) == 0 {
            let from = prop_eye(m, pi);
            let mut hits = 0u8;
            let mut n = skill_value(Sk::HgruntPellets);
            while n > 0 {
                // A pellet on the head counts three (sk_player_head).
                hits +=
                    monster_shot_lands(m, from, aim, target, player_pos, nprops, 535).unwrap_or(0);
                n -= 1;
            }
            if hits > 0 {
                damage_target(
                    target,
                    hits.saturating_mul(skill_hit(Sk::Bullet9mm)),
                    pos,
                    health,
                    armor,
                );
            }
            push_tracer(from, aim);
            sfx::play_world(sfx::SHOTGUN, pos);
            make_noise(pos, senses::VOL_MONSTER_BURST);
            prop_attack_cooldown_set(pi, 14);
        }
        return;
    }
    let state = PROP_AI_TIMER[pi]; // low nibble: burst ticks left, high: bursts since the pause
    let left = state & 15;
    if left > 0 {
        PROP_AI_TIMER[pi] = state - 1;
        if left & 1 == 0 {
            let from = prop_eye(m, pi);
            let dmg = skill_hit(Sk::Bullet9mmAr);
            let bullets = if impact_rng().below(4) == 0 { 3 } else { 1 };
            let mut b = 0;
            while b < bullets {
                // FireBullets with VECTOR_CONE_10DEGREES: the bullet either
                // crosses the target's body or goes wide of it.
                if let Some(worth) =
                    monster_shot_lands(m, from, aim, target, player_pos, nprops, 711)
                {
                    damage_target(target, dmg * worth, pos, health, armor);
                    push_tracer(from, aim);
                } else {
                    let off = [
                        impact_rng().signed(60) as i32,
                        impact_rng().signed(40) as i32,
                        impact_rng().signed(60) as i32,
                    ];
                    push_tracer(from, [aim[0] + off[0], aim[1] + off[1], aim[2] + off[2]]);
                }
                b += 1;
            }
            cue_or(SP::HG_MGUN, sfx::MP5, pos);
            make_noise(pos, senses::VOL_MONSTER_BURST);
        }
    } else if prop_attack_cooldown(pi) == 0 {
        let bursts = (state >> 4) + 1;
        let gap = 10 + 2 * impact_rng().below(3) as u8;
        if bursts >= 5 {
            prop_attack_cooldown_set(pi, gap + 8);
            PROP_AI_TIMER[pi] = 6;
        } else {
            prop_attack_cooldown_set(pi, gap);
            PROP_AI_TIMER[pi] = (bursts << 4) | 6;
        }
    }
}

/// CheckTraceHullAttack and the vortigaunt's combined beams pass through
/// player damage force before any extra shove from the animation event.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn actor_hit(
    target: u8,
    damage: u8,
    pos: [i32; 3],
    half_height: i32,
    health: &mut u16,
    armor: &mut u16,
) {
    let dealt = damage_target(target, damage, pos, health, armor);
    if dealt != 0 {
        add_knock_q6(ground_logic::actor_damage_q6(
            pos,
            half_height,
            LOGIC_PLAYER_POS,
            LOGIC_PLAYER_HALF_HEIGHT == PLAYER_DUCK_HALF_HEIGHT,
            dealt,
        ));
    }
}

/// The two shot beams, sound, damage and cooldown all belong to
/// ISLAVE_AE_ZAP_SHOOT. A subsequent interruption cannot undo a shot.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn slave_zap_tick(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    zap: sched_core::SlaveZap,
    k: u8,
    target: u8,
    visible: bool,
    aim: [i32; 3],
    d2: i32,
    health: &mut u16,
    armor: &mut u16,
) {
    const RANGE: i32 = 784;
    let pos = PROP_POS[pi];
    let beam = skill_hit(Sk::SlaveZap);
    if k == 2 {
        cue(SP::SLV_CHARGE, pos);
    }
    // ISLAVE_AE_ZAP_POWERUP's ArmBeams: lightning from each hand to a wall the
    // hand can reach, crackling while the charge builds.
    if k >= 2 && k < zap.shoot && k & 1 == 0 {
        slave_arm_beam(m, movers, pi, k & 2 != 0);
        crate::slave_glow_light(pi, pos);
    }
    if k >= zap.shoot && k <= zap.last_beam && visible {
        let from = [pos[0], pos[1] + 30, pos[2]];
        push_tracer_styled(from, aim, TRACER_BEAM);
        push_tracer_styled([from[0], from[1] + 8, from[2]], aim, TRACER_BEAM);
    }
    if k == zap.shoot {
        sfx::play_world(sfx::ELECTRO, pos);
        cue(SP::SLV_BEAM, pos);
        if !visible || d2 > RANGE * RANGE {
            return;
        }
        // The beam is DMG_SHOCK: the suit shows its icon (named only for a hit on the player,
        // so the kind never waits for the next one).
        if target == PROP_TARGET_PLAYER {
            hev::set_kind(hev::Kind::Shock);
        }
        actor_hit(target, beam.saturating_mul(2), pos, 36, health, armor);
    }
}

/// attack1 has three ISLAVE_AE_CLAW events. Each one sweeps from
/// half the human hull's height, even if the original target moved away.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn slave_claw_tick(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    tick: u8,
    health: &mut u16,
    armor: &mut u16,
) {
    if anim_event(9, hl_format::anim_event::SLAVE_CLAW, tick) != 1 {
        return;
    }
    let pos = PROP_POS[pi];
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let fwd = [
        sincos::sin_q12(yaw),
        0,
        sincos::sin_q12((yaw + 1024) & 4095),
    ];
    let (target, obstacle) = melee_contact(m, movers, pi, fwd, *health != 0, 36);
    let claw = skill_hit(Sk::SlaveClaw);
    if let Some(ei) = obstacle {
        if ei >= 0 {
            damage_brush_ent(
                m,
                m.n_logic.min(MAX_LOGIC),
                m.n_ents.min(MAX_ENTS),
                ei as usize,
                claw,
                logic_state::BrushStrike::Generic,
                SIM_NOW,
            );
        }
    } else if target == PROP_TARGET_PLAYER {
        hev::set_kind(hev::Kind::Slash);
        actor_hit(target, claw, pos, 36, health, armor);
        set_view_punch(Some(5), None, Some(-18));
    } else if target != PROP_TARGET_NONE && PROP_KIND[target as usize] != 9 {
        // CISlave::TakeDamage rejects friendly slash damage.
        damage_target(target, claw, pos, health, armor);
    }
    let hit = obstacle.is_some() || target != PROP_TARGET_NONE;
    let slot = if hit { SP::SLV_CLAW } else { SP::ZO_MISS };
    let voice = sfx::VoiceSample::Map(setpiece_sfx::id(slot));
    sfx::play_monster_voice(voice, pos, pan::slave_pitch(pi, false), 100);
}

/// Types whose think lives in this module although the model table calls them
/// passive: they are the only AI_IDLE actors the actor loop does not skip.
#[inline(always)]
pub(crate) fn idle_thinks(ty: u8) -> bool {
    ty == 12
        || ty == tentacle::KIND
        || ty == PROP_TYPE_LEECH
        || ty == PROP_TYPE_BIGMOMMA
        || ty == tripmine::PROP_TYPE_TRIPMINE
}

pub(crate) unsafe fn idle_think(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    ty: u8,
    player_pos: [i32; 3],
    in_player_pvs: bool,
    health: &mut u16,
    armor: &mut u16,
) {
    if ty == 12 {
        barnacle::tick(m, pi, player_pos, health, armor);
    } else if ty == tentacle::KIND {
        tick_tentacle(m, pi, player_pos, health, armor);
    } else if ty == PROP_TYPE_LEECH {
        tick_leech(m, movers, pi, player_pos, in_player_pvs, health, armor);
    } else if ty == PROP_TYPE_BIGMOMMA {
        tick_gonarch(m, movers, pi, player_pos, health, armor);
    } else if ty == tripmine::PROP_TYPE_TRIPMINE {
        tripmine::tick_map(m, movers, pi);
    }
}

pub(crate) const PROP_TYPE_LEECH: u8 = 13;

static mut TENTACLES: [tentacle::Tentacle; tentacle::SLOTS] =
    [tentacle::Tentacle::EMPTY; tentacle::SLOTS];

/// A new map starts with no tentacle thinking.
pub(crate) unsafe fn reset_tentacles() {
    TENTACLES = [tentacle::Tentacle::EMPTY; tentacle::SLOTS];
}

/// The tentacle state of prop `pi`, taking a free slot (spawned down its pit)
/// the first time; `None` when all four are in use.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.tentacle.slot"]
unsafe fn tentacle_slot(m: &Map, pi: usize) -> Option<&'static mut tentacle::Tentacle> {
    let slots = &mut *core::ptr::addr_of_mut!(TENTACLES);
    let mut free = tentacle::SLOTS;
    let mut i = 0usize;
    while i < tentacle::SLOTS {
        if slots[i].prop == pi as u8 {
            return Some(&mut slots[i]);
        }
        if slots[i].prop == tentacle::FREE && free == tentacle::SLOTS {
            free = i;
        }
        i += 1;
    }
    if free == tentacle::SLOTS {
        return None;
    }
    // The cooker keeps the tentacle's sweep limit in its carry word.
    slots[free] =
        tentacle::Tentacle::spawn(pi as u8, prop_yaw_value(PROP_YAW[pi]), m.prop_carry_id(pi));
    Some(&mut slots[free])
}

/// The tentacle's pose for drawing: its clip slot and q12 position in it.
pub(crate) unsafe fn tentacle_clip(pi: usize) -> Option<(usize, usize)> {
    let slots = &*core::ptr::addr_of!(TENTACLES);
    let mut i = 0usize;
    while i < tentacle::SLOTS {
        if slots[i].prop == pi as u8 {
            let (seq, cycle) = slots[i].pose();
            return Some((seq as usize, cycle as usize));
        }
        i += 1;
    }
    None
}

/// A trigger used tentacle `pi` (`CTentacle::CommandUse`): on, it hears a
/// noise where the activator stands; off, it dies; toggled, it thrashes at the
/// engine.
/// Its slot and thrash are in the tentacle code kit (crate::kit): a map without the kit has no
/// tentacle to use.
pub(crate) unsafe fn tentacle_use(m: &Map, pi: usize, use_type: u8, activator: [i32; 3]) {
    if use_type == map::USE_ON {
        crate::make_world_noise(activator, 1024);
    } else if crate::kit::loaded(crate::kit::kits::TENTACLE) {
        tentacle_use_kit(m, pi, use_type);
    }
}

/// `tentacle_use` off or toggled.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.tentacle.use"]
unsafe fn tentacle_use_kit(m: &Map, pi: usize, use_type: u8) {
    if let Some(t) = tentacle_slot(m, pi) {
        if use_type == map::USE_OFF {
            t.die();
        } else if use_type == map::USE_TOGGLE {
            t.thrash();
        }
    }
}

/// The world as the tentacle hears it: the player's own sound, and every
/// noise still carrying, at twice the usual reach.
struct TentacleWorld {
    pi: usize,
    player: [i32; 3],
}

impl tentacle::World for TentacleWorld {
    #[inline(never)]
    fn rand(&mut self, lo: i32, hi: i32) -> i32 {
        unsafe { lo + impact_rng().below((hi - lo + 1).max(1) as u32) as i32 }
    }

    #[inline(never)]
    #[link_section = ".text.kit.tentacle.world_hear"]
    fn hear(&mut self, ear: [i32; 3]) -> Option<[i32; 3]> {
        // The player's own sound is weighed first, so it wins a tie.
        unsafe {
            crate::noise_heard_with(
                ear,
                tentacle::HEARING,
                self.player,
                (*core::ptr::addr_of!(crate::PLAYER_NOISE)).volume(),
            )
        }
    }

    #[inline(never)]
    #[link_section = ".text.kit.tentacle.world_yaw_of"]
    fn yaw_of(&mut self, dx: i32, dz: i32) -> u16 {
        yaw_from_vec(dx, dz)
    }

    #[inline(never)]
    #[link_section = ".text.kit.tentacle.world_ticks"]
    fn ticks(&mut self, seq: u8) -> u16 {
        unsafe { script_clip_hold_ticks(self.pi, seq, 20) }
    }

    /// Its taps and bangs are the sample its `sound` keyvalue names (te_strike2
    /// for the silo, pl_dirt1 for dirt: the map's bank carries only its own),
    /// the taps at 0.4 volume; the song is te_sing1. All ATTN_NORM.
    #[inline(never)]
    #[optimize(size)]
    #[link_section = ".text.kit.tentacle.world_sound"]
    fn sound(&mut self, what: u8, height: i32) {
        unsafe {
            let mut pos = PROP_POS[self.pi];
            pos[1] += height;
            let slot = if what == tentacle::SOUND_SING {
                SP::TE_SING
            } else if setpiece_sfx::has(SP::TE_STRIKE) {
                SP::TE_STRIKE
            } else {
                SP::TE_DIRT
            };
            let volume = if what == tentacle::SOUND_TAP { 40 } else { 100 };
            crate::sfx::play_map_authored(setpiece_sfx::id(slot), pos, volume, 2);
        }
    }
}

/// monster_tentacle: hear, rise or sink to the noise's level, strike at it.
/// The claw hurts on contact with the player's hull (`HitTouch`), tested
/// against the posed studio hitboxes only while he stands inside the
/// tentacle's reach box.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.tentacle.tick"]
unsafe fn tick_tentacle_kit(
    m: &Map,
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) {
    let Some(t) = tentacle_slot(m, pi) else {
        return;
    };
    if PROP_SCRIPT_MODE[pi] != 0 {
        t.scripted();
        return;
    }
    let pos = PROP_POS[pi];
    let think = (AI_TICK.wrapping_add(pi as u32)) % tentacle::THINK_TICKS == 0;
    let mut world = TentacleWorld {
        pi,
        player: player_pos,
    };
    let mut hp = PROP_HEALTH[pi];
    if t.tick(pos, &mut hp, think, &mut world) {
        PROP_ACTIVE[pi] = 0;
        t.prop = tentacle::FREE;
        return;
    }
    PROP_HEALTH[pi] = hp;
    PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], t.yaw);
    PROP_STATE[pi] = PROP_STATE_IDLE;
    #[cfg(feature = "interaction-probe")]
    if SIM_NOW % 10 == 0 {
        reference_trace::probe_vals(
            SIM_NOW as u32,
            "tentacle",
            &[
                pi as i32,
                t.seq as i32,
                t.dir as i32,
                t.cycle as i32,
                hp as i32,
                t.yaw as i32,
                t.killing() as i32,
            ],
        );
    }
    // SetObjectCollisionBox: 400 either side, 850 up.
    let d = [
        player_pos[0] - pos[0],
        player_pos[1] - pos[1],
        player_pos[2] - pos[2],
    ];
    if *health == 0 || t.dying || d[0].abs() > 400 || d[2].abs() > 400 || d[1] < -64 || d[1] > 850 {
        return;
    }
    if let Some(hitbox) = crate::prop_studio_touch(m, pi, player_pos) {
        if let Some(dmg) = t.touch(crate::tentacle_claw_box(hitbox)) {
            #[cfg(feature = "interaction-probe")]
            reference_trace::probe_vals(
                SIM_NOW as u32,
                "tentacle_hit",
                &[pi as i32, hitbox as i32, dmg as i32, t.seq as i32],
            );
            // CTentacle::HitTouch is DMG_CRUSH.
            hev::set_kind(hev::Kind::Crush);
            damage_target(PROP_TARGET_PLAYER, dmg, pos, health, armor);
        }
    }
}

/// monster_tentacle's think (`tick_tentacle_kit`, tentacle code kit): a map without the kit has
/// no tentacle among its actors.
unsafe fn tick_tentacle(
    m: &Map,
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) {
    if crate::kit::loaded(crate::kit::kits::TENTACLE) {
        tick_tentacle_kit(m, pi, player_pos, health, armor);
    }
}

static mut LEECHES: [leech::Swim; leech::SLOTS] = [leech::Swim::EMPTY; leech::SLOTS];

/// A new map starts with no swimmer thinking.
pub(crate) unsafe fn reset_leeches() {
    LEECHES = [leech::Swim::EMPTY; leech::SLOTS];
}

/// The leech's view of the map for one think.
struct LeechWorld<'a> {
    m: &'a Map,
    movers: &'a [phys::Mover],
    pos: [i32; 3],
    yaw: u16,
    eye: Option<[i32; 3]>,
}

impl leech::World for LeechWorld<'_> {
    #[inline(never)]
    #[link_section = ".text.kit.leech.free_frac"]
    fn free_frac(&mut self, from: [i32; 3], to: [i32; 3]) -> i32 {
        match phys::trace_line(self.m, self.movers, from, to) {
            Some(hit) => hit.frac,
            None => 4096,
        }
    }

    #[inline(never)]
    #[link_section = ".text.kit.leech.wet"]
    fn wet(&mut self, p: [i32; 3]) -> bool {
        unsafe { water_touch(self.m, self.m.n_ents, p) }
    }

    #[inline(never)]
    fn rand(&mut self, lo: i32, hi: i32) -> i32 {
        unsafe { lo + impact_rng().below((hi - lo + 1).max(1) as u32) as i32 }
    }

    #[inline(never)]
    #[link_section = ".text.kit.leech.look"]
    fn look(&mut self) -> Option<leech::Enemy> {
        let eye = self.eye?;
        let (dx, dz) = (eye[0] - self.pos[0], eye[2] - self.pos[2]);
        let delta = [dx, eye[1] - self.pos[1], dz];
        if dist2_3([0; 3], delta) > leech::LOOK_RANGE * leech::LOOK_RANGE
            || !leech::in_view(self.yaw, dx, dz)
            || !actor_sight_clear(self.m, self.movers, self.pos, eye)
        {
            return None;
        }
        self.enemy()
    }

    #[inline(never)]
    #[link_section = ".text.kit.leech.enemy"]
    fn enemy(&mut self) -> Option<leech::Enemy> {
        // FVisible: a leech never sees a player standing on dry land, and
        // Look only keeps enemies whose waterlevel is not zero.
        Some(leech::Enemy {
            eye: self.eye?,
            wet: unsafe { PLAYER_WATER_LEVEL } != 0,
        })
    }
}

/// monster_leech: swim, hunt the player while he is in the water, bite.
/// Thinks at 10 Hz and only while the player can see its room (retail
/// FIND_CLIENT_IN_PVS); a leech outside the view keeps its place and
/// forgets its mood.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.leech.tick_leech"]
unsafe fn tick_leech_kit(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    in_player_pvs: bool,
    health: &mut u16,
    armor: &mut u16,
) {
    let mut slot = leech::SLOTS;
    let mut free = leech::SLOTS;
    let mut i = 0usize;
    while i < leech::SLOTS {
        let owner = LEECHES[i].prop;
        if owner == pi as u8 {
            slot = i;
        } else if owner != leech::FREE
            && (PROP_ACTIVE[owner as usize] == 0 || PROP_HEALTH[owner as usize] == 0)
        {
            LEECHES[i] = leech::Swim::EMPTY;
        }
        if LEECHES[i].prop == leech::FREE && free == leech::SLOTS {
            free = i;
        }
        i += 1;
    }
    if !in_player_pvs {
        if slot != leech::SLOTS {
            LEECHES[slot] = leech::Swim::EMPTY;
        }
        PROP_STATE[pi] = PROP_STATE_MOVE;
        return;
    }
    let pos = PROP_POS[pi];
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let eye = if *health > 0 {
        Some([player_pos[0], player_pos[1] + VIEW_HEIGHT, player_pos[2]])
    } else {
        None
    };
    let mut world = LeechWorld {
        m,
        movers,
        pos,
        yaw,
        eye,
    };
    if slot == leech::SLOTS {
        if free == leech::SLOTS {
            // Every slot is busy: this one holds its pose.
            PROP_STATE[pi] = PROP_STATE_MOVE;
            return;
        }
        slot = free;
        LEECHES[slot] = leech::Swim::spawn(pi as u8, pos, &mut world);
    }
    let wet = water_touch(m, m.n_ents, [pos[0], pos[1] + 1, pos[2]]);
    if (AI_TICK.wrapping_add(pi as u32)) % leech::THINK_TICKS == 0 {
        let motion = LEECHES[slot].think(pos, yaw, wet, &mut world);
        #[cfg(feature = "probe-fixes")]
        if SIM_NOW % 10 == 0 || motion.bite {
            reference_trace::probe_vals(
                SIM_NOW as u32,
                if motion.bite { "leech_bite" } else { "leech" },
                &[
                    pi as i32,
                    pos[0],
                    pos[1],
                    pos[2],
                    motion.biting as i32,
                    motion.dry as i32,
                ],
            );
        }
        if motion.bite {
            // The bite event only hurts a prey the leech is facing.
            if let Some(eye) = eye {
                if leech::bite_connects(yaw, eye[0] - pos[0], eye[2] - pos[2]) {
                    setpiece_sfx::play(hl_format::setpiece_audio::LEECH_BITE, pos);
                    damage_target(
                        PROP_TARGET_PLAYER,
                        skill_hit(Sk::LeechBite),
                        pos,
                        health,
                        armor,
                    );
                    LEECHES[slot].bit();
                }
            }
        }
        PROP_STATE[pi] = if motion.dry {
            PROP_STATE_IDLE
        } else if motion.biting {
            PROP_STATE_ATTACK
        } else {
            PROP_STATE_MOVE
        };
        if motion.turn_q12 != 0 {
            let turned = ((yaw as i32 + motion.turn_q12) & 0x0fff) as u16;
            PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], turned);
        }
        let mut to = pos;
        let mut axis = 0usize;
        while axis < 3 {
            // Slide: each axis moves on its own until a wall stops it.
            if motion.step[axis] != 0 {
                let mut next = to;
                next[axis] += motion.step[axis];
                // A start inside a hull reads as no hit, so also refuse any
                // step that ends in solid rock.
                if phys::trace_line(m, movers, to, next).is_none() && camera_leaf(m, next) > 0 {
                    to = next;
                }
            }
            axis += 1;
        }
        if to != pos {
            prop_set_pos_exact(m, pi, to);
        }
    }
}

/// Every melee and ranged monster's think: the schedule engine for the kinds it
/// runs (`sched::runs`), else the routine of its archetype (`ModelDef::arch`);
/// a type with no archetype stands idle.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn tick_monster(
    m: &Map,
    movers: &[phys::Mover],
    sight: &[phys::Mover],
    pi: usize,
    ty: u8,
    player_pos: [i32; 3],
    in_pvs: bool,
    health: &mut u16,
    armor: &mut u16,
    nprops: usize,
) {
    if sched::runs(ty) {
        sched::think(
            m, movers, sight, pi, player_pos, in_pvs, health, armor, nprops,
        );
        return;
    }
    match model_def(ty).archetype() {
        ARCH_BITER => tick_headcrab(m, movers, sight, pi, player_pos, health, armor, nprops),
        ARCH_GRUNT => tick_grunt(m, movers, sight, pi, player_pos, health, armor, nprops),
        ARCH_SHOOTER => tick_shooter(
            m, movers, sight, pi, player_pos, health, armor, nprops, true,
        ),
        ARCH_GARG => crate::garg::tick(m, movers, sight, pi, player_pos, nprops),
        _ => idle_think(m, movers, pi, ty, player_pos, in_pvs, health, armor),
    }
}

/// Net impulse from this actor pass. Each blow adds to velocity.
static mut KNOCK_Q6: [i32; 3] = [0; 3];

#[inline(always)]
pub(crate) unsafe fn take_knock_q6() -> [i32; 3] {
    core::mem::take(&mut *core::ptr::addr_of_mut!(KNOCK_Q6))
}

#[inline(always)]
pub(crate) unsafe fn add_knock_q6(k: [i32; 3]) {
    KNOCK_Q6[0] += k[0];
    KNOCK_Q6[1] += k[1];
    KNOCK_Q6[2] += k[2];
}

#[inline(always)]
pub(crate) unsafe fn add_knock(k: [i32; 3]) {
    add_knock_q6([k[0] * 64, k[1] * 64, k[2] * 64]);
}

/// Maker children reuse their dormant slot. The only additional squid
/// indices a room can acquire come from the transition mailbox. Keep
/// their rows until map exit, even if an actor dies and is revived.
const FOOD_SLOTS: usize = room_budget::MAX_SQUIDS + CARRY_CAPACITY;
const _: () = assert!(PROP_TYPE_BULLSQUID == 7);
static mut SQUID_FOOD: prop_pool::PropPool<squid_meal::Route, FOOD_SLOTS> =
    prop_pool::PropPool::new(squid_meal::Route::EMPTY);

pub(crate) unsafe fn clear_squid_food() {
    (*core::ptr::addr_of_mut!(SQUID_FOOD)).clear();
}

#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.squid.food_row"]
unsafe fn food_row(pi: usize) -> Option<&'static mut squid_meal::Route> {
    (*core::ptr::addr_of_mut!(SQUID_FOOD)).append_only(pi, squid_meal::Route::EMPTY)
}

/// The nearest landed meat or completed corpse within smell range,
/// and whether it is in the squid's view cone and sight.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.squid.nearest_carcass"]
unsafe fn nearest_carcass(
    m: &Map,
    sight: &[phys::Mover],
    pi: usize,
    nprops: usize,
) -> Option<([i32; 3], bool)> {
    let pos = PROP_POS[pi];
    let mut best: Option<([i32; 3], i32)> = None;
    let mut q = 0usize;
    while q < MAX_DEBRIS + nprops.min(LIVE_PROPS) {
        if let Some(source) = food_source(m, q) {
            let d2 = dist2_3_inline(source, pos);
            if d2 <= squid_meal::SMELL_RANGE * squid_meal::SMELL_RANGE
                && best.is_none_or(|(_, b)| d2 < b)
            {
                best = Some((source, d2));
            }
        }
        q += 1;
    }
    let (food, _) = best?;
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let in_cone = senses::in_view_cone(
        PROP_KIND[pi],
        sincos::sin_q12(yaw),
        sincos::sin_q12((yaw + 1024) & 0x0fff),
        food[0] - pos[0],
        food[2] - pos[2],
    );
    let seen = in_cone && {
        let eye = prop_eye(m, pi);
        actor_sight_clear(m, sight, eye, [food[0], food[1] + 8, food[2]])
    };
    Some((food, seen))
}

/// A bullsquid with no enemy: its meal (SCHED_SQUID_EAT, SCHED_SQUID_SNIFF_AND_EAT).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.squid.squid_forage"]
pub(crate) unsafe fn squid_forage(
    m: &Map,
    movers: &[phys::Mover],
    sight: &[phys::Mover],
    pi: usize,
    nprops: usize,
) -> bool {
    let mut fallback = squid_meal::Route::EMPTY;
    let route = food_row(pi).unwrap_or(&mut fallback);
    let meal = own_think::meal(&sched::own_fields(pi), route.goal);
    let scent = if meal.phase == squid_meal::Phase::None && ai_reacquire(pi) {
        nearest_carcass(m, sight, pi, nprops)
    } else {
        None
    };
    let radius = if meal.phase == squid_meal::Phase::Return {
        squid_meal::HOME_RADIUS
    } else {
        squid_meal::REACH
    };
    let at_goal = dist2_xz(PROP_POS[pi], meal.food()) <= radius * radius;
    let mut next = squid_meal::step(meal, SIM_NOW, scent, at_goal);
    route.advance(&mut next, PROP_POS[pi]);
    own_think::set_meal(sched::own_fields(pi), &next);
    #[cfg(feature = "interaction-probe")]
    if next.phase != meal.phase {
        crate::reference_trace::probe_vals(
            SIM_NOW as u32,
            "meal",
            &[pi as i32, next.phase as i32, next.food()[0], next.food()[2]],
        );
    }
    match next.phase {
        squid_meal::Phase::Walk | squid_meal::Phase::Return => {
            PROP_STATE[pi] = PROP_STATE_MOVE;
            prop_move_towards_point(m, movers, pi, next.food(), squid_meal::WALK_SPEED);
        }
        squid_meal::Phase::Sniff | squid_meal::Phase::Eat => {
            PROP_STATE[pi] = PROP_STATE_IDLE;
            prop_face_point(pi, next.food());
        }
        squid_meal::Phase::None => return false,
    }
    true
}

/// The clip a bullsquid's meal plays (eat, sniff and walk follow its die1 in the roster).
pub(crate) unsafe fn squid_meal_clip(pi: usize) -> Option<usize> {
    // The clip depends only on the phase. Leave the food pool to AI ticks.
    match own_think::meal(&sched::own_fields(pi), [0; 3]).phase {
        squid_meal::Phase::Eat => Some(8),
        squid_meal::Phase::Sniff => Some(9),
        squid_meal::Phase::Walk | squid_meal::Phase::Return => Some(10),
        squid_meal::Phase::None => None,
    }
}

// CheckTraceHullAttack sweeps head_hull from half the actor's height.
// The squid and zombie kits load independently of the resident vortigaunt.
// Keep one copy of the sweep in resident code. Both streaming kits and the
// resident claw action use it, including on maps where neither kit is loaded.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn melee_contact(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    fwd: [i32; 3],
    player_alive: bool,
    height: i32,
) -> (u8, Option<i32>) {
    let pos = PROP_POS[pi];
    let from = [pos[0], pos[1] + height, pos[2]];
    let to = [
        from[0] + ((70 * fwd[0] + 2048) >> 12),
        from[1],
        from[2] + ((70 * fwd[2] + 2048) >> 12),
    ];
    let obstacle = if m.hull3_head >= 0 {
        phys::hull_obstacle(m, m.hull3_head, movers, from, to)
    } else {
        phys::trace_line(m, movers, from, to).map(|hit| (hit.frac, hit.mover))
    };
    let mut best = obstacle.map_or(4096, |(frac, _)| frac);
    let mut victim = PROP_TARGET_NONE;
    if player_alive {
        let [x, y, z] = LOGIC_PLAYER_POS;
        let h = LOGIC_PLAYER_HALF_HEIGHT;
        let mins = [x - 16, y - h, z - 16];
        let maxs = [x + 16, y + h, z + 16];
        if let Some(frac) = ground_logic::head_hull_contact(from, to, mins, maxs, best) {
            best = frac;
            victim = PROP_TARGET_PLAYER;
        }
    }
    for other in 0..PROP_COUNT.min(CARRY_MAILBOX_FIRST) {
        if other == pi
            || PROP_ACTIVE[other] == 0
            || !ground_logic::actor_blocks_player(
                PROP_KIND[other],
                PROP_HEALTH[other],
                PROP_SCRIPT_LI[other] != u16::MAX,
                PROP_DORMANT[other] & PROP_RUNTIME_PRISONER != 0,
            )
        {
            continue;
        }
        let (mins, maxs) = actor_collision_bounds(PROP_KIND[other], PROP_POS[other]);
        if let Some(frac) = ground_logic::head_hull_contact(from, to, mins, maxs, best) {
            best = frac;
            victim = if PROP_HEALTH[other] != 0 {
                other as u8
            } else {
                PROP_TARGET_NONE
            };
        }
    }
    // Even a dying slidebox blocks the brush behind it.
    (
        victim,
        obstacle.and_then(|(frac, id)| (frac == best).then_some(id)),
    )
}

/// One tick of a bullsquid's bout (`PROP_AI_TIMER`: low 5 bits the animation ticks left, bit 7
/// adding 32 for the whip's long bout, bit 5 a melee bout, bit 6 the whip rather than the
/// bite): the spit 5 ticks in, the whip's or the bite's hit and the bite's throw. False when
/// no bout runs.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.squid.squid_bout_tick"]
pub(crate) unsafe fn squid_bout_tick(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    aim: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) -> bool {
    let pos = PROP_POS[pi];
    let t = PROP_AI_TIMER[pi];
    let left = (t & 31) | ((t >> 2) & 32);
    if left == 0 {
        return false;
    }
    PROP_STATE[pi] = PROP_STATE_ATTACK;
    let next = left - 1;
    PROP_AI_TIMER[pi] = (t & 0x60) | (next & 31) | ((next & 32) << 2);
    if t & 32 == 0 && left == 25 {
        let from = throwable::squid_mouth(pos, prop_yaw_value(PROP_YAW[pi]));
        // The enemy's view offset, rather than the usual body target.
        let target = PROP_AI_TARGET[pi];
        let eye = if target == PROP_TARGET_PLAYER {
            let [x, y, z] = LOGIC_PLAYER_POS;
            [x, y + LOGIC_PLAYER_VIEW_HEIGHT, z]
        } else if (target as usize) < PROP_COUNT.min(CARRY_MAILBOX_FIRST) {
            prop_eye(m, target as usize)
        } else {
            aim
        };
        // Local draw so a miss doesn't shift unrelated combat decisions.
        // +/-0.05 horizontally, -0.05..0 vertically, in Q12.
        let mut rng = LcgRng::new(((pi as u32) << 16) | SIM_NOW as u32);
        let spread = [
            rng.below(409) as i32 - 204,
            -(rng.below(205) as i32),
            rng.below(409) as i32 - 204,
        ];
        let dir = throwable::squid_spit_dir(from, eye, spread);
        let slot = spawn_projectile_dir(PROJ_SPIT, skill_hit(Sk::SquidSpit), from, dir, true);
        PROJECTILES[slot].owner = pi as u8;
        cue_or(SP::BC_SPIT, sfx::HC_ATTACK, pos);
        return true;
    }
    let whip = t & 96 == 96 && left == SQUID_WHIP_TICKS - 16;
    let bite = t & 96 == 32 && left == SQUID_BITE_TICKS - 5;
    let throw = t & 96 == 32 && left == SQUID_BITE_TICKS - 7;
    if !(whip || bite || throw) {
        return true;
    }
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let fwd = [
        sincos::sin_q12(yaw),
        0,
        sincos::sin_q12((yaw + 1024) & 0x0fff),
    ];
    // Trace afresh halfway up the 64-unit squid, even on the throw after a bite.
    let target = melee_contact(m, movers, pi, fwd, *health != 0, 32).0;
    if target == PROP_TARGET_NONE {
        return true;
    }
    if whip {
        // BSQUID_AE_TAILWHIP (whip frame 23): the whip's damage, the punch
        // (x 20, z -20) and a shove 200 to the squid's right and 100 up.
        if target == PROP_TARGET_PLAYER {
            hev::set_kind(hev::Kind::Club);
        }
        DMG_ALWAYSGIB = true;
        actor_hit(target, skill_hit(Sk::SquidWhip), pos, 32, health, armor);
        DMG_ALWAYSGIB = false;
        if target == PROP_TARGET_PLAYER {
            set_view_punch(Some(20), None, Some(-20));
        }
        melee_shove(m, target, ground_logic::shove_q6(fwd[2], -fwd[0], 10, 5));
    } else if bite {
        // BSQUID_AE_BITE (bite frame 7): the bite pulls the prey 100 in and 100 up.
        actor_hit(target, skill_hit(Sk::SquidBite), pos, 32, health, armor);
        melee_shove(m, target, ground_logic::shove_q6(fwd[0], fwd[2], -5, 5));
    } else {
        cue(SP::BC_BITE, pos);
        // BSQUID_AE_THROW (bite frame 10): it flings a player 300 away and 300 up
        // and shakes his view (UTIL_ScreenShake 25, 0.7 s).
        if target == PROP_TARGET_PLAYER {
            crate::garg::shake(LOGIC_PLAYER_POS, 25, 14, 2);
            add_knock_q6(ground_logic::shove_q6(fwd[0], fwd[2], 15, 15));
        }
    }
    true
}

/// Claws, kicks, bites and tail-whips impart velocity to any mobile prey. The following
/// throw event stays player-only. Never launch a corpse or a fixed turret.
#[inline(never)]
#[optimize(size)]
pub(crate) unsafe fn melee_shove(m: &Map, target: u8, impulse: [i32; 3]) {
    if target == PROP_TARGET_PLAYER {
        add_knock_q6(impulse);
        return;
    }
    let ti = target as usize;
    if PROP_ACTIVE[ti] == 0 || PROP_HEALTH[ti] == 0 || !monsterjump::walker(PROP_KIND[ti]) {
        return;
    }
    let airborne = PROP_DORMANT[ti] & PROP_RUNTIME_AIRBORNE != 0;
    PROP_JUMP[ti].shove(impulse, airborne.then_some(PROP_SCRIPT_GOAL[ti]));
    if !airborne {
        prop_take_off(m, ti);
    }
}

/// The bullsquid's bite (29 frames at 30 fps, kept at its old 24-tick bout) and
/// its whip (55 frames at 30 fps).
pub(crate) const SQUID_BITE_TICKS: u8 = 24;
pub(crate) const SQUID_WHIP_TICKS: u8 = 37;

// ---- Gonarch (monster_bigmomma) ----

/// Her mortar clock and her brood.
static mut BROOD: crate::gonarch::Brood = crate::gonarch::Brood::NEW;

#[inline(always)]
unsafe fn brood() -> &'static mut crate::gonarch::Brood {
    &mut *core::ptr::addr_of_mut!(BROOD)
}
/// The lob worked out when the mortar attack began, in sixteenths a tick.
static mut MORTAR_VEL: [i32; 3] = [0; 3];
/// Gonarch state clears with the map.
pub(crate) unsafe fn reset_gonarch() {
    BROOD = crate::gonarch::Brood::NEW;
}

/// One of her babies died (`CBigMomma::DeathNotice`).
pub(crate) unsafe fn gonarch_child_died() {
    brood().child_died();
}

/// How the node walker (`tick_boss_walker`) holds her: 0 she is walking to a
/// node and it owns her movement, 1 she waits at a node (for its delay or for
/// the damage it asks) and fights where she stands, 2 the path is over (or
/// she has none) and she hunts.
#[link_section = ".text.kit.gonarch.phase"]
unsafe fn gonarch_phase(pi: usize) -> u8 {
    if BOSS_WALKER == u16::MAX || LOGIC_PROP_LINK[BOSS_WALKER as usize] as usize != pi {
        return 2;
    }
    match LOGIC_STATE[BOSS_WALKER as usize] {
        LOGIC_STATE_TOP => 2,
        LOGIC_STATE_WAITING | LOGIC_STATE_GOING_DOWN => 1,
        _ => 0,
    }
}

/// CBigMomma in combat: the mortar first, then the leg slash, then laying a
/// baby, else a run at the enemy. Each action plays its sequence over
/// `PROP_AI_TIMER` ticks and does its work at the sequence's event; the
/// state names which (`PROP_STATE_ATTACK` the mortar, 6 the slash, 7 the lay).
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.gonarch.tick_gonarch"]
unsafe fn tick_gonarch_kit(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) {
    use crate::gonarch as G;
    let nprops = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
    let phase = gonarch_phase(pi);
    let timer = PROP_AI_TIMER[pi];
    let pos = PROP_POS[pi];
    if timer > 0 {
        PROP_AI_TIMER[pi] = timer - 1;
        if let Some(aim) = target_aim_point(PROP_AI_TARGET[pi], player_pos, nprops) {
            prop_face_point(pi, aim);
        }
        let left = timer - 1;
        match PROP_STATE[pi] {
            6 if left == G::SLASH_TICKS - G::SLASH_EVENT_TICK => {
                cue(SP::GON_ATTACK, pos);
                #[cfg(feature = "interaction-probe")]
                reference_trace::probe(SIM_NOW as u32, "gonarch", "slash", *health as i32);
                gonarch_slash(pi, pos, player_pos, health, armor, nprops);
            }
            7 if left == G::LAY_TICKS - G::LAY_EVENT_TICK => {
                cue(SP::GON_BIRTH, pos);
                if lay_baby(m, pi, pos) {
                    #[cfg(feature = "interaction-probe")]
                    reference_trace::probe(
                        SIM_NOW as u32,
                        "gonarch",
                        "lay",
                        brood().children as i32 + 1,
                    );
                    brood().laid(SIM_NOW, impact_rng().below(1000) as u16);
                }
            }
            PROP_STATE_ATTACK if left == G::MORTAR_TICKS - G::MORTAR_EVENT_TICK => {
                cue(SP::GON_SACK, pos);
                #[cfg(feature = "interaction-probe")]
                reference_trace::probe(SIM_NOW as u32, "gonarch", "mortar", 0);
                launch_mortar(pos);
                brood().launched(SIM_NOW, impact_rng().below(1000) as u16);
            }
            _ => {}
        }
        if left == 0 {
            PROP_STATE[pi] = PROP_STATE_IDLE;
        }
        return;
    }
    if phase == 0 {
        return;
    }
    let Some((_, visible, aim)) = acquire(m, movers, pi, player_pos, nprops, 2048) else {
        return;
    };
    let (dx, dz) = (aim[0] - pos[0], aim[2] - pos[2]);
    let dist = isqrt_i32(dx * dx + dz * dz);
    if visible {
        let yaw = prop_yaw_value(PROP_YAW[pi]);
        let (fx, fz) = (sincos::sin_q12(yaw), sincos::sin_q12((yaw + 1024) & 0x0fff));
        let in_cone = |cos| senses::within_cone(cos, fx, fz, dx, dz);
        if brood().mortar_ready(SIM_NOW, dist, in_cone(G::MORTAR_FACING_Q12)) {
            // VecCheckSplatToss: an arc whose apex is 150 to 500 units over
            // the midpoint (the ceiling caps it) that the walls leave clear.
            let start = [pos[0], pos[1] + G::MORTAR_MUZZLE_HEIGHT, pos[2]];
            let mid = [
                (start[0] + aim[0]) / 2,
                (start[1] + aim[1]) / 2,
                (start[2] + aim[2]) / 2,
            ];
            let rise = 150 + impact_rng().below(351) as i32;
            let top = [mid[0], mid[1] + rise, mid[2]];
            let apex = phys::trace_line(m, movers, mid, top).map_or(top[1], |h| h.pos[1]);
            if phys::trace_line(m, movers, start, [mid[0], apex, mid[2]]).is_none() {
                if let Some(v) = G::splat_toss(start, aim, apex) {
                    MORTAR_VEL = v;
                    PROP_STATE[pi] = PROP_STATE_ATTACK;
                    PROP_AI_TIMER[pi] = G::MORTAR_TICKS;
                    return;
                }
            }
        }
        if G::can_slash(in_cone(G::SLASH_FACING_Q12), dist) {
            PROP_STATE[pi] = 6;
            PROP_AI_TIMER[pi] = G::SLASH_TICKS;
            return;
        }
        // CanLayCrab: nothing else stands in the 64-unit square under her.
        let mut clear = true;
        let mut q = 0usize;
        while q < nprops {
            if q != pi && PROP_ACTIVE[q] != 0 && PROP_HEALTH[q] != 0 {
                let o = PROP_POS[q];
                if (o[0] - pos[0]).abs() < 32
                    && (o[2] - pos[2]).abs() < 32
                    && (o[1] - pos[1]).abs() < 64
                {
                    clear = false;
                }
            }
            q += 1;
        }
        if brood().can_lay(SIM_NOW, clear) {
            PROP_STATE[pi] = 7;
            PROP_AI_TIMER[pi] = G::LAY_TICKS;
            return;
        }
    }
    if phase == 2 {
        PROP_STATE[pi] = PROP_STATE_MOVE;
        prop_move_towards_point(m, movers, pi, aim, G::RUN_SPEED);
    } else {
        PROP_STATE[pi] = PROP_STATE_IDLE;
    }
}

/// `BIG_AE_MELEE_ATTACK1`: whatever she is fighting that stands in the box
/// 128 units in front of her (64 each side, 64 high) takes the slash; the
/// player is flung forward and up.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.gonarch.slash"]
unsafe fn gonarch_slash(
    pi: usize,
    pos: [i32; 3],
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
    nprops: usize,
) {
    let target = PROP_AI_TARGET[pi];
    let Some(at) = target_org(target, player_pos, nprops) else {
        return;
    };
    let yaw = prop_yaw_value(PROP_YAW[pi]);
    let (fx, fz) = (sincos::sin_q12(yaw), sincos::sin_q12((yaw + 1024) & 0x0fff));
    // a victim counts by its hull (16 around the player)
    if (at[0] - pos[0] - ((fx * 128) >> 12)).abs() > 80
        || (at[2] - pos[2] - ((fz * 128) >> 12)).abs() > 80
        || at[1] < pos[1] - 16
        || at[1] > pos[1] + 80
    {
        return;
    }
    damage_target(target, skill_hit(Sk::BigMommaSlash), pos, health, armor);
    if target == PROP_TARGET_PLAYER {
        add_view_punch(171, 0); // punchangle.x = 15
                                // velocity += forward * 220 + up 200 (units a second -> a tick)
        PENDING_GAUSS_SHOVE = [(fx * 11) >> 12, 10, (fz * 11) >> 12];
    }
}

/// `BIG_AE_LAY_CRAB`: a baby appears at her feet, woken from the stock cooked
/// beside her or remade from a corpse that has lain five seconds.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.gonarch.lay_baby"]
unsafe fn lay_baby(m: &Map, parent: usize, at: [i32; 3]) -> bool {
    let n = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
    let mut q = 0usize;
    while q < n
        && !(PROP_KIND[q] == 59
            && ((PROP_ACTIVE[q] == 0 && PROP_DORMANT[q] & PROP_RUNTIME_DORMANT_STOCK != 0)
                || (PROP_ACTIVE[q] != 0
                    && PROP_HEALTH[q] == 0
                    && SIM_NOW.wrapping_sub(PROP_DEATH_START[q]) > 100)))
    {
        q += 1;
    }
    if q >= n {
        return false;
    }
    prop_nav_cache_invalidate(q);
    PROP_HEALTH[q] = prop_start_health(59);
    PROP_DEATH_START[q] = 0; // alive: no flinch remembered yet
    PROP_STATE[q] = PROP_STATE_IDLE;
    PROP_AI_TIMER[q] = 0;
    PROP_SCRIPT_MODE[q] = 0;
    PROP_SCRIPT_LI[q] = u16::MAX;
    PROP_ANIM_CLIP[q] = PROP_ANIM_CLIP_FRESH;
    PROP_DORMANT[q] = 0;
    PROP_JUMP[q] = monsterjump::State::EMPTY;
    (*core::ptr::addr_of_mut!(PROP_FLIGHT)).release(q);
    PROP_ACTIVE[q] = 1;
    PROP_MAKER[q] = 0;
    PROP_NAME[q] = 0;
    PROP_AI_TARGET[q] = PROP_TARGET_NONE;
    // CBaseEntity::Create(.., pev->angles): the child faces where she does.
    PROP_YAW[q] = PROP_YAW[parent];
    prop_set_pos(m, &[], q, at);
    true
}

/// `BIG_AE_MORTAR_ATTACK`: the glob leaves her sack on the lob worked out when
/// the attack began.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.kit.gonarch.launch_mortar"]
unsafe fn launch_mortar(pos: [i32; 3]) {
    let start = [
        pos[0],
        pos[1] + crate::gonarch::MORTAR_MUZZLE_HEIGHT,
        pos[2],
    ];
    let slot = spawn_projectile_dir(PROJ_BMORTAR, 0, start, [0; 3], true);
    PROJECTILES[slot].vel = MORTAR_VEL;
    PROJECTILES[slot].remainder = [0; 3];
}

// Resident entry point: the human grunt is in its code kit (crate::kit), so the call goes in only
// while that kit is in RAM. A map without the kit has no grunt among its actors, so skipping is
// exact.
/// monster_human_grunt's think (`tick_grunt_kit`).
pub(crate) unsafe fn tick_grunt(
    m: &Map,
    movers: &[phys::Mover],
    sight: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
    nprops: usize,
) {
    if crate::kit::loaded(crate::kit::kits::GRUNT) {
        tick_grunt_kit(m, movers, sight, pi, player_pos, health, armor, nprops);
    }
}

// Resident entry points: the leech and the Gonarch are in their code kits (crate::kit), so each
// call goes in only while that kit is in RAM. A map without the kit places none of these
// monsters, so skipping is exact.
/// monster_leech's think (`tick_leech_kit`).
unsafe fn tick_leech(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    in_player_pvs: bool,
    health: &mut u16,
    armor: &mut u16,
) {
    if crate::kit::loaded(crate::kit::kits::LEECH) {
        tick_leech_kit(m, movers, pi, player_pos, in_player_pvs, health, armor);
    }
}

/// CBigMomma in combat (`tick_gonarch_kit`).
pub(crate) unsafe fn tick_gonarch(
    m: &Map,
    movers: &[phys::Mover],
    pi: usize,
    player_pos: [i32; 3],
    health: &mut u16,
    armor: &mut u16,
) {
    if crate::kit::loaded(crate::kit::kits::GONARCH) {
        tick_gonarch_kit(m, movers, pi, player_pos, health, armor);
    }
}
