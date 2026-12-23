//! Code kits: game code only some maps run (late-game monsters and set pieces), linked as
//! fixed-address overlays and read from the disc with the map that needs them. Every kit has a
//! fixed place in the world arena's head (the overlay host): `offset` bytes in, with `slot` bytes
//! for its code. A map loads the kits it needs (`game/kits.txt`) as one image the cook composes
//! for it (its kits' code back to back, nothing else) at the end of its texture chunk; the load
//! copies each kit to its place, and the map is
//! staged after the image's reserve, so a kit costs RAM only on the maps that load it, and a map
//! pays only for its own kits. Two kits one map loads never share bytes (the cook checks every map's set); kits no map
//! loads together may share a place. The cook's entity report and the maps' cooked monsters
//! check the table (hl-build), and the guest calls into a kit only while it is loaded.

/// A set of kits: bit `i` is [`KITS`]`[i]`.
pub type Set = u32;

/// No kit: the map runs only resident code.
pub const NONE: Set = 0;

/// One code kit: its code is the link's `.text.kit.<name>.*` (and `.rodata.kit.<name>.*`).
pub struct Kit {
    /// Its name in `game/kits.txt` and in its link sections.
    pub name: &'static str,
    /// Bytes from the overlay host's start to its first byte.
    pub offset: usize,
    /// Bytes its code may take from `offset` (the link fails if it outgrows them).
    pub slot: usize,
    /// The entity classes whose code it holds: a map that places one needs the kit.
    pub classes: &'static [&'static str],
    /// The cooked monster types whose code it holds: a map with one among its actors, or one
    /// that can arrive with the player, needs the kit.
    pub types: &'static [u8],
}

/// Every kit, by bit. The places come from a search over the maps' sets (each map's kits apart,
/// the reserve growth weighed against each map's headroom, c4a1b's kits as before; a map reads
/// only its own kits' code, so a place costs no load time); a slot is the larger of the kit's
/// retail and development linked sizes plus 64 bytes, rounded up to 128.
pub const KITS: [Kit; 24] = [
    // AH-64 (monster_apache): flight, guns and rockets.
    Kit {
        name: "apache",
        offset: 40192,
        slot: 8576,
        classes: &["monster_apache"],
        types: &[23],
    },
    // V-22 (monster_osprey): path flight, grunt resupply and crash.
    Kit {
        name: "osprey",
        offset: 9216,
        slot: 4736,
        classes: &["monster_osprey"],
        types: &[61],
    },
    // The func_tank family: mounted guns, lasers, rockets and mortars.
    Kit {
        name: "tank",
        offset: 40320,
        slot: 6784,
        classes: &[
            "func_tank",
            "func_tanklaser",
            "func_tankrocket",
            "func_tankmortar",
        ],
        types: &[],
    },
    // monster_leech: its swim and bite.
    Kit {
        name: "leech",
        offset: 47744,
        slot: 5248,
        classes: &["monster_leech"],
        types: &[13],
    },
    // The Gonarch (monster_bigmomma): combat, her node walk (info_bigmomma: she follows the
    // player into c4a2a and c4a2b), laying and her mortar glob.
    Kit {
        name: "gonarch",
        offset: 10752,
        slot: 6528,
        classes: &["monster_bigmomma", "info_bigmomma"],
        types: &[18],
    },
    // monster_gargantua.
    Kit {
        name: "garg",
        offset: 9088,
        slot: 7040,
        classes: &["monster_gargantua"],
        types: &[16],
    },
    // monster_nihilanth.
    Kit {
        name: "nihilanth",
        offset: 17792,
        slot: 8320,
        classes: &["monster_nihilanth"],
        types: &[17],
    },
    // monster_human_grunt's think and its grenades.
    Kit {
        name: "grunt",
        offset: 16128,
        slot: 6400,
        classes: &[],
        types: &[8],
    },
    // monster_tentacle: its think, its hearing and its Use.
    Kit {
        name: "tentacle",
        offset: 0,
        slot: 5120,
        classes: &[],
        types: &[50],
    },
    // monster_houndeye: its schedule hooks and its sonic blast.
    Kit {
        name: "hound",
        offset: 0,
        slot: 7552,
        classes: &[],
        types: &[6],
    },
    // monster_sitting_scientist's think and idle talk.
    Kit {
        name: "seated",
        offset: 0,
        slot: 2304,
        classes: &[],
        types: &[25],
    },
    // The free movers' local move (monster_alien_controller and the ichthyosaur).
    Kit {
        name: "flyer",
        offset: 5120,
        slot: 2304,
        classes: &[],
        types: &[11, 19],
    },
    // The alien grunt's and the controller's attacks.
    Kit {
        name: "alien",
        offset: 7552,
        slot: 1536,
        classes: &[],
        types: &[10, 11],
    },
    // func_mortar_field: its Use and its shells.
    Kit {
        name: "mortar",
        offset: 0,
        slot: 2176,
        classes: &["func_mortar_field"],
        types: &[],
    },
    // func_pushable: its push, sweep, float, support and carry over a changelevel.
    Kit {
        name: "push",
        offset: 24704,
        slot: 10112,
        classes: &["func_pushable"],
        types: &[],
    },
    // monster_cockroach's think.
    Kit {
        name: "roach",
        offset: 34944,
        slot: 5248,
        classes: &["monster_cockroach"],
        types: &[14],
    },
    // monster_bullchicken: its schedule hooks, its meal and its spit.
    Kit {
        name: "squid",
        offset: 10240,
        slot: 5888,
        classes: &["monster_bullchicken"],
        types: &[7],
    },
    // monster_zombie's schedule hooks (the vent zombie's too).
    Kit {
        name: "zombie",
        offset: 7552,
        slot: 2688,
        classes: &["monster_zombie"],
        types: &[5, 55],
    },
    // The headcrab's and the baby headcrab's schedule hooks and leap.
    Kit {
        name: "crab",
        offset: 22528,
        slot: 2176,
        classes: &["monster_headcrab", "monster_babycrab"],
        types: &[2, 59],
    },
    // Texture-backed PA and Office speech. Shares c1a2 with beam poses.
    Kit {
        name: "radio",
        offset: 18432,
        slot: 4096,
        classes: &[],
        types: &[],
    },
    // The player studio trace is used on two maps. It occupies
    // the gap before the zombie kit, without moving the world.
    Kit {
        name: "beam",
        offset: 0,
        slot: 3072,
        classes: &[],
        types: &[],
    },
    // The HEV word copier is used only in maps with a room or video
    // directory. No grunt shares these rooms, including carried actors.
    Kit {
        name: "suit",
        offset: 16128,
        slot: 2048,
        classes: &[],
        types: &[],
    },
    // A funnel owns both particle flights and their full two-burst simulation.
    Kit {
        name: "funnel",
        offset: 34816,
        slot: 4608,
        classes: &["env_funnel"],
        types: &[],
    },
    // The inbound ride's hidden faces (`tram_cells`), above the seated scientist.
    Kit {
        name: "ride",
        offset: 2304,
        slot: 640,
        classes: &[],
        types: &[],
    },
];

/// Bit of the kit named `name` (a const: an unknown name fails the build).
pub const fn bit(name: &str) -> Set {
    match index_of(name) {
        Some(index) => 1 << index,
        None => panic!("no such code kit"),
    }
}

/// [`KITS`] index of the kit named `name`.
pub const fn index_of(name: &str) -> Option<usize> {
    let mut index = 0;
    while index < KITS.len() {
        if str_eq(KITS[index].name, name) {
            return Some(index);
        }
        index += 1;
    }
    None
}

const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub const APACHE: Set = bit("apache");
pub const OSPREY: Set = bit("osprey");
pub const TANK: Set = bit("tank");
pub const LEECH: Set = bit("leech");
pub const GONARCH: Set = bit("gonarch");
pub const GARG: Set = bit("garg");
pub const NIHILANTH: Set = bit("nihilanth");
pub const GRUNT: Set = bit("grunt");
pub const TENTACLE: Set = bit("tentacle");
pub const HOUND: Set = bit("hound");
pub const SEATED: Set = bit("seated");
pub const FLYER: Set = bit("flyer");
pub const ALIEN: Set = bit("alien");
pub const MORTAR: Set = bit("mortar");
pub const PUSH: Set = bit("push");
pub const ROACH: Set = bit("roach");
pub const SQUID: Set = bit("squid");
pub const ZOMBIE: Set = bit("zombie");
pub const CRAB: Set = bit("crab");
pub const BEAM: Set = bit("beam");
pub const RADIO: Set = bit("radio");
pub const FUNNEL: Set = bit("funnel");
pub const SUIT: Set = bit("suit");
pub const RIDE: Set = bit("ride");

/// Bytes of the world arena's head the kits in `set` reserve: the end of the last one's slot,
/// padded to whole sectors (the core reads whole sectors). The model audit takes it from the
/// pool of every map that loads the set.
pub const fn reserve_bytes(set: Set) -> usize {
    let mut end = 0;
    let mut index = 0;
    while index < KITS.len() {
        if set & (1 << index) != 0 && KITS[index].offset + KITS[index].slot > end {
            end = KITS[index].offset + KITS[index].slot;
        }
        index += 1;
    }
    end.div_ceil(2048) * 2048
}

/// Bytes a kit's piece takes in a map's kit image: its linked length (`linked_end` less its
/// `offset`) to a word. A map's image is its kits' pieces back to back in [`KITS`] order, with
/// nothing between them, so a map reads only its own kits' code whatever their places.
pub const fn piece_bytes(offset: usize, linked_end: usize) -> usize {
    (linked_end - offset).next_multiple_of(4)
}

/// The first two kits of `set` whose slots share bytes, if any.
pub fn overlap(set: Set) -> Option<(&'static str, &'static str)> {
    for (a, first) in KITS.iter().enumerate() {
        for (b, second) in KITS.iter().enumerate().skip(a + 1) {
            if set & (1 << a) != 0
                && set & (1 << b) != 0
                && first.offset < second.offset + second.slot
                && second.offset < first.offset + first.slot
            {
                return Some((first.name, second.name));
            }
        }
    }
    None
}

/// Marks a kit image at the end of a texture chunk. A kit map's stored texture chunk is the
/// textures as the pack stores them (compressed or not), zeros to a word boundary, the image
/// uncompressed, the textures' stored length (u32) and this word (hl-build `stage_pack_family`).
/// The map load reads the kits with the textures in one command and copies them out before the
/// textures decode, so they cost no decode time.
pub const TAIL_MAGIC: [u8; 4] = *b"HLKT";

/// Marks the load overlay's image at the very end of a room's stored texture chunk, after any
/// kit image (game/src/loadovl.rs): the stored bytes before it, zeros to a word boundary, the
/// image as the pack stores a chunk, zeros to a word boundary, the image's length and the length
/// before it (u32 each), then this word. Every room's texture chunk has one.
pub const LOAD_TAIL_MAGIC: [u8; 4] = *b"HLLO";

/// Bytes a load overlay image of `image` stored bytes adds to `stored` bytes before it.
pub const fn load_tail(stored: usize, image: usize) -> usize {
    stored.next_multiple_of(4) - stored + image.next_multiple_of(4) + 8 + LOAD_TAIL_MAGIC.len()
}

/// Bytes a kit image of `image` bytes adds to a stored texture chunk of `texture` bytes: the
/// padding to a word boundary, the image, the stored length and [`TAIL_MAGIC`].
pub const fn texture_tail(texture: usize, image: usize) -> usize {
    texture.next_multiple_of(4) - texture + image + 4 + TAIL_MAGIC.len()
}

/// The kits whose code an entity class needs.
pub fn kits_of_class(class: &str) -> Set {
    let mut set = NONE;
    for (index, kit) in KITS.iter().enumerate() {
        if kit.classes.contains(&class) {
            set |= 1 << index;
        }
    }
    set
}

/// The kits whose code a cooked monster type needs.
pub fn kits_of_type(ty: u8) -> Set {
    let mut set = NONE;
    for (index, kit) in KITS.iter().enumerate() {
        if kit.types.contains(&ty) {
            set |= 1 << index;
        }
    }
    set
}

/// The names in a set, for messages.
#[cfg(not(target_arch = "mips"))]
pub fn names(set: Set) -> String {
    let mut out = String::new();
    for (index, kit) in KITS.iter().enumerate() {
        if set & (1 << index) != 0 {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(kit.name);
        }
    }
    out
}

/// The kits `table` (the text of `game/kits.txt`: `<map> <kit>...` lines, `#` comments) gives
/// `map`, or an error naming a kit the table does not know.
#[cfg(not(target_arch = "mips"))]
pub fn kits_of_map(table: &str, map: &str) -> Result<Set, String> {
    for line in table.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut words = line.split_whitespace();
        if words.next() != Some(map) {
            continue;
        }
        let mut set = NONE;
        for name in words {
            match index_of(name) {
                Some(index) => set |= 1 << index,
                None => return Err(format!("game/kits.txt: {map} names unknown kit {name}")),
            }
        }
        return Ok(set);
    }
    Ok(NONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_lines_and_comments() {
        let table = "# comment\nc2a5 apache tank\nc4a3 garg nihilanth # boss\n\n";
        assert_eq!(kits_of_map(table, "c2a5"), Ok(APACHE | TANK));
        assert_eq!(kits_of_map(table, "c4a3"), Ok(GARG | NIHILANTH));
        assert_eq!(kits_of_map(table, "c1a2"), Ok(NONE));
        assert!(kits_of_map("c1a2 nothing\n", "c1a2").is_err());
    }

    #[test]
    fn reserves_are_whole_sectors_and_cover_every_slot() {
        assert_eq!(reserve_bytes(NONE), 0);
        for (index, kit) in KITS.iter().enumerate() {
            let reserve = reserve_bytes(1 << index);
            assert_eq!(reserve % 2048, 0);
            assert!(reserve >= kit.offset + kit.slot);
            assert_eq!(kit.offset % 128, 0);
        }
        assert_eq!(kits_of_class("func_tank"), TANK);
        assert_eq!(kits_of_class("monster_zombie"), ZOMBIE);
        assert_eq!(kits_of_type(16), GARG);
        assert_eq!(overlap(APACHE | TANK), Some(("apache", "tank")));
        assert_eq!(overlap(GARG | NIHILANTH), None);
        assert_eq!(texture_tail(8, 100), 108);
        assert_eq!(texture_tail(9, 100), 111);
    }
}
