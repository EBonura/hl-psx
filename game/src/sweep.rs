//! Test only (feature `logic-sweep`): in each of the opening's 18 maps, put the
//! player by every button, charger, touchable door and breakable in turn and
//! use, touch or hit it with ordinary input, then go on to the next map. A run
//! logs `HLPSX_SWEEP`, `LOGIC_STATE` and `LOGIC_COUNTER` to see what each did.
//! Never part of a shipping build.

use crate::map;
use crate::semantic_input::{self, Sample};

/// [logic index | tick of this try << 16 | pass << 28,
///  how it was reached | submodel << 8 | room << 24,
///  the record's counter (a breakable's health, a charger's juice)]
#[used]
pub static mut HLPSX_SWEEP: [u32; 3] = [0; 3];
static mut AT: (u8, usize, u16) = (0, 0, 0);
static mut ROOM: usize = usize::MAX;

/// The opening's maps are the first 18 rooms of the map list.
const ROOMS: usize = 18;
/// Ticks the map runs before the first try.
const SETTLE: u32 = 40;

/// The pass that tries this record, and how many ticks one try lasts.
unsafe fn try_of(m: &map::Map, li: usize) -> Option<(u8, u16)> {
    let rec = m.logic(li);
    Some(match rec.kind {
        map::LOGIC_FUNC_BUTTON => (0, 50),
        map::LOGIC_HEALTH_CHARGER | map::LOGIC_HEV_CHARGER => (0, 60),
        map::LOGIC_FUNC_DOOR
            if rec.flags != u8::MAX
                || rec.targetname == 0
                || rec.spawnflags & crate::SF_DOOR_USE_ONLY != 0 =>
        {
            (1, 40)
        }
        map::LOGIC_FUNC_BREAKABLE => (2, 220),
        _ => return None,
    })
}

/// Before the tick takes its input: the input of the current try, and the
/// next room once every record of this one had its turn.
#[inline(never)]
#[optimize(size)]
pub unsafe fn step(
    m: &map::Map,
    map_name: &str,
    nlogic: usize,
    nents: usize,
    now: u32,
    player: &mut crate::phys::Player,
    yaw: &mut u16,
    pitch: &mut i16,
    health: &mut u16,
    weapons: &mut crate::Arsenal,
) -> (Sample, Option<usize>) {
    let mut out = Sample {
        forward: 0,
        strafe: 0,
        turn: 0,
        look: 0,
        actions: 0,
    };
    *health = crate::PLAYER_START_HEALTH / 2;
    if now < SETTLE {
        AT = (0, 0, 0);
        ROOM = 0;
        while ROOM < crate::menu::MAPS.len() && crate::menu::MAPS[ROOM] != map_name {
            ROOM += 1;
        }
        crate::LOGIC_PLAYER_SUIT = 1;
        if !weapons.owns(crate::W_CROWBAR) {
            weapons.give_weapon(crate::W_CROWBAR);
            weapons.select(crate::W_CROWBAR);
        }
        return (out, None);
    }
    let (mut pass, mut li, mut t) = AT;
    if pass > 2 {
        HLPSX_SWEEP[0] = 3 << 28;
        return (out, (ROOM + 1 < ROOMS).then_some(ROOM + 1));
    }
    if t == 0 {
        while li < nlogic && !try_of(m, li).is_some_and(|(p, _)| p == pass) {
            li += 1;
        }
        if li >= nlogic {
            AT = (pass + 1, 0, 0);
            return (out, None);
        }
        let rec = m.logic(li);
        let mut found = 0;
        if let Some(ei) = crate::logic_valid_brush(rec.brush, nents) {
            if crate::LOGIC_STATE[li] != crate::LOGIC_STATE_REMOVED {
                found = place(m, &rec, ei, player, yaw, pitch);
            }
            HLPSX_SWEEP[1] =
                found as u32 | (m.entity(ei).submodel as u32) << 8 | (ROOM as u32) << 24;
        }
        if found == 0 {
            HLPSX_SWEEP[0] = li as u32 | (pass as u32) << 28;
            AT = (pass, li + 1, 0);
            return (out, None);
        }
    }
    let rec = m.logic(li);
    let ticks = try_of(m, li).map_or(1, |(_, n)| n);
    t += 1;
    HLPSX_SWEEP[2] = crate::LOGIC_COUNTER[li] as u32;
    HLPSX_SWEEP[0] = li as u32 | (t as u32) << 16 | (pass as u32) << 28;
    if t > 4 && t < ticks - 5 {
        let use_only = rec.spawnflags & crate::SF_DOOR_USE_ONLY != 0;
        match rec.kind {
            map::LOGIC_FUNC_DOOR if !use_only => out.forward = 127,
            map::LOGIC_FUNC_BREAKABLE => {
                out.forward = 127;
                out.actions = semantic_input::ACTION_ATTACK;
            }
            map::LOGIC_FUNC_DOOR | map::LOGIC_FUNC_BUTTON if t >= 8 => {}
            _ => out.actions = semantic_input::ACTION_USE,
        }
    }
    let broken = pass == 2 && crate::LOGIC_STATE[li] == crate::LOGIC_STATE_REMOVED;
    if t >= ticks || broken {
        li += 1;
        t = 0;
    }
    AT = (pass, li, t);
    (out, None)
}

/// Stand on the nearest free floor from which the brush can be used, facing
/// its nearest point. 2: nothing in the way, 1: something is, 0: no such spot.
#[inline(never)]
#[optimize(size)]
unsafe fn place(
    m: &map::Map,
    rec: &map::LogicEnt,
    ei: usize,
    player: &mut crate::phys::Player,
    yaw: &mut u16,
    pitch: &mut i16,
) -> i32 {
    let delta = crate::visibility_logic::mover_bounds_delta(
        crate::ent_draw_offset(ei),
        crate::ENT_CACHE[ei].origin,
    );
    let (lo, hi) = crate::scientist_logic::translated_use_bounds(rec.mins, rec.maxs, delta);
    let movers = core::slice::from_raw_parts(
        core::ptr::addr_of!(crate::MOVERS).cast::<crate::phys::Mover>(),
        crate::MOVER_COUNT.min(crate::MAX_ENTS + 1),
    );
    let mut best = 0i32;
    let mut want = 2i32;
    while want > 0 && best == 0 {
        let mut gap = 18i32;
        while gap <= 58 && best == 0 {
            let mut y = lo[1] - 40;
            while y <= hi[1] + 40 && best == 0 {
                let (x0, x1) = (lo[0] - gap, hi[0] + gap);
                let (z0, z1) = (lo[2] - gap, hi[2] + gap);
                let mut k = 0i32;
                while k < 4 && best == 0 {
                    // Each side, from its middle outwards.
                    let (a, b) = if k < 2 { (x0, x1) } else { (z0, z1) };
                    let mid = (a + b) / 2;
                    let mut off = 0i32;
                    while off <= (b - a) / 2 && best == 0 {
                        let mut s = -1i32;
                        while s <= 1 && best == 0 {
                            let along = mid + off * s;
                            let p = match k {
                                0 => [along, y, z0],
                                1 => [along, y, z1],
                                2 => [x0, y, along],
                                _ => [x1, y, along],
                            };
                            s += 2;
                            if !crate::scientist_logic::aabb_in_search_radius(
                                p,
                                lo,
                                hi,
                                crate::PLAYER_SEARCH_RADIUS,
                            ) || !crate::phys::probe_pos_free(m, p, false)
                                || !crate::phys::probe_pos_supported(m, p, false)
                                || !crate::phys::movers_clear_at_hull(m, movers, p, m.hull1_head)
                            {
                                continue;
                            }
                            let eye = [p[0], p[1] + crate::VIEW_HEIGHT, p[2]];
                            let near =
                                crate::scientist_logic::nearest_aabb_delta(eye, lo, hi);
                            // A little past the surface, so the ray meets it.
                            let mid = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2 - eye[i]);
                            let hit_it = rec.kind == map::LOGIC_FUNC_BREAKABLE;
                            let deep = if hit_it { 12 } else { 4 };
                            let to = [0, 1, 2]
                                .map(|i| eye[i] + near[i] + (mid[i] - near[i]).clamp(-deep, deep));
                            // A swing carries 32 units, use needs no line of sight.
                            let clear = match crate::phys::trace_line(m, movers, eye, to) {
                                Some(hit) => {
                                    hit.mover == ei as i32
                                        && (!hit_it
                                            || (0..3)
                                                .map(|i| (hit.pos[i] - eye[i]).pow(2))
                                                .sum::<i32>()
                                                <= 30 * 30)
                                }
                                None => !hit_it,
                            };
                            if want == 2 && !clear {
                                continue;
                            }
                            let d = [to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]];
                            player.pos = p;
                            player.crouch = false;
                            player.clear_velocity();
                            player.on_ground = false;
                            player.ground_mover = -1;
                            let flat = crate::isqrt_i32(d[0] * d[0] + d[2] * d[2]).max(1);
                            *yaw = crate::yaw_from_vec(d[0], d[2]);
                            *pitch = (d[1] * 652 / flat).clamp(-1000, 1000) as i16;
                            best = want;
                        }
                        off += 16;
                    }
                    k += 1;
                }
                y += 12;
            }
            gap += 10;
        }
        want -= 1;
    }
    best
}
