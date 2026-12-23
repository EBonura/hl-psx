//! A map's progress in a kilobyte or two: which monsters are dead and where
//! they and the living ones stand, every door, button, trigger, counter,
//! charger, monster maker, breakable, pushable, train and scripted sequence,
//! the player's train and the rider on it, the delayed events still pending,
//! the removed sprites, the sprites and brushes an env_render changed and the
//! light switches.
//!
//! Two uses, one format, one pool. A save point (a manual save, or the
//! player's first touch of a trigger_autosave) keeps the capture with the
//! player's checkpoint; dying reloads the latest one, as retail reloads its
//! most recent save. A departure (leaving by trigger_changelevel) files the
//! left map's capture, so that walking back into any visited map finds it as
//! it was left (retail saves each level when it is left and keeps every one in
//! the save). Both live in `STORE`, and a card save carries the whole of it,
//! so a loaded game finds every visited map as the save left it.
//!
//! Either way the map is re-spawned exactly as a level entry does and the
//! capture is laid over it; what it does not name (the schedule a monster was
//! running, a boss's pattern) starts over, and a scripted sequence caught in
//! the middle plays again from its start on the same actor, as GoldSrc's does.
//!
//! A capture names records by position, so it carries the identity of the
//! map it was taken on (the cook's digest of the logic, entity and prop
//! lists, `hl_format::snapshot`). One taken on another cook of the map is not
//! laid over it: the map starts fresh and the rest of the save still loads.
//! The cook also bounds every map's capture (`snapshot::capture_bound`) and
//! refuses a map whose worst case passes `CAPACITY`, so a capture always fits.
//!
//! Deadlines are absolute simulation ticks, so a restored map resumes the tick
//! count its capture was taken at.

use crate::*;
use hl_format::snapshot as layout;
use trigger_rules::{saved_breakable_id, DeadGlobals, SavedDeaths};

/// The most a capture of any cooked map can take (the cook checks it).
pub const CAPACITY: usize = layout::CAPACITY;

/// Bytes kept for captures: the departure captures of visited maps, oldest
/// dropped first when it is full, and the most recent save point.
/// Each entry costs its capture plus a six-byte header (key, tick, length).
pub const STORE_BYTES: usize = 16 * 1024;
const STORE_HEADER: usize = 6;
/// A save point's key is its map with this bit; a departure's is the map.
const SAVE_KEY: u16 = 0x8000;
const NO_KEY: u16 = u16::MAX;
const _: () = assert!(STORE_HEADER + CAPACITY <= STORE_BYTES / 2);

// The capture's fixed sections are sized by the runtime's own tables.
const _: () = assert!(layout::DEAD_SLOTS == SavedDeaths::EMPTY.ids.len());
const _: () = assert!(layout::EVENT_SLOTS == MAX_LOGIC_EVENTS);
const _: () = assert!(layout::SPRITE_WORDS == SPRITE_STATE_WORDS);
const _: () = assert!(layout::RENDER_SLOTS == sprite::RENDER_SET_CAP);
const _: () = assert!(layout::TRAIN_SLOTS == MAX_TRAINS);
const _: () = assert!(layout::PROP_SLOTS == CARRY_MAILBOX_FIRST);
const _: () = assert!(layout::TRAM_BYTES == TRAM_HALVES * 2);

// Share the byte walker with the host regression suite.
include!("mapsnap_port.rs");

const _: () =
    assert!(LOGIC_STATE_BOTTOM == 0 && LOGIC_STATE_TOP == 2 && LOGIC_STATE_REMOVED == 255);

const OCC_STATE: u8 = PROP_SCI_FOLLOWING
    | PROP_SCI_PROVOKED
    | PROP_SCI_PREDISASTER
    | PROP_SCRIPT_NOINTERRUPT
    | PROP_SCI_HELLO_SAID;

/// Per-monster extra byte (flags bit 7): what follows it, and above these bits
/// what a corpse looks like (`corpse_look`).
const EXT_MAKER: u8 = 1;
const EXT_POS: u8 = 2;
const EXT_HEAL: u8 = 4;

/// A monster closer than this to where the map placed it (sideways, in map
/// units) counts as not moved, and its position is not written.
const MOVED: i32 = 2;

/// Bytes a train takes in a capture: segment, state, wait, distance, offset.
const TRAIN_BYTES: usize = layout::TRAIN_BYTES;

/// The player's train as the last simulation tick left it (`play` writes it
/// with the checkpoint), and, after a restore, as the capture had it. Its
/// halfwords are the capture's train section, followed by the turn
/// controller (`TRAM_DYNAMICS_CARRY`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TramSave {
    /// The approach leg a carried train drives before the chain starts.
    pub pre_total: i32,
    pub pre_left: i32,
    pub seg: u16,
    pub seg_dist: i16,
    pub speed: i16,
    pub remainder: i16,
    pub pre_from: [i16; 3],
    /// The rider's seat in the car's frame.
    pub rider: [i16; 3],
    /// `TRAM_*` bits, and the drive axis last read in the high byte.
    pub flags: u16,
}
pub const TRAM_PRESENT: u16 = 1;
pub const TRAM_ACTIVE: u16 = 2;
pub const TRAM_ATTACHED: u16 = 4;
pub const TRAM_CONTROLLING: u16 = 8;
pub const TRAM_WALKED_OFF: u16 = 16;
pub const TRAM_LEFT_STOPPED: u16 = 32;
/// Set by a restore, taken by the map start: the train comes from the capture.
pub const TRAM_RESTORED: u16 = 64;
const TRAM_SAVE_HALVES: usize = 15;
const TRAM_HALVES: usize = TRAM_SAVE_HALVES + 8;
const _: () = assert!(core::mem::size_of::<TramSave>() >= TRAM_SAVE_HALVES * 2);
const _: () = assert!(core::mem::size_of::<TramDynamicsCarry>() == 16);
pub static mut TRAM: TramSave = TramSave {
    pre_total: 0,
    pre_left: 0,
    seg: 0,
    seg_dist: 0,
    speed: 0,
    remainder: 0,
    pre_from: [0; 3],
    rider: [0; 3],
    flags: 0,
};

/// Captures, oldest first: key u16, tick u16, length u16, bytes.
static mut STORE: [u8; STORE_BYTES] = [0; STORE_BYTES];
static mut STORE_LEN: usize = 0;
/// The checkpoint of the save point in the store.
static mut CHECKPOINT: save::Checkpoint = save::Checkpoint::EMPTY;
/// Lungs at the latest checkpoint or, without one, at room entry. A failed
/// life must never credit its drowning damage to the player on retry.
static mut RETRY_BREATH: player_rules::Breath = player_rules::Breath::new();
/// Exact key for the next start (walking back and dying can target the same
/// map but require different captures), or `NO_KEY`.
static mut ARMED: u16 = NO_KEY;
/// Where the monsters, the trains and the player's train sections start in
/// the capture being restored, found by `apply_world`.
static mut PROPS_AT: u16 = 0;
static mut TRAINS_AT: u16 = 0;
static mut TRAM_AT: u16 = 0;
/// The format of the capture `apply_world` laid (0: none, or a stale one).
static mut FORMAT: u8 = 0;
/// The running map's dimensions and tick, refreshed every simulation tick so a
/// capture can run from the pause menu, which has no map in hand.
static mut DIMS: (u16, u16, u16) = (0, 0, 0);
/// The running map's identity (`Map::snapshot_id`), set when it starts.
static mut MAP_ID: u16 = hl_format::snapshot::ID_NONE;
/// Where the running map placed its props, set when it starts.
static mut PLACED: map::PropTable = map::PropTable::EMPTY;

#[inline(always)]
#[optimize(size)]
pub unsafe fn note_dims(nlogic: usize, nents: usize, tick: u16) {
    DIMS = (nlogic as u16, nents as u16, tick);
}

#[inline(always)]
#[optimize(size)]
unsafe fn store() -> &'static mut [u8; STORE_BYTES] {
    &mut *core::ptr::addr_of_mut!(STORE)
}

#[inline(always)]
fn rd16(b: &[u8], at: usize) -> u16 {
    u16::from(b[at]) | (u16::from(b[at + 1]) << 8)
}

#[inline(always)]
fn wr16(b: &mut [u8], at: usize, v: u16) {
    b[at] = v as u8;
    b[at + 1] = (v >> 8) as u8;
}

/// Where the entry keyed `key` starts in the store.
#[optimize(size)]
unsafe fn store_find(key: u16) -> Option<usize> {
    let st = store();
    let mut at = 0;
    while at + STORE_HEADER <= STORE_LEN {
        if rd16(st, at) == key {
            return Some(at);
        }
        at += STORE_HEADER + rd16(st, at + 4) as usize;
    }
    None
}

#[optimize(size)]
unsafe fn store_drop(at: usize) {
    let st = store();
    let n = STORE_HEADER + rd16(st, at + 4) as usize;
    // `copy_within(at + n..STORE_LEN, at)` with its own bound check, less the
    // generic range helper.
    assert!(at + n <= STORE_LEN && STORE_LEN <= st.len());
    core::ptr::copy(
        st.as_ptr().add(at + n),
        st.as_mut_ptr().add(at),
        STORE_LEN - at - n,
    );
    STORE_LEN -= n;
}

/// Drop a departure. If it was part of the history preceding the save,
/// the checkpoint can no longer restore that world, so retire it too.
#[optimize(size)]
unsafe fn store_forget(key: u16) {
    if let Some(at) = store_find(key) {
        if let Some(save) = save_entry() {
            if at < save {
                store_drop(save);
            }
        }
        store_drop(at);
    }
}

/// The save point in the store, whichever map it is for.
#[optimize(size)]
unsafe fn save_entry() -> Option<usize> {
    let st = store();
    let mut at = 0;
    while at + STORE_HEADER <= STORE_LEN {
        if rd16(st, at) & SAVE_KEY != 0 {
            return Some(at);
        }
        at += STORE_HEADER + rd16(st, at + 4) as usize;
    }
    None
}

/// Bytes the store holds (captures and headers), for the probe build.
#[cfg(feature = "interaction-probe")]
pub unsafe fn store_len() -> usize {
    STORE_LEN
}

/// One owner for breakage and scripted removal, including breakable pushables.
static mut DEAD: DeadGlobals<32> = DeadGlobals::new();

#[inline(always)]
unsafe fn deaths() -> &'static mut DeadGlobals<32> {
    &mut *core::ptr::addr_of_mut!(DEAD)
}

/// What a map entry started with, so a death that restarts the map from its
/// entry also takes the globals back to that moment.
struct Entry {
    dead: SavedDeaths,
    hash: [u16; 32],
    on: [bool; 32],
    count: usize,
}
static mut ENTRY: Entry = Entry {
    dead: SavedDeaths::EMPTY,
    hash: [0; 32],
    on: [false; 32],
    count: 0,
};

/// Both breakage and killtarget remove the same global identity. The hash
/// in wait_ticks avoids searching every logic record on each broken brush.
#[optimize(size)]
pub unsafe fn on_break(hash: u16) {
    let id = saved_breakable_id(hash);
    if deaths().kill(id) {
        #[cfg(feature = "interaction-probe")]
        reference_trace::probe(SIM_NOW as u32, "global_dead", "", id as i32);
    }
}

/// Apply the selected timeline after the saved world and carried brushes.
/// Looking up the ID on the brush itself also covers breakable pushables.
#[optimize(size)]
#[link_section = ".text.overlay.load.remove_dead"]
pub unsafe fn remove_dead(m: &Map, nlogic: usize, nents: usize) {
    let mut li = 0;
    while li < nlogic {
        if LOGIC_KIND[li] == map::LOGIC_FUNC_BREAKABLE {
            let rec = m.logic(li);
            let id = saved_breakable_id(rec.wait_ticks as u16);
            if deaths().contains(id) {
                LOGIC_BREAK_HP[li] = 0;
                logic_remove_entity(li, rec, nents);
                #[cfg(feature = "interaction-probe")]
                reference_trace::probe(0, "global_removed", "", id as i32);
            }
        }
        li += 1;
    }
}

/// A map starts: remember the globals it started with.
#[optimize(size)]
#[inline(never)]
#[link_section = ".text.overlay.load.snap_note_entry"]
pub unsafe fn note_entry() {
    if save_entry().is_none() {
        RETRY_BREATH = BREATH;
    }
    ENTRY.dead = deaths().note_entry();
    ENTRY.hash = GLOBAL_HASH;
    ENTRY.on = GLOBAL_ON;
    ENTRY.count = GLOBAL_COUNT;
}

/// Restarting a map from its entry: its globals come back too.
#[optimize(size)]
pub unsafe fn rollback_to_entry() {
    deaths().rollback_to_entry(ENTRY.dead);
    GLOBAL_HASH = ENTRY.hash;
    GLOBAL_ON = ENTRY.on;
    GLOBAL_COUNT = ENTRY.count;
}

use layout::{class, COUNTED, HP, SKIP};

/// Whether a brush's phase is a plain 0..4096 slide the capture can hold.
#[inline(always)]
#[optimize(size)]
unsafe fn phase_kept(ei: usize) -> bool {
    if ENT_CACHE[ei].kind == ENT_KIND_PUSHABLE {
        return false;
    }
    let li = ENT_BRUSH_LOGIC[ei] as usize;
    li < MAX_LOGIC
        && matches!(
            LOGIC_KIND[li],
            map::LOGIC_FUNC_DOOR | map::LOGIC_FUNC_BUTTON
        )
}

/// The world: logic states (zeros run-length coded, most records sit at their
/// starting state), counters, brushes, sprites, lights, broken globals, the
/// events still pending (their deadlines are absolute ticks), the waits of
/// scripted_sentences (ticks left from `tick`, the capture's clock) and the trains.
/// `dead` says whether to take the broken globals back (a save point) or keep
/// the live ones (walking back into a map).
// As for walk_props, specialize capture and restoration to keep only
// the direction that runs during play resident.
#[inline(always)]
#[optimize(size)]
unsafe fn walk_world<const READ: bool>(
    p: &mut Port,
    nlogic: usize,
    nents: usize,
    dead: bool,
    tick: u16,
) {
    let mut ver = VERSION;
    p.b(&mut ver);
    if READ {
        if ver < VERSION_8 || ver > VERSION {
            p.over = true;
            return;
        }
        p.ver = ver;
    }
    // The map this was taken on. The broken globals are game-wide (keyed by
    // global name, not by position) and are kept even when the map is not.
    let mut id = MAP_ID;
    p.w(&mut id);
    let mut n = deaths().saved.count;
    if READ {
        // The branch below must consume a register, never a delay-slot stack load.
        n = read_actor_byte(p);
    } else {
        p.b(&mut n);
    }
    if READ && dead {
        deaths().restore(SavedDeaths::EMPTY);
        deaths().saved.count = n.min(layout::DEAD_SLOTS as u8);
    }
    let mut d = 0;
    while d < (n as usize).min(layout::DEAD_SLOTS) {
        let mut gid = deaths().saved.ids[d];
        p.w(&mut gid);
        if READ && dead {
            deaths().saved.ids[d] = gid;
        }
        d += 1;
    }
    if READ && !hl_format::snapshot::applies(id, MAP_ID) {
        // Taken on another cook of this map: its positions name other
        // records. The map keeps its fresh start; the player's checkpoint,
        // arsenal and globals come from the save as usual.
        #[cfg(feature = "interaction-probe")]
        reference_trace::probe(0, "restore_stale", "", id as i32);
        p.over = true;
        return;
    }
    let mut run = 0u8;
    let mut li = 0;
    while li < nlogic {
        if class(LOGIC_KIND[li], p.v8()) & SKIP == 0 {
            let mut state = LOGIC_STATE[li];
            let hurt = LOGIC_KIND[li] == map::LOGIC_TRIGGER_HURT;
            if READ {
                if run == 0 {
                    let mut b = 0;
                    p.b(&mut b);
                    if b & 0x80 != 0 && b != LOGIC_STATE_REMOVED {
                        run = b & 0x7f;
                    } else {
                        state = b;
                    }
                }
                if run != 0 {
                    state = 0;
                    run -= 1;
                }
                if hurt && p.ver > VERSION_17 && state != LOGIC_STATE_REMOVED {
                    (state, LOGIC_TARGET[li], LOGIC_NEXT[li]) =
                        hurt_fields(state, tick, LOGIC_TARGET[li]);
                }
                LOGIC_STATE[li] = state;
            } else {
                if hurt && state != LOGIC_STATE_REMOVED {
                    state = hurt_byte(state, LOGIC_TARGET[li], tick, LOGIC_NEXT[li]);
                }
                if state == 0 && run < 126 {
                    run += 1;
                } else {
                    if run != 0 {
                        let mut b = 0x80 | run;
                        p.b(&mut b);
                    }
                    run = (state == 0) as u8;
                    if state != 0 {
                        p.b(&mut state);
                    }
                }
            }
        }
        li += 1;
    }
    if !READ && run != 0 {
        let mut b = 0x80 | run;
        p.b(&mut b);
    }
    li = 0;
    while li < nlogic {
        let c = class(LOGIC_KIND[li], p.v8());
        if LOGIC_KIND[li] == map::LOGIC_MULTISOURCE {
            p.multisource(
                core::ptr::addr_of_mut!(LOGIC_COUNTER[li]).cast(),
                core::ptr::addr_of_mut!(LOGIC_NEXT[li]),
                LOGIC_STATE[li] == LOGIC_STATE_TOP,
            );
        } else if c & COUNTED != 0 {
            p.w(core::ptr::addr_of_mut!(LOGIC_COUNTER[li]).cast());
            if c & HP != 0 {
                p.w(core::ptr::addr_of_mut!(LOGIC_BREAK_HP[li]));
            }
        } else if LOGIC_KIND[li] == map::LOGIC_ENV_BEVERAGE {
            p.beverage_stock(core::ptr::addr_of_mut!(LOGIC_COUNTER[li]).cast());
        } else if layout::has_return_clock(LOGIC_KIND[li]) {
            // Moving buttons and ordinary doors wait at TOP. Stationary
            // buttons, reversed doors, repeatable triggers and a scripted
            // sequence waiting to find its actor all use WAITING.
            p.return_deadline(
                matches!(LOGIC_STATE[li], LOGIC_STATE_TOP | LOGIC_STATE_WAITING),
                core::ptr::addr_of_mut!(LOGIC_NEXT[li]),
            );
        } else if LOGIC_KIND[li] == map::LOGIC_SENTENCE {
            p.sentence_wait(
                LOGIC_STATE[li] == LOGIC_STATE_WAITING,
                tick,
                core::ptr::addr_of_mut!(LOGIC_COUNTER[li]).cast(),
                core::ptr::addr_of_mut!(LOGIC_NEXT[li]),
            );
        }
        li += 1;
    }
    let mut ei = 0;
    while ei < nents {
        let mut bits = 0u8;
        if !READ {
            let mut k = 0;
            while k < 8 && ei + k < nents {
                bits |= ((ENT_ACTIVE[ei + k] != 0) as u8) << k;
                k += 1;
            }
        }
        p.b(&mut bits);
        if READ {
            let mut k = 0;
            while k < 8 && ei + k < nents {
                ent_set_active(ei + k, (bits >> k) & 1);
                k += 1;
            }
        }
        ei += 8;
    }
    ei = 0;
    while ei < nents {
        if phase_kept(ei) {
            let mut v = ENT_PHASE[ei] as u16;
            p.w(&mut v);
            if READ {
                ENT_PHASE[ei] = v as i16 as i32;
                ENT_RENDER_PHASE[ei] = ENT_PHASE[ei];
                ent_prev_off_store(ei, ent_draw_offset(ei));
            }
        }
        ei += 1;
    }
    // Pushables: one byte for a crate still where the map put it (a settled one sits
    // a few units off, so within 8 counts), else the marker and its offset
    // from there, as the changelevel carry keeps a func_pushable.
    ei = 0;
    while ei < nents {
        if ENT_CACHE[ei].kind == ENT_KIND_PUSHABLE {
            let mut o = ENT_CACHE[ei].origin;
            let mut moved = if !READ && o[0].abs().max(o[1].abs()).max(o[2].abs()) > 8 {
                0xFF
            } else {
                0
            };
            p.b(&mut moved);
            if moved != 0 {
                p.pos(&mut o);
                if READ {
                    ENT_CACHE[ei].origin = o;
                    ENT_PHASE[ei] = pushable::pack(0, 0, 0, pushable::SUPPORT_NONE, true);
                    ENT_RENDER_PHASE[ei] = ENT_PHASE[ei];
                    ent_prev_off_store(ei, o);
                }
            }
        }
        ei += 1;
    }
    let sprites: *mut u16 = core::ptr::addr_of_mut!(SPRITE_REMOVED).cast();
    let mut k = 0;
    while k < SPRITE_STATE_WORDS * 2 {
        p.w(sprites.add(k));
        k += 1;
    }
    let lights: *mut u16 = core::ptr::addr_of_mut!(LIGHTSTYLE_ACTIVE_MASK).cast();
    p.w(lights);
    p.w(lights.add(1));
    let mut n = 0u8;
    let mut e = 0;
    if READ {
        // The events queued when the map started (its autos) must not fire
        // again: the queue is exactly what was pending at the capture.
        // `refire_autos` then queues the autos retail runs on every load.
        while e < MAX_LOGIC_EVENTS {
            LOGIC_EVENTS[e] = EMPTY_LOGIC_EVENT;
            e += 1;
        }
    } else {
        while e < MAX_LOGIC_EVENTS {
            n += logic_state::event_active(LOGIC_EVENTS[e].meta) as u8;
            e += 1;
        }
    }
    p.b(&mut n);
    e = 0;
    let mut slot = 0;
    while slot < (n as usize).min(MAX_LOGIC_EVENTS) {
        if !READ {
            while !logic_state::event_active(LOGIC_EVENTS[e].meta) {
                e += 1;
            }
        }
        let ev = &mut LOGIC_EVENTS[if READ { slot } else { e }];
        let ev = ev as *mut LogicEvent;
        p.w(core::ptr::addr_of_mut!((*ev).at));
        p.w(core::ptr::addr_of_mut!((*ev).target));
        p.w(core::ptr::addr_of_mut!((*ev).killtarget));
        p.w(core::ptr::addr_of_mut!((*ev).meta));
        e += 1;
        slot += 1;
    }
    if !p.v8() {
        walk_sprite_render(p);
        // The trains are laid over after the map starts them
        // (`apply_trains`), the player's train when the map sets it up
        // (`apply_tram`); reading here only steps past them.
        if READ {
            TRAINS_AT = p.at as u16;
            skip_section(p, TRAIN_BYTES);
            TRAM_AT = p.at as u16;
            if p.ver != VERSION_9 {
                skip_section(p, layout::TRAM_BYTES);
            }
        } else {
            walk_trains(p);
            walk_tram(p);
        }
    }
    if READ {
        PROPS_AT = p.at as u16;
        (*core::ptr::addr_of_mut!(PVS_LIVE_DIRTY_BITS)).fill(u32::MAX);
        (*core::ptr::addr_of_mut!(PVS_LIVE_ENT_BITS)).fill(0);
    }
}

/// The sprites an env_render changed (`sprite::render_set`): how many, then
/// the sprite and its draw word for each.
#[optimize(size)]
unsafe fn walk_sprite_render(p: &mut Port) {
    let set = sprite::render_set();
    let mut n = set.len as u8;
    p.b(&mut n);
    let n = (n as usize).min(sprite::RENDER_SET_CAP);
    let mut i = 0;
    while i < n {
        let r = &mut set.rows[i];
        p.w(&mut r.sprite);
        let words: *mut u16 = core::ptr::addr_of_mut!(r.word).cast();
        p.w(words);
        p.w(words.add(1));
        i += 1;
    }
    if p.read {
        set.len = n;
    }
}

/// Step a reader past a section of a count byte and that many records.
#[optimize(size)]
unsafe fn skip_section(p: &mut Port, record: usize) {
    let mut n = 0u8;
    p.b(&mut n);
    p.at += n as usize * record;
    if p.at > p.cap {
        p.over = true;
    }
}

/// The player's train, when the map has one: its path state and rider
/// (`TRAM`), then its turn controller (`TRAM_DYNAMICS_CARRY`), as halfwords.
#[optimize(size)]
unsafe fn walk_tram(p: &mut Port) {
    let mut n = (TRAM.flags & TRAM_PRESENT != 0) as u8;
    p.b(&mut n);
    if n == 0 {
        return;
    }
    let tram: *mut u16 = core::ptr::addr_of_mut!(TRAM).cast();
    let dynamics: *mut u16 = core::ptr::addr_of_mut!(TRAM_DYNAMICS_CARRY).cast();
    let mut k = 0;
    while k < TRAM_HALVES {
        p.w(if k < TRAM_SAVE_HALVES {
            tram.add(k)
        } else {
            dynamics.add(k - TRAM_SAVE_HALVES)
        });
        k += 1;
    }
}

/// Every train: the corner it is heading from, its state bits, its wait or
/// speed, how far along it is and the offset its brush is drawn at.
#[optimize(size)]
unsafe fn walk_trains(p: &mut Port) {
    let mut n = TRAIN_COUNT.min(MAX_TRAINS) as u8;
    p.b(&mut n);
    if p.read && n as usize != TRAIN_COUNT {
        p.over = true;
        return;
    }
    let mut t = 0;
    while t < n as usize {
        p.b(core::ptr::addr_of_mut!(TRAIN_SEG[t]));
        p.b(core::ptr::addr_of_mut!(TRAIN_STATE[t]));
        p.w(core::ptr::addr_of_mut!(TRAIN_WAIT[t]));
        p.w(core::ptr::addr_of_mut!(TRAIN_DIST[t]).cast());
        let off: *mut u16 = core::ptr::addr_of_mut!(TRAIN_OFF[t]).cast();
        p.w(off);
        p.w(off.add(1));
        p.w(off.add(2));
        t += 1;
    }
}

/// Whether actor `pi`'s position belongs in a capture: a monster or talker
/// that has died, or walked away from where the map placed it.
#[inline(always)]
#[optimize(size)]
unsafe fn position_kept(pi: usize) -> bool {
    if !matches!(
        model_def(PROP_KIND[pi]).ai,
        AI_FLEE | AI_ALLY | AI_MELEE | AI_RANGED
    ) {
        return false;
    }
    if PROP_HEALTH[pi] == 0 || pi >= PLACED.n {
        return true;
    }
    let placed = PLACED;
    let at = placed.origin(pi);
    (PROP_POS[pi][0] - at[0]).abs() > MOVED || (PROP_POS[pi][2] - at[2]).abs() > MOVED
}

/// Return scalar reads in v0. An address-taken count or health byte here
/// lets LLVM schedule its reload in the preceding branch delay slot.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_actor_byte"]
unsafe fn read_actor_byte(p: &mut Port) -> u8 {
    let mut v = 0;
    p.b(&mut v);
    v
}

/// The monsters: who is alive, dead or gone, their health, the flags a
/// talker carries and, for one that has died or moved, where it stands.
// Specialize the two directions so only capture is resident. Restoration
// runs from the room-load overlay with apply_world.
#[inline(always)]
#[optimize(size)]
unsafe fn walk_props<const READ: bool>(p: &mut Port, m: Option<&Map>, tick: u16) {
    // Only what the map placed: an actor that came in with the player is the
    // transition's, laid in again by it.
    let nprops = PROP_COUNT.min(CARRY_MAILBOX_FIRST).min(PLACED.n);
    let mut count = nprops as u8;
    if READ {
        count = read_actor_byte(p);
    } else {
        p.b(&mut count);
    }
    if READ && p.ver >= VERSION_17 && count as usize != nprops {
        p.over = true;
        return;
    }
    let mut pi = 0;
    while pi < count as usize {
        let live = pi < nprops;
        let row = pi.min(LIVE_PROPS - 1);
        // bit 0 active, bit 1 alive, bits 2-6 the talker flags, bit 7 more
        // follows (format 8: the monstermaker bytes; 9: a byte saying what).
        let mut flags = 0u8;
        let mut ext = 0u8;
        let mut heal = 0;
        let mut talk = 0;
        // The ext byte and what it announces follow an active prop only.
        if !READ && PROP_ACTIVE[pi] != 0 {
            if PROP_DORMANT[pi] | PROP_MAKER[pi] != 0 {
                ext |= EXT_MAKER;
            }
            // A lift can be vertical only. The ordinary moved check is horizontal.
            if position_kept(pi)
                || (PROP_STATE[pi] == barnacle::HELD && prop_is_human(PROP_KIND[pi]))
            {
                ext |= EXT_POS;
            }
            if PROP_HEALTH[pi] != 0 && prop_is_human(PROP_KIND[pi]) {
                heal = sched::saved_remarks(pi, tick);
                if heal != 0 {
                    ext |= EXT_HEAL;
                }
                talk = sched::saved_talk(pi, tick, &mut ext);
                if talk != 0 {
                    ext |= EXT_TALK;
                }
            }
            if PROP_HEALTH[pi] == 0 {
                let variant = PROP_POSE_VARIANT[pi];
                ext |= corpse_bits(if PROP_FADING[pi] != 0 {
                    CORPSE_FADING
                } else if variant & pose_variants::DEATH != 0 {
                    variant & pose_variants::SLOT
                } else {
                    0
                });
            }
        }
        if !READ {
            flags = (PROP_ACTIVE[pi] != 0) as u8
                | ((PROP_HEALTH[pi] != 0) as u8) << 1
                | (PROP_OCC_VIS[pi] & OCC_STATE)
                | ((ext != 0) as u8) << 7;
        }
        p.b(&mut flags);
        if flags & 0x81 == 0x81 {
            if p.v8() {
                ext = EXT_MAKER;
            } else {
                p.b(&mut ext);
            }
        } else if READ {
            ext = 0;
        }
        let mut dormant = PROP_DORMANT[row];
        let mut maker = PROP_MAKER[row];
        if ext & EXT_MAKER != 0 {
            p.b(&mut dormant);
            p.b(&mut maker);
        } else if READ {
            dormant = 0;
            maker = 0;
        }
        let mut health = if READ { 0 } else { PROP_HEALTH[pi] };
        if flags & 2 != 0 {
            if READ {
                health = read_actor_byte(p);
            } else {
                p.b(&mut health);
            }
        }
        let mut pos = PROP_POS[row];
        let mut yaw = prop_yaw_value(PROP_YAW[row]);
        // Format 8 kept a following talker's position and whole yaw.
        let placed = if p.v8() {
            let follower = flags & 3 == 3 && flags & PROP_SCI_FOLLOWING != 0;
            if follower {
                p.pos(&mut pos);
                p.w(&mut yaw);
            }
            follower
        } else if ext & EXT_POS != 0 {
            p.pos(&mut pos);
            let mut y = (yaw >> 4) as u8;
            p.b(&mut y);
            yaw = u16::from(y) << 4;
            true
        } else {
            false
        };
        p.heal_wait(ext & EXT_HEAL != 0, &mut heal);
        p.talk_wait(flags, ext, &mut talk);
        if p.over {
            return;
        }
        if READ && live {
            if health != 0 && prop_is_human(PROP_KIND[pi]) {
                sched::restore_talk(pi, tick, talk, ext);
                sched::restore_remarks(pi, tick, heal);
            }
            PROP_OCC_VIS[pi] = (PROP_OCC_VIS[pi] & !OCC_STATE) | (flags & OCC_STATE);
            if flags & 1 == 0 {
                // Picked up, carried away, or still waiting in a maker's stock.
                PROP_ACTIVE[pi] = 0;
            } else {
                PROP_ACTIVE[pi] = 1;
                PROP_DORMANT[pi] = dormant;
                PROP_MAKER[pi] = maker;
                PROP_HEALTH[pi] = health;
                if flags & 2 == 0 {
                    PROP_STATE[pi] = PROP_STATE_DEAD;
                    PROP_DEATH_START[pi] = tick.wrapping_sub(300);
                    // The pose it fell in; a body that was fading is gone.
                    match if p.ver > VERSION_12 {
                        corpse_look(ext)
                    } else {
                        0
                    } {
                        0 => {}
                        CORPSE_FADING => PROP_FADING[pi] = 1,
                        slot => PROP_POSE_VARIANT[pi] = slot | pose_variants::DEATH,
                    }
                }
                if placed {
                    PROP_POS[pi] = pos;
                    PROP_YAW[pi] = prop_with_yaw(PROP_YAW[pi], yaw);
                    let leaf = m.map_or(0, |m| camera_leaf(m, pos));
                    if leaf > 0 && leaf <= i16::MAX as i32 {
                        PROP_LEAF[pi] = leaf as i16;
                    }
                    seed_prop_render_transform(pi);
                    PROP_OCC_VIS[pi] |= PROP_OCC_DIRTY;
                    prop_nav_cache_invalidate(pi);
                }
            }
        }
        pi += 1;
    }
}

/// Mark (or, with `on` false, unmark) every scripted sequence that owns an
/// actor with which one it is (`script_mark`).
#[optimize(size)]
unsafe fn mark_script_actors(on: bool) {
    let n = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
    let mut pi = 0;
    while pi < n {
        if PROP_ACTIVE[pi] != 0 && PROP_SCRIPT_LI[pi] != u16::MAX {
            let li = prop_script_li(pi);
            if li < MAX_LOGIC && LOGIC_KIND[li] == map::LOGIC_SCRIPTED {
                let primed = scientist_logic::script_is_primed(PROP_SCRIPT_MODE[pi]);
                let mark = script_mark(pi, primed, PLACED.n);
                let (from, to) = if on {
                    (LOGIC_STATE_BOTTOM, mark)
                } else {
                    (mark, LOGIC_STATE_BOTTOM)
                };
                if LOGIC_STATE[li] == from {
                    LOGIC_STATE[li] = to;
                }
            }
        }
        pi += 1;
    }
}

/// Walk the running map into `p`: its world, then its monsters.
#[inline(never)]
#[optimize(size)]
unsafe fn walk_capture(p: &mut Port, save: bool) {
    let (nlogic, nents, tick) = DIMS;
    mark_script_actors(true);
    walk_world::<false>(p, nlogic as usize, nents as usize, false, tick);
    mark_script_actors(false);
    walk_props::<false>(p, None, tick);
    if save {
        p.write_shots(&*core::ptr::addr_of!(PROJECTILES));
        p.lungs(&mut *core::ptr::addr_of_mut!(BREATH));
    }
    write_holds(p, save);
}

/// Capture the running map into the store under `key`, replacing that key's
/// entry and making room by dropping the oldest. The capture is measured
/// first: one that would not fit leaves the store as it was and returns
/// false (the cook's bound says it cannot happen).
#[inline(never)]
#[optimize(size)]
unsafe fn capture(key: u16) -> bool {
    let mut measure = Port::new(core::ptr::null_mut(), usize::MAX, 0, false);
    walk_capture(&mut measure, key & SAVE_KEY != 0);
    let n = measure.at;
    #[cfg(feature = "interaction-probe")]
    reference_trace::probe(DIMS.2 as u32, "capture", "", n as i32);
    if measure.over || n > CAPACITY {
        return false;
    }
    if key & SAVE_KEY == 0 {
        store_forget(key);
    }
    if key & SAVE_KEY != 0 || STORE_LEN + STORE_HEADER + n > STORE_BYTES {
        // A new checkpoint supersedes the old one. A departure that
        // cannot fit retires the checkpoint before evicting any of the
        // history it would need to roll back to.
        while let Some(at) = save_entry() {
            store_drop(at);
        }
    }
    while STORE_LEN + STORE_HEADER + n > STORE_BYTES {
        store_drop(0);
    }
    let st = store();
    let at = STORE_LEN;
    wr16(st, at, key);
    wr16(st, at + 2, DIMS.2);
    wr16(st, at + 4, n as u16);
    let mut p = Port::new(st.as_mut_ptr().add(at + STORE_HEADER), n, 0, false);
    walk_capture(&mut p, key & SAVE_KEY != 0);
    STORE_LEN += STORE_HEADER + n;
    true
}

/// Capture the map as it stands and keep it, with the player's checkpoint, as
/// the latest save point (a manual save or a trigger_autosave). False, with
/// the previous save point kept, when it cannot be taken.
#[optimize(size)]
pub unsafe fn keep_now(cp: &save::Checkpoint) -> bool {
    let ok = capture(cp.room_id | SAVE_KEY);
    if ok {
        CHECKPOINT = *cp;
        RETRY_BREATH = BREATH;
    }
    ok
}

/// A manual save is taken between simulation steps. The previous step's
/// think has run already. Leave the in-step clock alone for SaveTouch and
/// changelevel, and make repeated saves from the same pause idempotent.
#[cfg(not(feature = "semantic-input"))]
#[optimize(size)]
pub unsafe fn keep_manual(cp: &save::Checkpoint) -> bool {
    let completed = DIMS.2;
    DIMS.2 = completed.wrapping_add(1);
    let kept = keep_now(cp);
    DIMS.2 = completed;
    kept
}

/// Leaving `room` by changelevel: file the map as it stands for a return.
#[optimize(size)]
pub unsafe fn depart(room: u16) {
    if !capture(room) {
        // Too big to keep: an older capture would bring back a stale map.
        store_forget(room);
    }
    #[cfg(feature = "interaction-probe")]
    reference_trace::probe(0, "store", "", STORE_LEN as i32);
}

/// A new map starts (`id`: its `Map::snapshot_id`). A restore armed for it
/// (a save point to die back to, a card load) stays. Walking back always
/// uses the departure capture even if this map also has a save point.
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_arrive"]
pub unsafe fn arrive(m: &Map, room: u16, id: u16) {
    MAP_ID = id;
    PLACED = m.prop_table();
    if ARMED != room | SAVE_KEY {
        ARMED = if store_find(room).is_some() {
            room
        } else {
            NO_KEY
        };
    }
}

/// The map has started with the capture laid over it.
#[optimize(size)]
pub unsafe fn consume() {
    ARMED = NO_KEY;
}

/// A fresh game or chapter jump: no capture of an earlier session applies.
#[optimize(size)]
pub unsafe fn invalidate() {
    // New games and older cards start with full air. A current save replaces it.
    BREATH = player_rules::Breath::new();
    RETRY_BREATH = BREATH;
    deaths().restore(SavedDeaths::EMPTY);
    STORE_LEN = 0;
    ARMED = NO_KEY;
}

/// Restore the latest checkpoint, even across a changelevel. If no
/// complete checkpoint survives, retry from the current map's entry.
#[optimize(size)]
pub unsafe fn arm_for_death(room: u16) -> Option<save::Checkpoint> {
    BREATH = RETRY_BREATH;
    let key = CHECKPOINT.room_id | SAVE_KEY;
    if let Some(at) = store_find(key) {
        // Discard departures made after this save. Otherwise a later
        // visit could resurrect changes made during the failed life.
        STORE_LEN = at + STORE_HEADER + rd16(store(), at + 4) as usize;
        ARMED = key;
        return Some(CHECKPOINT);
    }
    ARMED = if store_find(room).is_some() {
        room
    } else {
        NO_KEY
    };
    None
}

/// A save was read from the card: hold what it carries for the map start.
/// `bytes` is the card's store (every visited map and the save point), or,
/// for a save written before the card kept the store, the map's capture alone
/// (`legacy_tick` its tick). A store that does not parse is not taken: the
/// game then loads with every map fresh, the saved one included.
#[optimize(size)]
pub unsafe fn arm_from_card(
    room: u16,
    cp: save::Checkpoint,
    bytes: &[u8],
    legacy_tick: Option<u16>,
) {
    // A legacy card without a capture must also forget the current game.
    invalidate();
    let st = store();
    let n = bytes.len();
    if let Some(tick) = legacy_tick {
        if n == 0 || n > CAPACITY {
            return;
        }
        wr16(st, 0, room | SAVE_KEY);
        wr16(st, 2, tick);
        wr16(st, 4, n as u16);
        st[STORE_HEADER..STORE_HEADER + n].copy_from_slice(bytes);
        STORE_LEN = STORE_HEADER + n;
    } else {
        if n > STORE_BYTES {
            return;
        }
        st[..n].copy_from_slice(bytes);
        // Every entry's length must land inside, the last exactly at the end.
        let mut at = 0;
        while at + STORE_HEADER <= n {
            at += STORE_HEADER + rd16(st, at + 4) as usize;
        }
        if at != n {
            return;
        }
        STORE_LEN = n;
    }
    CHECKPOINT = cp;
    if store_find(room | SAVE_KEY).is_some() {
        ARMED = room | SAVE_KEY;
    }
}

/// The capture a pending restore reads: its start, length and tick, and
/// whether it is a save point. Map load only.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.armed_entry"]
unsafe fn armed_entry() -> Option<(usize, usize, u16, bool)> {
    if ARMED == NO_KEY {
        return None;
    }
    let at = store_find(ARMED)?;
    let st = store();
    Some((
        at + STORE_HEADER,
        rd16(st, at + 4) as usize,
        rd16(st, at + 2),
        rd16(st, at) & SAVE_KEY != 0,
    ))
}

/// Start tick of the pending restore for this room. Player data comes from PENDING_RESTORE.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_pending_tick"]
pub unsafe fn pending_tick(room: u16) -> Option<u16> {
    if ARMED == NO_KEY || ARMED & !SAVE_KEY != room {
        return None;
    }
    let at = store_find(ARMED)?;
    Some(rd16(store(), at + 2))
}

/// The store, for a card save: every visited map and the save point just
/// kept.
#[optimize(size)]
pub unsafe fn card_bytes() -> &'static [u8] {
    &store()[..STORE_LEN]
}

/// The length of the save point's capture (0 when there is none).
#[cfg(feature = "interaction-probe")]
pub unsafe fn save_len() -> usize {
    save_entry().map_or(0, |at| rd16(store(), at + 4) as usize)
}

/// The tick of the capture a pending restore reads. Map load only.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_tick"]
pub unsafe fn tick() -> u16 {
    armed_entry().map_or(0, |e| e.2)
}

/// Lay the world of the pending capture over a freshly started map, then
/// its monsters. Runs before the carried doors, trains and pushables are laid
/// over it, so what crossed the transition wins, and before the scripted
/// sequences take their actors, so a dead one is not taken.
// Keep the reader's byte temporaries in a separate frame. Inlining into
// init_room_logic spills them into unsafe MIPS-I branch delay slots.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_apply_world"]
pub unsafe fn apply_world(m: &Map, nlogic: usize, nents: usize) {
    FORMAT = 0;
    let Some((at, len, tick, save)) = armed_entry() else {
        return;
    };
    let buf = store().as_mut_ptr().add(at);
    let mut p = Port::new(buf, len, 0, true);
    walk_world::<true>(&mut p, nlogic, nents, save, tick);
    if p.over {
        ARMED = NO_KEY;
        return;
    }
    // The brushes an env_render showed or hid: its state says it was the last one used.
    for li in 0..nlogic {
        if LOGIC_KIND[li] == map::LOGIC_ENV_RENDER && LOGIC_STATE[li] == LOGIC_STATE_TOP {
            env_render_brushes(m, nents, m.logic(li));
        }
    }
    let ver = p.ver;
    FORMAT = ver;
    let mut p = Port::new(buf, len, PROPS_AT as usize, true);
    p.ver = ver;
    walk_props::<true>(&mut p, Some(m), tick);
    let mut lungs = None;
    if (save && ver > VERSION_19 && !p.read_shots(&mut *core::ptr::addr_of_mut!(PROJECTILES)))
        || (save && ver > VERSION_20 && {
            lungs = p.read_lungs();
            lungs.is_none()
        })
        || !read_holds(&p, save, tick)
    {
        PROJECTILES = [Projectile::ZERO; MAX_PROJECTILES];
        ARMED = NO_KEY;
        return;
    }
    if let Some(b) = lungs {
        BREATH = b;
        RETRY_BREATH = b;
    }
    if ver == VERSION_8 {
        TRAINS_AT = u16::MAX;
    }
    if ver < VERSION_10 {
        TRAM_AT = u16::MAX;
    }
    #[cfg(feature = "interaction-probe")]
    {
        // What came back: dead monsters, then the first logic records off
        // their starting state (index, state).
        let nprops = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
        let mut dead = 0;
        let mut q = 0;
        while q < nprops {
            dead += (PROP_ACTIVE[q] != 0 && PROP_HEALTH[q] == 0) as i32;
            q += 1;
        }
        let mut vals = [dead, -1, 0, -1, 0, -1, 0, -1, 0];
        let mut k = 1;
        let mut l = 0;
        while l < nlogic && k < 9 {
            if LOGIC_STATE[l] != 0 && class(LOGIC_KIND[l], ver == VERSION_8) & SKIP == 0 {
                vals[k] = l as i32;
                vals[k + 1] = LOGIC_STATE[l] as i32;
                k += 2;
            }
            l += 1;
        }
        reference_trace::probe_vals(tick as u32, "restore", &vals);
    }
}

/// A reader over the pending capture from `from`, when it has that section.
/// Map load only.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.armed_port"]
unsafe fn armed_port(from: u16) -> Option<Port> {
    let (at, len, _, _) = armed_entry()?;
    if from as usize >= len {
        return None;
    }
    Some(Port::new(
        store().as_mut_ptr().add(at),
        len,
        from as usize,
        true,
    ))
}

/// Lay the trains of the pending capture over the ones the map just started.
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_apply_trains"]
pub unsafe fn apply_trains(m: &Map) {
    let Some(mut p) = armed_port(TRAINS_AT) else {
        return;
    };
    walk_trains(&mut p);
    if p.over {
        return;
    }
    let mut t = 0;
    while t < TRAIN_COUNT {
        let li = train_logic_index(TRAIN_LI[t]);
        let rec = m.logic(li);
        let ei = rec.brush as usize;
        if ei < MAX_ENTS {
            ent_prev_off_store(ei, ent_draw_offset(ei));
            live_entity_pvs_mark_dirty(ei);
        }
        if TRAIN_STATE[t] & TRAIN_ACTIVE_BIT != 0 && TRAIN_STATE[t] & TRAIN_WAITING_BIT == 0 {
            brush_train_audio_start(li, rec);
        } else {
            brush_train_audio_stop(li, rec);
        }
        t += 1;
    }
}

/// Load the player's train of the pending capture into `TRAM` and the turn
/// controller, marked `TRAM_RESTORED` for the map start to take.
#[optimize(size)]
#[link_section = ".text.overlay.load.snap_apply_tram"]
pub unsafe fn apply_tram() {
    let Some(mut p) = armed_port(TRAM_AT) else {
        return;
    };
    // A capture of a map without one leaves no train to take.
    TRAM.flags = 0;
    walk_tram(&mut p);
    if !p.over && TRAM.flags & TRAM_PRESENT != 0 {
        TRAM.flags |= TRAM_RESTORED;
    }
}

/// What the capture just laid does with scripted sequence `li`.
#[inline(always)]
pub unsafe fn script_resume_of(li: usize) -> ScriptResume {
    script_resume(LOGIC_STATE[li], LOGIC_STATE_WAITING, FORMAT)
}

/// One record per living placed barnacle (v17) or turret (v19) in prop order. An idle
/// barnacle also keeps its tongue growth clock. No owner index is accepted
/// from the card. The longest barnacle row is flags, ext, maker pair, HP
/// and these eleven bytes. AI_IDLE has no EXT_POS, EXT_HEAL or EXT_TALK.
#[inline(never)]
#[optimize(size)]
unsafe fn write_holds(p: &mut Port, save: bool) {
    let count = PROP_COUNT.min(CARRY_MAILBOX_FIRST).min(PLACED.n);
    let mut player_held = false;
    for i in 0..count {
        if PROP_ACTIVE[i] == 0 || PROP_HEALTH[i] == 0 {
            continue;
        }
        let mut v = PROP_AI_TARGET[i];
        let timer = PROP_AI_TIMER[i];
        let (phase, clip, start, born, extra) =
            if matches!(PROP_KIND[i], sentry_wake::KIND..=turret_aim::CLOSING_KIND) {
                // A departed player and carried actors have no stable target slot.
                if v as usize >= count && !(v == PROP_TARGET_PLAYER && save) {
                    v = PROP_TARGET_NONE;
                }
                let [lo, hi] = PROP_DEATH_START[i].to_le_bytes();
                let status = (PROP_MOVE_COOLDOWN[i] << 1) | prop_ai_target_visible(i) as u8;
                (
                    timer,
                    prop_attack_cooldown(i),
                    prop_yaw_value(PROP_YAW[i]),
                    turret_barrel(i).packed(),
                    [
                        lo,
                        hi,
                        status,
                        PROP_STATE[i] | (*turret_frenzy(i) as u8) << 2,
                    ],
                )
            } else if PROP_KIND[i] == PROP_TYPE_BARNACLE {
                let mut phase = match PROP_STATE[i] {
                    PROP_STATE_MOVE if timer <= 1 => timer + 1,
                    PROP_STATE_ATTACK if timer >= 1 && timer <= barnacle::HOLD_TICKS => timer + 2,
                    _ => 0,
                };
                let mut extra = [0u8; 4];
                if phase != 0 && v == PROP_TARGET_PLAYER && save {
                    if player_held {
                        p.over = true;
                        return;
                    }
                    player_held = true;
                    // The grab centers the player and subsequent pulls use at most
                    // a six-unit neck offset. Keep the exact next movement handoff.
                    if let Some(pos) = barnacle::PULL {
                        let dx = pos[0] - PROP_POS[i][0];
                        let dz = pos[2] - PROP_POS[i][2];
                        if dx.abs() > 6 || dz.abs() > 6 || pos[1] as i16 as i32 != pos[1] {
                            p.over = true;
                            return;
                        }
                        let y = (pos[1] as i16).to_le_bytes();
                        extra = [dx as u8, dz as u8, y[0], y[1]];
                    } else {
                        // In-tick checkpoints can follow consumption of the pull.
                        v = PROP_TARGET_NONE;
                    }
                } else if phase != 0 && barnacle::captive(i, v as usize) {
                    // Transition-only slots do not have stable snapshot identities.
                    let k = v as usize;
                    if k >= count || PROP_SCRIPT_MODE[k] != 0 {
                        p.over = true;
                        return;
                    }
                    let start = PROP_ANIM_START[k].to_le_bytes();
                    extra = [
                        PROP_ANIM_CLIP[k],
                        start[0],
                        start[1],
                        (PROP_YAW[k] & 15) as u8,
                    ];
                } else {
                    // Never bring the player back on a departure snapshot, or a
                    // victim that has died or escaped earlier in the same update.
                    phase = 0;
                    v = PROP_TARGET_NONE;
                }
                (
                    phase,
                    PROP_ANIM_CLIP[i],
                    PROP_ANIM_START[i],
                    barnacle::BORN,
                    extra,
                )
            } else {
                continue;
            };
        p.actor_tail(phase, v, clip, start, born, extra);
    }
}

/// Validate the whole tail before publishing either end of a hold.
#[inline(never)]
#[optimize(size)]
#[link_section = ".text.overlay.load.restore_holds"]
unsafe fn read_holds(p: &Port, save: bool, tick: u16) -> bool {
    if p.over || p.ver < VERSION_17 {
        return !p.over;
    }
    let count = PROP_COUNT.min(CARRY_MAILBOX_FIRST).min(PLACED.n);
    let mut claimed = [false; CARRY_MAILBOX_FIRST + 1];
    let mut born = None;
    for apply in [false, true] {
        let mut at = p.at;
        for i in 0..count {
            let gun = p.ver > VERSION_18
                && matches!(PROP_KIND[i], sentry_wake::KIND..=turret_aim::CLOSING_KIND);
            if (!gun && PROP_KIND[i] != PROP_TYPE_BARNACLE)
                || PROP_ACTIVE[i] == 0
                || PROP_HEALTH[i] == 0
            {
                continue;
            }
            if at + ACTOR_TAIL_BYTES > p.cap {
                return false;
            }
            let r = &*p.buf.add(at).cast::<[u8; ACTOR_TAIL_BYTES]>();
            at += ACTOR_TAIL_BYTES;
            if gun {
                let yaw = u16::from_le_bytes([r[3], r[4]]);
                let Some(barrel) = turret_aim::Barrel::restore(u16::from_le_bytes([r[5], r[6]]))
                else {
                    return false;
                };
                let k = r[1] as usize;
                if (k >= count && r[1] != PROP_TARGET_NONE && !(save && r[1] == PROP_TARGET_PLAYER))
                    || k == i
                    || yaw > 4095
                    || r[2] > PROP_ATTACK_COOLDOWN_MASK
                    || r[9]
                        > (if PROP_KIND[i] == sentry_wake::KIND {
                            1
                        } else {
                            199
                        })
                    || (r[10] & 3) > PROP_STATE_ATTACK
                    || (PROP_KIND[i] == sentry_wake::KIND && r[10] > PROP_STATE_ATTACK)
                {
                    return false;
                }
                if apply {
                    let stale = k < count && (PROP_ACTIVE[k] == 0 || PROP_HEALTH[k] == 0);
                    PROP_AI_TARGET[i] = if stale { PROP_TARGET_NONE } else { r[1] };
                    PROP_AI_TIMER[i] = r[0];
                    prop_attack_cooldown_set(i, r[2]);
                    PROP_YAW[i] = prop_with_yaw(PROP_YAW[i], yaw);
                    *turret_barrel(i) = barrel;
                    *turret_frenzy(i) = (r[10] >> 2) as u16;
                    PROP_DEATH_START[i] = u16::from_le_bytes([r[7], r[8]]);
                    PROP_MOVE_COOLDOWN[i] = r[9] >> 1;
                    prop_ai_set_target_visible(
                        i,
                        PROP_AI_TARGET[i] != PROP_TARGET_NONE && r[9] & 1 != 0,
                    );
                    PROP_STATE[i] = r[10] & 3;
                    seed_prop_render_transform(i);
                    PROP_OCC_VIS[i] |= PROP_OCC_DIRTY;
                }
                continue;
            }
            // 0 idle, 1/2 lift cadence, 3..204 attack timer plus two.
            // Target 254 during a hold means a player whose pending pull
            // was consumed before this in-tick checkpoint.
            let phase = r[0];
            let v = r[1] as usize;
            let player = v >= PROP_TARGET_NONE as usize;
            let clock = u16::from_le_bytes([r[5], r[6]]);
            if !apply {
                if born.is_some_and(|b| b != clock) || phase > barnacle::HOLD_TICKS + 2 {
                    return false;
                }
                born = Some(clock);
                if phase == 0 {
                    if r[1] != PROP_TARGET_NONE {
                        return false;
                    }
                    continue;
                }
                if player {
                    if !save
                        || CHECKPOINT.health == 0
                        || !CHECKPOINT.has_pos
                        || (r[7] as i8).unsigned_abs() > 6
                        || (r[8] as i8).unsigned_abs() > 6
                    {
                        return false;
                    }
                } else if v >= count
                    || !prop_is_human(PROP_KIND[v])
                    || PROP_ACTIVE[v] == 0
                    || PROP_HEALTH[v] == 0
                    || PROP_SCRIPT_MODE[v] != 0
                    || r[10] >= 16
                {
                    return false;
                }
                let slot = if player { CARRY_MAILBOX_FIRST } else { v };
                if claimed[slot] {
                    return false;
                }
                claimed[slot] = true;
                continue;
            }
            barnacle::BORN = clock;
            barnacle::LAST_SEEN = tick;
            PROP_ANIM_CLIP[i] = r[2];
            PROP_ANIM_START[i] = u16::from_le_bytes([r[3], r[4]]);
            if phase == 0 {
                continue;
            }
            PROP_STATE[i] = if phase <= 2 {
                PROP_STATE_MOVE
            } else {
                PROP_STATE_ATTACK
            };
            PROP_AI_TIMER[i] = if phase <= 2 { phase - 1 } else { phase - 2 };
            if player {
                PROP_AI_TARGET[i] = PROP_TARGET_PLAYER;
                if r[1] == PROP_TARGET_PLAYER {
                    barnacle::PULL = Some([
                        PROP_POS[i][0] + r[7] as i8 as i32,
                        i16::from_le_bytes([r[9], r[10]]) as i32,
                        PROP_POS[i][2] + r[8] as i8 as i32,
                    ]);
                }
            } else {
                PROP_AI_TARGET[i] = r[1];
                PROP_STATE[v] = barnacle::HELD;
                PROP_AI_TIMER[v] = i as u8;
                PROP_ANIM_CLIP[v] = r[7];
                PROP_ANIM_START[v] = u16::from_le_bytes([r[8], r[9]]);
                PROP_YAW[v] |= r[10] as u16;
                seed_prop_render_transform(v);
            }
        }
        if at != p.cap {
            return false;
        }
    }
    true
}
