//! Studio hit responses and the placement of broken brush fragments.

pub const IMPACT_KIND_WORLD: u8 = 0;
/// BLOOD_COLOR_RED: humans, and the barnacle.
pub const IMPACT_KIND_BLOOD: u8 = 1;
/// BLOOD_COLOR_YELLOW (the SDK's GREEN is the same palette index): headcrabs,
/// zombies and the Xen fauna.
pub const IMPACT_KIND_YBLOOD: u8 = 2;
/// DONT_BLEED: turrets, machines and scenery.
pub const IMPACT_KIND_NONE: u8 = 4;
/// TE_ARMOR_RICOCHET, a short flash and a sound at the impact.
pub const IMPACT_KIND_RICOCHET: u8 = 3;

/// RGB, particle count, spread, lifetime. The low two bits index the
/// burst. Machines share the world spark. Blood uses palette entries
/// 247 (red) and 195 (yellow).
#[inline(always)]
pub fn burst(kind: u8) -> [u8; 6] {
    const PRESETS: [[u8; 6]; 4] = [
        [232, 186, 82, 7, 44, 10],
        [103, 0, 0, 5, 28, 12],
        [203, 183, 15, 5, 28, 12],
        [255, 226, 153, 7, 44, 2],
    ];
    PRESETS[(kind & 3) as usize]
}

/// GoldSrc `BloodColor()` per actor type, from each monster's SDK Spawn().
pub fn prop_blood_kind(ty: u8) -> u8 {
    match ty {
        // headcrab, zombie, houndeye, bullsquid, vortigaunt, alien grunt,
        // controller, cockroach, gargantua, nihilanth, big momma, ichthyosaur,
        // flock, tentacle, vent zombie, snark, baby headcrab
        2 | 5 | 6 | 7 | 9 | 10 | 11 | 14 | 16 | 17 | 18 | 19 | 24 | 50 | 55 | 58 | 59 => {
            IMPACT_KIND_YBLOOD
        }
        // leech, G-Man, turrets, apache, Hazard Course hologram, tripmine,
        // osprey, gibs and scenery props
        13 | 15 | 20..=23 | 56 | 57 | 61..=75 | 77 | 108 | 109 => IMPACT_KIND_NONE,
        _ => IMPACT_KIND_BLOOD,
    }
}

/// Player traces here carry a positive hit before armour. CBarney and
/// CHGrunt emit a ricochet when the helmet absorbs it, leaving fractional
/// damage that rounds down to zero on the guest. A turret still sparks
/// normally and an unprotected hit keeps the target's blood colour.
#[inline(always)]
pub fn shot_impact(ty: u8, damage: u8) -> u8 {
    // CGMan::TraceAttack always emits UTIL_Ricochet, but still forwards
    // the full amount for scripted damage conditions.
    if damage == 0 || ty == crate::gman_damage::PROP_KIND {
        IMPACT_KIND_RICOCHET
    } else {
        prop_blood_kind(ty)
    }
}

/// R_BreakModel retries each fragment up to 32 times before giving up
/// on a brush embedded in solid world geometry.
#[inline(always)]
pub fn shard_spot(
    mut sample: impl FnMut() -> [i32; 3],
    mut solid: impl FnMut([i32; 3]) -> bool,
) -> Option<[i32; 3]> {
    for _ in 0..32 {
        let p = sample();
        if !solid(p) {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use hl_format::hitgroup::{scale_for, ARMOR, BARNEY, CHEST, HEAD, HELMET};

    #[test]
    fn embedded_shards_use_the_first_open_point_or_skip_after_32_tries() {
        for (first, attempts) in [(1, 1), (7, 7), (32, 32), (33, 32)] {
            let mut n = 0;
            let p = shard_spot(
                || {
                    n += 1;
                    [n, 42, -700]
                },
                |p| p[0] < first,
            );
            assert_eq!(p, (first <= 32).then_some([first, 42, -700]));
            assert_eq!(n, attempts);
        }
    }

    #[test]
    fn armor_flashes_for_two_ticks_and_machines_keep_the_long_burst() {
        assert_eq!(burst(IMPACT_KIND_NONE), burst(IMPACT_KIND_WORLD));
        assert_eq!(burst(IMPACT_KIND_NONE), [232, 186, 82, 7, 44, 10]);
        assert_eq!(burst(shot_impact(BARNEY, 0)), [255, 226, 153, 7, 44, 2]);
        assert_eq!(burst(shot_impact(BARNEY, 1)), [103, 0, 0, 5, 28, 12]);
        assert_eq!(burst(shot_impact(2, 1)), [203, 183, 15, 5, 28, 12]);
    }

    #[test]
    fn helmet_stops_the_pistol_but_not_a_magnum() {
        for (ty, group) in [(BARNEY, ARMOR), (8, HELMET)] {
            for hit in [8, 20] {
                assert_eq!(
                    shot_impact(ty, scale_for(ty, group, hit, 3, false) as u8),
                    IMPACT_KIND_RICOCHET
                );
            }
            assert_eq!(
                shot_impact(ty, scale_for(ty, group, 40, 3, false) as u8),
                IMPACT_KIND_BLOOD
            );
            assert_eq!(
                shot_impact(ty, scale_for(ty, HEAD, 8, 3, false) as u8),
                IMPACT_KIND_BLOOD
            );
        }
    }

    #[test]
    fn gman_ricochets_without_swallowing_script_conditions() {
        use crate::gman_damage::{take_damage, PROP_KIND};
        for hit in [8, 20, 40] {
            assert_eq!(shot_impact(PROP_KIND, hit), IMPACT_KIND_RICOCHET);
            let reaction = take_damage(100, hit);
            assert_eq!(reaction.health, 50);
            assert!(reaction.light_damage);
            assert_eq!(reaction.heavy_damage, hit >= 20);
        }
    }

    #[test]
    fn vest_flesh_and_machinery_keep_their_effects() {
        assert_eq!(
            shot_impact(BARNEY, scale_for(BARNEY, CHEST, 8, 3, false) as u8),
            IMPACT_KIND_BLOOD
        );
        assert_eq!(
            shot_impact(10, scale_for(10, ARMOR, 8, 3, false) as u8),
            IMPACT_KIND_RICOCHET
        );
        assert_eq!(
            shot_impact(10, scale_for(10, ARMOR, 40, 3, false) as u8),
            IMPACT_KIND_YBLOOD
        );
        assert_eq!(shot_impact(2, 8), IMPACT_KIND_YBLOOD);
        assert_eq!(shot_impact(21, 8), IMPACT_KIND_NONE);
    }
}
