//! Where a bullet lands on an actor changes what it does.
//!
//! Studio models tag every hitbox with a hit group. The retail game scales the
//! damage of a bullet by the group it strikes: a head hit multiplies by
//! `sk_monster_head`, the HECU helmet and the alien grunt's armour plates take
//! 20 off first. The cooker (`hl-content hitgroups`) writes each roster model's
//! runs of boxes per group; the game's build script keeps the runs named by
//! [`RULES`] and [`scale`] turns a hit into damage. Measured under the Xash3D
//! reference (glock 8, .357 40): zombie, vortigaunt and soldier heads take 24
//! and 120, the helmet takes 0 and 60, the agrunt's plates 0 and 20.

/// `HITGROUP_HEAD`.
pub const HEAD: u8 = 1;
/// `HITGROUP_CHEST`.
pub const CHEST: u8 = 2;
/// `HITGROUP_STOMACH`.
pub const STOMACH: u8 = 3;
/// Barney's actor type: his model's group 10 is a helmet, not the alien
/// grunt's plates, and his vest covers chest and stomach (CBarney::TraceAttack).
pub const BARNEY: u8 = 1;
/// The alien grunt's armour plates.
pub const ARMOR: u8 = 10;
/// The HECU grunt's helmet.
pub const HELMET: u8 = 11;
/// The tentacle's claw: its touch does the strike's damage (`CTentacle::HitTouch`).
pub const TENTACLE_CLAW: u8 = 3;
/// What armour and helmets absorb from one bullet.
pub const ABSORB: u16 = 20;

/// (actor model type, hit group) pairs the game acts on: the humanoid
/// walkers, whose groups were measured or share the studio layout of one that
/// was. Other models keep every box at face value until measured.
pub const RULES: &[(u8, u8)] = &[
    (0, HEAD),
    (1, HEAD),
    (1, CHEST),
    (1, STOMACH),
    (1, ARMOR),
    (5, HEAD),
    (8, HEAD),
    (8, HELMET),
    (9, HEAD),
    (10, HEAD),
    (10, ARMOR),
    // Gonarch: only her sack (group 1) is hurt by a bullet (CBigMomma::TraceAttack).
    (18, HEAD),
    (25, HEAD),
    (51, HEAD),
    (54, HEAD),
    (55, HEAD),
    // The tentacle's claw keeps bullets at face value (`scale`) and names the
    // boxes whose touch strikes.
    (50, TENTACLE_CLAW),
];

/// The damage of a bullet of `dmg` after it strikes `group`, with
/// `sk_monster_head` as `head`.
pub const fn scale(group: u8, dmg: u16, head: u16) -> u16 {
    match group {
        HEAD => dmg * head,
        HELMET => dmg.saturating_sub(ABSORB) * head,
        ARMOR => dmg.saturating_sub(ABSORB),
        _ => dmg,
    }
}

/// The group a box of model group `group` on actor type `ty` acts as:
/// Barney's group 10 is a helmet.
pub const fn rule_group(ty: u8, group: u8) -> u8 {
    if ty == BARNEY && group == ARMOR {
        HELMET
    } else {
        group
    }
}

/// `m_LastHitGroup` after a hit on `group` (a [`rule_group`]): a helmet hit is
/// a head shot (CBarney and CHGrunt::TraceAttack set HITGROUP_HEAD).
pub const fn last_hit_group(group: u8) -> u8 {
    if group == HELMET {
        HEAD
    } else {
        group
    }
}

/// The damage of a hit of `dmg` on model group `group` of actor type `ty`.
/// `club` is a crowbar strike (DMG_CLUB): Barney's vest halves bullets,
/// slashes and blasts but lets a club through; helmets and plates take 20 off
/// a club as off a bullet.
pub const fn scale_for(ty: u8, group: u8, dmg: u16, head: u16, club: bool) -> u16 {
    let group = rule_group(ty, group);
    if ty == BARNEY && (group == CHEST || group == STOMACH) {
        // flDamage / 2 on a float health; a half rounds up.
        if club {
            dmg
        } else {
            (dmg + 1) / 2
        }
    } else {
        scale(group, dmg, head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_measured_hits() {
        // glock (8) and .357 (40) on a head, a helmet and agrunt plates.
        assert_eq!([scale(HEAD, 8, 3), scale(HEAD, 40, 3)], [24, 120]);
        assert_eq!([scale(HELMET, 8, 3), scale(HELMET, 40, 3)], [0, 60]);
        assert_eq!([scale(ARMOR, 8, 3), scale(ARMOR, 40, 3)], [0, 20]);
        assert_eq!(scale(0, 8, 3), 8);
    }

    #[test]
    fn barney_vest_and_helmet() {
        // Vest: glock 8 -> 4, mp5 5 -> 3 (2.5), the crowbar's 10 passes.
        assert_eq!(scale_for(BARNEY, CHEST, 8, 3, false), 4);
        assert_eq!(scale_for(BARNEY, STOMACH, 5, 3, false), 3);
        assert_eq!(scale_for(BARNEY, CHEST, 10, 3, true), 10);
        // Helmet (his group 10): 20 off, then the head's 3.
        assert_eq!(scale_for(BARNEY, ARMOR, 8, 3, false), 0);
        assert_eq!(scale_for(BARNEY, ARMOR, 40, 3, false), 60);
        assert_eq!(last_hit_group(rule_group(BARNEY, ARMOR)), HEAD);
        // Other actors: chest and stomach at face value, group 10 is armour.
        assert_eq!(scale_for(5, CHEST, 8, 3, false), 8);
        assert_eq!(scale_for(10, ARMOR, 40, 3, false), 20);
        assert_eq!(last_hit_group(rule_group(10, ARMOR)), ARMOR);
        assert_eq!(scale_for(5, HEAD, 10, 3, true), 30);
    }
}
