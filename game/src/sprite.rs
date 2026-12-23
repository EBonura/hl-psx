//! Per-map sprite billboards (env_sprite / env_glow / env_spark / env_explosion)
//! and beam textures (env_beam / env_laser). The cooked pack streams from
//! WORLD.PAK chunk `SPRITE_CHUNK_BASE + map_index`; its frame textures append to
//! the shared texture atlas right after the map's models (so they reset per map
//! and share the residency budget). The draw itself lives in `main.rs`.
//!
//! Pack format ("HSPR", see `host/hl-content`):
//!   magic "HSPR" | u16 n_sprites, u16 n_frames_total
//!   per sprite (12B): u8 n_frames, u8 blend(0 normal/1 add), u16 first_frame,
//!                     u16 base_w, u16 base_h, u16 crush_w, u16 crush_h
//!   then n_frames_total texture blobs (u16 w,h | u16 clut[16] | u8 pix4).

use crate::vram::{upload_tex_blob_raw, TexSlot, EMPTY_SLOT};

pub const SPRITE_CHUNK_BASE: u32 = 3300; // WORLD.PAK chunk = base + map index
pub const MAX_SPRITES: usize = 12; // unique sprites per map (matches the cook cap)
                                   // The full 96-map campaign peaks at 49 sampled frame textures (c2a5e).
                                   // Keeping the old 14-frame table silently dropped tail sprites on 38 maps;
                                   // clearing only the previous map's live prefix keeps the linked image within
                                   // 8 bytes of the 14-frame build, and the audited VRAM peak still fits.
pub const MAX_SPRITE_FRAMES: usize = 49 + MAX_EXPL_FRAMES;
// Optional WXplo1 tail. A missing record must never alias a map sprite.
static mut WET_FIRST: usize = MAX_SPRITE_FRAMES;

#[derive(Copy, Clone)]
pub struct SpriteDef {
    pub n_frames: u8,
    pub first_frame: u16,
    pub base_w: u16, // native sprite pixel size, for world-scale
    pub base_h: u16,
    pub crush_w: u16, // the 4bpp texture size, for UVs
    pub crush_h: u16,
}

pub const EMPTY_DEF: SpriteDef = SpriteDef {
    n_frames: 0,
    first_frame: 0,
    base_w: 0,
    base_h: 0,
    crush_w: 0,
    crush_h: 0,
};

static mut SPRITE_DEFS: [SpriteDef; MAX_SPRITES] = [EMPTY_DEF; MAX_SPRITES];
static mut SPRITE_SLOTS: [TexSlot; MAX_SPRITE_FRAMES] = [EMPTY_SLOT; MAX_SPRITE_FRAMES];
static mut N_SPRITES: usize = 0;
static mut N_SPRITE_FRAMES: usize = 0;

// The resident pack contains the complete zerogxplode.spr animation followed by
// eleven weapon frames. Map resets keep both in place (see reserve_resident).
pub const EXPL_CHUNK_ID: u32 = 3002;
pub const MAX_EXPL_FRAMES: usize = 15;
pub const RES_FRAMES: usize = MAX_EXPL_FRAMES + 11;
static mut EXPL_DEF: SpriteDef = EMPTY_DEF;
static mut EXPL_SLOTS: [TexSlot; RES_FRAMES] = [EMPTY_SLOT; RES_FRAMES];
static mut WPN_DEFS: [SpriteDef; WPN_SPRITES] = [EMPTY_DEF; WPN_SPRITES];

/// Reset the sprite tables (called each map load before the pack streams).
#[link_section = ".text.overlay.load.sprite_reset"]
pub unsafe fn reset() {
    // Clear only the live prefix from the previous map. Runtime bounds keep the
    // MIPS build as two compact loops; iterating whole fixed arrays caused LLVM
    // to unroll the 49-slot clear and spent more code RAM than the slots did.
    let old_sprites = N_SPRITES;
    let old_frames = N_SPRITE_FRAMES;
    N_SPRITES = 0;
    N_SPRITE_FRAMES = 0;
    WET_FIRST = MAX_SPRITE_FRAMES;
    let defs = core::ptr::addr_of_mut!(SPRITE_DEFS).cast::<SpriteDef>();
    let mut i = 0;
    while i < old_sprites {
        defs.add(i).write(EMPTY_DEF);
        i += 1;
    }
    let slots = core::ptr::addr_of_mut!(SPRITE_SLOTS).cast::<TexSlot>();
    i = 0;
    while i < old_frames {
        slots.add(i).write(EMPTY_SLOT);
        i += 1;
    }
}

/// Parse an HSPR pack and append its frame textures to the shared atlas. Must
/// run after the map + model textures are uploaded (it appends, no atlas reset).
/// This is a once-per-map loader, not frame work. Keep it out of `play()` so
/// LTO cannot fold its parser and bounds exits into that already huge function;
/// doing so can exceed the MIPS-I PC16 branch span in diagnostic builds.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.load_pack"]
pub unsafe fn load_pack(data: &[u8]) {
    reset();
    if data.len() < 8 || &data[0..4] != b"HSPR" {
        return;
    }
    let mut n_sprites = u16::from_le_bytes([data[4], data[5]]) as usize;
    let n_frames = u16::from_le_bytes([data[6], data[7]]) as usize;
    if n_sprites > MAX_SPRITES + 1
        || n_frames > MAX_SPRITE_FRAMES
        || data.len() < 8 + 12 * n_sprites
    {
        return;
    }
    // Optional steam has sixteen frames and stays accessible as the last map id.
    // Only the underwater explosion has fifteen and always follows steam.
    let end = 8 + 12 * n_sprites;
    if n_sprites > 0 && data[end - 12] as usize == MAX_EXPL_FRAMES {
        let first = u16::from_le_bytes([data[end - 10], data[end - 9]]) as usize;
        if first + MAX_EXPL_FRAMES != n_frames {
            return;
        }
        n_sprites -= 1;
        WET_FIRST = first;
    }
    if n_sprites > MAX_SPRITES {
        return;
    }
    let mut off = 8;
    for i in 0..n_sprites {
        if off + 12 > data.len() {
            return;
        }
        SPRITE_DEFS[i] = SpriteDef {
            n_frames: data[off],
            first_frame: u16::from_le_bytes([data[off + 2], data[off + 3]]),
            base_w: u16::from_le_bytes([data[off + 4], data[off + 5]]),
            base_h: u16::from_le_bytes([data[off + 6], data[off + 7]]),
            crush_w: u16::from_le_bytes([data[off + 8], data[off + 9]]),
            crush_h: u16::from_le_bytes([data[off + 10], data[off + 11]]),
        };
        off += 12;
    }
    N_SPRITES = n_sprites;
    N_SPRITE_FRAMES = n_frames;
    // The frame section is exactly the upload_tex_blob layout.
    let slots = core::ptr::addr_of_mut!(SPRITE_SLOTS) as *mut TexSlot;
    upload_tex_blob_raw(&data[end..], n_frames, slots, MAX_SPRITE_FRAMES);
}

/// Parse the resident pack (HSPR: the explosion, then the weapon effects' sprites)
/// into EXPL_DEF/WPN_DEFS/EXPL_SLOTS, appending its frames to the atlas. Called
/// right after the atlas reset when the pack is not already resident.
#[inline(never)]
#[optimize(size)]
pub unsafe fn load_explosion(data: &[u8]) {
    EXPL_DEF = EMPTY_DEF;
    WPN_DEFS = [EMPTY_DEF; WPN_SPRITES];
    for s in (*core::ptr::addr_of_mut!(EXPL_SLOTS)).iter_mut() {
        *s = EMPTY_SLOT;
    }
    if data.len() < 20 || &data[0..4] != b"HSPR" {
        return;
    }
    let n_sprites = u16::from_le_bytes([data[4], data[5]]) as usize;
    let n_frames = u16::from_le_bytes([data[6], data[7]]) as usize;
    if n_sprites == 0
        || n_sprites > 1 + WPN_SPRITES
        || n_frames != RES_FRAMES
        || data[8] as usize != MAX_EXPL_FRAMES
        || data.len() < 8 + n_sprites * 12
    {
        return;
    }
    let mut i = 0;
    while i < n_sprites {
        let o = 8 + i * 12;
        let def = SpriteDef {
            n_frames: data[o],
            first_frame: u16::from_le_bytes([data[o + 2], data[o + 3]]),
            base_w: u16::from_le_bytes([data[o + 4], data[o + 5]]),
            base_h: u16::from_le_bytes([data[o + 6], data[o + 7]]),
            crush_w: u16::from_le_bytes([data[o + 8], data[o + 9]]),
            crush_h: u16::from_le_bytes([data[o + 10], data[o + 11]]),
        };
        if i == 0 {
            EXPL_DEF = def;
        } else {
            WPN_DEFS[i - 1] = def;
        }
        i += 1;
    }
    let slots = core::ptr::addr_of_mut!(EXPL_SLOTS) as *mut TexSlot;
    upload_tex_blob_raw(&data[8 + n_sprites * 12..], n_frames, slots, RES_FRAMES);
}

// The weapon effects' sprites (laser beam and dot, hot glow, smoke, Gluon beam
// and flare, explosion smoke puff) ride in the explosion's resident pack, sprites 1.. of it (the
// explosion is sprite 0), so one read brings them. They answer to `def` and
// `slot_for` as sprite ids `WPN_BASE + k`, so every beam and billboard routine
// takes them as it takes a map's own sprites.
pub const WPN_BASE: usize = 64;
pub const WPN_LASER_BEAM: usize = WPN_BASE;
pub const WPN_LASER_DOT: usize = WPN_BASE + 1;
pub const WPN_HOT_GLOW: usize = WPN_BASE + 2;
pub const WPN_SMOKE: usize = WPN_BASE + 3;
pub const WPN_XBEAM: usize = WPN_BASE + 4;
pub const WPN_XSPARK: usize = WPN_BASE + 5;
/// Optional animated TE_SMOKE immediately before the underwater-only tail.
pub unsafe fn blast_steam() -> Option<usize> {
    let id = N_SPRITES.checked_sub(1)?;
    (SPRITE_DEFS[id].n_frames == 16).then_some(id)
}

/// One frame of steam1 (`g_sModelIndexSmoke`), the explosions' smoke puff.
pub const WPN_STEAM: usize = WPN_BASE + 6;
pub const WPN_BUBBLE: usize = WPN_BASE + 7;
const WPN_SPRITES: usize = 8;

// Resident decals (decals.wad splats and gunshot holes): one 4bpp texture and
// two palettes holding every decal, loaded each map after the explosion. Each
// decal is a (u, v, cell size, world half-size) record; the families follow
// the SDK's random ranges (see `host/hl-content` build_decals).
pub const DECAL_CHUNK_ID: u32 = 3004;
pub const MAX_DECALS: usize = 32;
pub const DECAL_SHOT: usize = 0;
pub const DECAL_BLOOD: usize = 1;
pub const DECAL_YBLOOD: usize = 2;
pub const DECAL_SCORCH: usize = 3;
pub const DECAL_GLASS: usize = 4;
const DECAL_FAMILIES: usize = 7;
static mut DECAL_SLOT: TexSlot = EMPTY_SLOT;
/// The decal sheet's texture size, for [`reserve_resident`].
static mut DECAL_WH: (u16, u16) = (0, 0);
static mut DECAL_RECS: [[u8; 4]; MAX_DECALS] = [[0; 4]; MAX_DECALS];
/// First decal and count per family.
static mut DECAL_FAMILY: [(u8, u8); DECAL_FAMILIES] = [(0, 0); DECAL_FAMILIES];

#[inline(never)]
#[optimize(size)]
pub unsafe fn load_decals(data: &[u8]) {
    DECAL_SLOT = EMPTY_SLOT;
    DECAL_FAMILY = [(0, 0); DECAL_FAMILIES];
    if data.len() < 12 || &data[0..4] != b"HDCL" {
        return;
    }
    let n = data[4] as usize;
    let recs = 12 + n * 4;
    let blob = (recs + 3) & !3;
    if n > MAX_DECALS || blob > data.len() {
        return;
    }
    let mut first = 0u8;
    let mut f = 0;
    while f < DECAL_FAMILIES {
        let count = data[5 + f];
        DECAL_FAMILY[f] = (first, count);
        first = first.saturating_add(count);
        f += 1;
    }
    if first as usize > n {
        DECAL_FAMILY = [(0, 0); DECAL_FAMILIES];
        return;
    }
    let mut i = 0;
    while i < n {
        let o = 12 + i * 4;
        DECAL_RECS[i] = [data[o], data[o + 1], data[o + 2], data[o + 3]];
        i += 1;
    }
    if blob + 4 <= data.len() {
        DECAL_WH = (
            u16::from_le_bytes([data[blob], data[blob + 1]]),
            u16::from_le_bytes([data[blob + 2], data[blob + 3]]),
        );
    }
    upload_tex_blob_raw(&data[blob..], 1, core::ptr::addr_of_mut!(DECAL_SLOT), 1);
}

/// The shared decal texture; `valid` is false when none is resident.
#[inline]
pub fn decal_slot() -> TexSlot {
    unsafe { DECAL_SLOT }
}

/// Decal `pick` (reduced modulo the family size) of `family`, or None.
#[inline]
pub fn decal_pick(family: usize, pick: u32) -> Option<u8> {
    unsafe {
        let (first, count) = *(*core::ptr::addr_of!(DECAL_FAMILY)).get(family)?;
        if count == 0 {
            return None;
        }
        Some(first + (pick % count as u32) as u8)
    }
}

/// Whether decal `index` belongs to `family`.
#[inline]
pub fn decal_in_family(family: usize, index: u8) -> bool {
    unsafe {
        match (*core::ptr::addr_of!(DECAL_FAMILY)).get(family) {
            Some(&(first, count)) => index >= first && index - first < count,
            None => false,
        }
    }
}

/// (u, v, cell size, world half-size) of decal `index`.
#[inline]
pub fn decal_rec(index: u8) -> [u8; 4] {
    unsafe {
        *(*core::ptr::addr_of!(DECAL_RECS))
            .get(index as usize)
            .unwrap_or(&[0; 4])
    }
}

#[inline]
pub fn expl_def() -> SpriteDef {
    unsafe { EXPL_DEF }
}

/// WXplo1 lives with the wet room. Dry explosions use the shared pack.
#[inline]
pub fn expl_slot(frame: usize, wet: bool) -> TexSlot {
    unsafe {
        if wet {
            return *(*core::ptr::addr_of!(SPRITE_SLOTS))
                .get(WET_FIRST + frame)
                .unwrap_or(&EMPTY_SLOT);
        }
        *(*core::ptr::addr_of!(EXPL_SLOTS))
            .get(frame)
            .unwrap_or(&EMPTY_SLOT)
    }
}

#[inline]
pub fn n_sprites() -> usize {
    unsafe { N_SPRITES }
}

#[inline]
pub fn def(id: usize) -> SpriteDef {
    unsafe {
        if id >= WPN_BASE {
            return *(*core::ptr::addr_of!(WPN_DEFS))
                .get(id - WPN_BASE)
                .unwrap_or(&EMPTY_DEF);
        }
        *(*core::ptr::addr_of!(SPRITE_DEFS))
            .get(id)
            .unwrap_or(&EMPTY_DEF)
    }
}

/// The texture slot for sprite `id`'s frame `frame` (clamped to its range).
#[inline]
#[optimize(size)]
pub fn slot_for(id: usize, frame: usize) -> TexSlot {
    unsafe {
        let d = def(id);
        if d.n_frames == 0 {
            return EMPTY_SLOT;
        }
        let fi = d.first_frame as usize + frame.min(d.n_frames as usize - 1);
        if id >= WPN_BASE {
            return *(*core::ptr::addr_of!(EXPL_SLOTS))
                .get(MAX_EXPL_FRAMES + fi)
                .unwrap_or(&EMPTY_SLOT);
        }
        *(*core::ptr::addr_of!(SPRITE_SLOTS))
            .get(fi)
            .unwrap_or(&EMPTY_SLOT)
    }
}

/// Keep the resident pack (explosion and weapon sprites) and the decal sheet from the
/// previous map: right after `vram::begin_map`, allocate their windows again in the
/// order they were uploaded. True when every one lands where its pixels still are, so
/// the load skips both reads; false leaves the allocators part used (the caller starts
/// the map's allocation again and reads the chunks).
#[inline(never)]
#[optimize(size)]
pub unsafe fn reserve_resident() -> bool {
    if !crate::vram::reserve_again(&*core::ptr::addr_of!(DECAL_SLOT), DECAL_WH.0, DECAL_WH.1) {
        return false;
    }
    let slots = core::ptr::addr_of!(EXPL_SLOTS).cast::<TexSlot>();
    let mut k = 0usize;
    let mut i = 0usize;
    while i <= WPN_SPRITES {
        let def = if i == 0 { EXPL_DEF } else { WPN_DEFS[i - 1] };
        let mut f = 0;
        while f < def.n_frames {
            if k >= RES_FRAMES
                || !crate::vram::reserve_again(&*slots.add(k), def.crush_w, def.crush_h)
            {
                return false;
            }
            k += 1;
            f += 1;
        }
        i += 1;
    }
    k == RES_FRAMES
}

/// Placed sprites whose draw word an env_render changed (CRenderFxManager::Use
/// on a sprite): the few the maps touch, kept here instead of a word per
/// sprite. The oldest change is forgotten when a ninth sprite is touched.
pub const RENDER_SET_CAP: usize = 8;

#[derive(Clone, Copy)]
pub struct RenderRow {
    pub sprite: u16,
    pub word: u32,
}

pub struct RenderSet {
    pub rows: [RenderRow; RENDER_SET_CAP],
    pub len: usize,
}

static mut RENDER_SET: RenderSet = RenderSet {
    rows: [RenderRow { sprite: 0, word: 0 }; RENDER_SET_CAP],
    len: 0,
};

/// The changed sprites (a map capture keeps them).
#[inline(always)]
pub unsafe fn render_set() -> &'static mut RenderSet {
    &mut *core::ptr::addr_of_mut!(RENDER_SET)
}

/// A map starts with every sprite as the map placed it.
pub unsafe fn render_clear() {
    render_set().len = 0;
}

/// Sprite `sprite` now draws with `word`.
#[optimize(size)]
pub unsafe fn render_put(sprite: u16, word: u32) {
    let set = render_set();
    let n = set.len.min(RENDER_SET_CAP);
    let mut i = 0;
    while i < n {
        if set.rows[i].sprite == sprite {
            set.rows[i].word = word;
            return;
        }
        i += 1;
    }
    if n == RENDER_SET_CAP {
        let mut i = 1;
        while i < RENDER_SET_CAP {
            set.rows[i - 1] = set.rows[i];
            i += 1;
        }
        set.rows[RENDER_SET_CAP - 1] = RenderRow { sprite, word };
    } else {
        set.rows[n] = RenderRow { sprite, word };
        set.len = n + 1;
    }
}

/// Placed sprite `i`'s draw word: the map's, unless an env_render changed it.
#[inline]
pub fn render(m: &crate::map::Map, i: usize) -> u32 {
    let set = unsafe { render_set() };
    let mut k = 0;
    while k < set.len.min(RENDER_SET_CAP) {
        if set.rows[k].sprite as usize == i {
            return set.rows[k].word;
        }
        k += 1;
    }
    m.sprite_render(i)
}

/// CRenderFxManager::Use on a sprite whose draw word is `old`: the
/// env_render's own word `new` replaces each part its spawnflags do not mask
/// (1 renderfx, 2 renderamt, 4 rendermode, 8 rendercolor). Colour and amount
/// are one premultiplied field here, so masking either keeps both. The
/// sprite keeps its own framerate.
pub const fn render_apply(old: u32, new: u32, spawnflags: u16) -> u32 {
    const FX: u32 = 0xFF00_0000;
    const COLOUR: u32 = 0x7FFF;
    const MODE: u32 = 7 << 16;
    let mut w = old;
    if spawnflags & 1 == 0 {
        w = (w & !FX) | (new & FX);
    }
    if spawnflags & (2 | 8) == 0 {
        w = (w & !COLOUR) | (new & COLOUR);
    }
    if spawnflags & 4 == 0 {
        w = (w & !MODE) | (new & MODE);
    }
    w
}
