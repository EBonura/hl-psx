#![no_std]

//! Canonical on-disc contract shared by the host cooker and PS1 runtime.
//!
//! This crate deliberately contains only constants and small `const` helpers:
//! depending on it does not allocate resident PS1 state or introduce a runtime
//! service. Keeping both sides on this contract makes format drift a compile
//! error instead of a visual/gameplay omission.

pub mod ambient;
pub mod anim_event;
pub mod beam;
pub mod hev;
pub mod hitgroup;
pub mod pack_slice;
pub mod pad;
pub mod pvs_pair;
pub mod room_budget;
pub mod skill;
pub mod snapshot;
pub mod title;
pub mod voice_window;
pub mod weapon_audio;

/// Gib models: break shards (CBreakable, TE_BREAKMODEL), monster gibs
/// (CGib) and env_shooter pieces. Each cooks as model type `FIRST` + its index
/// with its submodels as bodies, at most eight (the body mask is a byte),
/// spread over the non-empty ones when there are more.
pub mod gib_model {
    pub const FIRST: u8 = 78;
    pub const MODELS: [(&str, u8); 30] = [
        ("metalplategibs", 8),
        ("glassgibs", 7),
        ("computergibs", 8),
        ("woodgibs", 3),
        ("concrete_gibs", 8),
        ("fleshgibs", 4),
        ("cindergibs", 8),
        ("ceilinggibs", 4),
        ("rockgibs", 3),
        ("hgibs", 8),
        ("agibs", 4),
        ("mil_crategibs", 8),
        ("tech_crategibs", 8),
        ("ventgibs", 8),
        ("metalplategibs_dark", 8),
        ("office_gibs", 8),
        ("mbarrel", 5),
        ("med_crategibs", 8),
        ("bookgibs", 8),
        ("cactusgibs", 4),
        ("metalgibs", 5),
        ("garbagegibs", 8),
        ("webgibs", 3),
        ("catwalkgibs", 4),
        ("concretegibs", 3),
        ("wetfloorsign_gibs", 8),
        ("metalplategibs_green", 8),
        ("mechgibs", 5),
        ("bonegibs", 5),
        ("bleachbones", 5),
    ];
    /// A gib model type: the range right after `FIRST`. Model types past it are ordinary
    /// models again.
    pub const fn contains(ty: u8) -> bool {
        ty >= FIRST && ((ty - FIRST) as usize) < MODELS.len()
    }
    pub const METAL_PLATE: u8 = 0;
    pub const GLASS: u8 = 1;
    pub const HGIBS: u8 = 9;
    pub const AGIBS: u8 = 10;
    pub const METAL_PLATE_GREEN: u8 = 26;

    /// The index of a gib model by its file stem (any case).
    pub fn index_of(stem: &str) -> Option<u8> {
        MODELS
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(stem))
            .map(|i| i as u8)
    }
}

pub mod map {
    /// Type word bit 8: a human-model monster_generic with
    /// SF_GENERICMONSTER_NOTSOLID. The passive flag alone allows solid puppets.
    pub const PROP_GENERIC_NONSOLID: u16 = 0x0100;

    /// First of pull_needle, give_shot and return_needle in model-roster.txt.
    /// The scripted sitter has only five common slots before these clips.
    pub const fn heal_slot(ty: u8) -> Option<usize> {
        match ty {
            0 => Some(15),
            54 => Some(5),
            _ => None,
        }
    }

    /// The needle is a bodygroup with base 4. Retain both positions for loaded heads only.
    pub const fn visible_actor_bodies(ty: u8, mask: u8, clips: usize) -> u8 {
        let mask = if mask == 0 { 1 } else { mask };
        match heal_slot(ty) {
            Some(first) if first + 3 <= clips => mask | (mask << 4) | (mask >> 4),
            _ => mask,
        }
    }

    pub const SCIENTIST_CORPSE_POSES: [&str; 7] = [
        "lying_on_back",
        "lying_on_stomach",
        "dead_sitting",
        "dead_hang",
        "dead_table1",
        "dead_table2",
        "dead_table3",
    ];
    /// Dead props never cross transitions; their carry word stores a map-local
    /// static pose clip instead. The flag distinguishes old cooked corpses.
    pub const PROP_CORPSE_CLIP: u16 = 0x8000;

    pub const MAGIC_HLMA: u32 = u32::from_le_bytes(*b"HLMA");
    pub const MAGIC_HLMB: u32 = u32::from_le_bytes(*b"HLMB");
    pub const MAGIC_HLMC: u32 = u32::from_le_bytes(*b"HLMC");
    pub const MAGIC_HLMD: u32 = u32::from_le_bytes(*b"HLMD");
    pub const MAGIC_HLME: u32 = u32::from_le_bytes(*b"HLME");
    pub const MAGIC_HLMF: u32 = u32::from_le_bytes(*b"HLMF");
    pub const MAGIC_HLMG: u32 = u32::from_le_bytes(*b"HLMG");
    pub const MAGIC_HLMH: u32 = u32::from_le_bytes(*b"HLMH");
    pub const MAGIC_HLMJ: u32 = u32::from_le_bytes(*b"HLMJ");
    pub const MAGIC_HLMK: u32 = u32::from_le_bytes(*b"HLMK");
    pub const MAGIC_LATEST: u32 = MAGIC_HLMK;
    pub const MAGIC_LATEST_BYTES: [u8; 4] = *b"HLMK";

    /// HLMK reuses the clip header's legacy hull-0 word for an optional
    /// controller hull-2 root. Render hull-0 still uses render nodes.
    pub const CONTROLLER_HULL_ABSENT: i32 = i32::MIN;
    pub const fn controller_hull_head(magic: u32, reserved: i32) -> i32 {
        if magic == MAGIC_HLMK {
            reserved
        } else {
            CONTROLLER_HULL_ABSENT
        }
    }

    pub const LEGACY_HEADER_SIZE: usize = 52;
    pub const HEADER_SIZE: usize = 56;
    pub const HEADER_MAGIC_OFFSET: usize = 0;
    pub const HEADER_VERT_COUNT_OFFSET: usize = 4;
    pub const HEADER_TRI_COUNT_OFFSET: usize = 8;
    pub const HEADER_TEXTURE_COUNT_OFFSET: usize = 12;

    /// Texture entry width flags. An HLTX entry is `u16 w | u16 h | u16
    /// clut[16] | u8 pix4[w * h / 2]` unless the top bit of `w` is set, which
    /// marks the sky's 8 bit form: `u16 w | u16 h | u16 clut[256] | u8 pix8[w *
    /// h]`. With bit 14 also set the 256 entry palette is left out and the
    /// entry uses the one carried by the nearest earlier 8 bit entry of the
    /// chunk. Room textures are at most 128 wide, so neither bit is ever set
    /// by a 4 bit entry.
    pub const TEXTURE_ENTRY_8BIT: u16 = 0x8000;
    pub const TEXTURE_ENTRY_SHARED_CLUT: u16 = 0x4000;
    pub const TEXTURE_ENTRY_WIDTH_MASK: u16 = 0x3fff;
    pub const TEXTURE_CLUT_256_BYTES: usize = 512;

    /// One bounded entry from an HLTX texture blob. A shared 8-bit palette
    /// is valid only after this same blob uploaded its own palette.
    pub struct TextureEntry<'a> {
        pub width: u16,
        pub height: u16,
        pub eight_bit: bool,
        pub shared_clut: bool,
        pub clut: &'a [u8],
        pub pixels: &'a [u8],
        pub bytes: usize,
    }

    pub fn parse_texture_entry(data: &[u8], shared_clut_ready: bool) -> Option<TextureEntry<'_>> {
        let header = data.get(..4)?;
        let flags = u16::from_le_bytes([header[0], header[1]]);
        let width = flags & TEXTURE_ENTRY_WIDTH_MASK;
        let height = u16::from_le_bytes([header[2], header[3]]);
        let eight_bit = flags & TEXTURE_ENTRY_8BIT != 0;
        let shared_clut = eight_bit && flags & TEXTURE_ENTRY_SHARED_CLUT != 0;
        // The 8-bit allocator owns exactly half a page per sky face.
        if eight_bit && (width != 128 || height != 128 || (shared_clut && !shared_clut_ready)) {
            return None;
        }
        let clut_bytes = if eight_bit {
            if shared_clut {
                0
            } else {
                TEXTURE_CLUT_256_BYTES
            }
        } else {
            32
        };
        let pixels_start = 4usize.checked_add(clut_bytes)?;
        let pixels_len =
            (width as usize).checked_mul(height as usize)? / if eight_bit { 1 } else { 2 };
        let bytes = pixels_start.checked_add(pixels_len)?;
        let entry = data.get(..bytes)?;
        Some(TextureEntry {
            width,
            height,
            eight_bit,
            shared_clut,
            clut: &entry[4..pixels_start],
            pixels: &entry[pixels_start..bytes],
            bytes,
        })
    }
    pub const HEADER_FACE_COUNT_OFFSET: usize = 16;
    pub const HEADER_BSP_OFFSET: usize = 20;
    pub const HEADER_CLIP_OFFSET: usize = 24;
    pub const HEADER_ENTITY_OFFSET: usize = 28;
    pub const HEADER_TRAM_OFFSET: usize = 32;
    pub const HEADER_PROP_OFFSET: usize = 36;
    pub const HEADER_SKY_TEXTURE_OFFSET: usize = 40;
    pub const HEADER_NAV_OFFSET: usize = 44;
    pub const HEADER_LOGIC_OFFSET: usize = 48;
    pub const HEADER_WORLD_PIPELINE_OFFSET: usize = 52;

    /// Lane L5 section: the room's static decals and light styles. It sits
    /// where the census-only world pipeline header used to, at the offset the
    /// `HEADER_WORLD_PIPELINE_OFFSET` word holds (0 = none). Layout: magic,
    /// u16 n_decals, u8 n_defs, u8 atlas texture slot, u16 light-style offset
    /// (0 = none), u16 n_mover_decals, decals (even-aligned), mover decals,
    /// definitions, light styles.
    pub const L5_SECTION_MAGIC: [u8; 4] = *b"L5X2";
    pub const L5_SECTION_HEADER: usize = 12;
    /// u8 u, v, w, h (atlas cell), u8 half width, half height (world units),
    /// u8 r, g, b (vertex tint).
    pub const L5_DEF_BYTES: usize = 9;
    /// i16 pos[3], u16 PVS leaf, u16 code: definition (bits 0..4), right
    /// direction (5..9) and down direction (10..14), each one of the 26 cube
    /// neighbours (ternary x + 3 y + 9 z, 13 unused) the texture's u and v axes run;
    /// u32 clip window: the drawn rectangle of the decal's square, signed bytes
    /// left, right, top, bottom, each an edge's position from the centre in
    /// 127ths of the half extent (game decal_light.rs `clip_word`).
    pub const L5_DECAL_BYTES: usize = 14;
    /// A decal on a brush entity: i16 pos[3] in the entity's own frame, u16
    /// brush entity index, u16 code (as above, directions in that frame), u16
    /// PVS leaf at the entity's rest pose, u32 clip window (as above).
    pub const L5_MOVER_DECAL_BYTES: usize = 16;
    pub const WORLD_PIPELINE_MAGIC: u32 = u32::from_le_bytes(*b"WRP1");
    pub const WORLD_PIPELINE_VERSION: u16 = 9;
    pub const WORLD_PIPELINE_HEADER_SIZE: usize = 48;
    pub const WORLD_PIPELINE_ARRAY_OFFSETS_OFFSET: usize = 24;
    pub const WORLD_PIPELINE_CELL_SIZE: usize = 20;
    pub const WORLD_PIPELINE_LEAF_RANGE_SIZE: usize = 4;
    pub const WORLD_PIPELINE_LEAF_CELL_SIZE: usize = 2;
    // One aligned cell-local position record: packed XYZ, then the migration
    // source id. A selected cell transforms this contiguous range in one hot
    // run; packet commands use one-byte local indices exactly as the resident
    // scene contract requires.
    pub const WORLD_PIPELINE_VERTEX_SIZE: usize = 8;
    // Packet-ready GT4 command: four cell-local u8 vertex indices, four
    // light-palette indices, packed UVs, texture/policy bytes, then
    // migration-only source ids.
    pub const WORLD_PIPELINE_FACE_SIZE: usize = 24;
    pub const WORLD_PIPELINE_TEMPLATE_SIZE: usize = 0;
    pub const WORLD_PIPELINE_MAX_CELL_FACES: usize = 32;
    pub const WORLD_PIPELINE_MAX_CELL_VERTICES: usize = 255;

    // Native-patch loop-vertex topology flags. Each patch is four 5-byte
    // faceverts whose index word keeps its top two bits for per-slot flags:
    //   slot 3 bit 15 -> this patch is a triangle fallback record
    //   any slot bit 14 -> that slot's boundary edge crosses a retained
    //                      source vertex (a real T-junction)
    pub const LOOPVERT_INDEX_MASK: u16 = 0x3fff;
    pub const LOOPVERT_TRIANGLE_FLAG: u16 = 0x8000;
    pub const LOOPVERT_BLOCKED_EDGE_FLAG: u16 = 0x4000;

    pub const WORLD_CELL_STATIC_OPAQUE: u16 = 1 << 0;
    pub const WORLD_CELL_ORDER_PROVEN: u16 = 1 << 1;
    pub const WORLD_FACE_QUAD: u8 = 1 << 0;
    pub const FACE_WORLD_PIPELINE_OWNED: u16 = 1 << 15;
    /// A face's corner or patch count shares its half word with the face's draw-order offset.
    pub const FACE_COUNT_MASK: u16 = (1 << FACE_ORDER_SHIFT) - 1;
    pub const FACE_ORDER_SHIFT: u32 = 10;
    pub const FACE_ORDER_MASK: u16 = 0x1f;

    /// The draw-order offset of a face, in ordering-table buckets (positive is farther), as the
    /// bits beside its count: a signed five-bit number of bucket pairs.
    pub const fn face_order_field(offset: i32) -> Option<u16> {
        if offset % 2 != 0 || offset < -32 || offset > 30 {
            return None;
        }
        Some(((offset / 2) as u16 & FACE_ORDER_MASK) << FACE_ORDER_SHIFT)
    }

    /// The offset `face_order_field` stored in a count half word.
    #[inline(always)]
    pub const fn face_order_offset(count: u16) -> i32 {
        ((count << 1) as i16 >> 11) as i32 * 2
    }

    pub const WORLD_TEMPLATE_UV_OFFSET: usize = 0;
    pub const WORLD_TEMPLATE_LIGHT_OFFSET: usize = 8;
    pub const WORLD_TEMPLATE_TEXTURE_OFFSET: usize = 12;
    pub const WORLD_TEMPLATE_FLAGS_OFFSET: usize = 13;
    pub const WORLD_TEMPLATE_SOURCE_FACE_OFFSET: usize = 14;
    pub const WORLD_TEMPLATE_SOURCE_CORNER_OFFSET: usize = 16;

    /// Sky volumes (optional, any magic): the world model's CONTENTS_SKY
    /// leaf bounds, merged, as `i16 min[3] | i16 max[3] | u16 first_leaf |
    /// u16 leaf_count` in world axes (x, z, y), then the u16 visleaf indices
    /// (leaf - 1, the PVS bit) of the leaves whose sky faces lie on each box,
    /// padded to 4. Then `u32 box_count | u32 leaf_count | "SKB2"`, which
    /// ends where the door-occluder section begins (or at the end of the
    /// room). GoldSrc draws the sky only through sky brush faces in visible
    /// leaves; the runtime draws it through these volumes when one of their
    /// leaves is in the camera's PVS.
    pub const SKY_BOX_TAG: [u8; 4] = *b"SKB2";
    pub const SKY_BOX_RECORD_SIZE: usize = 16;

    /// Sparse lightstyle face record = u16 compact face | u16 slots |
    /// u16 data offset. `slots` holds the face's three style slots (1..31,
    /// 0 = none, used slots first) in 5-bit fields, slot `p` at bit `5 * p`.
    /// The face's item range (loop vertices, or raw triangles) and its pool
    /// flag are its FaceRec's `first`, `count` (times four for a native patch
    /// face) and flags.
    pub const DYNAMIC_FACE_RECORD_SIZE: usize = 6;
    pub const DYNAMIC_SLOT_BITS: u32 = 5;
    pub const DYNAMIC_SLOT_MASK: u16 = (1 << DYNAMIC_SLOT_BITS) - 1;
    /// The plane section holds two tables: first the planes whose Q14 normal
    /// is exactly +X, +Y or +Z, as their i32 Q27.5 distance alone
    /// (`AXIAL_PLANE_RECORD_SIZE`, word aligned), then every other plane as
    /// `i16 normal[3] | i32 dist_q5` (`PLANE_RECORD_SIZE`). The BSP header's
    /// plane count word is `generic | axial << 16`. A node or clipnode plane
    /// reference is `tag[15:14] | index[13:0]`: tag 0 indexes the generic
    /// table, tags 1..3 (+X, +Y, +Z) the axial one. A face group packs the
    /// same reference into `flip[15] | tag[14:13] | index[12:0]`.
    pub const PLANE_RECORD_SIZE: usize = 10;
    pub const AXIAL_PLANE_RECORD_SIZE: usize = 4;
    pub const PLANE_REF_TAG_SHIFT: u32 = 14;
    pub const PLANE_REF_INDEX_MASK: u16 = 0x3fff;
    pub const FACE_GROUP_FLIP: u16 = 0x8000;
    pub const FACE_GROUP_TAG_SHIFT: u32 = 13;
    pub const FACE_GROUP_INDEX_MASK: u16 = 0x1fff;
    /// Q14 unit length of a cooked plane normal component.
    pub const PLANE_NORMAL_ONE: i16 = 1 << 14;
    pub const FACE_GROUP_RECORD_SIZE: usize = 2;
    pub const NODE_RECORD_SIZE: usize = 6;
    pub const LEAF_RECORD_SIZE: usize = 8;
    /// FaceRec = u16 first | u16 count | u16 plane_group | u8 bounds[4] |
    /// u8 tex | u8 flags; the records start on a 4-byte boundary (see
    /// `faces_offset`), so each one is three aligned words. `bounds` holds the face's bounding sphere exactly:
    /// the centre as three signed byte offsets from the face's reference
    /// vertex, then the radius in whole units. A face whose offsets or radius
    /// do not fit a byte stores radius byte 0 and, in its first two bytes, an
    /// index into the wide bounds table (`i16 center[3] | u16 radius`) that
    /// follows the face records.
    pub const FACE_RECORD_SIZE: usize = 12;
    pub const FACE_BOUNDS_OFFSET: usize = 6;
    pub const FACE_TEX_OFFSET: usize = 10;
    pub const FACE_FLAGS_OFFSET: usize = 11;
    pub const WIDE_FACE_BOUNDS_RECORD_SIZE: usize = 8;
    /// Face flags whose `first` indexes the loop-vertex pool (loop and native
    /// patch faces). The reference vertex is that loop vertex's index; other
    /// faces use the first corner of their first raw triangle. Both indices
    /// are masked with `LOOPVERT_INDEX_MASK`.
    pub const FACE_FLAGS_LOOP_POOL: u8 = 0x01 | 0x10;
    pub const TRI_RECORD_SIZE: usize = 16;
    pub const LOOP_VERTEX_RECORD_SIZE: usize = 5;
    pub const CLIPNODE_RECORD_SIZE: usize = 6;
    /// EntRec = u16 submodel | u16 kind | i32 radius2 | i32 head |
    /// i16 origin[3] | i16 move[3] | i16 center[3] | u16 head0 |
    /// u16 leaf_start | u16 leaf_count; the records start word aligned, so
    /// every field is naturally aligned. A record whose move vector does not fit i16 sets
    /// `ENTITY_KIND_WIDE_MOVE` in its kind word and keeps, in move[0], a u16
    /// index into the wide move table (`i32 move[3]`) after the records. The
    /// count word before the records is `n_ents | n_wide << 16`.
    pub const ENTITY_RECORD_SIZE: usize = 36;
    pub const ENTITY_WIDE_MOVE_RECORD_SIZE: usize = 12;
    pub const ENTITY_KIND_WIDE_MOVE: u16 = 0x0080;
    /// A water surface need not supply liquid contents. Keep the two
    /// visual kinds one bit apart, independent of the wide movement flag.
    pub const ENTITY_KIND_WATER: u16 = 6;
    pub const ENTITY_KIND_EMPTY_WATER: u16 = ENTITY_KIND_WATER | 0x0040;
    pub const ENTITY_RADIUS2_OFFSET: usize = 4;
    pub const ENTITY_HEAD_OFFSET: usize = 8;
    pub const ENTITY_ORIGIN_OFFSET: usize = 12;
    pub const ENTITY_MOVE_OFFSET: usize = 18;
    pub const ENTITY_CENTER_OFFSET: usize = 24;
    pub const ENTITY_HEAD0_OFFSET: usize = 30;
    pub const ENTITY_LEAF_START_OFFSET: usize = 32;
    pub const ENTITY_LEAF_COUNT_OFFSET: usize = 34;
    pub const PROP_RECORD_SIZE: usize = 24;
    pub const SPRITE_RECORD_SIZE: usize = 16;
    pub const NAV_NODE_RECORD_SIZE: usize = 18;
    /// LogicRec = u8 kind | u8 use | u16 spawnflags | u16 targetname |
    /// u16 target | u16 killtarget | u16 brush | u16 first_aux | u8 aux_count |
    /// u8 flags | i16 wait | u16 delay | u16 speed | u16 arg0 | u16 arg1 |
    /// u8 sound0 | u8 sound1 | i16 origin[3] | i16 mins[3] | i16 maxs[3]. A
    /// record whose three vectors do not all fit i16 sets `LOGIC_KIND_WIDE`
    /// in its kind byte and keeps, at `LOGIC_ORIGIN_OFFSET`, a u16 index into
    /// the wide table (`i32 origin[3], mins[3], maxs[3]`) after the records.
    /// The section header is `u16 n_logic, n_aux, n_names, name_bytes, n_wide,
    /// 0` and starts word aligned, so the records' halfwords are aligned.
    pub const LOGIC_RECORD_SIZE: usize = 46;
    pub const LOGIC_SECTION_HEADER_SIZE: usize = 12;
    pub const LOGIC_WIDE_COUNT_OFFSET: usize = 8;
    pub const LOGIC_WIDE_RECORD_SIZE: usize = 36;
    pub const LOGIC_KIND_WIDE: u8 = 0x80;
    pub const LOGIC_ORIGIN_OFFSET: usize = 28;
    pub const LOGIC_MINS_OFFSET: usize = 34;
    pub const LOGIC_MAXS_OFFSET: usize = 40;

    /// Tram waypoint-count flag: next/alt/flags/name tables follow the
    /// per-waypoint fire-on-pass ids (hl-bsp collect_tram_graph).
    pub const TRAM_GRAPH_BIT: u16 = 0x8000;
    pub const TRAM_NODE_NONE: u16 = u16::MAX;
    pub const PATH_TRACK_DISABLED: u16 = 1;
    pub const PATH_TRACK_ALTREVERSE: u16 = 4;
    pub const PROP_SPLIT_FORMAT: u32 = 0x8000_0000;
    pub const CLIP_PLANE_TAG_MASK: u16 = 0xc000;
    pub const FACE_GROUP_BITS: u16 = 12;
    pub const FACE_GROUP_MASK: u16 = (1 << FACE_GROUP_BITS) - 1;

    pub const LEAF_MARK_COUNT_MASK: u16 = 0x3fff;
    pub const LEAF_LIQUID_SHIFT: u32 = 14;
    pub const LEAF_LIQUID_NONE: u8 = 0;
    pub const LEAF_LIQUID_WATER: u8 = 1;
    pub const LEAF_LIQUID_SLIME: u8 = 2;
    pub const LEAF_LIQUID_LAVA: u8 = 3;

    #[inline(always)]
    pub const fn header_size(magic: u32) -> usize {
        if matches!(magic, MAGIC_HLMH | MAGIC_HLMJ | MAGIC_HLMK) {
            HEADER_SIZE
        } else {
            LEGACY_HEADER_SIZE
        }
    }

    #[inline(always)]
    pub const fn supports_tagged_clip_planes(magic: u32) -> bool {
        matches!(
            magic,
            MAGIC_HLMB
                | MAGIC_HLMC
                | MAGIC_HLMD
                | MAGIC_HLME
                | MAGIC_HLMF
                | MAGIC_HLMG
                | MAGIC_HLMH
                | MAGIC_HLMJ
                | MAGIC_HLMK
        )
    }

    #[inline(always)]
    pub const fn supports_split_leaf_counts(magic: u32) -> bool {
        matches!(
            magic,
            MAGIC_HLMC
                | MAGIC_HLMD
                | MAGIC_HLME
                | MAGIC_HLMF
                | MAGIC_HLMG
                | MAGIC_HLMH
                | MAGIC_HLMJ
                | MAGIC_HLMK
        )
    }

    #[inline(always)]
    pub const fn supports_texture_animation(magic: u32) -> bool {
        matches!(
            magic,
            MAGIC_HLME | MAGIC_HLMF | MAGIC_HLMG | MAGIC_HLMH | MAGIC_HLMJ | MAGIC_HLMK
        )
    }

    #[inline(always)]
    pub const fn supports_dynamic_lightmaps(magic: u32) -> bool {
        matches!(magic, MAGIC_HLMG | MAGIC_HLMH | MAGIC_HLMJ | MAGIC_HLMK)
    }

    #[inline(always)]
    pub const fn supports_world_pipeline(magic: u32) -> bool {
        matches!(magic, MAGIC_HLMH | MAGIC_HLMJ | MAGIC_HLMK)
    }

    #[inline(always)]
    pub const fn pack_leaf_mark_count(mark_count: u16, liquid: u8) -> Option<u16> {
        if mark_count > LEAF_MARK_COUNT_MASK || liquid > LEAF_LIQUID_LAVA {
            None
        } else {
            Some(mark_count | ((liquid as u16) << LEAF_LIQUID_SHIFT))
        }
    }

    #[inline(always)]
    pub const fn leaf_mark_count(packed: u16) -> u16 {
        packed & LEAF_MARK_COUNT_MASK
    }

    #[inline(always)]
    pub const fn leaf_liquid(packed: u16) -> u8 {
        (packed >> LEAF_LIQUID_SHIFT) as u8
    }

    /// The header's face count word: face records in the low half, wide
    /// bounds records in the high half.
    #[inline(always)]
    pub const fn pack_face_counts(faces: usize, wide_bounds: usize) -> Option<u32> {
        if faces > u16::MAX as usize || wide_bounds > u16::MAX as usize {
            None
        } else {
            Some(faces as u32 | (wide_bounds as u32) << 16)
        }
    }

    #[inline(always)]
    pub const fn face_count(word: u32) -> usize {
        (word & 0xffff) as usize
    }

    #[inline(always)]
    pub const fn wide_face_bounds_count(word: u32) -> usize {
        (word >> 16) as usize
    }

    /// Offset of the first face record: the end of the face groups, padded to
    /// a 4-byte boundary.
    #[inline(always)]
    pub const fn faces_offset(face_groups_end: usize) -> usize {
        (face_groups_end + 3) & !3
    }

    /// Bytes of the face records plus the wide bounds table after them.
    #[inline(always)]
    pub const fn faces_section_size(word: u32) -> usize {
        face_count(word) * FACE_RECORD_SIZE
            + wide_face_bounds_count(word) * WIDE_FACE_BOUNDS_RECORD_SIZE
    }

    /// A vector as three i16, when every component fits.
    pub const fn narrow_vec3(v: [i32; 3]) -> Option<[i16; 3]> {
        let mut out = [0i16; 3];
        let mut axis = 0;
        while axis < 3 {
            if v[axis] < i16::MIN as i32 || v[axis] > i16::MAX as i32 {
                return None;
            }
            out[axis] = v[axis] as i16;
            axis += 1;
        }
        Some(out)
    }

    fn le_u16(d: &[u8], o: usize) -> Option<u16> {
        Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]))
    }

    fn le_i32(d: &[u8], o: usize) -> Option<i32> {
        Some(i32::from_le_bytes([
            *d.get(o)?,
            *d.get(o + 1)?,
            *d.get(o + 2)?,
            *d.get(o + 3)?,
        ]))
    }

    /// Three i16 at `o`, widened.
    pub fn read_narrow_vec3(d: &[u8], o: usize) -> Option<[i32; 3]> {
        Some([
            le_u16(d, o)? as i16 as i32,
            le_u16(d, o + 2)? as i16 as i32,
            le_u16(d, o + 4)? as i16 as i32,
        ])
    }

    fn read_wide_vec3(d: &[u8], o: usize) -> Option<[i32; 3]> {
        Some([le_i32(d, o)?, le_i32(d, o + 4)?, le_i32(d, o + 8)?])
    }

    /// Where a cooked map's entity records are: `(records, n_ents, n_wide)`.
    /// Host readers only; the runtime keeps its own unchecked offsets.
    pub fn entity_records(d: &[u8]) -> Option<(usize, usize, usize)> {
        let ent_off = le_i32(d, HEADER_ENTITY_OFFSET)? as u32 as usize;
        let n_models = le_i32(d, ent_off)? as u32 as usize;
        let counts = le_i32(d, ent_off + 4 + n_models * 8)? as u32;
        Some((
            ent_off + 8 + n_models * 8,
            (counts & 0xffff) as usize,
            (counts >> 16) as usize,
        ))
    }

    /// Entity `i`'s move vector (wide records resolved).
    pub fn entity_move(d: &[u8], records: usize, n_ents: usize, i: usize) -> Option<[i32; 3]> {
        let o = records + i * ENTITY_RECORD_SIZE;
        if le_u16(d, o + 2)? & ENTITY_KIND_WIDE_MOVE == 0 {
            return read_narrow_vec3(d, o + ENTITY_MOVE_OFFSET);
        }
        let wide = le_u16(d, o + ENTITY_MOVE_OFFSET)? as usize;
        read_wide_vec3(
            d,
            records + n_ents * ENTITY_RECORD_SIZE + wide * ENTITY_WIDE_MOVE_RECORD_SIZE,
        )
    }

    /// Where a cooked map's logic records are: `(records, n_logic, n_wide)`.
    pub fn logic_records(d: &[u8]) -> Option<(usize, usize, usize)> {
        let off = le_i32(d, HEADER_LOGIC_OFFSET)? as u32 as usize;
        Some((
            off + LOGIC_SECTION_HEADER_SIZE,
            le_u16(d, off)? as usize,
            le_u16(d, off + LOGIC_WIDE_COUNT_OFFSET)? as usize,
        ))
    }

    /// Logic record `i`'s `[origin, mins, maxs]` (wide records resolved).
    pub fn logic_vectors(
        d: &[u8],
        records: usize,
        n_logic: usize,
        i: usize,
    ) -> Option<[[i32; 3]; 3]> {
        let o = records + i * LOGIC_RECORD_SIZE;
        if *d.get(o)? & LOGIC_KIND_WIDE == 0 {
            return Some([
                read_narrow_vec3(d, o + LOGIC_ORIGIN_OFFSET)?,
                read_narrow_vec3(d, o + LOGIC_MINS_OFFSET)?,
                read_narrow_vec3(d, o + LOGIC_MAXS_OFFSET)?,
            ]);
        }
        let wide = le_u16(d, o + LOGIC_ORIGIN_OFFSET)? as usize;
        let w = records + n_logic * LOGIC_RECORD_SIZE + wide * LOGIC_WIDE_RECORD_SIZE;
        Some([
            read_wide_vec3(d, w)?,
            read_wide_vec3(d, w + 12)?,
            read_wide_vec3(d, w + 24)?,
        ])
    }

    /// A face's three light style slots in the record's 5-bit fields.
    pub const fn pack_dynamic_slots(slots: [u8; 3]) -> Option<u16> {
        let mut packed = 0u16;
        let mut p = 0;
        while p < 3 {
            if slots[p] as u16 > DYNAMIC_SLOT_MASK {
                return None;
            }
            packed |= (slots[p] as u16) << (DYNAMIC_SLOT_BITS * p as u32);
            p += 1;
        }
        Some(packed)
    }

    /// Slot `p` (0..3) of a record's packed slots.
    #[inline(always)]
    pub const fn dynamic_slot(packed: u16, p: usize) -> usize {
        ((packed >> (DYNAMIC_SLOT_BITS * p as u32)) & DYNAMIC_SLOT_MASK) as usize
    }

    /// The BSP header's plane count word.
    #[inline(always)]
    pub const fn pack_plane_counts(generic: usize, axial: usize) -> Option<u32> {
        if generic > PLANE_REF_INDEX_MASK as usize + 1 || axial > PLANE_REF_INDEX_MASK as usize + 1
        {
            None
        } else {
            Some(generic as u32 | (axial as u32) << 16)
        }
    }

    #[inline(always)]
    pub const fn generic_plane_count(word: u32) -> usize {
        (word & 0xffff) as usize
    }

    #[inline(always)]
    pub const fn axial_plane_count(word: u32) -> usize {
        (word >> 16) as usize
    }

    /// Bytes of both plane tables.
    #[inline(always)]
    pub const fn planes_section_size(word: u32) -> usize {
        axial_plane_count(word) * AXIAL_PLANE_RECORD_SIZE
            + generic_plane_count(word) * PLANE_RECORD_SIZE
    }

    /// 1..3 when a cooked Q14 normal is exactly +X, +Y or +Z, else 0.
    pub const fn axial_plane_tag(normal: [i16; 3]) -> u16 {
        match normal {
            [PLANE_NORMAL_ONE, 0, 0] => 1,
            [0, PLANE_NORMAL_ONE, 0] => 2,
            [0, 0, PLANE_NORMAL_ONE] => 3,
            _ => 0,
        }
    }

    /// The normal an axial tag (1..3) stands for.
    #[inline(always)]
    pub const fn axial_plane_normal(tag: u16) -> [i16; 3] {
        [
            if tag == 1 { PLANE_NORMAL_ONE } else { 0 },
            if tag == 2 { PLANE_NORMAL_ONE } else { 0 },
            if tag == 3 { PLANE_NORMAL_ONE } else { 0 },
        ]
    }

    /// A node or clipnode plane reference.
    pub const fn pack_plane_ref(tag: u16, index: usize) -> Option<u16> {
        if tag > 3 || index > PLANE_REF_INDEX_MASK as usize {
            None
        } else {
            Some(tag << PLANE_REF_TAG_SHIFT | index as u16)
        }
    }

    /// A face group: a plane reference and whether the face uses its back.
    pub const fn pack_face_group(plane_ref: u16, flipped: bool) -> Option<u16> {
        let index = plane_ref & PLANE_REF_INDEX_MASK;
        if index > FACE_GROUP_INDEX_MASK {
            return None;
        }
        let tag = plane_ref >> PLANE_REF_TAG_SHIFT;
        let flip = if flipped { FACE_GROUP_FLIP } else { 0 };
        Some(flip | tag << FACE_GROUP_TAG_SHIFT | index)
    }

    /// The plane reference inside a face group.
    #[inline(always)]
    pub const fn face_group_plane_ref(group: u16) -> u16 {
        ((group >> FACE_GROUP_TAG_SHIFT) & 3) << PLANE_REF_TAG_SHIFT
            | (group & FACE_GROUP_INDEX_MASK)
    }

    /// The four bounds bytes of a face whose sphere fits the short form, or
    /// None when it needs a wide record.
    pub const fn encode_face_bounds(
        center: [i16; 3],
        radius: u16,
        reference: [i16; 3],
    ) -> Option<[u8; 4]> {
        if radius == 0 || radius > u8::MAX as u16 {
            return None;
        }
        let mut out = [0u8; 4];
        let mut axis = 0;
        while axis < 3 {
            let delta = center[axis] as i32 - reference[axis] as i32;
            if delta < i8::MIN as i32 || delta > i8::MAX as i32 {
                return None;
            }
            out[axis] = delta as i8 as u8;
            axis += 1;
        }
        out[3] = radius as u8;
        Some(out)
    }

    /// The four bounds bytes that point at wide record `index`.
    pub const fn wide_face_bounds(index: u16) -> [u8; 4] {
        [index as u8, (index >> 8) as u8, 0, 0]
    }

    /// Radius from the second bounds halfword; 0 marks a wide record whose
    /// index is the first halfword.
    #[inline(always)]
    pub const fn face_bounds_radius(hi: u16) -> i32 {
        (hi >> 8) as i32
    }

    /// Centre of a short-form sphere from both bounds halfwords and the
    /// reference vertex.
    #[inline(always)]
    pub const fn face_bounds_center(lo: u16, hi: u16, reference: [i32; 3]) -> [i32; 3] {
        [
            reference[0] + lo as u8 as i8 as i32,
            reference[1] + (lo >> 8) as u8 as i8 as i32,
            reference[2] + hi as u8 as i8 as i32,
        ]
    }
}

pub mod logic {
    pub const BRUSH_NONE: u16 = u16::MAX;
    /// A brush trigger's `brush` word with this bit set (and not NONE) holds
    /// the compact hull-1 clip head of a trigger that is not its box.
    pub const BRUSH_SHAPE: u16 = 0x8000;

    pub const FUNC_DOOR: u8 = 1;
    pub const FUNC_BUTTON: u8 = 2;
    pub const TRIGGER_ONCE: u8 = 3;
    pub const TRIGGER_MULTIPLE: u8 = 4;
    pub const TRIGGER_RELAY: u8 = 5;
    pub const MULTI_MANAGER: u8 = 6;
    pub const TRIGGER_AUTO: u8 = 7;
    pub const TRIGGER_CHANGELEVEL: u8 = 8;
    pub const INFO_LANDMARK: u8 = 9;
    pub const TRIGGER_COUNTER: u8 = 10;
    pub const TRIGGER_CHANGETARGET: u8 = 11;
    pub const ITEM_SUIT: u8 = 12;
    pub const ITEM_BATTERY: u8 = 13;
    pub const TRIGGER_HURT: u8 = 14;
    pub const FUNC_TRACKTRAIN: u8 = 15;
    /// func_breakable (and a breakable func_pushable): `flags` = its shard
    /// model as a `gib_model` index + 1, 0 when that model is not cooked.
    pub const FUNC_BREAKABLE: u8 = 16;
    pub const TRIGGER_TELEPORT: u8 = 17;
    pub const TRIGGER_PUSH: u8 = 18;
    pub const TRIGGER_GRAVITY: u8 = 19;
    pub const HEALTH_CHARGER: u8 = 20;
    pub const HEV_CHARGER: u8 = 21;
    pub const MONSTERMAKER: u8 = 22;
    pub const WEAPON_PICKUP: u8 = 23;
    pub const SCRIPTED: u8 = 24;
    pub const SCRIPTED_HAS_IDLE: u8 = 0x80;
    pub const SCRIPTED_HAS_PLAY: u8 = 0x40;
    /// `trigger_hurt` record flag: GoldSrc's RadiationThink drives the Geiger
    /// counter from this volume even while the player is outside it.
    pub const TRIGGER_HURT_RADIATION: u8 = 0x01;
    /// `trigger_hurt` record flag: a negative `dmg` (Xen's healing pools).
    /// CTriggerHurt::HurtTouch then calls TakeHealth with the magnitude.
    pub const TRIGGER_HURT_HEALS: u8 = 0x02;
    /// `trigger_hurt` record flag: the damage type is `DMG_FALL` or `DMG_DROWN`,
    /// which the HEV suit does not absorb.
    pub const TRIGGER_HURT_BYPASS_ARMOUR: u8 = 0x04;
    /// `trigger_hurt` record flag: `DMG_POISON` (or `DMG_PARALYZE`), whose
    /// effect keeps hurting the player for a while after he leaves the volume.
    pub const TRIGGER_HURT_POISON: u8 = 0x08;
    /// The pulse includes half a point above arg0. Player armour is charged
    /// before the original game's integer health-loss conversion.
    pub const TRIGGER_HURT_HALF: u8 = 0x80;
    /// A TRIGGER_GRAVITY record that is really a func_friction volume: `arg0` is
    /// the friction fraction in Q12 rather than the gravity multiplier.
    pub const GRAVITY_FRICTION: u8 = 0x01;
    pub const FUNC_TRAIN: u8 = 25;
    pub const WEAPONSTRIP: u8 = 26;
    pub const ENV_MESSAGE: u8 = 27;
    /// `env_message` record flag: the campaign's last credits card (END3).
    /// Once it has shown, the port's end card follows (GoldSrc just stops).
    pub const ENV_MESSAGE_ENDS_GAME: u8 = 0x01;
    pub const ENV_FADE: u8 = 28;
    /// `env_fade` arg1 bit: the record is a `player_loadsaved`. It fades out
    /// (never in), shows its message at `maxs[0]` ticks and reloads after its
    /// wait word (CRevertSaved's messagetime and loadtime).
    pub const ENV_FADE_REVERT: u16 = 0x04;
    pub const MAP_FLAGS: u8 = 29;
    pub const CDTRACK: u8 = 30;
    pub const SENTENCE: u8 = 31;
    pub const AMBIENT: u8 = 32;
    /// `wait_ticks` holds unsigned 8.8 Hz, `speed` duration in 20 Hz ticks,
    /// `arg0` amplitude and `arg1` radius. Older cooks leave frequency zero.
    pub const ENV_SHAKE: u8 = 33;
    pub const WALL_TOGGLE: u8 = 34;
    pub const MULTISOURCE: u8 = 35;
    pub const ENV_GLOBAL: u8 = 36;
    pub const ENV_EXPLOSION: u8 = 37;
    /// func_tank family. `speed` = player fire cooldown ticks, `arg0` = the
    /// laser tank's env_laser name, `arg1` = master. Seven aux words carry
    /// CFuncTank's keys, angles in q12 turns, rates in q12 per 20 Hz tick:
    /// 0 (yawrate | pitchrate << 8, yawrange), 1 (pitchrange, yawtolerance |
    /// pitchtolerance << 8), 2 (firerate q8, persistence ticks | flags << 8),
    /// 3 (barrel x, barrel y), 4 (barrel z, damage or mortar magnitude),
    /// 5 (minRange, maxRange), 6 (yaw centre, pitch centre). Each
    /// func_tankcontrols volume that uses the tank (at most two) follows as
    /// three words: (min x, min y), (min z, max x), (max y, max z).
    pub const TANK: u8 = 38;
    /// Tank flags byte: bullet type (bits 0-1), spread index (2-4), class (5-6).
    pub const TANK_CLASS_SHIFT: u16 = 5;
    pub const TANK_CLASS_GUN: u16 = 0;
    pub const TANK_CLASS_LASER: u16 = 1;
    pub const TANK_CLASS_ROCKET: u16 = 2;
    pub const TANK_CLASS_MORTAR: u16 = 3;
    pub const TANK_AUX_COUNT: u8 = 7;
    pub const BEAM: u8 = 39;
    pub const ENV_SPARK: u8 = 40;
    pub const MONSTERCLIP: u8 = 41;
    pub const MOMENTARY: u8 = 42;
    pub const TRIGGER_TRANSITION: u8 = 43;
    pub const FUNC_ROTATING: u8 = 44;
    pub const FUNC_PENDULUM: u8 = 45;
    pub const MAP_SOUND: u8 = 46;
    pub const WALL_FRAME: u8 = 47;
    pub const FUNC_GUNTARGET: u8 = 48;
    pub const TRIGGER_ENDSECTION: u8 = 49;
    pub const ENV_RENDER: u8 = 50;
    pub const LIGHTSTYLE: u8 = 51;
    pub const ENV_BEVERAGE: u8 = 52;
    /// A monster's `TriggerTarget`, fired once when its `TriggerCondition`
    /// holds (CBaseMonster::FCheckAITrigger). `arg0` is the cooked actor
    /// index, `arg1` the condition, `speed` the monster's view-cone
    /// half-angle in 4096ths of a turn (sight conditions only).
    pub const MONSTER_TRIGGER: u8 = 53;
    /// func_mortar_field: `arg0`/`arg1` the x/y momentary controllers'
    /// names, `speed` m_iCount | m_fControl << 8, one aux word (m_flSpread,
    /// 0); the record's bounds are the field.
    pub const MORTAR_FIELD: u8 = 58;
    /// Monster-only launch volume; two aux words hold Q4 per-tick x/y/z velocity.
    pub const TRIGGER_MONSTERJUMP: u8 = 59;
    /// Blood emitter: arg0 amount, arg1 palette color, mins Q12 direction,
    /// speed packs per-map bloodspray/blood sprite IDs (255 = absent),
    /// maxs[0] is Q12 world units per original unit.
    pub const ENV_BLOOD: u8 = 60;
    /// Bubble brush: bounds, arg0 wire density, arg1 sprite, wait interval;
    /// two aux words hold Q4 current velocity and Q12 world scale.
    pub const ENV_BUBBLES: u8 = 61;
    /// One-shot funnel: arg1 flare6 sprite, flag 1 reverses flight; aux
    /// words contain Q12 world scale and signed original absolute Z height.
    pub const ENV_FUNNEL: u8 = 62;
    /// Acoustic point: arg0 scaled radius, arg1 original room type.
    pub const ENV_SOUND: u8 = 63;
    /// Authored ammunition box: arg0 is its original per-map ordinal;
    /// each aux pair is (Arsenal ammo slot, quantity).
    pub const WEAPONBOX: u8 = 64;
    /// Global func_pushable identity metadata. `brush` binds destination-owned
    /// geometry; `arg0` is the stable global id. No touch/use action or HP.
    pub const GLOBAL_PUSHABLE: u8 = 65;
    /// trigger_autosave: a touch volume (the record's bounds or brush) that
    /// keeps a save point in RAM when the player first touches it. `arg1` is
    /// its `master`.
    pub const TRIGGER_AUTOSAVE: u8 = 66;
    /// Identity of a func_breakable that carries a `globalname`: `brush`
    /// binds the breakable's geometry, `arg0` is its global id (bit 15 set).
    /// Breaking it marks the id dead; a later map's breakable with a dead id
    /// is not spawned (CBaseEntity GLOBAL_DEAD).
    pub const GLOBAL_BREAKABLE: u8 = 67;
    /// Inert equipment metadata: arg0 is the cooked grunt index, arg1 its authored weapons.
    pub const GRUNT_EQUIPMENT: u8 = 68;
    /// A `speaker` that announces from a sentence group (its `preset`, or a
    /// `message` naming a group): the group's banked lines are its aux
    /// targets, local voice ids (see `crate::ambient`).
    pub const SPEAKER: u8 = 69;

    // CBaseMonster TriggerCondition values (monsters.h AITRIGGER_*). The
    // cooker emits only the ones the runtime evaluates.
    pub const AITRIGGER_SEEPLAYER_ANGRY_AT_PLAYER: u16 = 1;
    pub const AITRIGGER_TAKEDAMAGE: u16 = 2;
    pub const AITRIGGER_HALFHEALTH: u16 = 3;
    pub const AITRIGGER_DEATH: u16 = 4;
    pub const AITRIGGER_SEEPLAYER_UNCONDITIONAL: u16 = 10;
    pub const AITRIGGER_SEEPLAYER_NOT_IN_COMBAT: u16 = 11;
    // Boss hooks sharing the record, above the SDK's condition range.
    /// CNihilanth::DyingThink: FireTargets(m_szDeadUse, USE_ON) once dead.
    pub const AITRIGGER_DEATH_USE_ON: u16 = 0x100;
    /// CNihilanth::CommandUse: USE_OFF touches `target` (m_szDeadTouch) with
    /// the player. The record carries the monster's targetname.
    pub const AITRIGGER_COMMAND_TOUCH: u16 = 0x101;
    /// CBigMomma's info_bigmomma walk starting at node `target`. `arg0` is
    /// the actor, or NODE_WALK_INCOMING for a Gonarch arriving by transition.
    pub const AITRIGGER_NODE_WALK: u16 = 0x102;
    pub const NODE_WALK_INCOMING: u16 = u16::MAX;
    /// COsprey's path_corner flight (FlyThink/Flight/DeployThink). `target`
    /// is the first corner, `targetname` the osprey (CommandUse starts a
    /// SF_WAITFORTRIGGER one), `speed` its spawnflags, `flags` the corner the
    /// chain loops back to; three aux words per corner: (x, y), (z, speed),
    /// (yaw q12, pitch q8 | roll q8 << 8), angles reflected like props.
    pub const AITRIGGER_FLY_PATH: u16 = 0x103;
    /// CApache's path_corner chain, laid out like AITRIGGER_FLY_PATH;
    /// `speed` its spawnflags (SF_WAITFORTRIGGER waits for a Use).
    pub const AITRIGGER_APACHE_PATH: u16 = 0x104;
    /// An info_bigmomma node: `targetname`, `target` = reachtarget,
    /// `arg0` = next node name, `arg1` = health, `speed` = radius,
    /// `delay_ticks` = reachdelay, `spawnflags` = RUN(1) | WAIT(2).
    pub const BIGMOMMA_NODE: u8 = 54;
    /// A targeted infodecal (CDecal::TriggerDecal): `arg0` = decal family
    /// << 8 | index in the resident atlas, `arg1` = impact tint kind.
    pub const INFODECAL: u8 = 55;
    /// gibshooter / env_shooter (CGibShooter): `arg0` = gib count, `arg1` =
    /// debris kind (low byte) | SHOOTER_CAN, `wait_ticks` = interval, `mins` =
    /// world gib velocity per tick, `flags` = its per-axis jitter (variance x
    /// velocity), `speed` = gib life in ticks (m_flGibLife). A sprite
    /// shooter (SHOOTER_SPRITE) keeps its sprite in `maxs`: map-local sprite
    /// id, draw word (as a placed sprite's: RGB555 colour times renderamt,
    /// rendermode << 16, renderfx << 24) and world half width. A model-gib
    /// shooter (SHOOTER_MODEL) keeps its gib model type and body count there.
    pub const SHOOTER: u8 = 56;
    /// `arg1` bit of a SHOOTER whose shootmodel is models/can.mdl.
    pub const SHOOTER_CAN: u16 = 0x100;
    /// `arg1` bit of an env_shooter whose shootmodel is a sprite.
    pub const SHOOTER_SPRITE: u16 = 0x200;
    /// `arg1` bit of an env_shooter whose shootmodel is a cooked gib model.
    pub const SHOOTER_MODEL: u16 = 0x400;
    /// `arg1` bit of an env_shooter whose pieces make bounce sounds (shootsounds 0..4:
    /// a material CBreakable::MaterialSoundRandom has samples for).
    pub const SHOOTER_SOUND: u16 = 0x10;
    /// trigger_camera (CTriggerCamera, static: no path): `origin` = the view,
    /// `target` = what it looks at, `mins` = that target's cooked position,
    /// `wait_ticks` = hold, `speed` = initial yaw (q12).
    pub const TRIGGER_CAMERA: u8 = 57;
    pub const INFOBM_RUN: u16 = 1;
    pub const INFOBM_WAIT: u16 = 2;

    /// Cooked-only func_button/func_rot_button bit (unused by GoldSrc):
    /// the button has health and responds to damage.
    pub const SF_BUTTON_SHOOTABLE: u16 = 0x8000;

    pub const USE_OFF: u8 = 0;
    pub const USE_ON: u8 = 1;
    pub const USE_TOGGLE: u8 = 3;

    // Stable public names retained by the runtime and cooker. The shorter
    // names above make the dense-ID invariant readable in this one canonical
    // definition; consumers import only these explicit semantic aliases.
    pub const LOGIC_BRUSH_NONE: u16 = BRUSH_NONE;
    pub const LOGIC_BRUSH_SHAPE: u16 = BRUSH_SHAPE;
    pub const LOGIC_FUNC_DOOR: u8 = FUNC_DOOR;
    pub const LOGIC_FUNC_BUTTON: u8 = FUNC_BUTTON;
    pub const LOGIC_TRIGGER_ONCE: u8 = TRIGGER_ONCE;
    pub const LOGIC_TRIGGER_MULTIPLE: u8 = TRIGGER_MULTIPLE;
    pub const LOGIC_TRIGGER_RELAY: u8 = TRIGGER_RELAY;
    pub const LOGIC_MULTI_MANAGER: u8 = MULTI_MANAGER;
    pub const LOGIC_TRIGGER_AUTO: u8 = TRIGGER_AUTO;
    pub const LOGIC_TRIGGER_CHANGELEVEL: u8 = TRIGGER_CHANGELEVEL;
    pub const LOGIC_INFO_LANDMARK: u8 = INFO_LANDMARK;
    pub const LOGIC_TRIGGER_COUNTER: u8 = TRIGGER_COUNTER;
    pub const LOGIC_TRIGGER_CHANGETARGET: u8 = TRIGGER_CHANGETARGET;
    pub const LOGIC_ITEM_SUIT: u8 = ITEM_SUIT;
    pub const LOGIC_ITEM_BATTERY: u8 = ITEM_BATTERY;
    pub const LOGIC_TRIGGER_HURT: u8 = TRIGGER_HURT;
    pub const LOGIC_TRIGGER_HURT_RADIATION: u8 = TRIGGER_HURT_RADIATION;
    pub const LOGIC_TRIGGER_HURT_HEALS: u8 = TRIGGER_HURT_HEALS;
    pub const LOGIC_TRIGGER_HURT_BYPASS_ARMOUR: u8 = TRIGGER_HURT_BYPASS_ARMOUR;
    pub const LOGIC_TRIGGER_HURT_POISON: u8 = TRIGGER_HURT_POISON;
    pub const LOGIC_TRIGGER_HURT_HALF: u8 = TRIGGER_HURT_HALF;
    pub const LOGIC_GRAVITY_FRICTION: u8 = GRAVITY_FRICTION;
    pub const LOGIC_FUNC_TRACKTRAIN: u8 = FUNC_TRACKTRAIN;
    pub const LOGIC_FUNC_BREAKABLE: u8 = FUNC_BREAKABLE;
    pub const LOGIC_TRIGGER_TELEPORT: u8 = TRIGGER_TELEPORT;
    pub const LOGIC_TRIGGER_PUSH: u8 = TRIGGER_PUSH;
    pub const LOGIC_TRIGGER_GRAVITY: u8 = TRIGGER_GRAVITY;
    pub const LOGIC_HEALTH_CHARGER: u8 = HEALTH_CHARGER;
    pub const LOGIC_HEV_CHARGER: u8 = HEV_CHARGER;
    pub const LOGIC_MONSTERMAKER: u8 = MONSTERMAKER;
    pub const LOGIC_WEAPON_PICKUP: u8 = WEAPON_PICKUP;
    pub const LOGIC_SCRIPTED: u8 = SCRIPTED;
    pub const LOGIC_SCRIPTED_HAS_IDLE: u8 = SCRIPTED_HAS_IDLE;
    pub const LOGIC_SCRIPTED_HAS_PLAY: u8 = SCRIPTED_HAS_PLAY;
    /// Script arg1 bit 15. Matching source idle and play names hold frame
    /// zero until the play gesture starts (CCineMonster::PossessEntity).
    pub const SCRIPT_IDLE_FROZEN: u16 = 0x8000;
    /// c1a1b only. The scanner's scripted_sequence arg1 retains walk (1)
    /// in the low byte and the extra sitter's native play slot + 1 above it.
    pub const SCANNER_SITTER_SLOT: u8 = 10;
    pub const SCANNER_SITTER_WALK: u16 = ((SCANNER_SITTER_SLOT as u16 + 1) << 8) | 1;
    pub const LOGIC_FUNC_TRAIN: u8 = FUNC_TRAIN;
    pub const LOGIC_WEAPONSTRIP: u8 = WEAPONSTRIP;
    pub const LOGIC_ENV_MESSAGE: u8 = ENV_MESSAGE;
    pub const LOGIC_ENV_MESSAGE_ENDS_GAME: u8 = ENV_MESSAGE_ENDS_GAME;
    pub const LOGIC_ENV_FADE: u8 = ENV_FADE;
    pub const LOGIC_ENV_FADE_REVERT: u16 = ENV_FADE_REVERT;
    pub const LOGIC_MAP_FLAGS: u8 = MAP_FLAGS;
    pub const LOGIC_CDTRACK: u8 = CDTRACK;
    pub const LOGIC_SENTENCE: u8 = SENTENCE;
    pub const LOGIC_AMBIENT: u8 = AMBIENT;
    pub const LOGIC_ENV_SHAKE: u8 = ENV_SHAKE;
    pub const LOGIC_WALL_TOGGLE: u8 = WALL_TOGGLE;
    pub const LOGIC_MULTISOURCE: u8 = MULTISOURCE;
    pub const LOGIC_ENV_GLOBAL: u8 = ENV_GLOBAL;
    pub const LOGIC_ENV_EXPLOSION: u8 = ENV_EXPLOSION;
    pub const LOGIC_TANK: u8 = TANK;
    pub const LOGIC_BEAM: u8 = BEAM;
    pub const LOGIC_ENV_SPARK: u8 = ENV_SPARK;
    pub const LOGIC_MONSTERCLIP: u8 = MONSTERCLIP;
    pub const LOGIC_MOMENTARY: u8 = MOMENTARY;
    pub const LOGIC_TRIGGER_TRANSITION: u8 = TRIGGER_TRANSITION;
    pub const LOGIC_FUNC_ROTATING: u8 = FUNC_ROTATING;
    pub const LOGIC_FUNC_PENDULUM: u8 = FUNC_PENDULUM;
    pub const LOGIC_MAP_SOUND: u8 = MAP_SOUND;
    pub const LOGIC_WALL_FRAME: u8 = WALL_FRAME;
    pub const LOGIC_FUNC_GUNTARGET: u8 = FUNC_GUNTARGET;
    pub const LOGIC_TRIGGER_ENDSECTION: u8 = TRIGGER_ENDSECTION;
    pub const LOGIC_ENV_RENDER: u8 = ENV_RENDER;
    pub const LOGIC_LIGHTSTYLE: u8 = LIGHTSTYLE;
    pub const LOGIC_ENV_BEVERAGE: u8 = ENV_BEVERAGE;
    pub const LOGIC_MONSTER_TRIGGER: u8 = MONSTER_TRIGGER;
    pub const LOGIC_MORTAR_FIELD: u8 = MORTAR_FIELD;
    pub const LOGIC_TRIGGER_MONSTERJUMP: u8 = TRIGGER_MONSTERJUMP;
    pub const LOGIC_BIGMOMMA_NODE: u8 = BIGMOMMA_NODE;
    pub const LOGIC_INFODECAL: u8 = INFODECAL;
    pub const LOGIC_SHOOTER: u8 = SHOOTER;
    pub const LOGIC_SHOOTER_CAN: u16 = SHOOTER_CAN;
    pub const LOGIC_SHOOTER_SPRITE: u16 = SHOOTER_SPRITE;
    pub const LOGIC_SHOOTER_MODEL: u16 = SHOOTER_MODEL;
    pub const LOGIC_SHOOTER_SOUND: u16 = SHOOTER_SOUND;
    pub const LOGIC_TRIGGER_CAMERA: u8 = TRIGGER_CAMERA;
    pub const LOGIC_ENV_BLOOD: u8 = ENV_BLOOD;
    pub const LOGIC_ENV_BUBBLES: u8 = ENV_BUBBLES;
    pub const LOGIC_ENV_FUNNEL: u8 = ENV_FUNNEL;
    pub const LOGIC_ENV_SOUND: u8 = ENV_SOUND;
    pub const LOGIC_WEAPONBOX: u8 = WEAPONBOX;
    pub const LOGIC_GLOBAL_PUSHABLE: u8 = GLOBAL_PUSHABLE;
    pub const LOGIC_TRIGGER_AUTOSAVE: u8 = TRIGGER_AUTOSAVE;
    pub const LOGIC_GLOBAL_BREAKABLE: u8 = GLOBAL_BREAKABLE;
    pub const LOGIC_GRUNT_EQUIPMENT: u8 = GRUNT_EQUIPMENT;
    pub const LOGIC_SPEAKER: u8 = SPEAKER;

    pub const KINDS: [u8; 68] = [
        FUNC_DOOR,
        FUNC_BUTTON,
        TRIGGER_ONCE,
        TRIGGER_MULTIPLE,
        TRIGGER_RELAY,
        MULTI_MANAGER,
        TRIGGER_AUTO,
        TRIGGER_CHANGELEVEL,
        INFO_LANDMARK,
        TRIGGER_COUNTER,
        TRIGGER_CHANGETARGET,
        ITEM_SUIT,
        ITEM_BATTERY,
        TRIGGER_HURT,
        FUNC_TRACKTRAIN,
        FUNC_BREAKABLE,
        TRIGGER_TELEPORT,
        TRIGGER_PUSH,
        TRIGGER_GRAVITY,
        HEALTH_CHARGER,
        HEV_CHARGER,
        MONSTERMAKER,
        WEAPON_PICKUP,
        SCRIPTED,
        FUNC_TRAIN,
        WEAPONSTRIP,
        ENV_MESSAGE,
        ENV_FADE,
        MAP_FLAGS,
        CDTRACK,
        SENTENCE,
        AMBIENT,
        ENV_SHAKE,
        WALL_TOGGLE,
        MULTISOURCE,
        ENV_GLOBAL,
        ENV_EXPLOSION,
        TANK,
        BEAM,
        ENV_SPARK,
        MONSTERCLIP,
        MOMENTARY,
        TRIGGER_TRANSITION,
        FUNC_ROTATING,
        FUNC_PENDULUM,
        MAP_SOUND,
        WALL_FRAME,
        FUNC_GUNTARGET,
        TRIGGER_ENDSECTION,
        ENV_RENDER,
        LIGHTSTYLE,
        ENV_BEVERAGE,
        MONSTER_TRIGGER,
        BIGMOMMA_NODE,
        INFODECAL,
        SHOOTER,
        TRIGGER_CAMERA,
        MORTAR_FIELD,
        TRIGGER_MONSTERJUMP,
        ENV_BLOOD,
        ENV_BUBBLES,
        ENV_FUNNEL,
        ENV_SOUND,
        WEAPONBOX,
        GLOBAL_PUSHABLE,
        TRIGGER_AUTOSAVE,
        GLOBAL_BREAKABLE,
        GRUNT_EQUIPMENT,
    ];
}

/// Set-piece monster sounds cooked into each map's audio bank. A map carries a
/// slot's sample only when it places (or a monstermaker makes) that class; the
/// cooker records slot -> bank id as aux words of the map's MAP_FLAGS record.
pub mod setpiece_audio {
    pub struct Sound {
        /// Entity class whose presence brings the sample into a map's bank.
        pub class: &'static str,
        /// Path below `valve/sound/`, lower case as the bank manifest keys it.
        pub path: &'static str,
        /// Kept on an owner-addressed loop voice rather than as a one-shot.
        pub looping: bool,
        /// 1 carries gameplay information and may lower the quality of the
        /// map's other effects to fit; 2 and 3 compete for rate like the rest but
        /// are dropped first; 4 is spare SPU RAM only (placed after the allocation,
        /// so no other sound loses rate for it).
        pub tier: u8,
    }

    const fn s(class: &'static str, path: &'static str, looping: bool, tier: u8) -> Sound {
        Sound {
            class,
            path,
            looping,
            tier,
        }
    }

    /// A one-shot that competes for rate with its ladder capped at [`CUE_CAP_HZ`]
    /// (tier 3), or takes spare SPU RAM only (tier 4); see [`Sound::tier`].
    const fn sc(class: &'static str, path: &'static str, tier: u8) -> Sound {
        Sound {
            class,
            path,
            looping: false,
            tier,
        }
    }

    /// Highest rate the tier-3 cues added after the original set are cooked at.
    pub const CUE_CAP_HZ: u32 = 6_000;

    /// First slot of the cues that use [`CUE_CAP_HZ`].
    pub const FIRST_CUE: usize = 41;

    pub const GARG_STOMP: u8 = 0;
    pub const GARG_FLAME: u8 = 1;
    pub const APACHE_GUN: u8 = 2;
    pub const NIH_BALL: u8 = 3;
    pub const NIH_TELE: u8 = 4;
    pub const APACHE_ROTOR: u8 = 5;
    pub const OSPREY_ROTOR: u8 = 6;
    pub const APACHE_ROCKET: u8 = 7;
    pub const GARG_STEP: u8 = 8;
    pub const GARG_FLAME_ON: u8 = 9;
    // Attack cues of the common monsters (tier 2): the telegraph and strike
    // sounds each species makes on its animation events.
    pub const HE_WARM1: u8 = 10;
    pub const HE_WARM3: u8 = 11;
    pub const SLV_BEAM: u8 = 12;
    pub const SLV_CLAW: u8 = 13;
    pub const ZO_CLAW: u8 = 14;
    pub const AG_FIRE: u8 = 15;
    pub const CON_ATTACK: u8 = 16;
    pub const BC_SPIT: u8 = 17;
    pub const BC_BITE: u8 = 18;
    pub const HG_MGUN: u8 = 19;
    pub const GARG_PAIN: u8 = 20;
    pub const NIH_PAIN: u8 = 21;
    pub const NIH_LAUGH: u8 = 22;
    pub const NIH_RECHARGE: u8 = 23;
    pub const NIH_ATTACK: u8 = 24;
    pub const GARG_FLAME_OFF: u8 = 25;
    pub const NIH_DIE: u8 = 26;
    // Alerts, growls and charge-ups (tier 3, spare SPU RAM only).
    pub const HE_ALERT: u8 = 27;
    pub const HE_HUNT: u8 = 28;
    pub const HE_GROWL: u8 = 29;
    pub const HE_GROWL2: u8 = 30;
    pub const SLV_CHARGE: u8 = 31;
    pub const AG_ALERT: u8 = 32;
    pub const CON_ALERT: u8 = 33;
    pub const BC_GROWL: u8 = 34;
    // Gonarch (tier 3): her attack cry, the sack on a mortar, a baby's birth,
    // a pain cry, a footfall and her death.
    pub const GON_ATTACK: u8 = 35;
    pub const GON_SACK: u8 = 36;
    pub const GON_BIRTH: u8 = 37;
    pub const GON_PAIN: u8 = 38;
    pub const GON_STEP: u8 = 39;
    pub const GON_DIE: u8 = 40;
    // Cries and effect sounds the original plays that the port used to leave out or
    // to cover with a wrong sample. Tier 3 here competes for rate with a ladder capped
    // at 6,000 Hz (so each costs little); tier 4 is spare SPU RAM only.
    // Sparks of a resting button or valve (CBaseButton::ButtonSpark -> DoSpark).
    pub const SPARK: u8 = 41;
    pub const HC_BITE: u8 = 42;
    pub const ZO_MISS: u8 = 43;
    pub const AG_PAIN: u8 = 44;
    pub const AG_DIE: u8 = 45;
    pub const AG_PUNCH: u8 = 46;
    pub const CON_PAIN: u8 = 47;
    pub const CON_DIE: u8 = 48;
    pub const ICHY_PAIN: u8 = 49;
    pub const ICHY_DIE: u8 = 50;
    pub const ICHY_ATTACK: u8 = 51;
    pub const ICHY_BITE: u8 = 52;
    pub const BCL_BITE: u8 = 53;
    pub const BCL_DIE: u8 = 54;
    pub const LEECH_BITE: u8 = 55;
    pub const ROACH_DIE: u8 = 56;
    pub const TU_DIE: u8 = 57;
    pub const TU_FIRE: u8 = 58;
    pub const SCI_PAIN: u8 = 59;
    pub const GARG_SLASH: u8 = 60;
    // The tentacle (CTentacle): its claw's bang and taps by its `sound` keyvalue
    // (0, the default, the silo's te_strike; 1 dirt's pl_dirt; the cooker reads the
    // keyvalue into the pseudo-classes).
    pub const TE_STRIKE: u8 = 61;
    pub const TE_DIRT: u8 = 62;
    pub const HC_IDLE: u8 = 63;
    pub const HC_ALERT: u8 = 64;
    pub const ZO_ALERT: u8 = 65;
    pub const ZO_IDLE: u8 = 66;
    pub const HE_IDLE: u8 = 67;
    pub const BC_IDLE: u8 = 68;
    pub const AG_IDLE: u8 = 69;
    pub const CON_IDLE: u8 = 70;
    pub const ICHY_IDLE: u8 = 71;
    pub const LEECH_ALERT: u8 = 72;
    pub const TU_ALERT: u8 = 73;
    pub const NPC_STEP1: u8 = 74;
    pub const NPC_STEP3: u8 = 75;
    // The tentacle's song (spare SPU RAM only).
    pub const TE_SING: u8 = 76;
    // Sounds a scripted sequence's clip plays on its studio events (1004 and 1008),
    // for the clips Unforeseen Consequences plays. The class is `@seq:` and the clip's
    // name: a map whose scripted_sequence plays or idles in that clip carries them.
    // The runtime plays them by bank id from the script's own event records.
    pub const SEQ_STAYBACK: u8 = 77;
    pub const SEQ_CATSCREAM: u8 = 78;
    pub const SEQ_DRAGOFF: u8 = 79;
    // The barnacle's cry as its tongue takes hold and its chewing (CBarnacle::BarnacleThink).
    pub const BCL_ALERT: u8 = 80;
    pub const BCL_CHEW: u8 = 81;
    // The bullsquid's spit landing (CSquidSpit::Touch).
    pub const BC_SPITHIT: u8 = 82;
    // The scientist's fear: SC_SCREAM's first line (CScientist::Scream) and SC_FEAR's
    // (TASK_SAY_FEAR), one sample each.
    pub const SCI_SCREAM: u8 = 83;
    pub const SCI_FEAR: u8 = 84;
    // The player's footsteps by surface (PM_PlayStepSound): the first two samples of
    // each family, right foot then left. Concrete stays the resident pl_step1/2. The
    // cooker brings a family in when the map has walkable faces of that material
    // (`@step_<family>`), ladders (`@step_ladder`) or water (`@step_water`: slosh,
    // wade, and the swim and splash sounds of PM_Jump and PM_PlayWaterSounds, which
    // are the wade samples at full volume).
    pub const STEP_METAL: u8 = 85;
    pub const STEP_DIRT: u8 = 87;
    pub const STEP_VENT: u8 = 89;
    pub const STEP_GRATE: u8 = 91;
    pub const STEP_TILE: u8 = 93;
    pub const STEP_SLOSH: u8 = 95;
    pub const STEP_WADE: u8 = 97;
    pub const STEP_LADDER: u8 = 99;
    // PM_CheckFalling's cry on a landing above PLAYER_MAX_SAFE_FALL_SPEED (every map).
    pub const FALLPAIN: u8 = 101;
    // func_breakable shard noises (CBreakable::DamageSound) on a hit that does not
    // break it, by material family: glass 3, metal 2 (metal1 and metal3, the two it
    // picks from), wood 3, concrete 3, flesh 6. Then the second break sample of
    // CBreakable::Die's pair per family (the first is the entity's own map sound).
    // The cooker brings a family in when the map has a breakable of that material
    // (`@break_<family>`, `@bust_<family>`). Common families first: the cue group
    // keeps a leading run of slots, so flesh goes first when a bank is full.
    pub const BREAK_GLASS: u8 = 102;
    pub const BREAK_METAL: u8 = 105;
    pub const BREAK_WOOD: u8 = 107;
    pub const BREAK_CONCRETE: u8 = 110;
    pub const BUST2_GLASS: u8 = 113;
    pub const BUST2_METAL: u8 = 114;
    pub const BUST2_WOOD: u8 = 115;
    pub const BUST2_CONCRETE: u8 = 116;
    pub const BUST2_FLESH: u8 = 117;
    pub const BREAK_FLESH: u8 = 118;
    // A glock or MP5 casing landing (TE_BOUNCE_SHELL: the client plays pl_shell1..3 on
    // its first hard bounce and one in four after; the port banks the first sample).
    pub const SHELL: u8 = 124;
    // The talk monsters' own lines (CTalkMonster::PlaySentence), the first line of each
    // group: Barney's greeting (FIdleHello), the stare reply (FIdleStare), "stop
    // shooting" (TASK_TLK_STOPSHOOTING), the kill remark (CBarney::GetSchedule), the
    // idle remark (FIdleSpeak), the wound lines (GetScheduleOfType's idle stand) and the
    // refusal to follow (TASK_CANT_FOLLOW); the scientist's fear of the player
    // (TASK_SAY_FEAR), the heal line (TASK_SAY_HEAL) and the refusal to follow. A map
    // brings them in when it places a talker that is not pre-disaster (`@barney_post`,
    // `@scientist_post`): a pre-disaster talker never fights, follows or heals.
    pub const BA_HELLO: u8 = 125;
    pub const BA_STARE: u8 = 126;
    pub const BA_SCARED: u8 = 127;
    pub const BA_KILL: u8 = 128;
    pub const BA_IDLE: u8 = 129;
    pub const BA_WOUND: u8 = 130;
    pub const BA_MORTAL: u8 = 131;
    pub const BA_STOP: u8 = 132;
    pub const SC_PLFEAR: u8 = 133;
    pub const SC_HEAL: u8 = 134;
    pub const SC_STOP: u8 = 135;
    // The cockroach's squash (CRoach::Killed, four deaths in five) and its skitter as it
    // runs off (PickNewDest, one time in ten).
    pub const ROACH_SMASH: u8 = 136;
    pub const ROACH_WALK: u8 = 137;
    /// Past the last line of speech (and the roach's).
    pub const LINES_END: u8 = 138;
    // Vortigaunt alert and idle. The audited c1a1b bank has the first full
    // sentences. Other banks may fit just a word of each.
    pub const SLV_ALERT: u8 = 138;
    pub const SLV_IDLE: u8 = 139;
    // The turret's ping, once a second while it searches (CBaseTurret::Ping).
    pub const TU_PING: u8 = 140;
    pub const BODY_SPLAT: u8 = 141;
    pub const SPARK5: u8 = 142;
    pub const SPARK6: u8 = 143;
    pub const NPC_STEP2: u8 = 144;
    pub const NPC_STEP4: u8 = 145;
    pub const EMPTY: u8 = 146;
    pub const BA_SMELL: u8 = 147;
    pub const SPARK2: u8 = 148;
    pub const SPARK3: u8 = 149;
    pub const SPARK4: u8 = 150;
    pub const COUNT: usize = 151;

    /// Indexed by slot; within a tier, earlier slots are kept first.
    pub const SOUNDS: [Sound; COUNT] = [
        s("monster_gargantua", "garg/gar_stomp1.wav", false, 1),
        s("monster_gargantua", "garg/gar_flamerun1.wav", true, 1),
        s("monster_apache", "turret/tu_fire1.wav", false, 1),
        s("monster_nihilanth", "x/x_ballattack1.wav", false, 1),
        s("monster_nihilanth", "x/x_teleattack1.wav", false, 1),
        s("monster_apache", "apache/ap_rotor2.wav", true, 2),
        s("monster_osprey", "apache/ap_rotor4.wav", true, 2),
        s("monster_apache", "weapons/rocket1.wav", false, 2),
        s("monster_gargantua", "garg/gar_step1.wav", false, 2),
        s("monster_gargantua", "garg/gar_flameon1.wav", false, 2),
        s("monster_houndeye", "houndeye/he_attack1.wav", false, 2),
        s("monster_houndeye", "houndeye/he_attack3.wav", false, 2),
        s("monster_alien_slave", "hassault/hw_shoot1.wav", false, 2),
        s("monster_alien_slave", "zombie/claw_strike1.wav", false, 2),
        s("monster_zombie", "zombie/claw_strike1.wav", false, 2),
        s("monster_alien_grunt", "agrunt/ag_fire1.wav", false, 2),
        s(
            "monster_alien_controller",
            "controller/con_attack2.wav",
            false,
            2,
        ),
        s(
            "monster_bullchicken",
            "bullchicken/bc_attack2.wav",
            false,
            2,
        ),
        s("monster_bullchicken", "bullchicken/bc_bite3.wav", false, 2),
        s("monster_human_grunt", "hgrunt/gr_mgun1.wav", false, 2),
        s("monster_gargantua", "garg/gar_pain1.wav", false, 3),
        s("monster_nihilanth", "x/x_pain1.wav", false, 3),
        s("monster_nihilanth", "x/x_laugh1.wav", false, 3),
        s("monster_nihilanth", "x/x_recharge1.wav", false, 3),
        s("monster_nihilanth", "x/x_attack1.wav", false, 3),
        s("monster_gargantua", "garg/gar_flameoff1.wav", false, 3),
        s("monster_nihilanth", "x/x_die1.wav", false, 3),
        s("monster_houndeye", "houndeye/he_alert2.wav", false, 3),
        s("monster_houndeye", "houndeye/he_hunt1.wav", false, 3),
        s("monster_houndeye", "houndeye/he_pain3.wav", false, 3),
        s("monster_houndeye", "houndeye/he_pain1.wav", false, 3),
        s("monster_alien_slave", "debris/zap4.wav", false, 3),
        s("monster_alien_grunt", "agrunt/ag_alert3.wav", false, 3),
        s(
            "monster_alien_controller",
            "controller/con_alert2.wav",
            false,
            3,
        ),
        s(
            "monster_bullchicken",
            "bullchicken/bc_attackgrowl.wav",
            false,
            3,
        ),
        s("monster_bigmomma", "gonarch/gon_attack1.wav", false, 3),
        s("monster_bigmomma", "gonarch/gon_sack1.wav", false, 3),
        s("monster_bigmomma", "gonarch/gon_birth1.wav", false, 3),
        s("monster_bigmomma", "gonarch/gon_pain2.wav", false, 3),
        s("monster_bigmomma", "gonarch/gon_step1.wav", false, 3),
        s("monster_bigmomma", "gonarch/gon_die1.wav", false, 3),
        sc("@button_spark", "buttons/spark1.wav", 3),
        sc(
            "monster_headcrab,monster_babycrab",
            "headcrab/hc_headbite.wav",
            3,
        ),
        sc("monster_zombie", "zombie/claw_miss1.wav", 3),
        sc("monster_alien_grunt", "agrunt/ag_pain1.wav", 3),
        sc("monster_alien_grunt", "agrunt/ag_die1.wav", 3),
        sc("monster_alien_grunt", "zombie/claw_strike1.wav", 3),
        sc("monster_alien_controller", "controller/con_pain1.wav", 3),
        sc("monster_alien_controller", "controller/con_die1.wav", 3),
        sc("monster_ichthyosaur", "ichy/ichy_pain2.wav", 3),
        sc("monster_ichthyosaur", "ichy/ichy_die2.wav", 3),
        sc("monster_ichthyosaur", "ichy/ichy_attack1.wav", 3),
        sc("monster_ichthyosaur", "ichy/ichy_bite1.wav", 3),
        sc("monster_barnacle", "barnacle/bcl_bite3.wav", 3),
        sc("monster_barnacle", "barnacle/bcl_die1.wav", 3),
        sc("monster_leech", "leech/leech_bite1.wav", 3),
        sc("monster_cockroach", "roach/rch_die.wav", 3),
        sc(
            "monster_sentry,monster_miniturret,monster_turret",
            "turret/tu_die.wav",
            3,
        ),
        sc("monster_turret", "turret/tu_fire1.wav", 3),
        sc("monster_scientist", "scientist/sci_pain1.wav", 3),
        sc("monster_gargantua", "zombie/claw_strike1.wav", 3),
        sc("@tentacle_silo", "tentacle/te_strike2.wav", 3),
        sc("@tentacle_dirt", "player/pl_dirt1.wav", 3),
        sc(
            "monster_headcrab,monster_babycrab",
            "headcrab/hc_idle1.wav",
            3,
        ),
        sc(
            "monster_headcrab,monster_babycrab",
            "headcrab/hc_alert1.wav",
            3,
        ),
        sc("monster_zombie", "zombie/zo_alert10.wav", 3),
        sc("monster_zombie", "zombie/zo_idle1.wav", 3),
        sc("monster_houndeye", "houndeye/he_idle1.wav", 3),
        sc("monster_bullchicken", "bullchicken/bc_idle1.wav", 3),
        sc("monster_alien_grunt", "agrunt/ag_idle1.wav", 4),
        sc("monster_alien_controller", "controller/con_idle1.wav", 4),
        sc("monster_ichthyosaur", "ichy/ichy_idle1.wav", 4),
        sc("monster_leech", "leech/leech_alert1.wav", 4),
        sc(
            "monster_sentry,monster_miniturret,monster_turret",
            "turret/tu_alert.wav",
            4,
        ),
        sc(
            "monster_scientist,monster_barney,monster_zombie,monster_gman",
            "common/npc_step1.wav",
            3,
        ),
        sc(
            "monster_scientist,monster_barney,monster_zombie,monster_gman",
            "common/npc_step3.wav",
            3,
        ),
        sc("monster_tentacle", "tentacle/te_sing1.wav", 4),
        sc("@seq:c1a0_catwalk", "scientist/c1a0_sci_stayback.wav", 3),
        sc("@seq:c1a0_catwalk", "scientist/c1a0_sci_catscream.wav", 3),
        sc("@seq:ceiling_dangle", "scientist/sci_dragoff.wav", 3),
        sc("monster_barnacle", "barnacle/bcl_alert2.wav", 3),
        sc("monster_barnacle", "barnacle/bcl_chew1.wav", 3),
        sc("monster_bullchicken", "bullchicken/bc_spithit1.wav", 3),
        sc("monster_scientist", "scientist/sci_fear1.wav", 3),
        sc("monster_scientist", "scientist/nooo.wav", 3),
        sc("@step_metal", "player/pl_metal1.wav", 3),
        sc("@step_metal", "player/pl_metal2.wav", 3),
        sc("@step_dirt", "player/pl_dirt1.wav", 3),
        sc("@step_dirt", "player/pl_dirt2.wav", 3),
        sc("@step_vent", "player/pl_duct1.wav", 3),
        sc("@step_vent", "player/pl_duct2.wav", 3),
        sc("@step_grate", "player/pl_grate1.wav", 3),
        sc("@step_grate", "player/pl_grate2.wav", 3),
        sc("@step_tile", "player/pl_tile1.wav", 3),
        sc("@step_tile", "player/pl_tile2.wav", 3),
        sc("@step_water,@step_slosh", "player/pl_slosh1.wav", 3),
        sc("@step_water,@step_slosh", "player/pl_slosh2.wav", 3),
        sc("@step_water", "player/pl_wade1.wav", 3),
        sc("@step_water", "player/pl_wade2.wav", 3),
        sc("@step_ladder", "player/pl_ladder1.wav", 3),
        sc("@step_ladder", "player/pl_ladder2.wav", 3),
        sc("@player", "player/pl_fallpain3.wav", 3),
        sc("@break_glass", "debris/glass1.wav", 3),
        sc("@break_glass", "debris/glass2.wav", 3),
        sc("@break_glass", "debris/glass3.wav", 3),
        sc("@break_metal", "debris/metal1.wav", 3),
        sc("@break_metal", "debris/metal3.wav", 3),
        sc("@break_wood", "debris/wood1.wav", 3),
        sc("@break_wood", "debris/wood2.wav", 3),
        sc("@break_wood", "debris/wood3.wav", 3),
        sc("@break_concrete", "debris/concrete1.wav", 3),
        sc("@break_concrete", "debris/concrete2.wav", 3),
        sc("@break_concrete", "debris/concrete3.wav", 3),
        sc("@bust_glass", "debris/bustglass2.wav", 3),
        sc("@bust_metal", "debris/bustmetal2.wav", 3),
        sc("@bust_wood", "debris/bustcrate2.wav", 3),
        sc("@bust_concrete", "debris/bustconcrete2.wav", 3),
        sc("@bust_flesh", "debris/bustflesh2.wav", 3),
        sc("@break_flesh", "debris/flesh1.wav", 3),
        sc("@break_flesh", "debris/flesh2.wav", 3),
        sc("@break_flesh", "debris/flesh3.wav", 3),
        sc("@break_flesh", "debris/flesh5.wav", 3),
        sc("@break_flesh", "debris/flesh6.wav", 3),
        sc("@break_flesh", "debris/flesh7.wav", 3),
        sc("@player", "player/pl_shell1.wav", 3),
        sc("@barney_post", "barney/hellonicesuit.wav", 3),
        sc("@barney_post", "barney/yup.wav", 3),
        sc("@barney_post", "barney/donthurtem.wav", 3),
        sc("@barney_post", "barney/ba_gotone.wav", 3),
        sc("@barney_post", "barney/whatisthat.wav", 3),
        sc("@barney_post", "barney/imhit.wav", 3),
        sc("@barney_post", "barney/imdead.wav", 3),
        sc("@barney_post", "barney/stop1.wav", 3),
        sc("@scientist_post", "scientist/whatyoudoing.wav", 3),
        sc("@scientist_post", "scientist/heal1.wav", 3),
        sc("@scientist_post", "scientist/stop1.wav", 3),
        sc("monster_cockroach", "roach/rch_smash.wav", 3),
        sc("monster_cockroach", "roach/rch_walk.wav", 4),
        sc("monster_alien_slave", "aslave/slv_alert3.wav", 3),
        sc("monster_alien_slave", "aslave/slv_word1.wav", 3),
        sc("monster_miniturret", "turret/tu_ping.wav", 3),
        // Alias the map's original one-shot wherever it already exists.
        sc("@landing", "common/bodysplat.wav", 3),
        // Bind the late one-shots only on maps that could bank the pair.
        sc("@computer", "buttons/spark5.wav", 3),
        sc("@computer", "buttons/spark6.wav", 3),
        sc("@running", "common/npc_step2.wav", 3),
        sc("@running", "common/npc_step4.wav", 3),
        sc("@empty", "weapons/357_cock1.wav", 3),
        sc("@office", "barney/stench.wav", 3),
        sc("@spark", "buttons/spark2.wav", 3),
        sc("@spark", "buttons/spark3.wav", 3),
        sc("@spark", "buttons/spark4.wav", 3),
    ];
}

/// Where each CD track's music lives on the disc.
///
/// A map names a CD track (2..=28; track 1 was the data track of the
/// original disc). The music is XA-ADPCM: four songs share one 37.8 kHz stereo
/// file as interleaved channels, so a song costs a quarter of a CD-DA track.
/// Songs of similar length share a file because every song in a file takes
/// the longest one's space.
pub mod music {
    pub const FIRST_TRACK: u8 = 2;
    pub const LAST_TRACK: u8 = 28;
    /// Songs per file: the interleave stride of 37.8 kHz stereo at single speed.
    pub const SONGS_PER_FILE: usize = 4;
    pub const FILE_COUNT: usize = 7;
    /// Root-directory names, in file order. Each file's XA file number in the
    /// sector subheaders is its index plus one.
    pub const FILE_NAMES: [&str; FILE_COUNT] = [
        "MUSIC1.XA",
        "MUSIC2.XA",
        "MUSIC3.XA",
        "MUSIC4.XA",
        "MUSIC5.XA",
        "MUSIC6.XA",
        "MUSIC7.XA",
    ];
    /// `FILES[file][channel]` is the CD track whose song that channel holds
    /// (0 marks an unused slot). Tracks are grouped by length, longest first.
    pub const FILES: [[u8; SONGS_PER_FILE]; FILE_COUNT] = [
        [3, 2, 12, 17],
        [15, 19, 23, 10],
        [18, 6, 25, 5],
        [9, 20, 21, 11],
        [22, 24, 14, 4],
        [26, 13, 7, 27],
        [16, 8, 28, 0],
    ];

    /// The XA file number of file index `file`.
    pub const fn file_number(file: usize) -> u8 {
        file as u8 + 1
    }

    /// File index and channel of `track`, if the disc has its song.
    pub const fn locate(track: u8) -> Option<(usize, u8)> {
        if track == 0 {
            return None;
        }
        let mut file = 0;
        while file < FILE_COUNT {
            let mut channel = 0;
            while channel < SONGS_PER_FILE {
                if FILES[file][channel] == track {
                    return Some((file, channel as u8));
                }
                channel += 1;
            }
            file += 1;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{logic, map};

    #[test]
    fn texture_entry_bounds_the_full_palette_and_pixels() {
        let mut sky = [0u8; 4 + map::TEXTURE_CLUT_256_BYTES + 128 * 128];
        sky[..2].copy_from_slice(&(128 | map::TEXTURE_ENTRY_8BIT).to_le_bytes());
        sky[2..4].copy_from_slice(&128u16.to_le_bytes());
        assert!(map::parse_texture_entry(&sky[..36], false).is_none());
        assert!(map::parse_texture_entry(&sky[..515], false).is_none());
        assert!(map::parse_texture_entry(&sky[..sky.len() - 1], false).is_none());
        let parsed = map::parse_texture_entry(&sky, false).unwrap();
        assert_eq!(parsed.clut.len(), 512);
        assert_eq!(parsed.pixels.len(), 128 * 128);
        assert_eq!(parsed.bytes, sky.len());
    }

    #[test]
    fn sky_entry_rejects_page_overlap_and_foreign_shared_palette() {
        let mut sky = [0u8; 4 + map::TEXTURE_CLUT_256_BYTES + 128 * 128];
        sky[..2].copy_from_slice(&(256 | map::TEXTURE_ENTRY_8BIT).to_le_bytes());
        sky[2..4].copy_from_slice(&128u16.to_le_bytes());
        assert!(map::parse_texture_entry(&sky, false).is_none());
        sky[..2].copy_from_slice(&(128 | map::TEXTURE_ENTRY_8BIT).to_le_bytes());
        sky[2..4].copy_from_slice(&129u16.to_le_bytes());
        assert!(map::parse_texture_entry(&sky, false).is_none());

        sky[..2].copy_from_slice(
            &(128 | map::TEXTURE_ENTRY_8BIT | map::TEXTURE_ENTRY_SHARED_CLUT).to_le_bytes(),
        );
        sky[2..4].copy_from_slice(&128u16.to_le_bytes());
        let shared = &sky[..4 + 128 * 128];
        assert!(map::parse_texture_entry(shared, false).is_none());
        assert!(map::parse_texture_entry(shared, true)
            .unwrap()
            .clut
            .is_empty());
    }

    #[test]
    fn latest_format_is_supported_by_every_version_gate() {
        for magic in [map::MAGIC_HLMA, map::MAGIC_HLMH, map::MAGIC_HLMJ] {
            assert_eq!(
                map::controller_hull_head(magic, 123),
                map::CONTROLLER_HULL_ABSENT
            );
        }
        assert_eq!(map::controller_hull_head(map::MAGIC_HLMK, 123), 123);
        assert_eq!(map::controller_hull_head(map::MAGIC_HLMK, -2), -2);
        assert_eq!(
            map::controller_hull_head(map::MAGIC_HLMK, map::CONTROLLER_HULL_ABSENT),
            map::CONTROLLER_HULL_ABSENT
        );
        assert!(map::supports_tagged_clip_planes(map::MAGIC_LATEST));
        assert!(map::supports_split_leaf_counts(map::MAGIC_LATEST));
        assert!(map::supports_texture_animation(map::MAGIC_LATEST));
        assert!(map::supports_dynamic_lightmaps(map::MAGIC_LATEST));
        assert!(map::supports_world_pipeline(map::MAGIC_LATEST));
        assert_eq!(map::header_size(map::MAGIC_LATEST), map::HEADER_SIZE);
        assert_eq!(map::header_size(map::MAGIC_HLMG), map::LEGACY_HEADER_SIZE);
    }

    #[test]
    fn leaf_count_and_liquid_share_the_word_without_overlap() {
        for liquid in map::LEAF_LIQUID_NONE..=map::LEAF_LIQUID_LAVA {
            let packed = map::pack_leaf_mark_count(1234, liquid).unwrap();
            assert_eq!(map::leaf_mark_count(packed), 1234);
            assert_eq!(map::leaf_liquid(packed), liquid);
        }
        assert!(map::pack_leaf_mark_count(map::LEAF_MARK_COUNT_MASK + 1, 0).is_none());
        assert!(map::pack_leaf_mark_count(0, map::LEAF_LIQUID_LAVA + 1).is_none());
    }

    #[test]
    fn face_bounds_round_trip_exactly_or_go_wide() {
        let halves = |b: [u8; 4]| {
            (
                u16::from_le_bytes([b[0], b[1]]),
                u16::from_le_bytes([b[2], b[3]]),
            )
        };
        let reference = [-3000i16, 12, 7000];
        for (center, radius) in [
            ([-3000i16, 12, 7000], 7u16),
            ([-3128, 139, 6873], 255),
            ([-2873, -116, 7127], 1),
        ] {
            let (lo, hi) = halves(map::encode_face_bounds(center, radius, reference).unwrap());
            assert_eq!(map::face_bounds_radius(hi), radius as i32);
            let reference = reference.map(i32::from);
            assert_eq!(
                map::face_bounds_center(lo, hi, reference),
                center.map(i32::from)
            );
        }
        assert!(map::encode_face_bounds([-3129, 12, 7000], 9, reference).is_none());
        assert!(map::encode_face_bounds([-3000, 140, 7000], 9, reference).is_none());
        assert!(map::encode_face_bounds([-3000, 12, 7000], 256, reference).is_none());
        assert!(map::encode_face_bounds([-3000, 12, 7000], 0, reference).is_none());
        let (lo, hi) = halves(map::wide_face_bounds(0x1234));
        assert_eq!((lo, map::face_bounds_radius(hi)), (0x1234, 0));
    }

    #[test]
    fn plane_tables_and_references_round_trip() {
        let word = map::pack_plane_counts(1930, 2117).unwrap();
        assert_eq!(map::generic_plane_count(word), 1930);
        assert_eq!(map::axial_plane_count(word), 2117);
        assert_eq!(map::planes_section_size(word), 1930 * 10 + 2117 * 4);
        assert!(map::pack_plane_counts(16_385, 0).is_none());

        let one = map::PLANE_NORMAL_ONE;
        for (tag, normal) in [(1, [one, 0, 0]), (2, [0, one, 0]), (3, [0, 0, one])] {
            assert_eq!(map::axial_plane_tag(normal), tag);
            assert_eq!(map::axial_plane_normal(tag), normal);
        }
        assert_eq!(map::axial_plane_tag([-one, 0, 0]), 0);
        assert_eq!(map::axial_plane_tag([one, 2, 0]), 0);

        let r = map::pack_plane_ref(2, 0x1234).unwrap();
        assert_eq!(r, 0x9234);
        assert!(map::pack_plane_ref(0, 0x4000).is_none());
        for flipped in [false, true] {
            let g = map::pack_face_group(r, flipped).unwrap();
            assert_eq!(g & map::FACE_GROUP_FLIP != 0, flipped);
            assert_eq!(map::face_group_plane_ref(g), r);
        }
        let past = map::pack_plane_ref(2, 0x2000).unwrap();
        assert!(map::pack_face_group(past, false).is_none());
    }

    #[test]
    fn dynamic_slots_pack_into_five_bit_fields() {
        let packed = map::pack_dynamic_slots([3, 31, 0]).unwrap();
        let slots = [0, 1, 2].map(|p| map::dynamic_slot(packed, p));
        assert_eq!(slots, [3, 31, 0]);
        assert!(map::pack_dynamic_slots([32, 0, 0]).is_none());
    }

    #[test]
    fn face_count_word_holds_both_counts() {
        let word = map::pack_face_counts(7423, 21).unwrap();
        assert_eq!(map::face_count(word), 7423);
        assert_eq!(map::wide_face_bounds_count(word), 21);
        assert_eq!(map::faces_section_size(word), 7423 * 12 + 21 * 8);
        assert!(map::pack_face_counts(65536, 0).is_none());
    }

    #[test]
    fn face_records_start_on_a_word() {
        assert_eq!(map::faces_offset(40), 40);
        assert_eq!(map::faces_offset(41), 44);
        assert_eq!(map::faces_offset(42), 44);
        assert_eq!(map::faces_offset(43), 44);
    }

    #[test]
    fn face_count_order_and_world_ownership_share_one_word() {
        let owned = map::FACE_WORLD_PIPELINE_OWNED;
        let order = map::FACE_ORDER_MASK << map::FACE_ORDER_SHIFT;
        assert_eq!(owned | order | map::FACE_COUNT_MASK, u16::MAX);
        for offset in (-32..=30).step_by(2) {
            let field = map::face_order_field(offset).unwrap();
            for count in [0, 37, 1023] {
                for flag in [0, owned] {
                    let word = flag | field | count;
                    assert_eq!(word & map::FACE_COUNT_MASK, count);
                    assert_eq!(map::face_order_offset(word), offset);
                    assert_eq!(word & owned, flag);
                }
            }
        }
    }

    #[test]
    fn logic_kind_ids_are_dense_and_unique() {
        for (index, kind) in logic::KINDS.iter().copied().enumerate() {
            assert_eq!(kind as usize, index + 1);
        }
    }

    #[test]
    fn setpiece_audio_paths_are_lower_case_wavs_in_tier_order() {
        use super::setpiece_audio::{COUNT, FIRST_CUE, SOUNDS};
        assert!(COUNT < u8::MAX as usize);
        for sound in SOUNDS.iter() {
            assert!(sound.path.ends_with(".wav"));
            assert_eq!(sound.path, sound.path.to_ascii_lowercase());
            assert!((1..=4).contains(&sound.tier));
        }
        // The original set is in tier order. The cues after it keep the slots they
        // were added at (the game and the cooked maps name them by slot), so they
        // are only held to being one-shots of tier 3 or 4.
        assert!(SOUNDS[..FIRST_CUE]
            .windows(2)
            .all(|w| w[0].tier <= w[1].tier));
        assert!(SOUNDS[FIRST_CUE..]
            .iter()
            .all(|s| !s.looping && (3..=4).contains(&s.tier)));
    }

    #[test]
    fn every_cd_track_has_exactly_one_song_slot() {
        use super::music::{locate, FILES, FIRST_TRACK, LAST_TRACK};
        for track in FIRST_TRACK..=LAST_TRACK {
            let (file, channel) = locate(track).expect("every track has a song");
            assert_eq!(FILES[file][channel as usize], track);
        }
        // The cooker numbers channels by position among the used slots.
        for row in FILES.iter() {
            let used = row.iter().take_while(|&&t| t != 0).count();
            assert!(row[used..].iter().all(|&t| t == 0));
        }
        let used = FILES.iter().flatten().filter(|&&t| t != 0).count();
        assert_eq!(used, (LAST_TRACK - FIRST_TRACK + 1) as usize);
        assert!(locate(0).is_none() && locate(1).is_none() && locate(LAST_TRACK + 1).is_none());
    }
}
