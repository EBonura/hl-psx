//! User options: screen position (TV centering), brightness, music/SFX volume,
//! analog-stick deadzones. Held in RAM across menu<->play within a session and
//! written to the memory card (one `psx-settings` record, see `options_record`)
//! when an options page is left, then read back at boot. Modelled on the Celeste
//! Classic Collection's options.

use psx_display::{Brightness, Label, ScreenOffset};
use psx_pad::Deadzone;

use psx_gpu::display::{DisplayConfig, Resolution, VideoMode};
use psx_spu::{CdVolume, Volume};

/// The display mode `main` starts the GPU in; the screen offset moves its window.
pub const DISPLAY: DisplayConfig = DisplayConfig::new(VideoMode::Ntsc, Resolution::R320X240);

use crate::options_record::{Options, Saved, SCREEN_RANGE};
pub use crate::options_record::{
    ANALOG_DEADZONE_DEFAULT, ANALOG_DEADZONE_MAX, BRIGHTNESS_LEVELS, DEFAULT_BRIGHTNESS, VOL_MAX,
};

/// TV centering: +-24 px (X) and lines (Y) of screen shift.
pub static mut SCREEN: ScreenOffset<SCREEN_RANGE> = ScreenOffset::CENTRE;
pub static mut MUSIC_VOL: u8 = VOL_MAX; // CD-DA (music) 0..8
pub static mut SFX_VOL: u8 = VOL_MAX; // SPU voices (SFX + speech) 0..8

// Radial dead regions, axis units 0..128, one per stick: MOVE is the left stick
// (walk and strafe), LOOK the right stick (turn and pitch). psx_pad::Deadzone
// owns the radial test and squares the radius itself, so there is one
// implementation of that shape rather than one per game.
static mut MOVE_DEADZONE: u8 = ANALOG_DEADZONE_DEFAULT;
static mut MOVE_DEADZONE_ZONE: Deadzone = Deadzone::new(ANALOG_DEADZONE_DEFAULT as i16);
static mut LOOK_DEADZONE: u8 = ANALOG_DEADZONE_DEFAULT;
static mut LOOK_DEADZONE_ZONE: Deadzone = Deadzone::new(ANALOG_DEADZONE_DEFAULT as i16);

// ---- Brightness ------------------------------------------------------------
// The curve itself is `crate::brightness` (pure arithmetic, tested on the host).
use crate::brightness::{
    bright_curve, vm_shade_table, BRIGHTNESS_MIX, DEFAULT_MIX, VM_SHADE_LEN, VM_SHADE_MAX,
    VM_SHADE_MIN,
};
// Quake-PSX cooks six gamma'd copies of its one shared 256-colour palette into
// consecutive VRAM CLUT rows, so its slider is a row index in the texture-page
// word. Half-Life has no shared palette to copy: every cooked 4bpp texture owns
// a private 16-entry CLUT (see `vram::upload_one`), so the same trick would
// need six times the CLUT band. The band is 32 VRAM rows below the
// framebuffers, most of them already shared with texture pages, against a peak
// of roughly 400 resident textures: six variants do not fit and no amount of
// repacking makes them. What Half-Life does have is the equivalent choke point
// one stage later -- the per-map 256-entry light palette every lit world corner is
// looked up in, plus the single `shade` byte each studio model draw modulates
// with. Applying the curve there costs nothing per pixel and nothing per frame:
// the world palette is expanded once per map load (and once more when the level
// changes), the model paths pay one call per draw, and the viewmodel's
// per-triangle shades are a table rebuilt when the level changes.

// Level 4 (zero-based) preserves cooked lighting; lower levels darken and higher
// levels lift mid-tones. The full eight-level range remains available in Options,
// and `DEFAULT_BRIGHTNESS` (level 2) is what a fresh boot starts on.

static mut BRIGHTNESS: u8 = DEFAULT_BRIGHTNESS;
// Cached `BRIGHTNESS_MIX[BRIGHTNESS]`, so the per-draw entry point is one static
// load and a branch rather than a bounds-checked table index. Keep the cached
// initializer tied to the default so boot and the Options row cannot disagree.
static mut BRIGHT_MIX: i16 = DEFAULT_MIX;
// Set when the level changes with a map already resident; the pause menu is the
// only way that can happen, so it is consumed there rather than per frame.
static mut BRIGHT_DIRTY: bool = false;

#[optimize(size)]
/// Apply the current brightness curve to one 8-bit light or shade channel. At
/// the middle level (mix 0) this is a load, a compare and a return; at any
/// other level, the default included, it calls the curve, which is out of line.
#[inline]
pub fn bright(v: u8) -> u8 {
    let mix = unsafe { BRIGHT_MIX };
    if mix == 0 {
        return v;
    }
    bright_curve(v, mix)
}

/// [`bright`] undone: the channel value the current curve takes to `v`
/// (`brightness::unbright_curve`).
pub fn unbright(v: u8) -> u8 {
    crate::brightness::unbright_curve(v, unsafe { BRIGHT_MIX })
}

#[optimize(size)]
/// Out-of-line [`bright`], for the palette expansion. Inlining the gate at all
/// six call sites there costs several hundred bytes of image -- and image bytes
/// come straight out of the RAM left above `.bss` -- to save a jump on a path
/// that runs twice per map.
#[inline(never)]
#[link_section = ".psx_cold.brightness"]
pub fn bright_cold(v: u8) -> u8 {
    bright(v)
}

// The current level's curve over the viewmodel's shades. The viewmodel looks up
// one shade per triangle every frame, so the curve is applied here once per
// level change instead (81 bytes); the initializer is the default level's.
static mut VM_SHADE: [u8; VM_SHADE_LEN] = vm_shade_table(DEFAULT_MIX);

/// [`bright`] for a viewmodel shade (`VM_SHADE_MIN..=VM_SHADE_MAX`): one load.
#[inline(always)]
pub fn bright_vm_shade(shade: u8) -> u8 {
    debug_assert!(shade >= VM_SHADE_MIN && shade <= VM_SHADE_MAX);
    // SAFETY: the caller's shade is in VM_SHADE_MIN..=VM_SHADE_MAX (vm_normal_shade
    // clamps to that range), so the index is below VM_SHADE_LEN; the table is
    // written only by `set_mix`, on the main thread, never during a draw.
    unsafe {
        *core::ptr::addr_of!(VM_SHADE)
            .cast::<u8>()
            .add((shade - VM_SHADE_MIN) as usize)
    }
}

/// Make `mix` the current brightness curve: the per-draw mix and the viewmodel
/// shade table. Runs when the level changes or the options are restored.
#[optimize(size)]
#[inline(never)]
#[link_section = ".psx_cold.brightness"]
fn set_mix(mix: i16) {
    unsafe {
        BRIGHT_MIX = mix;
        VM_SHADE = vm_shade_table(mix);
    }
}

#[optimize(size)]
/// Select a brightness level. Marks the resident map's light palette stale; the
/// menu that changed it re-expands on the way out.
pub fn set_brightness_level(level: u8) {
    let level = level.min(BRIGHTNESS_LEVELS - 1);
    unsafe {
        if BRIGHTNESS == level {
            return;
        }
        BRIGHTNESS = level;
        set_mix(BRIGHTNESS_MIX[level as usize]);
        BRIGHT_DIRTY = true;
    }
}

#[optimize(size)]
/// Consume the "light palette needs re-expanding" flag.
#[cfg(not(feature = "semantic-input"))]
pub fn take_brightness_dirty() -> bool {
    unsafe {
        let dirty = BRIGHT_DIRTY;
        BRIGHT_DIRTY = false;
        dirty
    }
}

#[optimize(size)]
/// Re-issue the GP1 06h/07h display windows shifted by the screen offset. Moves
/// the picture on the TV without touching the VRAM layout (so it also shifts the
/// menu -- a live preview of the setting).
pub fn apply_display() {
    let screen = unsafe { SCREEN };
    crate::driver::with(|gpu| gpu.set_display(screen.apply_to(DISPLAY)));
}

#[optimize(size)]
/// Apply the audio volumes: music = CD input gain, SFX = SPU main (voice) volume.
pub fn apply_audio() {
    let (m, s) = unsafe { (MUSIC_VOL as i32, SFX_VOL as i32) };
    let cd = CdVolume((0x7FFF * m / VOL_MAX as i32) as i16);
    let vo = Volume((0x3FFF * s / VOL_MAX as i32) as i16);
    psx_spu::set_cd_volume(cd, cd);
    psx_spu::set_main_volume(vo, vo);
}

#[optimize(size)]
pub fn apply_all() {
    apply_display();
    apply_audio();
}

#[optimize(size)]
/// The CD (music) volume for the current setting -- music_apply() re-issues this
/// on each track change (so it must honour the slider, not force MAX).
pub fn music_cd_volume() -> CdVolume {
    let m = unsafe { MUSIC_VOL as i32 };
    CdVolume((0x7FFF * m / VOL_MAX as i32) as i16)
}

/// Adjust a setting by index (0 screen X, 1 screen Y, 2 music, 3 SFX,
/// 4 move deadzone, 5 look deadzone, 6 brightness) by `delta` and apply it
/// live. Returns the new value, and remembers a change for the card.
#[optimize(size)]
pub fn adjust(index: usize, delta: i32) -> i32 {
    let before = value(index);
    let now = adjust_value(index, delta);
    if now != before {
        unsafe { PERSIST_DIRTY = true };
    }
    now
}

#[optimize(size)]
fn adjust_value(index: usize, delta: i32) -> i32 {
    unsafe {
        match index {
            0 => {
                SCREEN = SCREEN.stepped_x(delta as i8);
                apply_display();
                SCREEN.x() as i32
            }
            1 => {
                SCREEN = SCREEN.stepped_y(delta as i8);
                apply_display();
                SCREEN.y() as i32
            }
            2 => {
                MUSIC_VOL = (MUSIC_VOL as i32 + delta).clamp(0, VOL_MAX as i32) as u8;
                apply_audio();
                MUSIC_VOL as i32
            }
            3 => {
                SFX_VOL = (SFX_VOL as i32 + delta).clamp(0, VOL_MAX as i32) as u8;
                apply_audio();
                SFX_VOL as i32
            }
            4 => {
                MOVE_DEADZONE =
                    (MOVE_DEADZONE as i32 + delta).clamp(0, ANALOG_DEADZONE_MAX as i32) as u8;
                MOVE_DEADZONE_ZONE = Deadzone::new(MOVE_DEADZONE as i16);
                MOVE_DEADZONE as i32
            }
            5 => {
                LOOK_DEADZONE =
                    (LOOK_DEADZONE as i32 + delta).clamp(0, ANALOG_DEADZONE_MAX as i32) as u8;
                LOOK_DEADZONE_ZONE = Deadzone::new(LOOK_DEADZONE as i16);
                LOOK_DEADZONE as i32
            }
            6 => {
                let level = (BRIGHTNESS as i32 + delta).clamp(0, BRIGHTNESS_LEVELS as i32 - 1);
                set_brightness_level(level as u8);
                BRIGHTNESS as i32 + 1
            }
            _ => 0,
        }
    }
}

#[optimize(size)]
pub fn value(index: usize) -> i32 {
    unsafe {
        match index {
            0 => SCREEN.x() as i32,
            1 => SCREEN.y() as i32,
            2 => MUSIC_VOL as i32,
            3 => SFX_VOL as i32,
            4 => MOVE_DEADZONE as i32,
            5 => LOOK_DEADZONE as i32,
            // The 1-based level; the menus print `option_label` instead.
            6 => BRIGHTNESS as i32 + 1,
            _ => 0,
        }
    }
}

#[optimize(size)]
/// What a picture row says in words, in the shared `psx-display` text:
/// `LEFT 4`, `DOWN 2`, `DEFAULT`, `BRIGHTER 3`. `None` for the rows that are
/// numbers or toggles. `DEFAULT` is the shipped level (`DEFAULT_BRIGHTNESS`), so
/// the cooked lighting (index 4) reads `BRIGHTER 3`.
pub fn option_label(index: usize) -> Option<Label> {
    unsafe {
        match index {
            0 => Some(SCREEN.label_x()),
            1 => Some(SCREEN.label_y()),
            6 => Some(Brightness::label_for_level(
                BRIGHTNESS as i8 - DEFAULT_BRIGHTNESS as i8,
            )),
            _ => None,
        }
    }
}

/// The left stick's (movement) dead region.
#[inline(always)]
#[cfg(not(feature = "semantic-input"))]
pub fn move_deadzone() -> Deadzone {
    unsafe { MOVE_DEADZONE_ZONE }
}

/// The right stick's (look) dead region.
#[inline(always)]
#[cfg(not(feature = "semantic-input"))]
pub fn look_deadzone() -> Deadzone {
    unsafe { LOOK_DEADZONE_ZONE }
}

// ---- Persistence -----------------------------------------------------------
// The card record is `options_record` (pure, host-tested); these three move
// the statics in and out of it.

/// An option changed since the card was last written.
static mut PERSIST_DIRTY: bool = false;

#[optimize(size)]
fn current() -> Options {
    unsafe {
        Options {
            move_deadzone: MOVE_DEADZONE,
            look_deadzone: LOOK_DEADZONE,
            music: MUSIC_VOL,
            sfx: SFX_VOL,
            brightness: BRIGHTNESS,
            screen: SCREEN,
        }
    }
}

/// Take the options from a card record. Nothing is applied to the hardware
/// here; the caller follows with `apply_all`.
#[optimize(size)]
#[cfg_attr(
    target_arch = "mips",
    link_section = ".text.overlay.1.restore_settings"
)]
#[inline(never)]
#[optimize(size)]
pub fn restore(record: &Saved) {
    let o = Options::from_record(record);
    unsafe {
        MOVE_DEADZONE = o.move_deadzone;
        MOVE_DEADZONE_ZONE = Deadzone::new(o.move_deadzone as i16);
        LOOK_DEADZONE = o.look_deadzone;
        LOOK_DEADZONE_ZONE = Deadzone::new(o.look_deadzone as i16);
        MUSIC_VOL = o.music;
        SFX_VOL = o.sfx;
        BRIGHTNESS = o.brightness;
        set_mix(BRIGHTNESS_MIX[o.brightness as usize]);
        SCREEN = o.screen;
        PERSIST_DIRTY = false;
    }
}

/// Write the options to the card when one changed since the last write. Called
/// where a player leaves an options page, so a run of adjustments is one card
/// write. A missing, unformatted or full card is not an error here: the
/// options simply last for the session, as they did before they were saved.
#[optimize(size)]
pub fn persist_if_changed() {
    let dirty = unsafe {
        let dirty = PERSIST_DIRTY;
        PERSIST_DIRTY = false;
        dirty
    };
    if dirty {
        let _ = crate::save::write_settings(&current().to_record());
    }
}

// ---- Difficulty ------------------------------------------------------------
// skill.cfg level minus one: 0 Easy, 1 Medium, 2 Hard. Chosen on the main
// menu's New Game row, restored from a save, and kept for the session.
static mut SKILL: u8 = 1;

#[optimize(size)]
pub fn skill() -> usize {
    unsafe { (SKILL as usize).min(2) }
}

#[optimize(size)]
pub fn set_skill(level: u8) {
    unsafe { SKILL = level.min(2) };
}

/// Called by the title menu only. Not inlined on the scene core: there the menu is an overlay
/// image the EXE's hazard patcher never sees, and this body inlined into `menu::run` left a
/// load in a branch delay slot that `hazard-scan --raw` refuses. Here it is resident and patched.
#[optimize(size)]
#[inline(never)]
pub fn step_skill(delta: i32) {
    unsafe { SKILL = (SKILL as i32 + delta).clamp(0, 2) as u8 };
}

// ---- Debug toggles ---------------------------------------------------------
// Session-only cheats, reachable from the main-menu Options screen and the
// in-game pause menu. Held here beside the other RAM-only options so both
// menus and the gameplay loop read one source of truth. They persist across
// menu<->play like the sliders do, because arming one from the main menu
// before starting a level is the point.

pub const DEBUG_FLY: u8 = 1 << 0; // noclip: free flight, no collision or gravity
pub const DEBUG_WEAPONS: u8 = 1 << 1; // every weapon, fully loaded
pub const DEBUG_GOD: u8 = 1 << 2; // no damage, topped up on enable
pub const DEBUG_STATS: u8 = 1 << 3; // position / leaf / room / fps overlay

/// Menu order; the index is the bit position, so row `i` toggles `1 << i`.
pub const DEBUG_LABELS: [&str; 4] = ["Fly Mode", "All Weapons", "God Mode", "Show Stats"];

static mut DEBUG_FLAGS: u8 = 0;

#[inline(always)]
pub fn debug_on(bit: u8) -> bool {
    unsafe { DEBUG_FLAGS & bit != 0 }
}

#[optimize(size)]
pub fn debug_toggle(index: usize) {
    if index < DEBUG_LABELS.len() {
        unsafe { DEBUG_FLAGS ^= 1 << index };
    }
}

#[optimize(size)]
/// Arm a debug bit unconditionally. Camera-pin diagnostic builds use this so
/// every capture self-documents its pose in the stats overlay; shipping
/// builds fold the pin away and never call it.
#[allow(dead_code)]
pub fn debug_force(bit: u8) {
    unsafe { DEBUG_FLAGS |= bit };
}
