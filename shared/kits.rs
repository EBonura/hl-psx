//! Code kits: game code only some maps run (late-game monsters and set pieces), linked as
//! fixed-address overlays and read from the disc with the map that needs it. A kit runs at the
//! world arena's head (the overlay host), and the map is staged after the kit's reserve, so a kit
//! costs RAM only on the maps that load it. `game/kits.txt` names each map's kit; the cook's
//! entity report checks it (hl-build), and the guest calls into a kit only while it is loaded.

/// No kit: the map runs only resident code.
pub const NONE: u8 = 0;
/// Armour, aircraft and water: monster_apache, monster_osprey, the func_tank family and
/// monster_leech (c3a1a has tanks and leeches) (`.text.overlay.2.*`).
pub const AIR: u8 = 2;
/// Xen giants: monster_gargantua and monster_nihilanth (`.text.overlay.3.*`).
pub const XEN: u8 = 3;
/// The Gonarch and her brood: monster_bigmomma (`.text.overlay.4.*`).
pub const BROOD: u8 = 4;

/// Bytes of the world arena's head a kit reserves: its overlay padded to whole sectors (the
/// core reads whole sectors). The link fails if a kit outgrows its reserve; the model audit
/// takes the reserve from the pool of every map that loads the kit.
pub const fn reserve_bytes(kit: u8) -> usize {
    match kit {
        AIR => 13 * 2048,
        XEN => 8 * 2048,
        BROOD => 4 * 2048,
        _ => 0,
    }
}

/// WORLD.PAK chunk id of kit `kit`'s code: `CHUNK_BASE + kit` (hl-build copies it into each of
/// the kit's maps' room clusters). Inside the room-alias range (1000..3100), uncompressed (below 3000).
pub const CHUNK_BASE: u32 = 2990;

/// The entity classes whose code is in each kit.
pub const CLASSES: [(&str, u8); 11] = [
    ("monster_apache", AIR),
    ("monster_osprey", AIR),
    ("func_tank", AIR),
    ("func_tanklaser", AIR),
    ("func_tankrocket", AIR),
    ("func_tankmortar", AIR),
    ("monster_leech", AIR),
    ("monster_gargantua", XEN),
    ("monster_nihilanth", XEN),
    ("monster_bigmomma", BROOD),
    // Her nodes: she follows the player into c4a2a and c4a2b and walks them there.
    ("info_bigmomma", BROOD),
];

/// The kit of entity class `class`, or [`NONE`].
pub fn kit_of_class(class: &str) -> u8 {
    let mut index = 0;
    while index < CLASSES.len() {
        if CLASSES[index].0 == class {
            return CLASSES[index].1;
        }
        index += 1;
    }
    NONE
}

/// The kit `table` (the text of `game/kits.txt`: `<map> <kit>` lines, `#` comments) gives
/// `map`, or [`NONE`] when the map is not listed.
pub fn kit_of_map(table: &str, map: &str) -> u8 {
    for line in table.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        if let (Some(name), Some(kit)) = (words.next(), words.next()) {
            if name == map {
                return kit.parse().unwrap_or(NONE);
            }
        }
    }
    NONE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lines_and_comments() {
        let table = "# comment\nc2a5 2\nc4a3 3 # nihilanth\n\n";
        assert_eq!(kit_of_map(table, "c2a5"), AIR);
        assert_eq!(kit_of_map(table, "c4a3"), XEN);
        assert_eq!(kit_of_map(table, "c1a2"), NONE);
    }

    #[test]
    fn reserves_are_whole_sectors() {
        for kit in [AIR, XEN, BROOD] {
            assert!(reserve_bytes(kit) > 0);
            assert_eq!(reserve_bytes(kit) % 2048, 0);
        }
        assert_eq!(reserve_bytes(NONE), 0);
        assert_eq!(kit_of_class("func_tank"), AIR);
        assert_eq!(kit_of_class("monster_zombie"), NONE);
    }
}
