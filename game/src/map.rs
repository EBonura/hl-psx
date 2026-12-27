//! Parse a cooked `.hlm` map (`host/hl-bsp --cook`). HLMA adds BSP visibility
//! plus brush-entity leaf membership for PVS culling; HLMB additionally tags
//! exact positive axial clip planes for faster collision traversal. HLMC packs
//! the world model's GoldSrc PVS-cluster count separately from the BSP's total
//! leaf-record count (submodels append leaves which are not PVS bits). HLMD
//! keeps that layout and stores plane distances in Q27.5 so collision retains
//! GoldSrc's 1/32-unit `DIST_EPSILON` without growing any plane record. HLMF
//! appends the texture-animation chain section after the logic names (offset
//! derived, so the 52-byte header layout is unchanged). HLMG adds sparse,
//! independently switchable lightmap planes after the base light palette; its
//! 15-bit face count carries GoldSrc's map-wide water-alpha verdict in bit 15.
//! HLMH grows the header by one word for a versioned source-addressed world
//! pipeline section. HLMJ keeps the same layout and stores world PVS rows as
//! complete odd-leaf anchors or tagged even-leaf XOR deltas.
//!
//!   magic "HLMA" .. "HLMJ" | u32 n_verts,n_tris,n_texs,n_faces,bsp_off
//!     | u32 clip_off,ent_off,tram_off,prop_off,sky_tex_base,nav_off,logic_off
//!     | HLMH/J: u32 world_pipeline_off
//!   verts i16×3 | u32 n_loopverts | FaceVert[5B] × n_loopverts
//!     | TriRec[16B] × n_tris (raw/dirty faces only) | light palette (u16 × 256)
//!     FaceVert = u16 idx, u8 uv[2], u8 light_idx     (loop faces fan these)
//!     TriRec   = u16 idx[3], u8 uv[6], u8 tex, u8 light_idx[3]
//!   optional legacy textures × n_texs: u16 w,h | u16 clut[16] | u8 pix[w*h/2]
//!   modern streamed builds keep texture pixels in a separate HLTX chunk:
//!     magic "HLTX" | u32 n_texs | textures...
//!     A sky face is an 8 bit entry instead: top bit of w set, then
//!     u16 w,h | u16 clut[256] | u8 pix[w*h], the clut left out (and bit 14
//!     of w set) when it shares the earlier sky entry's.
//!   bsp @ bsp_off:
//!     u32 n_planes,n_face_groups,n_nodes,leaf_counts,n_marks,vis_len
//!       n_planes = n_generic | n_axial << 16
//!       HLMA/B leaf_counts = n_leaves (legacy; PVS bits assumed n_leaves-1)
//!       HLMC/D leaf_counts = n_leaves | (n_visleaves << 16)
//!     i32 dist_q5 × n_axial (planes whose normal is exactly +X, +Y or +Z)
//!     PlaneRec[10B] × n_generic = i16 Q14 normal[3], i32 dist_q5
//!       plane_ref = tag[15:14] | index[13:0]; tag 0 indexes PlaneRec,
//!       tag 1/2/3 the axial table with normal +X/+Y/+Z
//!     FaceGroup[2B] × n_face_groups = flip[15] | tag[14:13] | index[12:0]
//!     FaceRec[12B] × n_faces | WideBounds[8B] × n_wide
//!       FaceRec = u16 first, u16 count, u16 plane_group, u8 bounds[4],
//!                 u8 tex, u8 flags
//!                 (bit0: loop; bit1: liquid; bit4: native patch records)
//!       bounds = i8 centre offset[3] from the face's reference vertex,
//!                u8 radius; radius 0 = u16 index into WideBounds
//!                (i16 center[3], u16 radius). n_faces | n_wide << 16 is
//!                the header's face count word.
//!       loop face: (first,count) = loopvert range; raw face: = tri range
//!       patch face: first = loopvert start, count = fixed four-corner records
//!         (bit15 on record corner 3 marks a triangle fallback)
//!     nodes  (u16 plane_ref, i16 c0, i16 c1) × n_nodes
//!     leaves (u32 visofs, u16 mark_start, u16 mark_count) × n_leaves
//!       HLMH and earlier: signed -1 means all visible; HLMJ world rows use
//!       bit31 for even-leaf deltas, submodel-only leaves still use -1
//!     marks  u16 × n_marks (4-aligned on BOTH sides -- see marks_off)
//!     vis    u8  × vis_len (pad 4)
//!   clip:
//!     u32 n_clip | i32 legacy_hull0_head | i32 hull1_head | i32 hull3_head |
//!     i32 spawn[3] |
//!     i32 spawn_yaw | ClipNode[6B] × n_clip
//!       plane_ref as for nodes (tag 00=generic, 01=+X, 10=+Y, 11=+Z)
//!   entities:
//!     u32 n_models | (u32 firstface,u32 numface) × n_models
//!     u32 n_ents | n_wide << 16 | EntRec[36B] × n_ents | i32 move[3] × n_wide |
//!     u32 n_ent_leafs | u16 leaf_idx[]   (EntRec: hl_format ENTITY_RECORD_SIZE)
//!   tram header (24 bytes):
//!     u16 submodel,n_way | u32 packed speed/wheels/authored_start |
//!     i32 clip_head | i32 authored_base[3]
//!   tram payload:
//!     i32 way[3] × n_way | u16 way_speed × n_way | u16 way_pass × n_way
//!   props/items:
//!     u32 0x80000000|(n_sprites<<16)|n_props |
//!     PropRec[24B] × n_props | SpriteRec[16B] × n_sprites
//!   nav (18-byte packed nodes in both modes):
//!     exact retail route: u16 n_nav,0x8000|route_bytes |
//!       (i32 origin[3],i16 leaf,u16 route_off,u8 node_type,u8 pad) × n_nav |
//!       GoldSrc compressed NextNodeInRoute bytes
//!     legacy/custom fallback: u16 n_nav,n_nav_links |
//!       (i32 origin[3],i16 leaf,u16 first_link,u8 link_count,u8 pad) × n_nav |
//!       u16 link_dest × n_nav_links
//!   logic:
//!     u16 n_logic,n_aux,n_names,name_bytes,n_wide,0 |
//!     LogicRec[46B] × n_logic | i32 origin[3],mins[3],maxs[3] × n_wide |
//!     LogicAux[4B] × n_aux |   (LogicRec: hl_format LOGIC_RECORD_SIZE)
//!     u16 name_offsets[n_names] | u8 nul_terminated_names[name_bytes]
//!   texanim (HLME/HLMF, at align4(logic names end)):
//!     u16 n_chains | u16 map identity (hl_format::snapshot) | per chain: u8 n_primary | u8 n_alt |
//!     u8 primary_tex_ids[] | u8 alt_tex_ids[]
//!   sky volumes (optional, any magic): `i16 min[3],max[3] | u16 first,count`
//!     × n, u16 visleaf × m (padded to 4), then `u32 n | u32 m | "SKB2"`
//!     ending where the door-occluder section begins (or at the end of the
//!     room); see `hl_format::map::SKY_BOX_TAG`.
//!   door occluders (optional, any magic): records located from the file's
//!     last eight bytes `u32 section_offset | "DSL1"`; layout in the cooker's
//!     `append_door_seals`. Readers that predate it ignore the trailing bytes.
//!
//! Fields are read via `from_le_bytes` (include_bytes! is only byte-aligned).

use crate::decal_light::{style_gain, style_level};
use crate::tram_cells;
pub use hl_format::logic::*;
use hl_format::map as cooked;
use psx_gte::math::Vec3I16;

// ponytail: unchecked byte reads. The R3000 has no data cache, so every field
// read hits RAM; the per-read bounds branch is pure overhead and, more
// importantly, blocks LLVM from coalescing the consecutive byte loads into a
// single MIPS unaligned word load (lwl/lwr). Offsets all come from header
// counts in our own cooked blob (magic-checked at load), so they are in range
// by construction. If a map ever fails to cook cleanly, re-add the checks.
// SAFETY (both): in range by construction (see above); the load itself is the SDK's.
#[inline(always)]
fn rd_u32(d: &[u8], o: usize) -> u32 {
    unsafe { psx_asset::le::read_u32_unchecked(d, o) }
}
#[inline(always)]
fn rd_i32(d: &[u8], o: usize) -> i32 {
    unsafe { psx_asset::le::read_i32_unchecked(d, o) }
}
/// Halfword load. The cook starts every section at an even offset and keeps every halfword
/// field even within its record, so this is one `lh`/`lhu`, not two byte loads and a shift.
#[inline(always)]
fn rd_u16(d: &[u8], o: usize) -> u16 {
    debug_assert_eq!((d.as_ptr() as usize + o) & 1, 0);
    u16::from_le(unsafe { d.as_ptr().add(o).cast::<u16>().read() })
}

#[inline(always)]
fn rd_i16(d: &[u8], o: usize) -> i16 {
    rd_u16(d, o) as i16
}
/// Word load for cooked fields whose format guarantees a word-aligned offset
/// (the map buffer itself is u32 aligned): one `lw`.
#[inline(always)]
fn rd_i32_aligned(d: &[u8], o: usize) -> i32 {
    debug_assert_eq!((d.as_ptr() as usize + o) & 3, 0);
    i32::from_le(unsafe { d.as_ptr().add(o).cast::<i32>().read() })
}

/// Three cooked i16 at an even offset, widened: three `lh`.
#[inline(always)]
fn rd_vec3_i16(d: &[u8], o: usize) -> [i32; 3] {
    [
        rd_i16(d, o) as i32,
        rd_i16(d, o + 2) as i32,
        rd_i16(d, o + 4) as i32,
    ]
}

#[inline(always)]
fn align4(x: usize) -> usize {
    (x + 3) & !3
}

/// Convert a Q27.5 plane distance for render-only callers which still operate
/// on whole world units. Collision and BSP-side tests retain Q5 end to end.
#[inline(always)]
fn q5_to_world_nearest(value: i32) -> i32 {
    if value >= 0 {
        value.wrapping_add(16) >> 5
    } else {
        -((-value).wrapping_add(16) >> 5)
    }
}

#[inline(always)]
fn expand5(v: u16) -> u8 {
    ((v << 3) | (v >> 2)) as u8
}

/// Re-quantise a curved channel triple back into the cooked rgb555 packing.
/// The source was already 5-bit, so this only rounds the curve's own output.
#[inline(always)]
fn pack_rgb555(r: u8, g: u8, b: u8) -> u16 {
    (r as u16 >> 3) | ((g as u16 >> 3) << 5) | ((b as u16 >> 3) << 10)
}

#[inline(always)]
fn unpack_rgb555(v: u16) -> (u8, u8, u8) {
    (
        expand5(v & 31),
        expand5((v >> 5) & 31),
        expand5((v >> 10) & 31),
    )
}

// Load-time-expanded light palette (see `expand_light_palette`).
static mut LIGHT_PAL_RGB: [u32; 256] = [0; 256]; // 0x00BBGGRR, one lw per corner
                                                 // Same treatment for HLMG's sparse lightstyle palette, so a flickering light
                                                 // tracks the brightness setting instead of adding un-curved colour on top of a
                                                 // curved base. Kept in the cooked rgb555 packing rather than pre-expanded to a
                                                 // word: the per-corner decode then keeps the exact shape it had when it read
                                                 // the map blob, and LLVM's unrolling of the 3x3 dynamic loop does not change.
static mut DYNAMIC_PAL_555: [u16; DYNAMIC_PALETTE_COLORS] = [0; DYNAMIC_PALETTE_COLORS];
// Where the two palettes were expanded from, so the options screen can re-run
// the curve without threading a `&Map` through the pause menu.
static mut LIGHT_PAL_SRC: *const u8 = core::ptr::null();
static mut LIGHT_PAL_SRC_OFF: usize = 0;
static mut DYNAMIC_PAL_SRC_OFF: usize = 0; // zero when the map has no lightstyles

#[inline(always)]
unsafe fn pal_rgb555_at(base: *const u8, off: usize) -> (u8, u8, u8) {
    let p = base.add(off);
    unpack_rgb555(u16::from_le_bytes([*p, *p.add(1)]))
}

/// Expand both light palettes from the resident map blob, applying the current
/// brightness curve. Costs 320 curve evaluations and runs only on map load and
/// on a brightness change, so it is kept out of the hot text bucket.
#[inline(never)]
#[cfg_attr(target_arch = "mips", link_section = ".psx_cold.brightness")]
#[optimize(size)]
fn expand_light_palettes() {
    let base = unsafe { LIGHT_PAL_SRC };
    if base.is_null() {
        return;
    }
    let (light_off, dynamic_off) = unsafe { (LIGHT_PAL_SRC_OFF, DYNAMIC_PAL_SRC_OFF) };
    for i in 0..256 {
        let (r, g, b) = unsafe { pal_rgb555_at(base, light_off + i * 2) };
        let word = crate::settings::bright_cold(r) as u32
            | ((crate::settings::bright_cold(g) as u32) << 8)
            | ((crate::settings::bright_cold(b) as u32) << 16);
        unsafe { LIGHT_PAL_RGB[i] = word };
    }
    for i in 0..DYNAMIC_PALETTE_COLORS {
        let packed = if dynamic_off == 0 {
            0
        } else {
            let (r, g, b) = unsafe { pal_rgb555_at(base, dynamic_off + 4 + i * 2) };
            pack_rgb555(
                crate::settings::bright_cold(r),
                crate::settings::bright_cold(g),
                crate::settings::bright_cold(b),
            )
        };
        unsafe { DYNAMIC_PAL_555[i] = packed };
    }
}

/// Re-run the brightness curve over the resident map's palettes. No-op before
/// the first map load.
#[cfg(not(feature = "semantic-input"))]
pub fn reapply_brightness() {
    expand_light_palettes();
}

// HLMG's dynamic-light context is selected once per face by the world/entity
// walkers. Ordinary faces leave it disabled, so their triangle hot path is the
// same three base-palette reads as before.
static mut DYNAMIC_TRI_FIRST: u16 = u16::MAX;
static mut DYNAMIC_TRI_COUNT: u16 = 0;
static mut DYNAMIC_DATA_OFF: usize = 0;
/// Style planes the selected face stores per item (its used slots come first).
static mut DYNAMIC_PLANES: usize = 0;
/// Gain of each of the selected face's three style planes (0 = leave it).
static mut DYNAMIC_GAIN: [i16; 3] = [0; 3];
/// Per light-style slot: signed gain (256 = the full stored delta), the slots
/// whose gain is not zero, and the step and switch mask they were computed at.
static mut STYLE_GAIN: [i16; 32] = [0; 32];
static mut STYLE_DEV: u32 = 0;
static mut STYLE_STEP: u32 = u32::MAX;
static mut STYLE_ON: u32 = 0;
static mut DYNAMIC_LOOP_POOL: bool = false;
const DYNAMIC_PALETTE_COLORS: usize = 64;
const DYNAMIC_FACE_REC_SZ: usize = cooked::DYNAMIC_FACE_RECORD_SIZE;

const PLANE_SZ: usize = cooked::PLANE_RECORD_SIZE;
pub const PLANE_NORMAL_FRAC_BITS: i32 = 14;
pub const PLANE_NORMAL_ONE: i32 = 1 << PLANE_NORMAL_FRAC_BITS;
const FACE_GROUP_SZ: usize = cooked::FACE_GROUP_RECORD_SIZE;
const NODE_SZ: usize = cooked::NODE_RECORD_SIZE;
// The cooker writes the fields back-to-back: 12 + 2 + 2 + 1 + 1 = 18 bytes.
// Do not use Rust's naturally aligned struct size here. A stale 20-byte stride
// corrupted every waypoint after node zero and made scripted actors walk into
// walls instead of following the authored info_node graph.
const NAV_NODE_SZ: usize = cooked::NAV_NODE_RECORD_SIZE;
const NAV_EXACT_ROUTES: u16 = 0x8000;
pub const SKY_TEX_NONE: usize = usize::MAX;

pub const MATERIAL_CONCRETE: u8 = 0;
#[allow(dead_code)] // completes the cooked material id table; no code names it
pub const MATERIAL_METAL: u8 = 1;
pub const MATERIAL_DIRT: u8 = 2;
#[allow(dead_code)] // completes the cooked material id table; no code names it
pub const MATERIAL_VENT: u8 = 3;
pub const MATERIAL_GRATE: u8 = 4;
pub const MATERIAL_TILE: u8 = 5;
pub const MATERIAL_SLOSH: u8 = 6;
pub const MATERIAL_WOOD: u8 = 7;
#[allow(dead_code)] // completes the cooked material id table; no code names it
pub const MATERIAL_COMPUTER: u8 = 8;
#[allow(dead_code)] // completes the cooked material id table; no code names it
pub const MATERIAL_GLASS: u8 = 9;

pub struct Node {
    pub n: [i16; 3],
    pub dist_q5: i32,
    pub c0: i32,
    pub c1: i32,
}

/// Where a map placed its props: `Map::prop_table`.
#[derive(Clone, Copy)]
pub struct PropTable {
    data: &'static [u8],
    off: usize,
    pub n: usize,
}

impl PropTable {
    pub const EMPTY: PropTable = PropTable {
        data: &[],
        off: 0,
        n: 0,
    };

    /// Prop `i`'s placed origin (before it settles on the floor).
    #[inline]
    pub fn origin(&self, i: usize) -> [i32; 3] {
        let o = self.off + i * PROP_SZ;
        [
            rd_i32(self.data, o + 4),
            rd_i32(self.data, o + 8),
            rd_i32(self.data, o + 12),
        ]
    }
}

pub struct Map {
    data: &'static [u8],
    /// Camera cells of the inbound ride (`tram_cells`): their count, zero on every other map, and
    /// their words.
    pub tram_cells: (usize, *const u32),
    pub n_tris: usize,
    pub n_texs: usize,
    pub n_faces: usize,
    pub sky_tex_base: usize,
    v_off: usize,
    lv_off: usize,       // 4-aligned `idx | uv << 16` words, one per loop vertex
    lv_light_off: usize, // parallel light-palette indices, one byte per vertex
    tri_off: usize,
    light_pal_off: usize, // 256 rgb555 entries, indexed by light_idx
    dynamic_off: usize,   // HLMG sparse lightstyle appendix; zero on older maps
    n_dynamic_faces: usize,
    /// Lane L5 section (static decals, light styles); zero when the room has none.
    l5_off: usize,
    water_alpha_supported: bool,

    // BSP / PVS
    n_generic_planes: usize,
    n_axial_planes: usize,
    pub n_face_groups: usize,
    pub n_nodes: usize,
    /// PVS clusters in world dmodel[0]. GoldSrc RLE rows contain exactly this
    /// many bits; later leaf records belong to brush submodels.
    pub n_visleaves: usize,
    pub n_marks: usize,
    axial_planes_off: usize, // word aligned i32 dist_q5 per axial plane
    planes_off: usize,       // generic PlaneRecs, after the axial table
    face_groups_off: usize,
    faces_off: usize,
    wide_bounds_off: usize,
    nodes_off: usize,
    leaves_off: usize,
    marks_off: usize,
    vis_off: usize,
    vis_len: usize,
    // Clip hull + spawn
    pub n_clip: usize,
    pub hull1_head: i32,
    pub controller_hull_head: i32,
    pub hull3_head: i32, // crouch hull (32x32x36); < 0 = none -> fall back to hull1
    pub spawn_pos: [i32; 3],
    pub spawn_yaw: i32,
    clipn_off: usize,
    // Entities (brush models)
    pub n_models: usize,
    pub n_ents: usize,
    models_off: usize,
    ents_off: usize,
    ent_wide_off: usize, // i32 move[3] of the records flagged ENTITY_KIND_WIDE_MOVE
    ent_leafs_off: usize,
    n_ent_leafs: usize,
    // Tram (func_tracktrain ride)
    pub tram_submodel: usize,
    pub tram_speed: i32,
    pub tram_start: usize,
    pub tram_head: i32,
    pub tram_base: [i32; 3], // authored-start waypoint: places the brush on the track
    pub n_way: usize,
    /// Branch tables follow the waypoints (altpath, loops, disabled nodes).
    pub tram_graph: bool,
    way_off: usize,
    // Props/items (point-entity model placements)
    pub n_props: usize,
    props_off: usize,
    pub n_sprites: usize,
    sprites_off: usize,
    // AI navigation graph (land info_node graph)
    pub n_nav: usize,
    nav_meta: u16,
    nav_nodes_off: usize,
    nav_links_off: usize,
    // Half-Life-style target/use/touch entity graph
    pub n_logic: usize,
    pub n_logic_aux: usize,
    pub n_logic_names: usize,
    logic_off: usize,
    logic_wide_off: usize, // i32 origin/mins/maxs of the records flagged LOGIC_KIND_WIDE
    logic_aux_off: usize,
    logic_name_offsets_off: usize,
    logic_names_off: usize,
    // Texture-animation chains (HLME/HLMF; zero on older magics)
    pub n_tex_anim: usize,
    tex_anim_off: usize,
}

const LEAF_SZ: usize = cooked::LEAF_RECORD_SIZE;
const FACE_SZ: usize = cooked::FACE_RECORD_SIZE;
const TRI_SZ: usize = cooked::TRI_RECORD_SIZE;
const CLIPNODE_SZ: usize = cooked::CLIPNODE_RECORD_SIZE;
const ENT_SZ: usize = cooked::ENTITY_RECORD_SIZE;
const PROP_SZ: usize = cooked::PROP_RECORD_SIZE;
/// High targetname bit used by the cooker for actors supplied only by an
/// incoming transition. Runtime strips it before ordinary target dispatch.
pub const PROP_NAME_INCOMING_ONLY: u16 = 0x8000;
/// Owner key of a breakable's cooked loot slots: this | its submodel index.
pub const BREAKABLE_LOOT_KEY: u16 = 0x4000;
const SPRITE_REC_SZ: usize = cooked::SPRITE_RECORD_SIZE;
const LOGIC_SZ: usize = cooked::LOGIC_RECORD_SIZE;

// ---- GoldSrc animated textures (+0../+9 primary, +a../+j alternate) ----
// Display remap consulted by the per-triangle decode: entry i = the chain
// frame to draw for source texture i this tick, identity elsewhere. Row 0 is
// entity frame-state 0 (a face's own chain), row 1 frame-state 1 (the OTHER
// chain -- R_TextureAnimation's alternate swap). main.rs rebuilds the rows at
// 10 Hz; the emit hot path pays one indexed byte load, like LIGHT_PAL_RGB.
pub const TEX_ANIM_MAX: usize = 256;

const fn tex_anim_identity() -> [u8; TEX_ANIM_MAX] {
    let mut row = [0u8; TEX_ANIM_MAX];
    let mut i = 0;
    while i < TEX_ANIM_MAX {
        row[i] = i as u8;
        i += 1;
    }
    row
}

static mut TEX_ANIM_REMAP: [[u8; TEX_ANIM_MAX]; 2] = [tex_anim_identity(); 2];
static mut TEX_ANIM_SELECT: u8 = 0;

/// Select which frame-state row the triangle decoders resolve through. Set
/// alongside EMIT_BLEND by the entity walkers (frame-toggled func_walls,
/// pressed buttons); the world always draws with frame-state 0.
#[inline(always)]
pub fn tex_anim_select(alt_frame: bool) {
    unsafe { TEX_ANIM_SELECT = alt_frame as u8 };
}

/// Reset both rows to identity (per-map, textures change meaning on load).
pub fn tex_anim_reset() {
    let identity = tex_anim_identity();
    unsafe {
        TEX_ANIM_REMAP = [identity; 2];
        TEX_ANIM_SELECT = 0;
    }
}

/// Point source texture `id` at the given display frames. Returns true when
/// either row actually changed (drives the render-cache invalidation counter).
#[inline]
#[optimize(size)]
pub fn tex_anim_set(id: usize, frame0: u8, frame1: u8) -> bool {
    let i = id & (TEX_ANIM_MAX - 1);
    unsafe {
        let changed = TEX_ANIM_REMAP[0][i] != frame0 || TEX_ANIM_REMAP[1][i] != frame1;
        TEX_ANIM_REMAP[0][i] = frame0;
        TEX_ANIM_REMAP[1][i] = frame1;
        changed
    }
}

/// Resolve a source texture id to its current display frame under the active
/// frame-state row. Identity for everything that is not a chain member.
#[inline(always)]
pub fn tex_anim_display(tex: usize) -> usize {
    unsafe {
        *(*core::ptr::addr_of!(TEX_ANIM_REMAP))
            .get_unchecked(TEX_ANIM_SELECT as usize)
            .get_unchecked(tex & (TEX_ANIM_MAX - 1)) as usize
    }
}

#[cfg(test)]
pub use psx_goldsrc::texture_animation::frame_index as tex_anim_frame_index;

pub const SPRITE_ID_MASK: u16 = 0x000F;
pub const SPRITE_INITIAL_ON: u16 = 0x0010;
pub const SPRITE_ONCE: u16 = 0x0020;

pub struct ClipNode {
    /// Generic plane normal. Tagged axial nodes leave this zero and carry the
    /// canonical positive axis in `axis`, avoiding three normal loads.
    pub n: [i16; 3],
    pub c0: i16,
    pub c1: i16,
    /// 0 = generic, 1 = +X, 2 = +Y, 3 = +Z.
    pub axis: u8,
    pub dist_q5: i32,
}

// `axis` occupies the two bytes that were already padding before `dist`, so
// the decoded hot-path record does not grow.
const _: [(); 16] = [(); core::mem::size_of::<ClipNode>()];

#[derive(Clone, Copy)]
pub struct NavNode {
    pub pos: [i32; 3],
    #[allow(dead_code)]
    pub leaf: i16,
    pub first_link: usize,
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct LogicEnt {
    pub kind: u8,
    pub use_type: u8,
    pub spawnflags: u16,
    pub targetname: u16,
    pub target: u16,
    pub killtarget: u16,
    pub brush: u16,
    pub first_aux: usize,
    pub aux_count: usize,
    pub flags: u8,
    pub wait_ticks: i16,
    pub delay_ticks: u16,
    pub speed: u16,
    pub arg0: u16,
    pub arg1: u16,
    pub sound0: u8,
    pub sound1: u8,
    pub origin: [i32; 3],
    pub mins: [i32; 3],
    pub maxs: [i32; 3],
}

#[derive(Clone, Copy)]
pub struct LogicAux {
    pub target: u16,
    pub delay_ticks: u16,
}

#[derive(Clone, Copy)]
pub struct Ent {
    // Retain the four 16-bit fields at their cooked widths. Widen only
    // for indexing, arithmetic and the tagged runtime collision root.
    pub submodel: u16,
    pub kind: u16, // 0 static, 1 door, 2 visual, 3 button, 4 ladder, 5 fan, 7 axial brush, 8 platrot, 9 pushable, 10 pendulum, 11 rot button
    pub blend: u8, // 0 opaque, 1 average, 2 additive, 3 cutout; bit7 hidden
    pub origin: [i32; 3],
    pub mv: [i32; 3],
    pub center: [i32; 3],
    pub radius: u16, // bounding sphere
    /// The next brush that can move, and this one's collision mover (`link_moving_brushes`).
    pub next_moving: u8,
    pub mover_slot: u8,
    pub head: i32,  // submodel hull-1 clipnode root
    pub head0: u16, // submodel hull-0 BSP node root (point solidity for grates)
    pub leaf_start: u16,
    pub leaf_count: u16,
}

impl Ent {
    #[inline(always)]
    pub fn water_surface(&self) -> bool {
        matches!(
            self.kind,
            cooked::ENTITY_KIND_WATER | cooked::ENTITY_KIND_EMPTY_WATER
        )
    }

    #[inline(always)]
    pub fn swimmable(&self) -> bool {
        self.kind == cooked::ENTITY_KIND_WATER
    }
}

// The sample-cart and Office crate routes watch ENT_CACHE origins by
// address. A changed offset or stride requires updating their RAM probes.
const _: () = {
    assert!(core::mem::size_of::<Ent>() == 56);
    assert!(core::mem::offset_of!(Ent, origin) == 0);
};

#[derive(Clone, Copy)]
pub struct RenderTri {
    pub idx: [u16; 3],
    pub tex: usize,
    pub uv_words: [u16; 3],
    pub rgb: [u32; 3],
}

/// PS1-ready loop vertex used by the hot world fan walker. Keeping the light
/// colour in the palette's packed 0x00BBGGRR form avoids unpacking three bytes,
/// spilling a nested tuple, and repacking the same colour into the GPU packet.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct PackedLoopVert {
    pub idx: u16,
    pub uv: u16,
    pub rgb: u32,
}

impl PackedLoopVert {
    pub const EMPTY: Self = Self {
        idx: 0,
        uv: 0,
        rgb: 0,
    };
}

#[inline]
fn tri_corner(tri: &RenderTri, corner: usize) -> PackedLoopVert {
    PackedLoopVert {
        idx: tri.idx[corner],
        uv: tri.uv_words[corner],
        rgb: tri.rgb[corner],
    }
}

#[inline]
fn same_packed_corner(a: PackedLoopVert, b: PackedLoopVert) -> bool {
    a.idx == b.idx && a.uv == b.uv && a.rgb == b.rgb
}

/// Return the four packet corners for two adjacent, consistently wound
/// triangles. The resulting GT4 splits as `(b,a,c) + (a,d,c)`, exactly the
/// two input triangles. Matching the complete packed shared corners prevents
/// a merge across a UV or light seam even when the geometric indices agree.
///
/// The renderer still performs its view-dependent near-plane, clamp, winding,
/// and opposite-side checks before accepting the quad. This helper proves only
/// the topology and attributes that are invariant across camera motion.
#[inline]
pub fn tri_pair_quad_corners(t0: &RenderTri, t1: &RenderTri) -> Option<[PackedLoopVert; 4]> {
    if t0.tex != t1.tex {
        return None;
    }
    // By reference: an array of two tuple copies of both triangles was a
    // 160-byte memcpy per attempt.
    let pairs = [(t0, t1), (t1, t0)];
    for (first, second) in pairs {
        for rotation in 0..3 {
            let b = tri_corner(first, rotation);
            let a = tri_corner(first, (rotation + 1) % 3);
            let c = tri_corner(first, (rotation + 2) % 3);
            if a.idx == b.idx || a.idx == c.idx || b.idx == c.idx {
                continue;
            }
            for second_rotation in 0..3 {
                let second_a = tri_corner(second, second_rotation);
                let d = tri_corner(second, (second_rotation + 1) % 3);
                let second_c = tri_corner(second, (second_rotation + 2) % 3);
                if same_packed_corner(a, second_a)
                    && same_packed_corner(c, second_c)
                    && d.idx != a.idx
                    && d.idx != b.idx
                    && d.idx != c.idx
                {
                    return Some([a, b, c, d]);
                }
            }
        }
    }
    None
}

/// Apply the cook-time pair solution without repeating the 18-way search. The
/// low two bits select the second rotation, bits 2..3 the first rotation, and
/// bit 4 swaps the two input triangles.
#[inline(always)]
pub fn encoded_pair_quad_corners(t0: RenderTri, t1: RenderTri, code: u8) -> [PackedLoopVert; 4] {
    let (first, second) = if code & 0x10 == 0 {
        (&t0, &t1)
    } else {
        (&t1, &t0)
    };
    let r0 = ((code >> 2) & 3) as usize;
    let r1 = (code & 3) as usize;
    [
        tri_corner(first, (r0 + 1) % 3),
        tri_corner(first, r0),
        tri_corner(first, (r0 + 2) % 3),
        tri_corner(second, (r1 + 1) % 3),
    ]
}

#[cfg(test)]
mod tri_pair_tests {
    use super::{
        encoded_pair_quad_corners, tex_anim_frame_index, tri_pair_quad_corners, RenderTri,
    };

    fn tri(idx: [u16; 3], uv: [u16; 3], rgb: [u32; 3]) -> RenderTri {
        RenderTri {
            idx,
            tex: 7,
            uv_words: uv,
            rgb,
        }
    }

    #[test]
    fn adjacent_children_map_to_the_exact_gt4_diagonal() {
        let a = tri([0, 4, 2], [10, 40, 20], [100, 400, 200]);
        let b = tri([4, 1, 2], [40, 11, 20], [400, 110, 200]);
        let corners = tri_pair_quad_corners(&a, &b).expect("shared child edge");
        assert_eq!(
            [
                corners[0].idx,
                corners[1].idx,
                corners[2].idx,
                corners[3].idx,
            ],
            [4, 0, 2, 1]
        );
    }

    #[test]
    fn rotated_input_order_is_still_pairable() {
        let a = tri([2, 0, 4], [20, 10, 40], [200, 100, 400]);
        let b = tri([1, 2, 4], [11, 20, 40], [110, 200, 400]);
        assert!(tri_pair_quad_corners(&a, &b).is_some());
    }

    #[test]
    fn encoded_pair_solution_matches_the_runtime_search() {
        let a = tri([2, 0, 4], [20, 10, 40], [200, 100, 400]);
        let b = tri([1, 2, 4], [11, 20, 40], [110, 200, 400]);
        let searched = tri_pair_quad_corners(&a, &b).expect("shared child edge");
        // This pair is solved with the input order intact, rotating the first
        // triangle once and the second twice.
        let encoded = encoded_pair_quad_corners(a, b, 0x20 | (1 << 2) | 2);
        let fields = |corners: [super::PackedLoopVert; 4]| {
            corners.map(|corner| (corner.idx, corner.uv, corner.rgb))
        };
        assert_eq!(fields(encoded), fields(searched));
    }

    #[test]
    fn packed_uv_or_light_seams_stay_as_two_triangles() {
        let a = tri([0, 4, 2], [10, 40, 20], [100, 400, 200]);
        let uv_seam = tri([4, 1, 2], [41, 11, 20], [400, 110, 200]);
        let light_seam = tri([4, 1, 2], [40, 11, 20], [401, 110, 200]);
        assert!(tri_pair_quad_corners(&a, &uv_seam).is_none());
        assert!(tri_pair_quad_corners(&a, &light_seam).is_none());
    }

    #[test]
    fn a_single_shared_vertex_is_not_a_quad() {
        let a = tri([0, 1, 2], [0, 1, 2], [10, 11, 12]);
        let b = tri([2, 3, 4], [2, 3, 4], [12, 13, 14]);
        assert!(tri_pair_quad_corners(&a, &b).is_none());
    }

    #[test]
    fn texture_animation_uses_one_frame_per_tenth() {
        let frames = (0..10)
            .map(|tenth| tex_anim_frame_index(tenth, 3))
            .collect::<alloc::vec::Vec<_>>();
        assert_eq!(frames, [0, 1, 2, 0, 1, 2, 0, 1, 2, 0]);
        assert_eq!(tex_anim_frame_index(123, 0), 0);
    }
}

impl Map {
    #[inline(always)]
    pub fn face_needs_generic_emit(&self, face: usize) -> bool {
        self.face_liquid(face)
            || self.face_cutout_backed(face)
            || self.face_coplanar_backdrop(face)
            || self.face_lightstyle(face) != 0
    }

    /// Load overlay code (loadovl.rs): only the map load reads a header.
    #[optimize(size)]
    #[cfg_attr(target_arch = "mips", link_section = ".text.overlay.load.map_load")]
    pub fn load(data: &'static [u8]) -> Map {
        // The ride's camera cells end the room; the sections inside are found from the end
        // of what comes before them.
        let len = data.len() & !3;
        let (data, tram_cells) =
            if len >= tram_cells::FOOTER && data[len - 4..len] == tram_cells::TAG {
                let (data, cells) = data.split_at(len - rd_u32(data, len - 8) as usize);
                let count = rd_u32(cells, cells.len() - tram_cells::FOOTER) as usize;
                assert!(cells.as_ptr().cast::<u32>().is_aligned() && cells.len() >= count * 8);
                (data, (count, cells.as_ptr().cast::<u32>()))
            } else {
                (data, (0, core::ptr::null()))
            };
        let magic = rd_u32(data, cooked::HEADER_MAGIC_OFFSET);
        let n_verts = rd_u32(data, cooked::HEADER_VERT_COUNT_OFFSET) as usize;
        let n_tris = rd_u32(data, cooked::HEADER_TRI_COUNT_OFFSET) as usize;
        let n_texs = rd_u32(data, cooked::HEADER_TEXTURE_COUNT_OFFSET) as usize;
        let face_counts = rd_u32(data, cooked::HEADER_FACE_COUNT_OFFSET);
        let n_faces = cooked::face_count(face_counts);
        let bsp_off = rd_u32(data, cooked::HEADER_BSP_OFFSET) as usize;
        let clip_off = rd_u32(data, cooked::HEADER_CLIP_OFFSET) as usize;
        let ent_off = rd_u32(data, cooked::HEADER_ENTITY_OFFSET) as usize;
        let tram_off = rd_u32(data, cooked::HEADER_TRAM_OFFSET) as usize;
        let prop_off = rd_u32(data, cooked::HEADER_PROP_OFFSET) as usize;
        let sky_tex_raw = rd_u32(data, cooked::HEADER_SKY_TEXTURE_OFFSET);
        let sky_tex_base = if sky_tex_raw == u32::MAX {
            SKY_TEX_NONE
        } else {
            sky_tex_raw as usize
        };
        let nav_off = rd_u32(data, cooked::HEADER_NAV_OFFSET) as usize;
        let logic_off = rd_u32(data, cooked::HEADER_LOGIC_OFFSET) as usize;

        let v_off = cooked::header_size(magic);
        // verts | u32 n_loopverts + FaceVert[5B] loop pool | TriRec[16B] (dirty
        // faces only, = n_tris) | light palette.
        let lv_count_off = v_off + n_verts * 6;
        let n_loopverts = rd_u32(data, lv_count_off) as usize;
        // Two parallel arrays: 4-aligned `idx | uv << 16` words, then one
        // light index per vertex. Same forty bits as the old interleaved
        // five-byte record, but the hot pair is one aligned word instead of
        // LWL + LWR. Mirror the cook's padding here and before the TriRecs.
        let lv_off = align4(lv_count_off + 4);
        let lv_light_off = lv_off + n_loopverts * 4;
        let tri_off = align4(lv_light_off + n_loopverts);
        let light_pal_off = tri_off + n_tris * TRI_SZ; // palette follows the raw tris
        let (dynamic_off, n_dynamic_faces, water_alpha_supported) =
            if cooked::supports_dynamic_lightmaps(magic) {
                let off = light_pal_off + 256 * 2;
                let packed = rd_u16(data, off);
                (off, (packed & 0x7fff) as usize, packed & 0x8000 != 0)
            } else {
                (0, 0, false)
            };

        let plane_counts = rd_u32(data, bsp_off);
        let n_generic_planes = cooked::generic_plane_count(plane_counts);
        let n_axial_planes = cooked::axial_plane_count(plane_counts);
        let n_face_groups = rd_u32(data, bsp_off + 4) as usize;
        let n_nodes = rd_u32(data, bsp_off + 8) as usize;
        let leaf_counts = rd_u32(data, bsp_off + 12);
        let (n_leaves, n_visleaves) = if cooked::supports_split_leaf_counts(magic) {
            let n_leaves = (leaf_counts & 0xffff) as usize;
            let n_visleaves = (leaf_counts >> 16) as usize;
            (n_leaves, n_visleaves.min(n_leaves.saturating_sub(1)))
        } else {
            let n_leaves = leaf_counts as usize;
            (n_leaves, n_leaves.saturating_sub(1))
        };
        let n_marks = rd_u32(data, bsp_off + 16) as usize;
        let vis_len = rd_u32(data, bsp_off + 20) as usize;
        let axial_planes_off = bsp_off + 24;
        let planes_off = axial_planes_off + n_axial_planes * cooked::AXIAL_PLANE_RECORD_SIZE;
        let face_groups_off = axial_planes_off + cooked::planes_section_size(plane_counts);
        let faces_off = cooked::faces_offset(face_groups_off + n_face_groups * FACE_GROUP_SZ);
        let wide_bounds_off = faces_off + n_faces * FACE_SZ;
        let nodes_off = faces_off + cooked::faces_section_size(face_counts);
        let leaves_off = nodes_off + n_nodes * NODE_SZ;
        // The cook 4-aligns before the mark array (leaves are 8 B but the BSP
        // region start parity varies per map); reading unaligned here shifted
        // every marksurface window one entry back on parity-2 maps -- each leaf
        // gained its neighbour's tail face and lost its own last face (the
        // map-dependent "missing geometry" bug).
        let marks_off = align4(leaves_off + n_leaves * LEAF_SZ);
        let vis_off = align4(marks_off + n_marks * 2);

        let n_clip = rd_u32(data, clip_off) as usize;
        // HLMK alone reuses the legacy hull-0 word for controller hull2.
        // Earlier versions ignore it; point hull0 remains render-node based.
        let controller_hull_head = cooked::controller_hull_head(magic, rd_i32(data, clip_off + 4));
        let hull1_head = rd_i32(data, clip_off + 8);
        let hull3_head = rd_i32(data, clip_off + 12);
        let spawn_pos = [
            rd_i32(data, clip_off + 16),
            rd_i32(data, clip_off + 20),
            rd_i32(data, clip_off + 24),
        ];
        let spawn_yaw = rd_i32(data, clip_off + 28);
        let clipn_off = clip_off + 32;

        let n_models = rd_u32(data, ent_off) as usize;
        let models_off = ent_off + 4;
        let n_ents_off = models_off + n_models * 8;
        let n_ents = rd_u16(data, n_ents_off) as usize;
        let n_ent_wide = rd_u16(data, n_ents_off + 2) as usize;
        let ents_off = n_ents_off + 4;
        let ent_wide_off = ents_off + n_ents * ENT_SZ;
        let n_ent_leafs_off = ent_wide_off + n_ent_wide * cooked::ENTITY_WIDE_MOVE_RECORD_SIZE;
        let n_ent_leafs = rd_u32(data, n_ent_leafs_off) as usize;
        let ent_leafs_off = n_ent_leafs_off + 4;

        let tram_submodel = rd_u16(data, tram_off) as usize;
        let raw_n_way = rd_u16(data, tram_off + 2);
        let tram_graph = raw_n_way & cooked::TRAM_GRAPH_BIT != 0;
        let n_way = (raw_n_way & !cooked::TRAM_GRAPH_BIT) as usize;
        let (tram_speed, tram_start, _tram_wheels) =
            crate::tram_logic::decode_motion_word(rd_u32(data, tram_off + 4), n_way);
        let tram_head = rd_i32(data, tram_off + 8);
        let tram_base = [
            rd_i32(data, tram_off + 12),
            rd_i32(data, tram_off + 16),
            rd_i32(data, tram_off + 20),
        ];
        let way_off = tram_off + 24;

        let prop_counts = rd_u32(data, prop_off);
        let split_props = prop_counts & cooked::PROP_SPLIT_FORMAT != 0;
        let n_props = if split_props {
            (prop_counts & 0xFFFF) as usize
        } else {
            prop_counts as usize
        };
        let n_sprites = if split_props {
            ((prop_counts >> 16) & 0x7FFF) as usize
        } else {
            0
        };
        let props_off = prop_off + 4;
        let sprites_off = props_off + n_props * PROP_SZ;

        let n_nav = rd_u16(data, nav_off) as usize;
        let nav_meta = rd_u16(data, nav_off + 2);
        let nav_nodes_off = nav_off + 4;
        let nav_links_off = nav_nodes_off + n_nav * NAV_NODE_SZ;

        let n_logic = rd_u16(data, logic_off) as usize;
        let n_logic_aux = rd_u16(data, logic_off + 2) as usize;
        let n_logic_names = rd_u16(data, logic_off + 4) as usize;
        let logic_name_bytes = rd_u16(data, logic_off + 6) as usize;
        let n_logic_wide = rd_u16(data, logic_off + cooked::LOGIC_WIDE_COUNT_OFFSET) as usize;
        let logic_records_off = logic_off + cooked::LOGIC_SECTION_HEADER_SIZE;
        let logic_wide_off = logic_records_off + n_logic * LOGIC_SZ;
        let logic_aux_off = logic_wide_off + n_logic_wide * cooked::LOGIC_WIDE_RECORD_SIZE;
        let logic_name_offsets_off = logic_aux_off + n_logic_aux * 4;
        let logic_names_off = logic_name_offsets_off + n_logic_names * 2;
        // HLME/HLMF/HLMG: texture-animation chains follow the (4-aligned)
        // logic name blob; older magics have no such section.
        let (n_tex_anim, tex_anim_off) = if cooked::supports_texture_animation(magic) {
            let off = align4(logic_names_off + logic_name_bytes);
            (rd_u16(data, off) as usize, off + 4)
        } else {
            (0, 0)
        };

        // The census-only world pipeline header is retired: the same header
        // word now points at the L5X2 section, or is zero.
        let l5_off = if cooked::supports_world_pipeline(magic) {
            let off = rd_u32(data, cooked::HEADER_WORLD_PIPELINE_OFFSET) as usize;
            if off != 0 && rd_u32(data, off) == u32::from_le_bytes(cooked::L5_SECTION_MAGIC) {
                off
            } else {
                0
            }
        } else {
            0
        };

        Map {
            data,
            tram_cells,
            n_tris,
            n_texs,
            n_faces,
            sky_tex_base,
            v_off,
            lv_off,
            lv_light_off,
            tri_off,
            light_pal_off,
            dynamic_off,
            n_dynamic_faces,
            l5_off,
            water_alpha_supported,

            n_generic_planes,
            n_axial_planes,
            n_face_groups,
            n_nodes,
            n_visleaves,
            n_marks,
            axial_planes_off,
            planes_off,
            face_groups_off,
            faces_off,
            wide_bounds_off,
            nodes_off,
            leaves_off,
            marks_off,
            vis_off,
            vis_len,
            n_clip,
            hull1_head,
            controller_hull_head,
            hull3_head,
            spawn_pos,
            spawn_yaw,
            clipn_off,
            n_models,
            n_ents,
            models_off,
            ents_off,
            ent_wide_off,
            ent_leafs_off,
            n_ent_leafs,
            tram_submodel,
            tram_speed,
            tram_start,
            tram_head,
            tram_base,
            n_way,
            tram_graph,
            way_off,
            n_props,
            props_off,
            n_sprites,
            sprites_off,
            n_nav,
            nav_meta,
            nav_nodes_off,
            nav_links_off,
            n_logic,
            n_logic_aux,
            n_logic_names,
            logic_off: logic_records_off,
            logic_wide_off,
            logic_aux_off,
            logic_name_offsets_off,
            logic_names_off,
            n_tex_anim,
            tex_anim_off,
        }
    }

    /// Door-occluder section `(record count, first record offset)`, found
    /// from the trailing `u32 offset | "DSL1"` the cook appends 4-aligned;
    /// `(0, 0)` when absent. Older runtimes ignore the trailing bytes.
    #[inline(always)]
    pub fn door_seal_section(&self) -> (usize, usize) {
        let len = self.data.len() & !3;
        if len < 12 || self.door_seal_word(len - 4) != u32::from_le_bytes(*b"DSL1") {
            return (0, 0);
        }
        let off = self.door_seal_word(len - 8) as usize & !3;
        (self.door_seal_word(off) as usize & 0xffff, off + 4)
    }

    /// Sky volumes `(count, first record offset, leaf table offset)` from
    /// the `u32 boxes | u32 leaves | "SKB2"` trailer that ends where the
    /// door-occluder section starts (or at the end of the room); `(0, 0, 0)`
    /// when the room has none.
    #[inline(always)]
    pub fn sky_box_section(&self) -> (usize, usize, usize) {
        let (_, seal_first) = self.door_seal_section();
        let end = if seal_first != 0 {
            seal_first - 4
        } else {
            self.data.len() & !3
        };
        if end < 12 || self.door_seal_word(end - 4) != u32::from_le_bytes(cooked::SKY_BOX_TAG) {
            return (0, 0, 0);
        }
        let n = self.door_seal_word(end - 12) as usize;
        let leaves = self.door_seal_word(end - 8) as usize;
        let table = n * cooked::SKY_BOX_RECORD_SIZE + (leaves * 2).next_multiple_of(4);
        if table + 12 > end {
            return (0, 0, 0);
        }
        let first = end - 12 - table;
        (n, first, first + n * cooked::SKY_BOX_RECORD_SIZE)
    }

    /// Sky volume `i` of the section at `first`: `[min x, min y, min z, max
    /// x, max y, max z]` in world axes, and its `(first leaf, leaf count)` in
    /// the leaf table.
    #[inline(always)]
    pub fn sky_box(&self, first: usize, i: usize) -> ([i16; 6], usize, usize) {
        let o = first + i * cooked::SKY_BOX_RECORD_SIZE;
        (
            [
                rd_i16(self.data, o),
                rd_i16(self.data, o + 2),
                rd_i16(self.data, o + 4),
                rd_i16(self.data, o + 6),
                rd_i16(self.data, o + 8),
                rd_i16(self.data, o + 10),
            ],
            rd_u16(self.data, o + 12) as usize,
            rd_u16(self.data, o + 14) as usize,
        )
    }

    /// Visleaf (PVS bit) `j` of the sky leaf table at `table`.
    #[inline(always)]
    pub fn sky_leaf(&self, table: usize, j: usize) -> usize {
        rd_u16(self.data, table + j * 2) as usize
    }

    /// Aligned word at byte offset `o` of the door-occluder section. Records
    /// are laid out in words from a 4-aligned base (see the cooker's
    /// `append_door_seals`); members are halfword pairs.
    #[inline(always)]
    pub fn door_seal_word(&self, o: usize) -> u32 {
        u32::from_le(unsafe { self.data.as_ptr().add(o).cast::<u32>().read() })
    }

    /// The cook's identity of this map's logic, entity and prop lists
    /// (hl_format::snapshot), in the texture-animation section header; 0 when
    /// the map has none.
    #[inline(always)]
    pub fn snapshot_id(&self) -> u16 {
        if self.tex_anim_off == 0 {
            hl_format::snapshot::ID_NONE
        } else {
            rd_u16(
                self.data,
                self.tex_anim_off - 4 + hl_format::snapshot::ID_OFFSET,
            )
        }
    }

    /// `(primary_frames, alternate_frames)` of texture-animation chain `i` as
    /// compact texture ids. Chains are variable-length back-to-back records;
    /// per-map counts are tiny (a handful of blinking screens), so the walk is
    /// cheaper than caching offsets in resident RAM.
    #[optimize(size)]
    pub fn tex_anim_chain(&self, i: usize) -> (&'static [u8], &'static [u8]) {
        let mut o = self.tex_anim_off;
        let mut c = 0usize;
        while c < i && c < self.n_tex_anim {
            o += 2 + self.data[o] as usize + self.data[o + 1] as usize;
            c += 1;
        }
        if c != i || i >= self.n_tex_anim {
            return (&[], &[]);
        }
        let np = self.data[o] as usize;
        let na = self.data[o + 1] as usize;
        (
            &self.data[o + 2..o + 2 + np],
            &self.data[o + 2 + np..o + 2 + np + na],
        )
    }

    /// `(model_type, origin, packed orientation, leaf)` for point prop/item `i`.
    /// Orientation retains yaw/body in its low half and pitch/roll in its high
    /// half, so the 24-byte record remains binary-compatible.
    #[inline]
    pub fn prop(&self, i: usize) -> (u16, [i32; 3], i32, i16) {
        let o = self.props_off + i * PROP_SZ;
        (
            rd_u16(self.data, o),
            [
                rd_i32(self.data, o + 4),
                rd_i32(self.data, o + 8),
                rd_i32(self.data, o + 12),
            ],
            rd_i32(self.data, o + 16),
            rd_i16(self.data, o + 2),
        )
    }

    /// The placed props' table, readable without the `Map` (a save point can
    /// be taken from the pause menu, which has no map in hand).
    #[inline(always)]
    pub fn prop_table(&self) -> PropTable {
        PropTable {
            data: self.data,
            off: self.props_off,
            n: self.n_props,
        }
    }

    /// Immutable packed orientation for point prop/item `i`.
    #[inline(always)]
    pub fn prop_orientation(&self, i: usize) -> i32 {
        rd_i32(self.data, self.props_off + i * PROP_SZ + 16)
    }

    /// Logic-name id of the prop's targetname (0 = unnamed); scripts and
    /// triggers address monsters through this. Bit 15 marks a direct-launch
    /// fallback and is stripped during prop initialization.
    #[inline]
    pub fn prop_name(&self, i: usize) -> u16 {
        rd_u16(self.data, self.props_off + i * PROP_SZ + 20)
    }

    /// Stable cross-map identity cooked into PropRec's former padding word.
    /// Bit 15 marks `globalname` on live props. On authored scientist corpses,
    /// which never transition, it marks a map-local static pose clip instead.
    #[inline]
    pub fn prop_carry_id(&self, i: usize) -> u16 {
        rd_u16(self.data, self.props_off + i * PROP_SZ + 22)
    }

    /// `(origin, leaf, targetname, packed)` for placed sprite `i`.
    /// `packed` holds local sprite id, initial/once flags, and half-width.
    #[inline]
    pub fn sprite_prop(&self, i: usize) -> ([i32; 3], i16, u16, u16) {
        let o = self.sprites_off + i * SPRITE_REC_SZ;
        (
            [
                rd_i16(self.data, o) as i32,
                rd_i16(self.data, o + 2) as i32,
                rd_i16(self.data, o + 4) as i32,
            ],
            rd_i16(self.data, o + 6),
            rd_u16(self.data, o + 8),
            rd_u16(self.data, o + 10),
        )
    }

    /// Placed sprite `i`'s draw word: rendercolor x renderamt as RGB555 (bits 0..15),
    /// rendermode (16..23), renderfx (24..31).
    #[inline]
    pub fn sprite_render(&self, i: usize) -> u32 {
        let o = self.sprites_off + i * SPRITE_REC_SZ + 12;
        rd_u16(self.data, o) as u32 | (rd_u16(self.data, o + 2) as u32) << 16
    }

    #[inline]
    pub fn waypoint(&self, i: usize) -> [i32; 3] {
        let o = self.way_off + i * 12;
        [
            rd_i32(self.data, o),
            rd_i32(self.data, o + 4),
            rd_i32(self.data, o + 8),
        ]
    }

    /// GoldSrc tracktrain forward look-ahead (`wheels`). Read it lazily from
    /// the already-resident room blob so the parsed `Map` grows by zero bytes.
    #[inline(always)]
    pub fn tram_wheels(&self) -> i32 {
        crate::tram_logic::decode_motion_word(rd_u32(self.data, self.way_off - 20), self.n_way).2
    }

    /// Authored speed change at waypoint `i` (the path_track's "speed" key in
    /// u/s; 0 = keep the current speed, matching HL's CPathTrack).
    #[inline]
    pub fn way_speed(&self, i: usize) -> i32 {
        rd_u16(self.data, self.way_off + self.n_way * 12 + i * 2) as i32
    }

    /// Fire-on-pass logic-name id at waypoint `i` (`path_track.message`, or a
    /// terminal `path_track.netname` fired by CFuncTrackTrain::DeadEnd; 0 =
    /// none). The intro ride's changelevels + station scripts fire this way --
    /// the train's passage, not the rider, is the trigger in HL.
    #[inline]
    pub fn way_pass(&self, i: usize) -> u16 {
        rd_u16(self.data, self.way_off + self.n_way * 14 + i * 2)
    }

    #[inline]
    fn way_table(&self, table: usize, i: usize) -> u16 {
        rd_u16(
            self.data,
            self.way_off + self.n_way * (16 + table * 2) + i * 2,
        )
    }

    /// CPathTrack m_pnext of waypoint `i` as a waypoint index, or None.
    #[inline]
    pub fn way_next(&self, i: usize) -> Option<usize> {
        if !self.tram_graph {
            return (i + 1 < self.n_way).then_some(i + 1);
        }
        let next = self.way_table(0, i) as usize;
        (next < self.n_way).then_some(next)
    }

    /// CPathTrack m_paltpath of waypoint `i`, or None.
    #[inline]
    pub fn way_alt(&self, i: usize) -> Option<usize> {
        if !self.tram_graph {
            return None;
        }
        let alt = self.way_table(1, i) as usize;
        (alt < self.n_way).then_some(alt)
    }

    /// Authored path_track DISABLED/ALTREVERSE spawnflags of waypoint `i`.
    #[inline]
    pub fn way_flags(&self, i: usize) -> u16 {
        if self.tram_graph {
            self.way_table(2, i)
        } else {
            0
        }
    }

    /// path_track targetname id of waypoint `i` (0 = synthetic or linear map).
    #[inline]
    pub fn way_name(&self, i: usize) -> u16 {
        if self.tram_graph {
            self.way_table(3, i)
        } else {
            0
        }
    }

    /// `(first_face, num_faces)` for BSP submodel `m` (0 = world).
    #[inline]
    pub fn submodel(&self, m: usize) -> (usize, usize) {
        let o = self.models_off + m * 8;
        (
            rd_u32(self.data, o) as usize,
            rd_u32(self.data, o + 4) as usize,
        )
    }

    #[inline]
    pub fn entity_radius2(&self, i: usize) -> i32 {
        rd_i32_aligned(
            self.data,
            self.ents_off + i * ENT_SZ + cooked::ENTITY_RADIUS2_OFFSET,
        )
    }

    #[inline]
    pub fn entity(&self, i: usize) -> Ent {
        // Records and the wide move table start word aligned (cook), so
        // every field is a single naturally aligned load.
        let o = self.ents_off + i * ENT_SZ;
        let d = self.data;
        let raw_kind = rd_u16(d, o + 2);
        let mv_at = o + cooked::ENTITY_MOVE_OFFSET;
        let mv = if raw_kind & cooked::ENTITY_KIND_WIDE_MOVE == 0 {
            rd_vec3_i16(d, mv_at)
        } else {
            let w = self.ent_wide_off
                + rd_u16(d, mv_at) as usize * cooked::ENTITY_WIDE_MOVE_RECORD_SIZE;
            [
                rd_i32_aligned(d, w),
                rd_i32_aligned(d, w + 4),
                rd_i32_aligned(d, w + 8),
            ]
        };
        Ent {
            submodel: rd_u16(d, o),
            kind: raw_kind & 0xFF & !cooked::ENTITY_KIND_WIDE_MOVE,
            blend: (raw_kind >> 8) as u8,
            origin: rd_vec3_i16(d, o + cooked::ENTITY_ORIGIN_OFFSET),
            mv,
            center: rd_vec3_i16(d, o + cooked::ENTITY_CENTER_OFFSET),
            radius: psx_math::int32::isqrt_i32(self.entity_radius2(i)) as u16,
            next_moving: 0xFF,
            mover_slot: 0xFF,
            head: rd_i32_aligned(d, o + cooked::ENTITY_HEAD_OFFSET),
            head0: rd_u16(d, o + cooked::ENTITY_HEAD0_OFFSET),
            leaf_start: rd_u16(d, o + cooked::ENTITY_LEAF_START_OFFSET),
            leaf_count: rd_u16(d, o + cooked::ENTITY_LEAF_COUNT_OFFSET),
        }
    }

    #[inline]
    pub fn ent_leaf(&self, i: usize) -> usize {
        if i >= self.n_ent_leafs {
            return 0;
        }
        rd_u16(self.data, self.ent_leafs_off + i * 2) as usize
    }

    #[inline]
    pub fn nav_node(&self, i: usize) -> NavNode {
        let o = self.nav_nodes_off + i * NAV_NODE_SZ;
        let d = self.data;
        NavNode {
            pos: [rd_i32(d, o), rd_i32(d, o + 4), rd_i32(d, o + 8)],
            leaf: rd_i16(d, o + 12),
            first_link: rd_u16(d, o + 14) as usize,
        }
    }

    #[inline]
    pub fn nav_has_exact_routes(&self) -> bool {
        self.nav_meta & NAV_EXACT_ROUTES != 0
    }

    /// GoldSrc `CGraph::NextNodeInRoute`, operating directly on the cooker-
    /// repacked human-hull/door-capable table from the retail `.nod` file.
    /// Returning `current` means the source graph considers the destination
    /// unreachable (the SDK uses the same sentinel behavior).
    #[inline(never)]
    #[optimize(size)]
    pub fn nav_route_next(&self, current: usize, dest: usize) -> usize {
        if !self.nav_has_exact_routes() || current >= self.n_nav || dest >= self.n_nav {
            return current;
        }
        let route_len = (self.nav_meta & !NAV_EXACT_ROUTES) as usize;
        let mut p = self.nav_links_off + self.nav_node(current).first_link;
        let end = self.nav_links_off + route_len;
        let mut left = dest + 1;
        while left > 0 && p < end {
            let phrase = self.data[p] as i8;
            p += 1;
            if phrase < 0 {
                let count = -(phrase as i16) as usize;
                if left <= count {
                    return dest;
                }
                left -= count;
            } else {
                if p >= end {
                    return current;
                }
                let delta = self.data[p] as i8 as i32;
                p += 1;
                let count = phrase as usize + 1;
                if left <= count {
                    let mut next = current as i32 + delta;
                    if next >= self.n_nav as i32 {
                        next -= self.n_nav as i32;
                    } else if next < 0 {
                        next += self.n_nav as i32;
                    }
                    return next as usize;
                }
                left -= count;
            }
        }
        current
    }

    #[inline]
    pub fn nav_node_type(&self, i: usize) -> u8 {
        if !self.nav_has_exact_routes() || i >= self.n_nav {
            return 1; // legacy nodes were all cooked from land info_node ents
        }
        self.data[self.nav_nodes_off + i * NAV_NODE_SZ + 16]
    }

    #[inline]
    pub fn logic(&self, i: usize) -> LogicEnt {
        let o = self.logic_off + i * LOGIC_SZ;
        let d = self.data;
        let raw_kind = d[o];
        let [origin, mins, maxs] = self.logic_vectors(o, raw_kind);
        LogicEnt {
            kind: raw_kind & !cooked::LOGIC_KIND_WIDE,
            use_type: d[o + 1],
            spawnflags: rd_u16(d, o + 2),
            targetname: rd_u16(d, o + 4),
            target: rd_u16(d, o + 6),
            killtarget: rd_u16(d, o + 8),
            brush: rd_u16(d, o + 10),
            first_aux: rd_u16(d, o + 12) as usize,
            aux_count: d[o + 14] as usize,
            flags: d[o + 15],
            wait_ticks: rd_i16(d, o + 16),
            delay_ticks: rd_u16(d, o + 18),
            speed: rd_u16(d, o + 20),
            arg0: rd_u16(d, o + 22),
            arg1: rd_u16(d, o + 24),
            sound0: d[o + 26],
            sound1: d[o + 27],
            origin,
            mins,
            maxs,
        }
    }

    /// `(arg0, first_aux, aux_count)` of logic record `i`: what a beam's tick and draw ask of
    /// every beam that is on before they need the rest of its record.
    #[inline]
    pub fn logic_beam_head(&self, i: usize) -> (u16, usize, usize) {
        let o = self.logic_off + i * LOGIC_SZ;
        let d = self.data;
        (
            rd_u16(d, o + 22),
            rd_u16(d, o + 12) as usize,
            d[o + 14] as usize,
        )
    }

    /// `[origin, mins, maxs]` of the logic record at `o` whose kind byte is
    /// `raw_kind`: three i16 triples in place, or nine i32 in the wide table.
    #[inline(always)]
    fn logic_vectors(&self, o: usize, raw_kind: u8) -> [[i32; 3]; 3] {
        let d = self.data;
        if raw_kind & cooked::LOGIC_KIND_WIDE == 0 {
            return [
                rd_vec3_i16(d, o + cooked::LOGIC_ORIGIN_OFFSET),
                rd_vec3_i16(d, o + cooked::LOGIC_MINS_OFFSET),
                rd_vec3_i16(d, o + cooked::LOGIC_MAXS_OFFSET),
            ];
        }
        let w = self.logic_wide_off
            + rd_u16(d, o + cooked::LOGIC_ORIGIN_OFFSET) as usize * cooked::LOGIC_WIDE_RECORD_SIZE;
        [
            [rd_i32(d, w), rd_i32(d, w + 4), rd_i32(d, w + 8)],
            [rd_i32(d, w + 12), rd_i32(d, w + 16), rd_i32(d, w + 20)],
            [rd_i32(d, w + 24), rd_i32(d, w + 28), rd_i32(d, w + 32)],
        ]
    }

    /// AABB-only precheck for the per-tick touch hotlist. Reject the
    /// overwhelmingly common non-overlap after reading only the kind byte and
    /// the bounds, before decoding the rest of the record.
    #[inline]
    pub fn logic_touches_bounds(&self, i: usize, pmins: [i32; 3], pmaxs: [i32; 3]) -> bool {
        let o = self.logic_off + i * LOGIC_SZ;
        let d = self.data;
        let raw_kind = d[o];
        if raw_kind & cooked::LOGIC_KIND_WIDE != 0 {
            let [_, mins, maxs] = self.logic_vectors(o, raw_kind);
            return pmins[0] <= maxs[0]
                && pmaxs[0] >= mins[0]
                && pmins[1] <= maxs[1]
                && pmaxs[1] >= mins[1]
                && pmins[2] <= maxs[2]
                && pmaxs[2] >= mins[2];
        }
        // In place: one aligned halfword per bound, read only as far as the
        // first separating axis.
        let at = |off: usize| rd_i16(d, o + off) as i32;
        let (mn, mx) = (cooked::LOGIC_MINS_OFFSET, cooked::LOGIC_MAXS_OFFSET);
        pmins[0] <= at(mx)
            && pmaxs[0] >= at(mn)
            && pmins[1] <= at(mx + 2)
            && pmaxs[1] >= at(mn + 2)
            && pmins[2] <= at(mx + 4)
            && pmaxs[2] >= at(mn + 4)
    }

    #[inline]
    pub fn logic_aux(&self, i: usize) -> LogicAux {
        if i >= self.n_logic_aux {
            return LogicAux {
                target: 0,
                delay_ticks: 0,
            };
        }
        let o = self.logic_aux_off + i * 4;
        LogicAux {
            target: rd_u16(self.data, o),
            delay_ticks: rd_u16(self.data, o + 2),
        }
    }

    /// Only requested for the explicit PLAYER flag. A room owns one
    /// set of box extents even when several beams share it.
    pub fn beam_player(&self) -> Option<&'static hl_format::beam::Bounds> {
        use hl_format::beam::{Bounds, BOUNDS_BYTES as BYTES};
        let start = self.logic_aux_off + (self.n_logic_aux * 4).checked_sub(BYTES)?;
        let block = self.data.get(start..start + BYTES)?;
        let ptr = block.as_ptr().cast::<Bounds>();
        if !ptr.is_aligned() {
            return None;
        }
        // SAFETY: aligned, checked exact length, repr(C) i16 arrays,
        // little-endian PS1. Map data lives for this room's simulation.
        Some(unsafe { &*ptr })
    }

    #[allow(dead_code)]
    pub fn logic_name(&self, id: u16) -> &'static str {
        if id == 0 || id as usize > self.n_logic_names {
            return "";
        }
        let idx = id as usize - 1;
        let start = rd_u16(self.data, self.logic_name_offsets_off + idx * 2) as usize;
        let mut end = start;
        while self.logic_names_off + end < self.data.len()
            && self.data[self.logic_names_off + end] != 0
        {
            end += 1;
        }
        // SAFETY: the cooker writes each name from a Rust `String` (entity text
        // goes through `from_utf8_lossy`), so the bytes are valid UTF-8; the
        // checked conversion would cost a kilobyte of code and tables.
        unsafe {
            core::str::from_utf8_unchecked(
                &self.data[self.logic_names_off + start..self.logic_names_off + end],
            )
        }
    }

    #[inline(always)]
    pub fn clipnode(&self, i: usize) -> ClipNode {
        let o = self.clipn_off + i * CLIPNODE_SZ;
        self.tagged_node(o)
    }

    /// Both node tables start with a plane reference and two signed children.
    /// Keep the axial tag for box tests instead of expanding a unit normal.
    #[inline(always)]
    pub fn visibility_node(&self, i: usize) -> ClipNode {
        self.tagged_node(self.nodes_off + i * NODE_SZ)
    }

    /// Node `i` of either table (`clip`: the hulls', else the drawn tree's), decoded once.
    #[inline(always)]
    pub fn brush_node(&self, clip: bool, i: usize) -> ClipNode {
        let (at, size) = if clip {
            (self.clipn_off, CLIPNODE_SZ)
        } else {
            (self.nodes_off, NODE_SZ)
        };
        self.tagged_node(at + i * size)
    }

    #[inline(always)]
    fn tagged_node(&self, o: usize) -> ClipNode {
        let plane_ref = rd_u16(self.data, o);
        // The tag picks the table: a generic node reads its 10-byte record,
        // an axial one only its distance word (its normal is the axis).
        let axis = (plane_ref >> cooked::PLANE_REF_TAG_SHIFT) as u8;
        let plane = (plane_ref & cooked::PLANE_REF_INDEX_MASK) as usize;
        // Both tables have cook-validated plane references. Decode the plane
        // directly here: routing this hot traversal through plane() kept a
        // bounds branch and an out-of-line call on every BSP node visit.
        let (n, dist_q5) = if axis == 0 {
            let po = self.planes_off + plane * PLANE_SZ;
            (
                [
                    rd_i16(self.data, po),
                    rd_i16(self.data, po + 2),
                    rd_i16(self.data, po + 4),
                ],
                rd_i32(self.data, po + 6),
            )
        } else {
            ([0, 0, 0], self.axial_plane_dist(plane))
        };
        ClipNode {
            n,
            c0: rd_i16(self.data, o + 2),
            c1: rd_i16(self.data, o + 4),
            axis,
            dist_q5,
        }
    }

    #[inline]
    pub fn vertex_count(&self) -> usize {
        rd_u32(self.data, cooked::HEADER_VERT_COUNT_OFFSET) as usize
    }

    #[inline]
    pub fn vert(&self, i: usize) -> Vec3I16 {
        let o = self.v_off + i * 6;
        #[cfg(target_arch = "mips")]
        unsafe {
            // Runtime maps live in the u32-aligned MAP_BUF, HEADER_SIZE is
            // four-aligned, and every six-byte vertex begins on an even
            // address. Tell LLVM that fact explicitly: the generic byte-slice
            // decoder expanded each vertex into six LBU instructions plus
            // shifts/ORs before RTPS. Native i16 loads reduce that to three
            // memory instructions without changing the cooked format or RAM.
            let p = self.data.as_ptr().add(o).cast::<i16>();
            Vec3I16::new(p.read(), p.add(1).read(), p.add(2).read())
        }
        #[cfg(not(target_arch = "mips"))]
        {
            // Host-side parsers/tests may supply byte-aligned slices.
            Vec3I16::new(
                rd_i16(self.data, o),
                rd_i16(self.data, o + 2),
                rd_i16(self.data, o + 4),
            )
        }
    }

    /// One aligned u32 of a TriRec (the cook 4-aligns the array; word `w` of
    /// record `t`). Unchecked: t < n_tris is the caller contract and the cook
    /// sizes the section (this is the hottest data read in the game).
    #[inline(always)]
    fn tri_word(&self, t: usize, w: usize) -> u32 {
        unsafe {
            let p = self.data.as_ptr().add(self.tri_off + t * TRI_SZ + w * 4) as *const u32;
            *p
        }
    }

    #[inline]
    pub fn tri_uv_words(&self, t: usize) -> [u16; 3] {
        let w1 = self.tri_word(t, 1);
        let w2 = self.tri_word(t, 2);
        [(w1 >> 16) as u16, w2 as u16, (w2 >> 16) as u16]
    }

    /// Just the three vertex indices -- the cheap read used to project + cull a
    /// triangle before deciding whether to decode its (heavier) uv/rgb/tex.
    #[inline]
    pub fn tri_idx(&self, t: usize) -> [u16; 3] {
        let w0 = self.tri_word(t, 0);
        let w1 = self.tri_word(t, 1);
        [
            w0 as u16 & 0x3fff,
            (w0 >> 16) as u16 & 0x3fff,
            w1 as u16 & 0x3fff,
        ]
    }

    #[inline]
    pub fn tri_tex(&self, t: usize) -> usize {
        tex_anim_display((self.tri_word(t, 3) & 0xFF) as usize)
    }

    /// Look up a per-corner lightmap colour. Reads the palette pre-expanded at
    /// load (`expand_light_palette`): one static read instead of an uncached
    /// blob u16 load plus three shift/or unpacks per corner, on the hottest
    /// per-triangle path in the game.
    #[inline]
    pub(crate) fn light_word(&self, idx: u8) -> u32 {
        unsafe { *(*core::ptr::addr_of!(LIGHT_PAL_RGB)).get_unchecked(idx as usize) }
    }

    /// Number of map-painted decals in this room, world and brush entity
    /// ones together (0 when it has none).
    #[inline(always)]
    pub fn l5_decal_count(&self) -> usize {
        if self.l5_off == 0 {
            0
        } else {
            rd_u16(self.data, self.l5_off + 4) as usize
                + rd_u16(self.data, self.l5_off + 10) as usize
        }
    }

    /// Static map decals `(count, definitions offset, records offset, atlas
    /// texture slot)`; count 0 when the room paints none. The records
    /// (even-aligned) come first, the byte-packed definitions after them.
    #[inline]
    pub fn l5_decals(&self) -> (usize, usize, usize, usize) {
        let o = self.l5_off;
        let n = rd_u16(self.data, o + 4) as usize;
        let k = rd_u16(self.data, o + 10) as usize;
        let recs = o + cooked::L5_SECTION_HEADER;
        (
            n,
            recs + n * cooked::L5_DECAL_BYTES + k * cooked::L5_MOVER_DECAL_BYTES,
            recs,
            unsafe { *self.data.get_unchecked(o + 7) } as usize,
        )
    }

    /// Decals painted on brush entities `(count, records offset)`, the
    /// records following the world decals'.
    #[inline]
    pub fn l5_mover_decals(&self) -> (usize, usize) {
        let o = self.l5_off;
        let n = rd_u16(self.data, o + 4) as usize;
        (
            rd_u16(self.data, o + 10) as usize,
            o + cooked::L5_SECTION_HEADER + n * cooked::L5_DECAL_BYTES,
        )
    }

    /// Brush entity decal `i`: `(entity-local position, entity, code, rest
    /// PVS leaf, clip window)`.
    #[inline]
    pub fn l5_mover_decal(&self, recs: usize, i: usize) -> ([i32; 3], usize, u16, usize, u32) {
        let o = recs + i * cooked::L5_MOVER_DECAL_BYTES;
        (
            [
                rd_i16(self.data, o) as i32,
                rd_i16(self.data, o + 2) as i32,
                rd_i16(self.data, o + 4) as i32,
            ],
            rd_u16(self.data, o + 6) as usize,
            rd_u16(self.data, o + 8),
            rd_u16(self.data, o + 10) as usize,
            rd_u16(self.data, o + 12) as u32 | (rd_u16(self.data, o + 14) as u32) << 16,
        )
    }

    /// Decal definition `d`: `[u, v, w, h, half w, half h, r, g, b]`.
    #[inline]
    pub fn l5_def(&self, defs: usize, d: usize) -> &[u8] {
        unsafe {
            core::slice::from_raw_parts(
                self.data.as_ptr().add(defs + d * cooked::L5_DEF_BYTES),
                cooked::L5_DEF_BYTES,
            )
        }
    }

    /// The PVS leaf of decal record `i`, on its own: most decals of a map are out of the PVS.
    #[inline]
    pub fn l5_decal_leaf(&self, recs: usize, i: usize) -> usize {
        rd_u16(self.data, recs + i * cooked::L5_DECAL_BYTES + 6) as usize
    }

    /// Decal record `i`: `(position, PVS leaf, code, clip window)`.
    #[inline]
    pub fn l5_decal(&self, recs: usize, i: usize) -> ([i32; 3], usize, u16, u32) {
        let o = recs + i * cooked::L5_DECAL_BYTES;
        (
            [
                rd_i16(self.data, o) as i32,
                rd_i16(self.data, o + 2) as i32,
                rd_i16(self.data, o + 4) as i32,
            ],
            rd_u16(self.data, o + 6) as usize,
            rd_u16(self.data, o + 8),
            rd_u16(self.data, o + 10) as u32 | (rd_u16(self.data, o + 12) as u32) << 16,
        )
    }

    /// Select the sparse qrad style planes for one face. The records are sorted
    /// by compact face id, so a tiny binary search is paid only by the handful
    /// of faces carrying switchable or animated lighting; all ordinary faces
    /// reset the context immediately through their packed zero gate. A face
    /// whose styles all sit at their start level (nothing in `STYLE_DEV`)
    /// leaves the baked colours untouched.
    #[inline]
    pub fn select_dynamic_face(&self, face: usize) {
        Self::reset_dynamic_face();
        if unsafe { STYLE_DEV } == 0 || self.dynamic_off == 0 || self.face_lightstyle(face) == 0 {
            return;
        }
        let records_off = self.dynamic_off + 4 + DYNAMIC_PALETTE_COLORS * 2;
        let mut lo = 0usize;
        let mut hi = self.n_dynamic_faces;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if (rd_u16(self.data, records_off + mid * DYNAMIC_FACE_REC_SZ) as usize) < face {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let o = records_off + lo * DYNAMIC_FACE_REC_SZ;
        if lo >= self.n_dynamic_faces || rd_u16(self.data, o) as usize != face {
            return;
        }
        let slots = rd_u16(self.data, o + 2);
        let mut any = 0i16;
        let mut used = 0usize;
        let mut plane = 0;
        while plane < 3 {
            let slot = cooked::dynamic_slot(slots, plane);
            let gain = unsafe { *(*core::ptr::addr_of!(STYLE_GAIN)).get_unchecked(slot & 31) };
            unsafe { DYNAMIC_GAIN[plane] = if slot != 0 { gain } else { 0 } };
            any |= unsafe { DYNAMIC_GAIN[plane] };
            used += (slot != 0) as usize;
            plane += 1;
        }
        if any == 0 {
            return;
        }
        let data_blob = records_off + self.n_dynamic_faces * DYNAMIC_FACE_REC_SZ;
        // The item range and pool flag are the face record's own.
        let (first, count) = self.face_tris(face);
        let flags = unsafe {
            *self
                .data
                .get_unchecked(self.faces_off + face * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
        };
        let items = if flags & 0x10 != 0 { count * 4 } else { count };
        unsafe {
            DYNAMIC_TRI_FIRST = first as u16;
            DYNAMIC_TRI_COUNT = items as u16;
            DYNAMIC_DATA_OFF = data_blob + rd_u16(self.data, o + 4) as usize;
            DYNAMIC_PLANES = used;
            DYNAMIC_LOOP_POOL = flags & cooked::FACE_FLAGS_LOOP_POOL != 0;
        }
    }

    #[inline(always)]
    pub fn reset_dynamic_face() {
        unsafe {
            DYNAMIC_TRI_FIRST = u16::MAX;
            DYNAMIC_TRI_COUNT = 0;
            DYNAMIC_GAIN = [0; 3];
            DYNAMIC_LOOP_POOL = false;
        }
    }

    /// Recompute every light style's gain for pattern step `step` (10 Hz) and
    /// the switch mask `on` (bit = slot, from `LIGHTSTYLE_ACTIVE_MASK`). A
    /// style's gain is how far its level has moved from the level the baked
    /// base holds, toward the other end of its swing, in 1/256 of the stored
    /// plane delta: `(level - start) / start` for a style that starts lit
    /// (negative when it dims) and `level / 256` for one that starts dark.
    /// Recomputed only when the step or the mask changes.
    #[inline(always)]
    pub fn tick_lightstyles(&self, step: u32, on: u32) {
        if self.l5_off != 0 && unsafe { step != STYLE_STEP || on != STYLE_ON } {
            self.retick_lightstyles(step, on);
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn retick_lightstyles(&self, step: u32, on: u32) {
        unsafe {
            STYLE_STEP = step;
            STYLE_ON = on;
            let styles = rd_u16(self.data, self.l5_off + 8) as usize;
            let t = self.l5_off + styles;
            let n = if styles == 0 {
                0
            } else {
                *self.data.get_unchecked(t) as usize
            };
            let mut dev = 0u32;
            let mut slot = 1usize;
            while slot <= n {
                let r = t + 4 + (slot - 1) * 6;
                let pattern = core::slice::from_raw_parts(
                    self.data
                        .as_ptr()
                        .add(t + rd_u16(self.data, r + 4) as usize),
                    *self.data.get_unchecked(r + 1) as usize,
                );
                let off = *self.data.get_unchecked(r) & 1 != 0 && on >> slot & 1 == 0;
                let gain = style_gain(
                    style_level(off, pattern, step),
                    rd_u16(self.data, r + 2) as i32,
                );
                STYLE_GAIN[slot] = gain as i16;
                dev |= ((gain != 0) as u32) << slot;
                slot += 1;
            }
            STYLE_DEV = dev;
        }
    }

    /// Forget the previous room's styles; the first `tick_lightstyles` of a
    /// room recomputes them.
    pub fn reset_lightstyles() {
        unsafe {
            STYLE_STEP = u32::MAX;
            STYLE_DEV = 0;
        }
    }

    /// One corner's colour `rgb` moved by each lit plane of the selected face:
    /// plane `p`'s palette magnitude is the byte at `at + p * stride`, scaled by
    /// that plane's gain / 256 per channel and clamped to the channel range.
    /// `decal_light::shift_light` per lit plane, with the channels kept apart across the
    /// planes and taken straight from the rgb555 palette entry (the same sums and clamps).
    #[inline(never)]
    #[optimize(size)]
    fn dynamic_corner(&self, at: usize, stride: usize, rgb: u32) -> u32 {
        let gains = unsafe { DYNAMIC_GAIN };
        let (mut r, mut g, mut b) = (
            (rgb & 0xff) as i32,
            ((rgb >> 8) & 0xff) as i32,
            ((rgb >> 16) & 0xff) as i32,
        );
        let mut lit = false;
        let mut p = self.data.as_ptr().wrapping_add(at);
        let mut plane = 0;
        while plane < 3 {
            let gain = gains[plane] as i32;
            if gain != 0 {
                let packed = unsafe {
                    *(*core::ptr::addr_of!(DYNAMIC_PAL_555))
                        .get_unchecked((*p as usize) & (DYNAMIC_PALETTE_COLORS - 1))
                };
                let (dr, dg, db) = unpack_rgb555(packed);
                r = (r + ((dr as i32 * gain) >> 8)).clamp(0, 255);
                g = (g + ((dg as i32 * gain) >> 8)).clamp(0, 255);
                b = (b + ((db as i32 * gain) >> 8)).clamp(0, 255);
                lit = true;
            }
            p = p.wrapping_add(stride);
            plane += 1;
        }
        if lit {
            r as u32 | (g as u32) << 8 | (b as u32) << 16
        } else {
            rgb
        }
    }

    /// The faces with a dynamic record are few: every other one stops at the count.
    #[inline(always)]
    fn apply_dynamic_light(&self, tri: usize, rgb: &mut [u32; 3]) {
        if unsafe { DYNAMIC_TRI_COUNT } != 0 {
            self.light_dynamic_tri(tri, rgb);
        }
    }

    #[inline(never)]
    fn light_dynamic_tri(&self, tri: usize, rgb: &mut [u32; 3]) {
        if unsafe { DYNAMIC_LOOP_POOL } {
            return;
        }
        let first = unsafe { DYNAMIC_TRI_FIRST } as usize;
        let count = unsafe { DYNAMIC_TRI_COUNT } as usize;
        if tri < first || tri >= first + count {
            return;
        }
        // One byte per corner for each stored plane, plane-major.
        let row = unsafe { DYNAMIC_DATA_OFF } + (tri - first) * 3 * unsafe { DYNAMIC_PLANES };
        let mut corner = 0;
        while corner < 3 {
            rgb[corner] = self.dynamic_corner(row + corner, 3, rgb[corner]);
            corner += 1;
        }
    }

    #[inline]
    fn apply_dynamic_loop_light(&self, vertex: usize, rgb: u32) -> u32 {
        if !unsafe { DYNAMIC_LOOP_POOL } {
            return rgb;
        }
        let first = unsafe { DYNAMIC_TRI_FIRST } as usize;
        let count = unsafe { DYNAMIC_TRI_COUNT } as usize;
        if vertex < first || vertex >= first + count {
            return rgb;
        }
        let at = unsafe { DYNAMIC_DATA_OFF } + (vertex - first) * unsafe { DYNAMIC_PLANES };
        self.dynamic_corner(at, 1, rgb)
    }

    /// Pre-expand the 256-entry rgb555 light palette into bytes, with the
    /// options screen's brightness curve baked in. Call once after `load` (the
    /// palette is per-map); `reapply_brightness` repeats it in place when the
    /// level changes with the map still resident.
    pub fn expand_light_palette(&self) {
        unsafe {
            LIGHT_PAL_SRC = self.data.as_ptr();
            LIGHT_PAL_SRC_OFF = self.light_pal_off;
            DYNAMIC_PAL_SRC_OFF = self.dynamic_off;
        }
        Self::reset_lightstyles();
        expand_light_palettes();
    }

    #[inline]
    pub fn tri_rgb_words(&self, t: usize) -> [u32; 3] {
        let w3 = self.tri_word(t, 3);
        let mut rgb = [
            self.light_word((w3 >> 8) as u8),
            self.light_word((w3 >> 16) as u8),
            self.light_word((w3 >> 24) as u8),
        ];
        self.apply_dynamic_light(t, &mut rgb);
        rgb
    }

    #[inline]
    pub fn render_tri(&self, t: usize, uv_words: [u16; 3]) -> RenderTri {
        let w0 = self.tri_word(t, 0);
        let w1 = self.tri_word(t, 1);
        let w3 = self.tri_word(t, 3);
        let mut tri = RenderTri {
            idx: [
                w0 as u16 & 0x3fff,
                (w0 >> 16) as u16 & 0x3fff,
                w1 as u16 & 0x3fff,
            ],
            tex: tex_anim_display((w3 & 0xFF) as usize),
            uv_words,
            rgb: [
                self.light_word((w3 >> 8) as u8),
                self.light_word((w3 >> 16) as u8),
                self.light_word((w3 >> 24) as u8),
            ],
        };
        self.apply_dynamic_light(t, &mut tri.rgb);
        tri
    }

    /// Recover the cook-time swap/rotation solution packed into the unused high
    /// two bits of this record's three 14-bit indices.
    #[inline(always)]
    pub fn tri_quad_pair_code(&self, t: usize) -> Option<u8> {
        let w0 = self.tri_word(t, 0);
        let w1 = self.tri_word(t, 1);
        let code = (((w0 as u16) >> 14) as u8)
            | ((((w0 >> 16) as u16 >> 14) as u8) << 2)
            | ((((w1 as u16) >> 14) as u8) << 4);
        (code & 0x20 != 0).then_some(code)
    }

    // ---- BSP / PVS ----

    /// Out of line, as it always compiled: one shared copy for its callers.
    #[inline(never)]
    pub fn node(&self, i: usize) -> Node {
        self.node_inline(i)
    }

    /// [`Self::node`]'s body, always inlined: for the hull-0 trace recursion, where a
    /// call would return the node through a stack slot in every one of its frames.
    #[inline(always)]
    pub fn node_inline(&self, i: usize) -> Node {
        let (plane, c0, c1) = self.node_record(i);
        let (n, dist_q5) = self.cooked_plane_q5(plane);
        Node { n, dist_q5, c0, c1 }
    }

    // faces_offset is aligned to 4. The records before the nodes are 12
    // and 8 bytes each, and every subsequent node advances by six bytes.
    #[inline(always)]
    fn node_record(&self, i: usize) -> (u16, i32, i32) {
        let o = self.nodes_off + i * NODE_SZ;
        (
            rd_u16(self.data, o),
            rd_i16(self.data, o + 2) as i32,
            rd_i16(self.data, o + 4) as i32,
        )
    }

    /// The two children of node `i`.
    #[inline(always)]
    pub fn node_children(&self, i: usize) -> (i32, i32) {
        let (_, c0, c1) = self.node_record(i);
        (c0, c1)
    }

    /// Render BSP trace. Decode one distance and two children per segment.
    /// On axial planes use the tagged coordinate directly so the R3000
    /// need not form a normal and issue six multiplies.
    #[inline(always)]
    pub fn node_segment_q5(&self, i: usize, a: [i32; 3], b: [i32; 3]) -> (i32, i32, i32, i32) {
        self.node_pair_q5::<false>(i, a, b)
    }

    /// Extreme signed distances over an axis-aligned box. Every tagged
    /// axial normal points along the positive axis, so only oblique
    /// planes need a min/max corner choice for each normal component.
    #[inline(always)]
    pub fn node_box_q5(&self, i: usize, low: [i32; 3], high: [i32; 3]) -> (i32, i32, i32, i32) {
        self.node_pair_q5::<true>(i, low, high)
    }

    #[inline(always)]
    fn node_pair_q5<const BOX: bool>(
        &self,
        i: usize,
        mut a: [i32; 3],
        mut b: [i32; 3],
    ) -> (i32, i32, i32, i32) {
        const SHIFT: i32 = PLANE_NORMAL_FRAC_BITS - 5;
        let (plane, c0, c1) = self.node_record(i);
        let tag = plane >> cooked::PLANE_REF_TAG_SHIFT;
        let p = (plane & cooked::PLANE_REF_INDEX_MASK) as usize;
        let (da, db) = if tag != 0 {
            let d = self.axial_plane_dist(p);
            let side = |v: [i32; 3]| {
                (v[tag as usize - 1].wrapping_mul(PLANE_NORMAL_ONE) >> SHIFT).wrapping_sub(d)
            };
            (side(a), side(b))
        } else {
            let (n, d) = self.cooked_plane_q5(plane);
            if BOX {
                for k in 0..3 {
                    if n[k] < 0 {
                        core::mem::swap(&mut a[k], &mut b[k]);
                    }
                }
            }
            let side = |v: [i32; 3]| {
                ((n[0] as i32 * v[0] + n[1] as i32 * v[1] + n[2] as i32 * v[2]) >> SHIFT)
                    .wrapping_sub(d)
            };
            (side(a), side(b))
        };
        (da, db, c0, c1)
    }

    /// Which side of node `i`'s plane `e` is on, as `dot12_q5(n, e) - dist_q5`
    /// on the decoded node, and the node's two children. The same arithmetic
    /// without the out-of-line [`Self::node`] returning a Node through memory;
    /// an axial plane's two zero products are left out (they add nothing).
    #[inline(always)]
    pub fn node_side_q5(&self, i: usize, e: [i32; 3]) -> (i32, i32, i32) {
        const SHIFT: i32 = PLANE_NORMAL_FRAC_BITS - 5;
        let (plane_ref, c0, c1) = self.node_record(i);
        let tag = plane_ref >> cooked::PLANE_REF_TAG_SHIFT;
        let p = (plane_ref & cooked::PLANE_REF_INDEX_MASK) as usize;
        let side = if tag != 0 {
            ((e[tag as usize - 1] * PLANE_NORMAL_ONE) >> SHIFT) - self.axial_plane_dist(p)
        } else {
            let po = self.planes_off + p * PLANE_SZ;
            ((rd_i16(self.data, po) as i32 * e[0]
                + rd_i16(self.data, po + 2) as i32 * e[1]
                + rd_i16(self.data, po + 4) as i32 * e[2])
                >> SHIFT)
                - rd_i32(self.data, po + 6)
        };
        (side, c0, c1)
    }

    /// Distance word of axial plane `i` (cook-validated index). The table
    /// starts word aligned in the u32-aligned map buffer.
    #[inline(always)]
    fn axial_plane_dist(&self, i: usize) -> i32 {
        rd_i32_aligned(
            self.data,
            self.axial_planes_off + i * cooked::AXIAL_PLANE_RECORD_SIZE,
        )
    }

    /// The plane a cook-validated plane reference names.
    #[inline(always)]
    fn cooked_plane_q5(&self, plane_ref: u16) -> ([i16; 3], i32) {
        let tag = plane_ref >> cooked::PLANE_REF_TAG_SHIFT;
        let i = (plane_ref & cooked::PLANE_REF_INDEX_MASK) as usize;
        if tag != 0 {
            return (cooked::axial_plane_normal(tag), self.axial_plane_dist(i));
        }
        let po = self.planes_off + i * PLANE_SZ;
        (
            [
                rd_i16(self.data, po),
                rd_i16(self.data, po + 2),
                rd_i16(self.data, po + 4),
            ],
            rd_i32(self.data, po + 6),
        )
    }

    #[inline]
    fn plane(&self, plane_ref: u16) -> ([i16; 3], i32) {
        let (n, dist_q5) = self.plane_q5(plane_ref);
        (n, q5_to_world_nearest(dist_q5))
    }

    #[inline]
    fn plane_q5(&self, plane_ref: u16) -> ([i16; 3], i32) {
        let i = (plane_ref & cooked::PLANE_REF_INDEX_MASK) as usize;
        let count = if plane_ref >> cooked::PLANE_REF_TAG_SHIFT != 0 {
            self.n_axial_planes
        } else {
            self.n_generic_planes
        };
        if i >= count {
            return ([0, PLANE_NORMAL_ONE as i16, 0], 0);
        }
        self.cooked_plane_q5(plane_ref)
    }

    #[inline]
    fn signed_plane(&self, group: u16) -> ([i16; 3], i32) {
        let (n, d) = self.plane(cooked::face_group_plane_ref(group));
        if group & cooked::FACE_GROUP_FLIP == 0 {
            (n, d)
        } else {
            ([-n[0], -n[1], -n[2]], -d)
        }
    }

    /// Compile one already-unioned visibility row into the renderer's visible-face
    /// lists. This is `psx_goldsrc::pvs_faces::compile_faces` with the face-id
    /// bound split from the entry capacity (see `pvs_compile`) and every field of
    /// a face read once, as three words, from its 12-byte record: the generic walk
    /// asks the map for each flag and field separately, and the byte readers
    /// behind those calls were most of the cost of a rebuild. The lists have
    /// the same entries and order as `pvs_compile::compile_faces_capped`.
    /// Here `group_face` must be empty. Only the water bit of the first
    /// face table was used in play, so store it in the group head instead.
    /// The `pvs-check` feature compares both representations on every rebuild.
    ///
    /// # Panics
    /// Panics on inconsistent buffer shapes, as `compile_faces` does.
    #[inline(never)]
    pub fn compile_visible_faces(
        &self,
        visibility: &[u8],
        animated: &[u32],
        previous_groups: usize,
        out: psx_goldsrc::pvs_faces::FaceBuffers<'_>,
    ) -> psx_goldsrc::pvs_faces::FaceSummary {
        use psx_goldsrc::pvs_faces::{
            FaceSummary, PVS_FACE_COUNT_MASK, PVS_FACE_CUTOUT, PVS_FACE_SPECIAL, PVS_GROUP_LIQUID,
            PVS_LINK_END,
        };
        let face_limit = out.marks.len() * 32;
        let entry_capacity = out.indices.len();
        let max_groups = out.group_first.len();
        let group_capacity = out.active_groups.len();
        let max_leaves = visibility.len() * 8;
        let texture_count = animated.len() * 32;
        assert!(face_limit <= u16::MAX as usize + 1 && max_groups <= u16::MAX as usize);
        assert!(out.next.len() >= entry_capacity);
        // At most 32767 entries. The largest valid index is 32766, so
        // adding the liquid bit still cannot produce the 0xffff sentinel.
        assert!(entry_capacity < PVS_GROUP_LIQUID as usize);
        assert!(out.group_face.is_empty() && group_capacity <= max_groups);
        assert!(previous_groups <= group_capacity);
        assert!(out.animated_textures.len() == animated.len() && texture_count.is_power_of_two());
        let mut old_group = 0usize;
        while old_group < previous_groups {
            out.group_first[out.active_groups[old_group] as usize] = PVS_LINK_END;
            old_group += 1;
        }
        let mut summary = FaceSummary::default();
        out.animated_textures.fill(0);
        out.marks.fill(0);

        let base = self.data.as_ptr();
        let n_marks = self.n_marks;
        let record_count = out.records.len();
        let texture_mask = texture_count - 1;
        let mut face_count = 0usize;
        let mut group_count = 0usize;
        let mut triangle_references = 0usize;
        let mut has_translucent = false;
        let mut has_texture_animation = false;
        let mut leaf_count = 0usize;

        let leaves = self.n_visleaves.min(max_leaves);
        let mut i = 0usize;
        while i < leaves {
            // SAFETY: i < leaves <= max_leaves = visibility.len() * 8.
            let row = unsafe { *visibility.get_unchecked(i >> 3) };
            // Most of a row is zero bytes: skip each in one test.
            if row == 0 && i & 7 == 0 {
                i += 8;
                continue;
            }
            let bit = row & (1u8 << (i & 7));
            i += 1;
            if bit == 0 {
                continue;
            }
            leaf_count += 1;
            let leaf_record = self.leaves_off + i * LEAF_SZ;
            // Leaf records are 8 bytes at an even offset (nodes are 6 bytes
            // after the word-aligned faces section).
            let first_mark = rd_u16(self.data, leaf_record + 4) as usize;
            let mark_end = (first_mark
                + cooked::leaf_mark_count(rd_u16(self.data, leaf_record + 6)) as usize)
                .min(n_marks);
            let mut mj = first_mark;
            while mj < mark_end {
                // SAFETY: mark indices below n_marks lie inside the marks section.
                let face =
                    unsafe { base.add(self.marks_off + mj * 2).cast::<u16>().read() } as usize;
                mj += 1;
                if face >= face_limit {
                    continue;
                }
                let mark_bit = 1u32 << (face & 31);
                // SAFETY: face < face_limit = marks.len() * 32.
                let mark_word = unsafe { out.marks.get_unchecked_mut(face >> 5) };
                if *mark_word & mark_bit != 0 {
                    continue;
                }
                *mark_word |= mark_bit;
                // SAFETY: a marked face id indexes a record of the faces section (the
                // cooker emits only valid marks); records are three aligned words.
                let rec = unsafe { base.add(self.faces_off + face * FACE_SZ).cast::<u32>() };
                let (w0, w1, w2) = unsafe {
                    (
                        u32::from_le(rec.read()),
                        u32::from_le(rec.add(1).read()),
                        u32::from_le(rec.add(2).read()),
                    )
                };
                let raw_count = (w0 >> 16) as u16;
                let packed_group = w1 as u16;
                let tex_flags = (w2 >> 16) as u16;
                let count = raw_count & cooked::FACE_COUNT_MASK;
                if count == 0 || count > PVS_FACE_COUNT_MASK {
                    continue;
                }
                if face_count >= entry_capacity {
                    continue;
                }
                let group = (packed_group & cooked::FACE_GROUP_MASK) as usize;
                if group >= max_groups {
                    continue;
                }
                let flags = (tex_flags >> 8) as u8;
                let liquid = flags & 2 != 0;
                let head = out.group_first[group];
                let (next, water) = if head == PVS_LINK_END {
                    if group_count >= group_capacity {
                        break;
                    }
                    out.active_groups[group_count] = group as u16;
                    group_count += 1;
                    (PVS_LINK_END, 0)
                } else {
                    (head & !PVS_GROUP_LIQUID, head & PVS_GROUP_LIQUID)
                };

                let entry = face_count;
                out.indices[entry] = face as u16;
                let tex = (tex_flags & 0xff) as usize;
                let tex_index = tex & texture_mask;
                let is_animated = animated[tex_index >> 5] & (1 << (tex_index & 31)) != 0;
                has_translucent |= liquid;
                has_texture_animation |= is_animated;
                if is_animated {
                    out.animated_textures[tex_index >> 5] |= 1u32 << (tex_index & 31);
                }
                triangle_references += count as usize;
                out.next[entry] = next;
                out.group_first[group] =
                    entry as u16 | water | if liquid { PVS_GROUP_LIQUID } else { 0 };
                face_count += 1;
            }
        }

        // The cached records, in a second pass with nothing else live: decoding
        // the sphere inside the walk above spilled its registers on every face.
        let records = face_count.min(record_count);
        let mut entry = 0usize;
        while entry < records {
            let face = out.indices[entry] as usize;
            // SAFETY: as in the walk above, `face` came from a valid mark.
            let rec = unsafe { base.add(self.faces_off + face * FACE_SZ).cast::<u32>() };
            let (w0, w1, w2) = unsafe {
                (
                    u32::from_le(rec.read()),
                    u32::from_le(rec.add(1).read()),
                    u32::from_le(rec.add(2).read()),
                )
            };
            let first = w0 as u16;
            let count = (w0 >> 16) as u16 & cooked::FACE_COUNT_MASK;
            let flags = (w2 >> 24) as u8;
            let (center, radius) =
                self.decode_face_bounds(first, flags, (w1 >> 16) as u16, w2 as u16);
            // Cutout-backed (0x40), liquid (2), coplanar backdrop (8) and a
            // lightstyle plane all send a face down the generic emit path.
            let special =
                flags & (0x40 | 2 | 8) != 0 || (w1 as u16 >> cooked::FACE_GROUP_BITS) & 1 != 0;
            out.records[entry] = psx_goldsrc::pvs_faces::PvsFaceRec {
                first,
                count: count
                    | if special { PVS_FACE_SPECIAL } else { 0 }
                    | if flags & 0x40 != 0 {
                        PVS_FACE_CUTOUT
                    } else {
                        0
                    },
                center: [center[0] as i16, center[1] as i16, center[2] as i16],
                radius: radius as u16,
                tex: (w2 >> 16) as u8,
                // loop 1, liquid 2, refined 4, backdrop 8, patch 0x10 move up three bits.
                meta: (flags & 0x1f) << 3,
            };
            entry += 1;
        }

        summary.leaf_count = leaf_count;
        summary.face_count = face_count;
        summary.group_count = group_count;
        summary.triangle_references = triangle_references;
        summary.has_translucent = has_translucent;
        summary.has_texture_animation = has_texture_animation;
        summary
    }

    /// `(visofs, mark_start, mark_count)` for leaf `i`.
    #[inline]
    pub fn leaf(&self, i: usize) -> (i32, usize, usize) {
        let o = self.leaves_off + i * LEAF_SZ;
        (
            rd_i32(self.data, o),
            rd_u16(self.data, o + 4) as usize,
            cooked::leaf_mark_count(rd_u16(self.data, o + 6)) as usize,
        )
    }

    /// The HLMJ tag is meaningful only after checking the map version. Older
    /// signed negative visibility offsets keep their all-visible meaning.
    #[inline]
    pub fn paired_pvs(&self) -> bool {
        matches!(
            rd_u32(self.data, cooked::HEADER_MAGIC_OFFSET),
            cooked::MAGIC_HLMJ | cooked::MAGIC_HLMK
        )
    }

    #[inline]
    pub fn decode_paired_pvs(&self, leaf: usize, out: &mut [u8], merge: bool) -> bool {
        if !self.paired_pvs() || leaf == 0 || leaf > self.n_visleaves {
            return false;
        }
        let leaves =
            &self.data[self.leaves_off..self.leaves_off + (self.n_visleaves + 1) * LEAF_SZ];
        hl_format::pvs_pair::decode(self.vis(), leaves, leaf, out.len(), out, merge)
    }

    /// Source BSP liquid class for leaf `i`: 0 ordinary, 1 water, 2 slime,
    /// 3 lava. This is the authoritative GoldSrc point-contents result used by
    /// swimming; func_water entities remain a separate moving-volume path.
    #[inline]
    pub fn leaf_liquid(&self, i: usize) -> u8 {
        // The world BSP rooted at node zero addresses leaf 0 plus exactly
        // dmodel[0].visleafs. Later records belong to brush submodels.
        if i > self.n_visleaves {
            return 0;
        }
        let o = self.leaves_off + i * LEAF_SZ;
        cooked::leaf_liquid(rd_u16(self.data, o + 6))
    }

    /// Face index referenced by marksurface `j`.
    #[inline]
    pub fn mark(&self, j: usize) -> usize {
        rd_u16(self.data, self.marks_off + j * 2) as usize
    }

    #[inline]
    pub fn face_plane(&self, f: usize) -> ([i16; 3], i32) {
        self.group_plane(self.face_group(f))
    }

    #[inline]
    pub fn group_plane(&self, group: usize) -> ([i16; 3], i32) {
        if group >= self.n_face_groups {
            return ([0, 4096, 0], 0);
        }
        self.signed_plane(rd_u16(
            self.data,
            self.face_groups_off + group * FACE_GROUP_SZ,
        ))
    }

    /// Fused plane-group decode for the PVS active-group hot loop. Both the
    /// group id and its signed plane reference are cook-validated, so avoid the
    /// two generic bounds branches and nested calls paid once per visible group
    /// per frame.
    #[inline(always)]
    pub fn cooked_group_plane(&self, group: usize) -> ([i16; 3], i32) {
        let packed = rd_u16(self.data, self.face_groups_off + group * FACE_GROUP_SZ);
        self.unpack_group_plane(packed)
    }

    /// Test a cook-validated active face group without expanding an axial
    /// normal. Keep the Q14 product's wrap before the arithmetic shift.
    #[inline(always)]
    pub fn group_faces_eye(&self, group: usize, eye: [i32; 3]) -> bool {
        let packed = rd_u16(self.data, self.face_groups_off + group * FACE_GROUP_SZ);
        let axis = (packed >> cooked::FACE_GROUP_TAG_SHIFT) & 3;
        let c = match axis {
            1 => eye[0],
            2 => eye[1],
            3 => eye[2],
            _ => {
                let (n, d) = self.unpack_group_plane(packed);
                return super::dot_plane(n, eye) > d;
            }
        };
        let plane = (packed & cooked::FACE_GROUP_INDEX_MASK) as usize;
        let d = q5_to_world_nearest(self.axial_plane_dist(plane));
        let (c, d) = if packed & cooked::FACE_GROUP_FLIP != 0 {
            (c.wrapping_neg(), -d)
        } else {
            (c, d)
        };
        (c << PLANE_NORMAL_FRAC_BITS) >> PLANE_NORMAL_FRAC_BITS > d
    }

    #[inline(always)]
    fn unpack_group_plane(&self, packed: u16) -> ([i16; 3], i32) {
        let flipped = packed & cooked::FACE_GROUP_FLIP != 0;
        let tag = (packed >> cooked::FACE_GROUP_TAG_SHIFT) & 3;
        let plane = (packed & cooked::FACE_GROUP_INDEX_MASK) as usize;
        let (n, d_q5) = if tag != 0 {
            (
                cooked::axial_plane_normal(tag),
                self.axial_plane_dist(plane),
            )
        } else {
            let o = self.planes_off + plane * PLANE_SZ;
            // Plane records are 10 bytes, so the i32 distance alternates
            // between word-aligned and word+2. Two aligned halfword loads are
            // exact in both cases and avoid the four-byte reconstruction in
            // this hot loop.
            let d_lo = rd_u16(self.data, o + 6) as u32;
            let d_hi = rd_u16(self.data, o + 8) as u32;
            (
                [
                    rd_i16(self.data, o),
                    rd_i16(self.data, o + 2),
                    rd_i16(self.data, o + 4),
                ],
                (d_lo | (d_hi << 16)) as i32,
            )
        };
        let d = q5_to_world_nearest(d_q5);
        if flipped {
            ([-n[0], -n[1], -n[2]], -d)
        } else {
            (n, d)
        }
    }

    /// `face_plane` through the fused cooked decode, for the per-face entity
    /// passes: the same plane, without the two bounds branches and the nested
    /// out-of-line `group_plane` call per face. The cook validates every face's
    /// group and every group's plane reference.
    #[inline(always)]
    pub fn face_plane_cooked(&self, f: usize) -> ([i16; 3], i32) {
        self.cooked_group_plane(self.face_group(f))
    }

    #[inline]
    pub fn face_group(&self, f: usize) -> usize {
        (rd_u16(self.data, self.faces_off + f * FACE_SZ + 4) & cooked::FACE_GROUP_MASK) as usize
    }

    /// Compact authored dynamic-light gate (0 = ordinary baked lighting,
    /// 1 = face has one or more sparse lightstyle planes).
    #[inline]
    pub fn face_lightstyle(&self, f: usize) -> u8 {
        let o = self.faces_off + f * FACE_SZ;
        ((rd_u16(self.data, o + 4) >> cooked::FACE_GROUP_BITS) as u8) & 1
    }

    /// GoldSrc `sound/materials.txt` classification packed by the cooker into
    /// the otherwise-unused face metadata bits (zero/default = concrete).
    #[inline]
    pub fn face_material(&self, f: usize) -> u8 {
        let o = self.faces_off + f * FACE_SZ;
        unsafe {
            let p = self.data.as_ptr().add(o);
            let packed_group = rd_u16(self.data, o + 4);
            (((packed_group >> 13) as u8) & 7)
                | ((p.add(cooked::FACE_FLAGS_OFFSET).read() >> 4) & 8)
        }
    }

    #[inline(never)]
    #[optimize(size)]
    fn impact_material_faces(
        &self,
        pos: [i32; 3],
        normal_q12: [i32; 3],
        first: usize,
        count: usize,
    ) -> Option<(i32, u8)> {
        let end = first.saturating_add(count).min(self.n_faces);
        let mut best = i32::MAX;
        let mut material = None;
        for f in first.min(end)..end {
            let (n, dist) = self.face_plane(f);
            let alignment = ((n[0] as i32 * normal_q12[0])
                + (n[1] as i32 * normal_q12[1])
                + (n[2] as i32 * normal_q12[2]))
                >> 12;
            if alignment.abs() < PLANE_NORMAL_ONE / 2 {
                continue;
            }
            let plane_pos =
                ((n[0] as i32 * pos[0]) + (n[1] as i32 * pos[1]) + (n[2] as i32 * pos[2]))
                    >> PLANE_NORMAL_FRAC_BITS;
            let plane_error = (plane_pos - dist).abs();
            if plane_error > 6 {
                continue;
            }
            let (center, radius) = self.face_bounds(f);
            // Saturating: a face is a few thousand units across at most, and an
            // outlier only has to compare farther than `reach`.
            let sq = |v: i32| v.saturating_mul(v);
            let distance2 = sq(pos[0] - center[0])
                .saturating_add(sq(pos[1] - center[1]))
                .saturating_add(sq(pos[2] - center[2]));
            let reach = radius + 8;
            if distance2 > reach.saturating_mul(reach) {
                continue;
            }
            // Plane agreement dominates; the centre term disambiguates two
            // coplanar materials sharing a leaf or brush submodel.
            let score = (plane_error * 1_000_000).saturating_add(distance2);
            if score < best {
                best = score;
                material = Some((score, self.face_material(f)));
            }
        }
        material
    }

    /// Material at a static-world impact. The normal-side nudge selects the
    /// visible leaf, reducing the cold crowbar lookup from every map face to
    /// that leaf's compact marksurface list.
    pub fn world_impact_material(&self, pos: [i32; 3], normal_q12: [i32; 3], leaf: i32) -> u8 {
        if let Some(found) = self.leaf_impact_material(pos, normal_q12, leaf) {
            return found;
        }
        let (first, count) = self.submodel(0);
        self.impact_material_faces(pos, normal_q12, first, count)
            .map_or(MATERIAL_CONCRETE, |(_, material)| material)
    }

    /// The material of the nearest of `leaf`'s own faces under an impact, or None when the
    /// leaf is outside the visible set or none of its faces holds the point: the bounded part
    /// of [`Self::world_impact_material`], without its every-face fallback.
    #[optimize(size)]
    pub fn leaf_impact_material(
        &self,
        pos: [i32; 3],
        normal_q12: [i32; 3],
        leaf: i32,
    ) -> Option<u8> {
        if leaf >= 0 {
            let (_, mark_first, mark_count) = self.leaf(leaf as usize);
            let mut best: Option<(i32, u8)> = None;
            let mut i = mark_first;
            while i < mark_first.saturating_add(mark_count).min(self.n_marks) {
                let f = self.mark(i);
                if let Some(found) = self.impact_material_faces(pos, normal_q12, f, 1) {
                    if best.map_or(true, |old| found.0 < old.0) {
                        best = Some(found);
                    }
                }
                i += 1;
            }
            if let Some((_, found)) = best {
                return Some(found);
            }
        }
        None
    }

    /// Material at an entity-local brush impact (caller applies the mover's
    /// inverse translation/rotation once, matching its collision trace).
    pub fn submodel_impact_material(
        &self,
        submodel: usize,
        local_pos: [i32; 3],
        local_normal_q12: [i32; 3],
    ) -> u8 {
        let (first, count) = self.submodel(submodel);
        self.impact_material_faces(local_pos, local_normal_q12, first, count)
            .map_or(MATERIAL_CONCRETE, |(_, material)| material)
    }

    /// (center, radius): the face's frustum-cull bounding sphere, exactly as
    /// the cook measured it. Out of line: the PVS compile decodes in place and
    /// the loop emitter's key bias reads [`Self::face_radius`].
    #[inline(never)]
    pub fn face_bounds(&self, f: usize) -> ([i32; 3], i32) {
        // SAFETY: face records are three aligned words inside the faces
        // section (the cook pads their start to four bytes).
        let rec = unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ)
                .cast::<u32>()
        };
        let (w0, w1, w2) = unsafe {
            (
                u32::from_le(rec.read()),
                u32::from_le(rec.add(1).read()),
                u32::from_le(rec.add(2).read()),
            )
        };
        self.decode_face_bounds(w0 as u16, (w2 >> 24) as u8, (w1 >> 16) as u16, w2 as u16)
    }

    /// Just the radius of [`Self::face_bounds`]: one halfword unless the face
    /// has a wide record.
    #[inline(always)]
    pub fn face_radius(&self, f: usize) -> i32 {
        let o = self.faces_off + f * FACE_SZ;
        let hi = rd_u16(self.data, o + cooked::FACE_BOUNDS_OFFSET + 2);
        let radius = cooked::face_bounds_radius(hi);
        if radius != 0 {
            return radius;
        }
        let lo = rd_u16(self.data, o + cooked::FACE_BOUNDS_OFFSET);
        self.wide_face_bounds(lo as usize).1
    }

    /// The sphere from a face record's `first`, flags and two bounds halfwords:
    /// a centre offset from the face's reference vertex (its first loop vertex,
    /// or the first corner of its first raw triangle), or a wide record.
    #[inline(always)]
    fn decode_face_bounds(&self, first: u16, flags: u8, lo: u16, hi: u16) -> ([i32; 3], i32) {
        let radius = cooked::face_bounds_radius(hi);
        if radius == 0 {
            return self.wide_face_bounds(lo as usize);
        }
        let first = first as usize;
        let index = if flags & cooked::FACE_FLAGS_LOOP_POOL != 0 {
            rd_u16(self.data, self.loopvert_o(first))
        } else {
            rd_u16(self.data, self.tri_off + first * TRI_SZ)
        } & cooked::LOOPVERT_INDEX_MASK;
        let v = self.vert(index as usize);
        (
            cooked::face_bounds_center(lo, hi, [v.x as i32, v.y as i32, v.z as i32]),
            radius,
        )
    }

    /// A face sphere too large for the short form: `i16 center[3] | u16 radius`.
    #[cold]
    #[inline(never)]
    fn wide_face_bounds(&self, index: usize) -> ([i32; 3], i32) {
        let o = self.wide_bounds_off + index * cooked::WIDE_FACE_BOUNDS_RECORD_SIZE;
        (
            [
                rd_i16(self.data, o) as i32,
                rd_i16(self.data, o + 2) as i32,
                rd_i16(self.data, o + 4) as i32,
            ],
            rd_u16(self.data, o + 6) as i32,
        )
    }

    /// (first, count): a loop face's loop-vertex range, or a raw face's tri range.
    #[inline]
    pub fn face_tris(&self, f: usize) -> (usize, usize) {
        let o = self.faces_off + f * FACE_SZ;
        (
            rd_u16(self.data, o) as usize,
            (rd_u16(self.data, o + 2) & cooked::FACE_COUNT_MASK) as usize,
        )
    }

    /// The draw-order offset the cook chose for face `f`, in ordering-table buckets.
    #[inline]
    pub fn face_order_offset(&self, f: usize) -> i32 {
        cooked::face_order_offset(rd_u16(self.data, self.faces_off + f * FACE_SZ + 2))
    }

    /// True if face `f` stores a vertex loop (fan at render time); else raw tris.
    #[inline]
    pub fn face_is_loop(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 1
                != 0
        }
    }

    /// True when `(first,count)` addresses fixed four-corner records in the
    /// loop-vertex pool. Native records preserve the source quad until runtime;
    /// bit15 on the fourth corner marks a three-corner fallback record.
    #[inline]
    pub fn face_is_patch(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 0x10
                != 0
        }
    }

    /// True for a masked-cutout face the cook found solid brushwork close
    /// behind (grate over slabs). Only these take the cutout OT pull-forward;
    /// a freestanding cutout (gate, trim) pulled forward would paint over
    /// nearer opaque geometry instead.
    #[inline]
    pub fn face_cutout_backed(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 0x40
                != 0
        }
    }

    /// True when the cook refined this raw face into UV-grid cells. Children
    /// receive local painter keys; only explicitly tagged regular cells may
    /// combine their two coplanar triangles into one depth-safe GT4.
    #[inline]
    pub fn face_refined_topology(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 4
                != 0
        }
    }

    /// True for a liquid face that is directly coplanar with opaque terrain.
    /// The PS1 renderer biases it behind that terrain so subdivision cannot
    /// reverse the source BSP's surface ownership.
    #[inline]
    pub fn face_coplanar_backdrop(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 8
                != 0
        }
    }

    /// True if the face belongs to a liquid boundary. This identity is kept
    /// even when GoldSrc's map-wide VIS test requires opaque water.
    #[inline]
    pub fn face_liquid(&self, f: usize) -> bool {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_FLAGS_OFFSET)
                .read()
                & 2
                != 0
        }
    }

    /// True when this liquid face may be blended over geometry visible across
    /// the boundary. GoldSrc decides this once for the complete map.
    #[inline]
    pub fn face_translucent(&self, f: usize) -> bool {
        self.water_alpha_supported && self.face_liquid(f)
    }

    #[inline]
    pub fn water_alpha_supported(&self) -> bool {
        self.water_alpha_supported
    }

    #[inline]
    pub fn face_tex(&self, f: usize) -> usize {
        unsafe {
            self.data
                .as_ptr()
                .add(self.faces_off + f * FACE_SZ + cooked::FACE_TEX_OFFSET)
                .read() as usize
        }
    }

    #[inline]
    fn loopvert_o(&self, v: usize) -> usize {
        self.lv_off + v * 4
    }

    #[inline]
    pub fn loop_vert_idx(&self, v: usize) -> u16 {
        rd_u16(self.data, self.loopvert_o(v))
    }

    /// Fused single-pass decode of one static loop vertex in PS1-ready packed
    /// form. One offset computation + one unaligned word read + one palette
    /// hit. Patch batches select this after one face-context test.
    #[inline]
    fn loop_vert_static(&self, v: usize) -> PackedLoopVert {
        let o = self.loopvert_o(v);
        unsafe {
            let idx_uv = self.data.as_ptr().add(o).cast::<u32>().read();
            let light = *self.data.as_ptr().add(self.lv_light_off + v);
            let rgb = *core::ptr::addr_of!(LIGHT_PAL_RGB)
                .cast::<u32>()
                .add(light as usize);
            PackedLoopVert {
                // Five-byte loop records are intentionally dense, so their
                // first word is not generally aligned. On MIPS, one explicit
                // unaligned word read becomes LWL/LWR instead of four LBU
                // loads plus shifts and ORs in every world-fan iteration.
                //
                // Bits 14/15 of the index word are cook-authored topology
                // flags (triangle/seamed markers, blocked edges, the runtime
                // subdivision bit), NOT part of the vertex index. The legacy
                // fan walk consumed them unmasked, so any flagged face that
                // fell back from the quad path projected through a garbage
                // index (real_index | 0x4000) -- an unchecked write into the
                // projection scratch on trusted paths, a bounds panic on
                // checked ones. Flag readers use `loop_vert_idx` (raw).
                idx: idx_uv as u16 & 0x3fff,
                uv: (idx_uv >> 16) as u16,
                rgb,
            }
        }
    }

    #[inline(always)]
    pub fn dynamic_loop_active() -> bool {
        unsafe { DYNAMIC_LOOP_POOL }
    }

    /// General loop-vertex decode used by rolling fans. It retains switchable
    /// qrad lightstyles; four-corner patches hoist this sparse-state decision
    /// through `patch_corners` instead.
    #[inline]
    pub fn loop_vert(&self, v: usize) -> PackedLoopVert {
        let mut vertex = self.loop_vert_static(v);
        vertex.rgb = self.apply_dynamic_loop_light(v, vertex.rgb);
        vertex
    }

    /// Persistent runtime subdivision bit for a native quad. The cooker leaves
    /// bit 15 of corner zero unused; triangle/seamed markers live on corner
    /// three and blocked-edge flags use bit 14. Keeping ownership beside the
    /// source patch avoids four edge-table searches on policy-hold frames.
    #[inline(always)]
    pub unsafe fn patch_subdiv_active(&self, first: usize) -> bool {
        rd_u16(self.data, self.loopvert_o(first)) & 0x8000 != 0
    }

    /// A native quad that was rejected before its decision on the last rank frame: bit 15 of its
    /// second corner word (the cooker keeps corner one's flag bits clear). Hold frames decide such
    /// a patch fresh instead of replaying its stored bit.
    #[inline(always)]
    pub unsafe fn patch_undecided(&self, first: usize) -> bool {
        rd_u16(self.data, self.loopvert_o(first + 1)) & 0x8000 != 0
    }

    #[inline(always)]
    pub unsafe fn set_patch_undecided(&self, first: usize, undecided: bool) {
        let ptr = self
            .data
            .as_ptr()
            .add(self.loopvert_o(first + 1))
            .cast::<u16>()
            .cast_mut();
        let word = ptr.read_unaligned();
        ptr.write_unaligned((word & 0x7fff) | ((undecided as u16) << 15));
    }

    #[inline(always)]
    pub unsafe fn set_patch_subdiv_active(&self, first: usize, active: bool) {
        let ptr = self
            .data
            .as_ptr()
            .add(self.loopvert_o(first))
            .cast::<u16>()
            .cast_mut();
        let word = ptr.read_unaligned();
        ptr.write_unaligned((word & 0x7fff) | ((active as u16) << 15));
    }

    #[inline(always)]
    pub fn loop_corners4(&self, first: usize) -> [PackedLoopVert; 4] {
        // Test the face context once per patch, not once per corner. Ordinary
        // static geometry then compiles to four straight packed decodes.
        if Self::dynamic_loop_active() {
            [
                self.loop_vert(first),
                self.loop_vert(first + 1),
                self.loop_vert(first + 2),
                self.loop_vert(first + 3),
            ]
        } else {
            [
                self.loop_vert_static(first),
                self.loop_vert_static(first + 1),
                self.loop_vert_static(first + 2),
                self.loop_vert_static(first + 3),
            ]
        }
    }

    /// Decode the patch at loop vertex `first` into `out` (returned by value the corners cost two
    /// copies) and return its blocked-edge mask, from the topology bits of the same words.
    #[inline(always)]
    pub fn patch_corners(&self, first: usize, out: &mut [PackedLoopVert; 4]) -> u8 {
        let blocked_edges = self.patch_corners_static(first, out);
        if Self::dynamic_loop_active() {
            self.light_patch_vertices(first, out);
        }
        blocked_edges
    }

    #[inline(never)]
    fn patch_corners_static(&self, first: usize, out: &mut [PackedLoopVert; 4]) -> u8 {
        // The R3000 has no data cache, so every load is a RAM
        // stall. Read each corner's index/uv word once and take the topology
        // flags from it (they used to be four more byte loads), and fetch the
        // four light-palette indices as one unaligned word instead of four
        // byte loads. Same bits, fewer loads.
        unsafe {
            let words = self.data.as_ptr().add(self.loopvert_o(first)).cast::<u32>();
            let lights = self
                .data
                .as_ptr()
                .add(self.lv_light_off + first)
                .cast::<u32>()
                .read_unaligned();
            let palette = core::ptr::addr_of!(LIGHT_PAL_RGB).cast::<u32>();
            let (mut blocked_edges, mut i) = (0, 0);
            while i < 4 {
                let idx_uv = words.add(i).read();
                *out.get_unchecked_mut(i) = PackedLoopVert {
                    idx: idx_uv as u16 & 0x3fff,
                    uv: (idx_uv >> 16) as u16,
                    rgb: *palette.add(((lights >> (8 * i)) & 0xff) as usize),
                };
                // Edge bits follow the outline: corners 0, 1, 3, 2.
                blocked_edges |= ((idx_uv as u16 >> 14) as u8 & 1) << (i ^ (i >> 1));
                i += 1;
            }
            blocked_edges
        }
    }

    /// The raw words of [`Self::patch_corners`]: index, topology bits and uv of each
    /// corner, and the four light-palette indices.
    #[inline(always)]
    pub unsafe fn patch_words(&self, first: usize) -> ([u32; 4], u32) {
        let data = self.data.as_ptr();
        let words = data.add(self.loopvert_o(first)).cast::<[u32; 4]>().read();
        let lights = data.add(self.lv_light_off + first).cast::<u32>();
        (words, lights.read_unaligned())
    }

    // Only the light varies on switchable faces. Keep the uncommon light
    // walk out of the fast decoder and preserve partially covered patches.
    #[inline(never)]
    pub(crate) fn light_patch_vertices(&self, first: usize, vertices: &mut [PackedLoopVert; 4]) {
        for (i, v) in vertices.iter_mut().enumerate() {
            v.rgb = self.apply_dynamic_loop_light(first + i, v.rgb);
        }
    }

    /// Build a RenderTri from three absolute loop-vertex indices (the runtime fan
    /// of a loop face), carrying the face's single texture.
    #[inline]
    pub fn loop_render_tri(&self, tex: usize, va: usize, vb: usize, vc: usize) -> RenderTri {
        // Submodel loops can carry switchable lightstyles. Hoist their sparse
        // context test over the complete triangle instead of repeating it for
        // each of its three vertices.
        let (a, b, c) = if Self::dynamic_loop_active() {
            (self.loop_vert(va), self.loop_vert(vb), self.loop_vert(vc))
        } else {
            (
                self.loop_vert_static(va),
                self.loop_vert_static(vb),
                self.loop_vert_static(vc),
            )
        };
        RenderTri {
            idx: [a.idx, b.idx, c.idx],
            tex,
            uv_words: [a.uv, b.uv, c.uv],
            rgb: [a.rgb, b.rgb, c.rgb],
        }
    }

    pub fn vis(&self) -> &'static [u8] {
        &self.data[self.vis_off..self.vis_off + self.vis_len]
    }
}
impl psx_goldsrc::pvs_faces::FaceSource for Map {
    #[inline(always)]
    fn visible_leaf_count(&self) -> usize {
        self.n_visleaves
    }
    #[inline(always)]
    fn mark_count(&self) -> usize {
        self.n_marks
    }
    #[inline(always)]
    fn leaf(&self, leaf: usize) -> (i32, usize, usize) {
        Map::leaf(self, leaf)
    }
    #[inline(always)]
    fn mark(&self, mark: usize) -> usize {
        Map::mark(self, mark)
    }
    #[inline(always)]
    fn face_needs_generic_emit(&self, face: usize) -> bool {
        Map::face_needs_generic_emit(self, face)
    }
    #[inline(always)]
    fn face_tris(&self, face: usize) -> (usize, usize) {
        Map::face_tris(self, face)
    }
    #[inline(always)]
    fn face_group(&self, face: usize) -> usize {
        Map::face_group(self, face)
    }
    #[inline(always)]
    fn face_liquid(&self, face: usize) -> bool {
        Map::face_liquid(self, face)
    }
    #[inline(always)]
    fn face_cutout_backed(&self, face: usize) -> bool {
        Map::face_cutout_backed(self, face)
    }
    #[inline(always)]
    fn face_coplanar_backdrop(&self, face: usize) -> bool {
        Map::face_coplanar_backdrop(self, face)
    }
    #[inline(always)]
    fn face_bounds(&self, face: usize) -> ([i32; 3], i32) {
        Map::face_bounds(self, face)
    }
    #[inline(always)]
    fn face_tex(&self, face: usize) -> usize {
        Map::face_tex(self, face)
    }
    #[inline(always)]
    fn face_is_loop(&self, face: usize) -> bool {
        Map::face_is_loop(self, face)
    }
    #[inline(always)]
    fn face_is_patch(&self, face: usize) -> bool {
        Map::face_is_patch(self, face)
    }
    #[inline(always)]
    fn face_refined_topology(&self, face: usize) -> bool {
        Map::face_refined_topology(self, face)
    }
}
