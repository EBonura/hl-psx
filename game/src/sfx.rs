//! Authored sound identifiers and the game-owned shared playback state.
use hl_format::weapon_audio as wa;

pub const CHUNK_ID: u32 = 3000;
pub const CHUNK_ID_LIGHT: u32 = 3050;
pub const CHUNK_ID_TRAINING_WEAPONS: u32 = 3051;
/// Per-map core profile table: "HCPT", u16 count, u16 pad, then one u16
/// chunk id per map index (the cooker's census of which core sounds a map's
/// entities can emit; 0 = no entry). Profiles live at 3053..=3099.
pub const CORE_TABLE_CHUNK: u32 = 3052;
/// Maps the core profile table can describe.
pub const CORE_TABLE_MAPS: usize = 128;

// ---- sample ids (host/hl-content `SOUNDS` order) ----
pub const GLOCK: u8 = 0;
pub const MP5: u8 = 1;
pub const SHOTGUN: u8 = 2;
pub const PYTHON: u8 = 3;
pub const XBOW: u8 = 4;
pub const GAUSS: u8 = 5;
pub const RPG: u8 = 6;
pub const CBAR_MISS: u8 = 7;
pub const CBAR_HIT: u8 = 8;
pub const EXPLODE: u8 = 9;
pub const RIC: u8 = 10;
pub const ELECTRO: u8 = 11;
pub const PAIN: u8 = 12;
pub const BODYDROP: u8 = 13;
#[allow(dead_code)] // completes the sound bank id table; no code names it
pub const DOOR_MOVE: u8 = 14;
#[allow(dead_code)] // completes the sound bank id table; no code names it
pub const DOOR_STOP: u8 = 15;
pub const BUTTON: u8 = 16;
pub const PICKUP: u8 = 17;
pub const SUIT: u8 = 18;
pub const HC_ATTACK: u8 = 19;
pub const ZO_ATTACK: u8 = 20;
pub const HE_BLAST: u8 = 21;
pub const GLASS_BREAK: u8 = 22;
pub const WOOD_BREAK: u8 = 23;
pub const MEDSHOT: u8 = 24;
pub const STEP1: u8 = 25;
pub const STEP2: u8 = 26;
pub const RELOAD: u8 = 27;
pub const DRY: u8 = 28;
pub const ZO_PAIN: u8 = 29;
pub const HC_PAIN: u8 = 30;
pub const HC_DIE: u8 = 31;
pub const GR_PAIN: u8 = 32;
pub const GR_DIE: u8 = 33;
pub const BA_PAIN: u8 = 34;
pub const BA_DIE: u8 = 35;
pub const HE_PAIN: u8 = 36;
pub const HE_DIE: u8 = 37;
pub const SLV_PAIN: u8 = 38;
pub const SLV_DIE: u8 = 39;
pub const BC_PAIN: u8 = 40;
pub const BC_DIE: u8 = 41;
pub const OFFICE_PING: u8 = BC_PAIN;
pub const OFFICE_ALERT: u8 = HE_DIE;
const _: () = assert!(OFFICE_ALERT as usize == wa::OFFICE_ALERT_SLOT);
const OFFICE_MOTOR: u8 = BC_DIE;
// Slot 42 was the suit bell. In six small banks it now holds USE_CLICK.
pub const GEIGER: u8 = 43; // radiation/toxic-zone click
pub const HEV_ACTIVATE: u8 = 44; // suit power-on voice (pickup)
                                 // ids 45 and 46 held "health critical" and "near death"; hev.rs speaks them now
pub const CHARGER_HEALTH_LOOP: u8 = 47;
pub const CHARGER_HEV_LOOP: u8 = 48;
pub const FLASHLIGHT: u8 = 49;
pub const M203: u8 = 50;
pub const SHOTGUN_DOUBLE: u8 = 51;
pub const GAUSS_CHARGE: u8 = 52;
pub const AMMO_PICKUP: u8 = 53;
pub const HEALTHKIT: u8 = 54;
pub const HEALTH_DENY: u8 = 55;
pub const SUIT_DENY: u8 = 56;
pub const RELOAD_357: u8 = 57;
pub const RELOAD_XBOW: u8 = 58;
pub const MP5_CLIP_RELEASE: u8 = 59;
pub const MP5_CLIP_INSERT: u8 = 60;
pub const RELOAD_GLOCK: u8 = 61;
pub const RELOAD_SHOTGUN_ALT: u8 = 62;
pub const SHOTGUN_PUMP: u8 = 63;
pub const BARNEY_ATTACK: u8 = 64;
pub const MENU_MOVE: u8 = 65;
pub const BULLET_HIT1: u8 = 66; // flesh bullet impact (TEXTURETYPE CHAR_TEX_FLESH)
pub const BULLET_HIT2: u8 = 67;
pub const WOOD_IMPACT: u8 = 68; // debris/wood1: crowbar against CHAR_TEX_WOOD
pub const CBAR_HITBOD: u8 = 69; // crowbar landing on flesh (never the world dong)
                                // ---- the weapons' own sounds (ids 70.. of the cooked core) ----
pub const MINE_DEPLOY: u8 = 70; // tripmine stuck on a wall (mine_deploy)
pub const MINE_ACTIVATE: u8 = 71; // its beam comes up (mine_activate)
pub const SQK_HUNT1: u8 = 72; // a snark squeaks as it springs
pub const SQK_HUNT2: u8 = 73;
pub const SQK_HUNT3: u8 = 74;
pub const SQK_BITE: u8 = 75; // sqk_deploy1, the sound a bite makes
pub const SQK_BLAST: u8 = 76; // a snark pops
pub const EGON_WINDUP: u8 = 77; // the Gluon Gun spinning up
pub const EGON_RUN: u8 = 78; // its running hum, restarted while the beam holds
pub const EGON_OFF: u8 = 79; // and spinning down
pub const HORNET_FIRE: u8 = 80; // the hive hand's shot
pub const HORNET_BUZZ: u8 = 81; // a hornet in flight
pub const HORNET_HIT: u8 = 82; // and where it lands
pub const ROCKET_FLY: u8 = 83; // a rocket's motor (rocket1)
pub const XBOW_HIT: u8 = 84; // a bolt into the world
pub const XBOW_HITBOD: u8 = 85; // and into flesh
pub const GRENADE_HIT: u8 = 86; // a grenade's bounce (grenade_hit1)
pub const SATCHEL_BOUNCE: u8 = 87; // a satchel's (g_bounce2)
pub const GRENADE_PIN: u8 = 88; // the pin of a hand grenade
pub const WPN_SELECT: u8 = wa::USE_CLICK_FULL as u8; // the HUD's weapon selection click
pub(super) static mut USE_CLICK: u8 = MENU_MOVE;
/// "No sound": past the bank, so `Hsfx` ignores it.
pub const NO_SOUND: u8 = u8::MAX;
pub const MENU_ACCEPT: u8 = BUTTON;
// Dialogue is not a global SFX id anymore -- it streams per-map (chunk
// 3100+idx) and plays via play_voice / play_voice_world (local ids).

const MAX_SFX: usize = 91;

// The Canal maps share immutable shots in slots 36 and 68 as well as
// the low IDs. Track eligibility across the full bank, including its tail.
const REF_WORDS: usize = MAX_SFX.div_ceil(32);
type Bank = psx_goldsrc::hsfx::Hsfx<MAX_SFX, CHARGER_HEALTH_LOOP, CHARGER_HEV_LOOP, REF_WORDS>;
static mut STATE: Bank = Bank::new();

#[inline(always)]
unsafe fn state() -> &'static mut Bank {
    &mut *core::ptr::addr_of_mut!(STATE)
}
pub const VOICE_CHUNK_BASE: u32 = 3100;

#[inline]
pub unsafe fn stop_all() {
    pan_clear();
    state().stop_all();
    bank_stop();
}

/// The SPU driver the pack loaders upload through. `Spu::new` resets the SPU
/// and writes the silence block every one-shot's repeat address points at,
/// which `init_from_pack` used to get from `psx_spu::init`, so each bank load
/// takes a fresh driver. The dialogue loader reuses it: a map change must not
/// reset the voices that are playing.
static mut SPU: Option<psx_spu::Spu> = None;
static mut ROOM_CORE_END: u32 = 0x1010;
// Last processed request can be neutral when its program lacks safe space.
static mut ROOM_APPLIED: u8 = u8::MAX;
/// The room env_sound last asked for, kept while the eyes are under water.
static mut ROOM_DRY: u8 = 0;
static mut ROOM_UNDERWATER: bool = false;
/// The DSP's waterroom_type: the room heard with the eyes under water.
const ROOM_WATER: u8 = 14;
static mut ROOM_SAMPLE_END: u32 = 0x1010;
static mut ROOM_EFFECT_BYTES: u32 = 0;

fn checked_room_bank(pack: &[u8], base: u32, limit: usize, compact: bool) -> u32 {
    crate::env_sound_audio::loaded_bank_end(pack, base, limit, compact)
        .expect("sound bank exceeds SPU RAM or has invalid layout")
}

/// Stop old effect writes before a map bank replaces any of their storage.
unsafe fn mute_room_effect() {
    psx_spu::stop_reverb();
    ROOM_EFFECT_BYTES = 0;
}

/// Optional effects use only their exact, safe top-of-SPU workspace. Tight
/// banks retain every authored sample and receive neutral output instead.
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn apply_room(room: u8) {
    ROOM_DRY = room;
    program_room(if ROOM_UNDERWATER { ROOM_WATER } else { room });
}

/// The listener's eyes went under water or came back up: the DSP swaps to
/// the water room and back to the env_sound room (waterlevel > 2 picks
/// waterroom_type over room_type).
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn set_underwater(under: bool) {
    if ROOM_UNDERWATER != under {
        ROOM_UNDERWATER = under;
        program_room(if under { ROOM_WATER } else { ROOM_DRY });
    }
}

#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn program_room(room: u8) {
    use psx_spu::{ReverbArea, ReverbInput, ReverbPreset};
    if ROOM_APPLIED == room {
        return;
    }
    let program = crate::env_sound_audio::program_for_bank(room, ROOM_SAMPLE_END)
        .expect("unsupported room program");
    mute_room_effect();
    if let Some(work) = crate::env_sound_audio::workspace(&program, ROOM_SAMPLE_END) {
        let spu = (*core::ptr::addr_of_mut!(SPU))
            .as_mut()
            .expect("room effect before SPU init");
        let started = spu.start_reverb(
            ReverbArea::new(work.base, work.bytes),
            &ReverbPreset::new(program.registers, work.bytes),
            ReverbInput::ALL_VOICES,
            program.wet as i16,
        );
        if started.is_err() {
            // DMA timed out with the previous program already muted.
            // Let the next request retry the transfer.
            ROOM_APPLIED = u8::MAX;
            return;
        }
        ROOM_EFFECT_BYTES = work.bytes;
    } else if program.wet != 0 {
        ROOM_APPLIED = u8::MAX;
        return;
    }
    ROOM_APPLIED = room;
}

// ---- the held weapon's bank ----
//
// The sounds of `hl_format::weapon_audio::BANK_IDS` are not in the core bank: the
// weapon in hand brings them (a bank chunk streamed when it is drawn) into the
// region the core's last entry reserves. They play on the pool's last voice.

/// The viewmodel whose bank sits in the region, `BANK_NONE` before any does.
static mut BANK_LIVE: u8 = BANK_NONE;
const BANK_NONE: u8 = u8::MAX;
/// SPU address / 8 and rate of each sound of the live bank.
static mut BANK_ADDR: [(u16, u16); wa::BANK_MAX_IDS] = [(0, 0); wa::BANK_MAX_IDS];
/// Where the core reserves the region (SPU byte address) and its length in bytes; 0 when it has none.
static mut BANK_REGION: (u32, u32) = (0, 0);
/// The bank's own voice: the tail of what was Hsfx's 15-voice one-shot pool (the
/// suit's words are 15 and the chargers 16). `init_from_pack` takes it out of the
/// pool's rotation (`reserve_pool_tail`), so no pool sound starts on it and cuts a
/// shotgun's second barrel, and a banked sound cuts nothing of the pool's.
const BANK_VOICE: u8 = 14;
pub const SPEECH_SLOTS: usize = BANK_VOICE as usize;
/// The one banked sound that holds until it is stopped (the Tau Cannon's charge hum
/// loops, `bank_stop` ends it); every other banked sound is a one-shot.
const BANK_HELD: u8 = GAUSS_CHARGE;

/// Find the bank region of a freshly uploaded core `pack`: the ADPCM of its last entry.
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn locate_bank_region(pack: &[u8]) {
    BANK_LIVE = BANK_NONE;
    BANK_REGION = (0, 0);
    let n = u32::from_le_bytes(pack[4..8].try_into().unwrap()) as usize;
    // A pack of the original ids and no more holds no weapon at all (the
    // lightweight profile); otherwise the region is its last entry.
    if n <= wa::CORE_IDS {
        return;
    }
    // The mutable final sample never aliases an earlier slot. Its size
    // includes a 32-byte header on disc and a 16-byte tail in SPU RAM.
    let offset = 12 + (n - 1) * 8;
    let len = u32::from_le_bytes(pack[offset..offset + 4].try_into().unwrap()) - 32;
    BANK_REGION = (ROOM_CORE_END - len - 16, len);
}

/// The viewmodel whose bank is live.
#[inline]
pub unsafe fn bank_live() -> u8 {
    BANK_LIVE
}

/// Lay the bank chunk of viewmodel `wm` (an HSFX pack) into the region, in the
/// order `BANK_IDS[wm]` names. False when it does not fit or does not match.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn load_bank(wm: usize, pack: &[u8]) -> bool {
    use psx_sfx::PARKING_TAIL;
    // Whatever the old bank was playing is about to be overwritten.
    let voice = psx_spu::Voice::new(BANK_VOICE);
    voice.set_volume(psx_spu::Volume::SILENCE, psx_spu::Volume::SILENCE);
    psx_spu::Voice::release(voice.mask());
    BANK_LIVE = BANK_NONE;
    let ids = wa::BANK_IDS[wm];
    let (base, room) = BANK_REGION;
    if ids.is_empty() || pack.len() < 8 || &pack[0..4] != b"HSFX" {
        return false;
    }
    if u32::from_le_bytes(pack[4..8].try_into().unwrap()) as usize != ids.len() {
        return false;
    }
    let Some(spu) = (*core::ptr::addr_of_mut!(SPU)).as_mut() else {
        return false;
    };
    let mut at = base;
    let mut k = 0;
    while k < ids.len() {
        let off = u32::from_le_bytes(pack[8 + k * 8..12 + k * 8].try_into().unwrap()) as usize;
        let len = u32::from_le_bytes(pack[12 + k * 8..16 + k * 8].try_into().unwrap()) as usize;
        let sample = &pack[off..off + len];
        let adpcm = &sample[32..];
        if at + wa::spu_bytes(adpcm.len()) as u32 > base + room {
            return false;
        }
        BANK_ADDR[k] = (
            (at / 8) as u16,
            u32::from_le_bytes(sample[16..20].try_into().unwrap()) as u16,
        );
        if spu.upload_adpcm(psx_spu::SpuAddr::new(at), adpcm).is_err() {
            return false;
        }
        at = (at + adpcm.len() as u32 + 15) & !15;
        if spu
            .upload_adpcm(psx_spu::SpuAddr::new(at), psx_sfx::parking_tail())
            .is_err()
        {
            return false;
        }
        at += PARKING_TAIL.len() as u32;
        k += 1;
    }
    BANK_LIVE = wm as u8;
    true
}

/// End whatever the bank's voice is playing (the Tau Cannon's charge hum, which
/// loops until told to stop).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn bank_stop() {
    let voice = psx_spu::Voice::new(BANK_VOICE);
    voice.set_volume(psx_spu::Volume::SILENCE, psx_spu::Volume::SILENCE);
    psx_spu::Voice::release(voice.mask());
}

/// Play a banked sound when its weapon's bank is the live one.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn bank_play(id: u8, den: u16, percent: u8) {
    if BANK_LIVE == BANK_NONE {
        return;
    }
    let ids = wa::BANK_IDS[BANK_LIVE as usize];
    let mut k = 0;
    while k < ids.len() {
        if ids[k] == id {
            let (addr, rate) = BANK_ADDR[k];
            let at = psx_spu::SpuAddr::new(addr as u32 * 8);
            let volume = psx_spu::Volume::linear(1, den.max(1));
            let voice = psx_spu::Voice::new(BANK_VOICE);
            if id == BANK_HELD {
                // A loop keeps its sustain until `bank_stop`, like the chargers' beds.
                voice.configure_sample(at, rate as u32, volume, psx_spu::Adsr::sample());
                psx_spu::Voice::start(voice.mask());
            } else {
                let rate = (u32::from(rate) * u32::from(percent) + 50) / 100;
                psx_sfx::OneShot::new(psx_sfx::Sample::resident(at, rate, 0), volume).play(voice);
            }
            return;
        }
        k += 1;
    }
}

#[inline(always)]
fn banked(id: u8) -> bool {
    (id as usize) < wa::REGION_ENTRY && wa::BANKED_MASK[(id >> 5) as usize] >> (id & 31) & 1 != 0
}

#[inline]
#[optimize(size)]
pub unsafe fn init_from_pack(pack: &[u8]) -> usize {
    let end = checked_room_bank(pack, 0x1010, MAX_SFX, true);
    pan_clear();
    mute_room_effect();
    ROOM_CORE_END = end;
    ROOM_SAMPLE_END = end;
    ROOM_APPLIED = u8::MAX;
    // SAFETY: the game drives the SPU from this module alone, one caller at a time.
    let spu =
        (*core::ptr::addr_of_mut!(SPU)).insert(psx_spu::Spu::new(psx_io::periph::SpuDma::steal()));
    let ready = state().init_from_compact_pack(spu, pack);
    USE_CLICK = wa::use_click(pack, psx_pack::fnv1a32).unwrap_or(MENU_MOVE);
    // The bank plays on the pool's last voice: take it out of the rotation.
    state().reserve_pool_tail(BANK_VOICE);
    locate_bank_region(pack);
    assert_eq!(
        ready,
        u32::from_le_bytes(pack[4..8].try_into().unwrap()) as usize
    );
    ready
}

#[inline]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.overlay.load.load_dialogue_pack"
)]
#[optimize(size)]
pub unsafe fn load_dialogue_pack(pack: &[u8]) -> usize {
    let dialogue_end = if pack.is_empty() {
        ROOM_CORE_END
    } else {
        checked_room_bank(pack, ROOM_CORE_END, 96, false)
    };
    // The suit's words (hev.rs) sit above the dialogue and below the room
    // effect's workspace.
    let end = dialogue_end + crate::hev::spu_bytes(pack);
    // Even a same-number preset must be re-admitted against this new bank.
    mute_room_effect();
    ROOM_APPLIED = u8::MAX;
    ROOM_SAMPLE_END = end;
    let spu = (*core::ptr::addr_of_mut!(SPU))
        .get_or_insert_with(|| psx_spu::Spu::new(psx_io::periph::SpuDma::steal()));
    let ready = state().load_compact_dialogue_pack(spu, pack);
    if pack.is_empty() {
        crate::hev::unload();
    } else {
        crate::hev::load(spu, pack, dialogue_end);
    }
    if !pack.is_empty() {
        assert_eq!(
            ready,
            u32::from_le_bytes(pack[4..8].try_into().unwrap()) as usize
        );
    }
    ready
}

/// Who says a line, so each speaker has its own channel (GoldSrc CHAN_VOICE):
/// lines of different speakers overlap while speech voices are free, and a
/// speaker's next line cuts its last.
pub const fn speech_owner_prop(pi: usize) -> u16 {
    pi as u16 & 0x7fff
}

/// A logic entity's own voice (an ambient sentence, a speaker, a sentence with
/// no actor).
pub const fn speech_owner_logic(li: usize) -> u16 {
    0x8000 | (li as u16 & 0x3fff)
}

/// The player's suit.
pub const SPEECH_OWNER_PLAYER: u16 = 0xc000;

/// The SPU, once the first bank load made it (hev.rs copies staged words with it).
#[inline(always)]
pub unsafe fn spu() -> Option<&'static mut psx_spu::Spu> {
    (*core::ptr::addr_of_mut!(SPU)).as_mut()
}

#[cfg(hl_voice_windows)]
static mut WINDOW: Option<hl_format::voice_window::Window<'static>> = None;

// The room occupies its own region of WORLD_ARENA until play returns.
// Clear even on a failed load, before the next menu, room or kit reuses it.
#[cfg(hl_voice_windows)]
pub struct SpeechScope;
#[cfg(hl_voice_windows)]
impl Drop for SpeechScope {
    fn drop(&mut self) {
        unsafe { bind_window(None) }
    }
}

#[cfg(hl_voice_windows)]
#[optimize(size)]
pub unsafe fn bind_window(window: Option<hl_format::voice_window::Window<'static>>) {
    WINDOW = window;
    // The suit's staged words live in the same window and go with it.
    crate::hev::bind_room(window.and_then(|window| window.hev()));
}

#[cfg(hl_voice_windows)]
pub unsafe fn has_window() -> bool {
    matches!(WINDOW, Some(window) if window.talks())
}

/// How many further members of a follow or stay group the room holds
/// (`hl_format::voice_window::reply`).
#[cfg(hl_voice_windows)]
pub unsafe fn reply_members(group: usize) -> u8 {
    match WINDOW {
        Some(window) => window.replies(group),
        None => 0,
    }
}

#[cfg(hl_voice_windows)]
#[inline(never)]
#[optimize(size)]
unsafe fn staged(id: u8) -> Option<([u8; 2], psx_asset::Audio<'static>)> {
    let window = WINDOW?;
    let data = if let Some(clip) = window.clip(id) {
        clip
    } else if crate::kit::loaded(crate::kit::kits::RADIO) {
        crate::radio::fetch(window, id)?
    } else {
        return None;
    };
    Some((window.slots, psx_asset::Audio::from_bytes(data).ok()?))
}

/// The room's speech holds line `id`.
pub unsafe fn has_line(id: u8) -> bool {
    #[cfg(hl_voice_windows)]
    if staged(id).is_some() {
        return true;
    }
    let _ = id;
    false
}

#[inline]
#[optimize(size)]
pub unsafe fn play_voice_authored(
    local_id: u8,
    pos: [i32; 3],
    volume_percent: u8,
    packed_attenuation: u8,
    owner: u16,
) -> u16 {
    trace(1, local_id, pos);
    #[cfg(hl_voice_windows)]
    if let Some((slots, audio)) = staged(local_id) {
        let Some(spu) = (*core::ptr::addr_of_mut!(SPU)).as_mut() else {
            return 0;
        };
        let ticks = state().play_staged_owned(
            spu,
            slots,
            &audio,
            pos,
            [volume_percent, packed_attenuation],
            owner,
        );
        pan_line(pos, ticks, packed_attenuation);
        return ticks;
    }
    let ticks = state().play_voice_owned(local_id, pos, volume_percent, packed_attenuation, owner);
    pan_line(pos, ticks, packed_attenuation);
    ticks
}

// No caller in the game at present.
#[allow(dead_code)]
#[inline]
pub unsafe fn voice_ticks(local_id: u8) -> u16 {
    #[cfg(hl_voice_windows)]
    if let Some((_, audio)) = staged(local_id) {
        return audio
            .sample_count()
            .saturating_mul(20)
            .div_ceil(audio.sample_rate_hz().max(1))
            .clamp(1, u16::MAX as u32) as u16;
    }
    state().voice_ticks(local_id)
}

/// Retune the dialogue line just started to `percent` of its sample's rate
/// (EMIT_SOUND_DYN's pitch). Call right after a `play_voice*` that returned a
/// duration; 100 leaves it alone.
#[inline(never)]
#[optimize(size)]
pub unsafe fn dialogue_pitch(percent: u8) {
    if percent == 100 {
        return;
    }
    let voice = state().speech_voice();
    let at = psx_hw::spu::voice::base(voice as u32);
    let base = core::ptr::read_volatile((at + psx_hw::spu::voice::PITCH) as *const u16) as u32;
    let pitch = (base * percent as u32 / 100).clamp(1, 0x3fff);
    psx_spu::Voice::new(voice).set_pitch(psx_spu::Pitch::raw(pitch as u16));
}

/// The mixer slot of the most recent successful line.
#[inline]
pub unsafe fn speech_slot() -> usize {
    state().speech_slot()
}

/// Silence `owner`'s line: a speaker died mid-sentence (CTalkMonster::Killed
/// calls StopTalking), or a friend is told to stop (ShutUpFriends).
#[inline(never)]
pub unsafe fn stop_speech(owner: u16) {
    state().stop_speech(owner)
}

#[inline]
pub unsafe fn play_voice_world(local_id: u8, pos: [i32; 3], owner: u16) -> u16 {
    play_voice_authored(local_id, pos, 100, 2, owner)
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn play_map_authored(
    local_id: u8,
    pos: [i32; 3],
    volume_percent: u8,
    packed_attenuation: u8,
) {
    trace(2, local_id, pos);
    let gain = state().authored_volume(volume_percent, packed_attenuation, pos);
    let (left, right) = if crate::pan::placed(packed_attenuation) {
        stereo(gain.0 as u16, pos)
    } else {
        (gain.0 as u16, gain.0 as u16)
    };
    state().play_map_stereo(
        local_id,
        psx_spu::Volume(left as i16),
        psx_spu::Volume(right as i16),
    )
}

/// The listener’s body sounds share the rotating one-shot pool. Use the
/// original gain in ten-thousandths so crouched steps retain their level.
#[inline]
pub unsafe fn play_map_body(local_id: u8, gain: u16) {
    trace(2, local_id, [0; 3]);
    let vol = psx_spu::Volume::linear(gain, 10_000);
    state().play_map_stereo(local_id, vol, vol);
}

#[inline]
pub unsafe fn concrete_step(alt: u8, gain: u16) {
    let id = if alt == 0 { STEP1 } else { STEP2 };
    trace(0, id, [0; 3]);
    let vol = psx_spu::Volume::linear(gain, 10_000);
    state().play_world_stereo(id, vol, vol);
}

#[inline]
pub unsafe fn play_map_world(local_id: u8, pos: [i32; 3]) {
    play_map_at(local_id, pos, crate::pan::NORMAL_REACH)
}

#[inline]
pub unsafe fn play_map_at(local_id: u8, pos: [i32; 3], reach: i32) {
    trace(2, local_id, pos);
    world_shot(local_id, pos, true, reach)
}

/// Out of line: Hsfx's distance falloff would otherwise be inlined at every
/// map-loop call site.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn play_map_loop_world(local_id: u8, pos: [i32; 3], owner: u16) {
    trace(3, local_id, pos);
    pan_source(owner, Some(pos), 0);
    state().play_map_loop_world(local_id, pos, owner)
}

/// The move loop of a brush (a door, a platform, a train, a rotating brush; `ei` past the
/// brushes: the ridden tram): keyed where the brush is now, then followed every tick by
/// `pan_tick`, which fades it as the original does, from `percent` of full at the brush
/// in a line to silence at `reach` tens of units (`pan::brush_loop_level`).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn play_map_loop_brush(local_id: u8, ei: usize, owner: u16, reach: u8, percent: u8) {
    let pos = crate::brush_sound_at(ei);
    trace(3, local_id, pos);
    let at = [ei as i32, percent as i32, 0];
    pan_source(owner, Some(at), reach);
    state().play_map_loop_world(local_id, pos, owner);
    // The engine crate keys the voice by its own curve (full at the listener): level it now,
    // from the listener of the last tick, not at the end of this one.
    if let Some(voice) = state().map_loop_voice(owner) {
        let slot = voice.wrapping_sub(LOOP_VOICE_FIRST) as usize;
        if slot < LOOP_VOICES {
            let pan = &mut *core::ptr::addr_of_mut!(PAN);
            pan_voice(voice, &mut pan.loops[slot], pan_at(at), true, true, reach);
        }
    }
}

#[inline]
pub unsafe fn play_map_loop_authored(
    local_id: u8,
    pos: [i32; 3],
    owner: u16,
    volume_percent: u8,
    packed_attenuation: u8,
) {
    trace(3, local_id, pos);
    // A loop with no falloff is level on both sides, as in the original.
    pan_source(
        owner,
        if crate::pan::placed(packed_attenuation) {
            Some(pos)
        } else {
            None
        },
        0,
    );
    state().play_map_loop_authored(local_id, pos, owner, volume_percent, packed_attenuation)
}

#[inline]
pub unsafe fn stop_map_loop(owner: u16) {
    pan_source(owner, None, 0);
    state().stop_map_loop(owner)
}

/// The SPU voice `owner`'s map loop (or owner-keyed one-shot) holds, if any.
#[inline]
pub unsafe fn map_loop_voice(owner: u16) -> Option<u8> {
    state().map_loop_voice(owner)
}

/// Re-level the map's authored loops (ambient_generic) against the listener,
/// keying those that came into range: once per simulation tick, after set_ear.
#[inline]
pub unsafe fn update_map_loops() {
    state().update_map_loops()
}

/// Set the level of the voice `owner`'s map loop holds, in place (GoldSrc's
/// SND_CHANGE_VOL). False when it holds none.
#[inline]
pub unsafe fn set_map_loop_volume(owner: u16, gain: psx_spu::Volume) -> bool {
    state().set_map_loop_volume(owner, gain)
}

/// Move `owner`'s map loop to `play_map_loop_world`'s level for `pos`, in
/// place. False when it holds no voice.
#[inline]
pub unsafe fn set_map_loop_world(owner: u16, pos: [i32; 3]) -> bool {
    let held = state().set_map_loop_world(owner, pos);
    if held {
        pan_source(owner, Some(pos), 0);
    }
    held
}

// ---------------------------------------------------------------- left and right
//
// A rotating one-shot gets its stereo levels at key-on. Longer lived
// voices (loops and dialogue) also follow the listener each tick.

/// Loop owners whose place is remembered. An owner over the count stays centred.
const PAN_SOURCES: usize = 32;
const PAN_FREE: u16 = u16::MAX;
const LOOP_VOICE_FIRST: u8 = 17;
const LOOP_VOICES: usize = 7;
/// In `PanLine::voice`: the line was keyed since the last `pan_tick`.
const PAN_FRESH: u8 = 0x80;

#[derive(Clone, Copy)]
struct PanVoice {
    /// The level the engine gave both sides, and the two this file wrote from it.
    base: u16,
    wrote: (u16, u16),
}

#[derive(Clone, Copy)]
struct PanLine {
    voice: u8,
    left: u16,
    at: [i16; 3],
    level: PanVoice,
}

struct Pan {
    owners: [u16; PAN_SOURCES],
    at: [[i16; 3]; PAN_SOURCES],
    /// Tens of units to silence for a brush's loop, which this file fades itself: its `at`
    /// is then the brush and its percent of full, not a place. 0: the engine levels it.
    reach: [u8; PAN_SOURCES],
    loops: [PanVoice; LOOP_VOICES],
    /// One panning state per speaker channel.
    lines: [PanLine; SPEECH_SLOTS],
}

// Kept separate from mutable loop/line records while pan_voice updates them.
struct Listener {
    ear: [i32; 3],
    sin_cos: (i16, i16),
}

static mut LISTENER: Listener = Listener {
    ear: [0; 3],
    sin_cos: (0, 4096),
};

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn stereo(base: u16, at: [i32; 3]) -> (u16, u16) {
    let ear = LISTENER.ear;
    let (sin, cos) = LISTENER.sin_cos;
    let delta = [at[0] - ear[0], at[1] - ear[1], at[2] - ear[2]];
    crate::pan::levels(base, sin as i32, cos as i32, delta)
}

const PAN_VOICE_NEW: PanVoice = PanVoice {
    base: 0,
    wrote: (0, 0),
};
static mut PAN: Pan = Pan {
    owners: [PAN_FREE; PAN_SOURCES],
    at: [[0; 3]; PAN_SOURCES],
    reach: [0; PAN_SOURCES],
    loops: [PAN_VOICE_NEW; LOOP_VOICES],
    lines: [PanLine {
        voice: 0,
        left: 0,
        at: [0; 3],
        level: PAN_VOICE_NEW,
    }; SPEECH_SLOTS],
};

fn pan_at(pos: [i32; 3]) -> [i16; 3] {
    [pos[0] as i16, pos[1] as i16, pos[2] as i16]
}

/// Remember where `owner`'s loop is (`Some`), or that it has stopped (`None`). With a
/// `reach` the place is a brush and its percent of full (`play_map_loop_brush`), which a
/// fan rewrites every tick it spins.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn pan_source(owner: u16, pos: Option<[i32; 3]>, reach: u8) {
    let pan = &mut *core::ptr::addr_of_mut!(PAN);
    let mut slot = PAN_SOURCES;
    let mut i = PAN_SOURCES;
    while i > 0 {
        i -= 1;
        if pan.owners[i] == owner {
            slot = i;
            break;
        }
        if pan.owners[i] == PAN_FREE {
            slot = i;
        }
    }
    if slot < PAN_SOURCES {
        match pos {
            Some(pos) => {
                pan.owners[slot] = owner;
                pan.at[slot] = pan_at(pos);
                pan.reach[slot] = reach;
            }
            None if pan.owners[slot] == owner => pan.owners[slot] = PAN_FREE,
            None => {}
        }
    }
}

/// No loop is remembered: a new room's bank is in.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn pan_clear() {
    let pan = &mut *core::ptr::addr_of_mut!(PAN);
    pan.owners = [PAN_FREE; PAN_SOURCES];
}

/// Give `voice` its two levels for a source at `at`. `fresh`: the engine has just
/// keyed it. False when somebody else has written the voice since this file did
/// and `owned` is not set (a line's voice went to another sound).
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn pan_voice(
    voice: u8,
    level: &mut PanVoice,
    at: [i16; 3],
    fresh: bool,
    owned: bool,
    reach: u8,
) -> bool {
    let reg = psx_hw::spu::voice::base(voice as u32) as *mut u16;
    let now = (
        core::ptr::read_volatile(reg),
        core::ptr::read_volatile(reg.add(1)),
    );
    if fresh || now != level.wrote {
        // The engine writes one level to both sides, in fixed mode.
        if now.0 != now.1 || !(fresh || owned) {
            return false;
        }
        level.base = now.0;
    }
    let mut at = [at[0] as i32, at[1] as i32, at[2] as i32];
    if reach != 0 {
        let percent = at[1] as u8;
        at = crate::brush_sound_at(at[0] as usize);
        level.base = crate::pan::brush_loop_level(percent, reach, at, LISTENER.ear);
    }
    let (left, right) = stereo(level.base, at);
    core::ptr::write_volatile(reg, left);
    core::ptr::write_volatile(reg.add(1), right);
    level.wrote = (left, right);
    true
}

/// A talker's line has just started at `pos` for `ticks`: the next `pan_tick` (this
/// simulation tick's or the next one's) places it.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn pan_line(pos: [i32; 3], ticks: u16, attenuation: u8) {
    if ticks == 0 {
        return;
    }
    let voice = state().speech_voice();
    let line = &mut (*core::ptr::addr_of_mut!(PAN)).lines[speech_slot()];
    line.voice = voice | PAN_FRESH;
    line.at = pan_at(pos);
    line.left = if crate::pan::placed(attenuation) {
        ticks
    } else {
        0
    };
}

/// S_UpdateFrame takes both distance and direction from the view origin.
/// Set the same eye position in both paths, including on room entry.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn set_listener(ear: [i32; 3], yaw: u16) {
    state().set_ear(ear);
    LISTENER.ear = ear;
    LISTENER.sin_cos = (
        psx_math::sincos::sin_q12(yaw & 0xfff) as i16,
        psx_math::sincos::cos_q12(yaw & 0xfff) as i16,
    );
}

/// Whether loop voice `voice` still holds the two levels `pan_tick` gave it, so that nothing
/// has levelled it since.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn pan_holds(voice: u8) -> bool {
    let slot = voice.wrapping_sub(LOOP_VOICE_FIRST) as usize;
    if slot >= LOOP_VOICES {
        return false;
    }
    let reg = psx_hw::spu::voice::base(voice as u32) as *const u16;
    let now = (
        core::ptr::read_volatile(reg),
        core::ptr::read_volatile(reg.add(1)),
    );
    let wrote = (*core::ptr::addr_of!(PAN)).loops[slot].wrote;
    // Level on both sides is what an unplaced voice looks like: `apply` compares that itself.
    now == wrote && now.0 != now.1
}

/// Once per simulation tick, after the loops were levelled.
#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
pub unsafe fn pan_tick() {
    let pan = &mut *core::ptr::addr_of_mut!(PAN);
    let mut i = 0;
    while i < PAN_SOURCES {
        if pan.owners[i] != PAN_FREE {
            if let Some(voice) = state().map_loop_voice(pan.owners[i]) {
                let slot = voice.wrapping_sub(LOOP_VOICE_FIRST) as usize;
                if slot < LOOP_VOICES {
                    pan_voice(
                        voice,
                        &mut pan.loops[slot],
                        pan.at[i],
                        false,
                        true,
                        pan.reach[i],
                    );
                }
            }
        }
        i += 1;
    }
    for (slot, line) in pan.lines.iter_mut().enumerate() {
        if line.left > 0 && state().speech_slot_active(slot) {
            line.left -= 1;
            let fresh = line.voice & PAN_FRESH != 0;
            line.voice &= !PAN_FRESH;
            if !pan_voice(line.voice, &mut line.level, line.at, fresh, false, 0) {
                line.left = 0;
            }
        }
    }
}

#[inline]
pub unsafe fn play_vol(id: u8, den: u16) {
    if id == NO_SOUND {
        return;
    }
    trace(0, id, [0; 3]);
    if banked(id) {
        bank_play(id, den, 100)
    } else {
        state().play_vol(id, den)
    }
}

/// CCrowbar::Swing uses the surface gain and a separate 98..101 pitch
/// draw on CHAN_ITEM. Leave the gameplay and impact RNG streams alone.
#[inline(never)]
#[optimize(size)]
pub unsafe fn crowbar_wall(den: u16, tick: u16) {
    if den != 0 {
        let gain = psx_spu::Volume::linear(1, den);
        let pitch = 98 + ((tick as u32).wrapping_mul(0x9e37_79b1) >> 30) as u8;
        trace(0, CBAR_HIT, [0; 3]);
        state().play_world_stereo_pitch(CBAR_HIT, gain, gain, pitch);
    }
}

#[inline]
pub unsafe fn shotgun_action(id: u8, tick: u16) {
    trace(0, id, [0; 3]);
    bank_play(
        id,
        1,
        crate::pan::shotgun_action_pitch(tick, id == SHOTGUN_PUMP),
    );
}

#[inline]
pub unsafe fn play(id: u8) {
    play_vol(id, 1)
}

/// CBasePlayer::PlayerUse emits both UI clicks at 0.4 on the listener.
#[inline(never)]
#[optimize(size)]
pub unsafe fn use_click(found: bool) {
    let id = if found { USE_CLICK } else { DRY };
    let gain = psx_spu::Volume::linear(2, 5);
    trace(0, id, [0; 3]);
    state().play_world_stereo(id, gain, gain);
}

/// CBasePlayerWeapon::PlayEmptySound plays 357_cock1 at 0.8. A room
/// without this recording keeps the resident fallback at the same level.
#[inline]
pub unsafe fn empty_click(id: u8) {
    let gain = psx_spu::Volume::linear(4, 5);
    if id == NO_SOUND {
        trace(0, DRY, [0; 3]);
        state().play_world_stereo(DRY, gain, gain);
    } else {
        trace(2, id, [0; 3]);
        state().play_map_stereo(id, gain, gain);
    }
}

#[inline]
pub unsafe fn charger_stop() {
    state().charger_stop()
}

#[inline(never)]
#[cfg_attr(target_arch = "mips", optimize(size))]
unsafe fn world_shot(id: u8, pos: [i32; 3], map: bool, reach: i32) {
    let ear = LISTENER.ear;
    let delta = [pos[0] - ear[0], pos[1] - ear[1], pos[2] - ear[2]];
    let gain = crate::pan::world_level(crate::pan::FULL as u16, reach, delta);
    if gain == 0 {
        return;
    }
    let (left, right) = stereo(gain, pos);
    let (left, right) = (psx_spu::Volume(left as i16), psx_spu::Volume(right as i16));
    if map {
        state().play_map_stereo(id, left, right)
    } else {
        state().play_world_stereo(id, left, right)
    }
}

#[inline]
pub unsafe fn play_world(id: u8, pos: [i32; 3]) {
    trace(0, id, pos);
    world_shot(id, pos, false, crate::pan::resident_reach(id))
}

pub enum VoiceSample {
    Core(u8),
    Map(u8),
}

/// A normal-attenuation positional cue, with per-actor pitch and volume.
#[inline(never)]
#[optimize(size)]
pub unsafe fn play_monster_voice(sound: VoiceSample, pos: [i32; 3], pitch: u8, volume: u8) -> bool {
    let (id, map) = match sound {
        VoiceSample::Core(id) => (id, false),
        VoiceSample::Map(id) => (id, true),
    };
    if id == u8::MAX {
        return false;
    }
    trace(if map { 2 } else { 0 }, id, pos);
    let gain = state().authored_volume(volume, 2, pos);
    if gain.0 != 0 {
        let (l, r) = stereo(gain.0 as u16, pos);
        let (l, r) = (psx_spu::Volume(l as i16), psx_spu::Volume(r as i16));
        if map {
            state().play_map_stereo_pitch(id, l, r, pitch);
        } else {
            state().play_world_stereo_pitch(id, l, r, pitch);
        }
    }
    true
}

/// CBaseTurret uses the same sample for both directions at half volume,
/// ATTN_NORM. Retire raises the playback rate by one fifth.
#[inline]
pub unsafe fn play_turret_motor(pos: [i32; 3], pitch: u8) {
    trace(0, OFFICE_MOTOR, pos);
    let gain = state().authored_volume(50, 2, pos);
    let (left, right) = stereo(gain.0 as u16, pos);
    state().play_world_stereo_pitch(
        OFFICE_MOTOR,
        psx_spu::Volume(left as i16),
        psx_spu::Volume(right as i16),
        pitch,
    )
}

/// Interaction-probe trace: one `probe event=sfx` line per playback request.
/// a = path (0 resident core id, 1 dialogue voice, 2 map-bank one-shot, 3 map
/// loop), b = the id in that path's table, c..e = world position (0 when the
/// sound is not positional). Never part of a shipping build.
#[cfg(feature = "interaction-probe")]
#[inline(never)]
unsafe fn trace(path: i32, id: u8, pos: [i32; 3]) {
    crate::reference_trace::probe_vals(
        crate::SIM_NOW as u32,
        "sfx",
        &[path, id as i32, pos[0], pos[1], pos[2]],
    );
}

/// The resident sound last asked for (u8::MAX before any). The weapon journeys
/// read it to prove which sample a shot, a blast or a placed mine plays, so
/// the link map must keep the symbol: a volatile store does.
pub static mut LAST_CORE: u8 = u8::MAX;

#[cfg(not(feature = "interaction-probe"))]
#[inline(always)]
unsafe fn trace(path: i32, id: u8, _pos: [i32; 3]) {
    if path == 0 {
        core::ptr::write_volatile(core::ptr::addr_of_mut!(LAST_CORE), id);
    }
}
