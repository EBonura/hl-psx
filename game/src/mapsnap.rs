//! A map's progress in a kilobyte or two: which monsters are dead and where
//! they and the living ones stand, every door, button, trigger, counter,
//! charger, monster maker, breakable, pushable, train and scripted sequence,
//! the delayed events still pending, the removed sprites, the sprites an
//! env_render changed and the light switches.
//!
//! Two uses, one format. A save point (a manual save, or the player's first
//! touch of a trigger_autosave) keeps the capture with the player's checkpoint
//! and, for a manual save, writes it to the card beside it; dying reloads the
//! latest one from RAM, as retail reloads its most recent save. A departure
//! (leaving by trigger_changelevel) files the left map's capture in a store of
//! visited maps, so that walking back into any of them finds it as it was left
//! (retail saves each level when it is left and keeps every one in the save).
//! Either way the map is re-spawned exactly as a level entry does and the
//! capture is laid over it; what it does not name (the schedule a monster was
//! running, a boss's pattern) starts over, and a scripted sequence caught in
//! the middle plays again from its start.
//!
//! A capture names records by position, so it carries the identity of the
//! map it was taken on (the cook's digest of the logic, entity and prop
//! lists, `hl_format::snapshot`). One taken on another cook of the map is not
//! laid over it: the map starts fresh and the rest of the save still loads.
//!
//! Deadlines are absolute simulation ticks, so a restored map resumes the tick
//! count its capture was taken at.
//!
//! `HERE` is the current map's save point, or the departure capture of the map
//! just re-entered; `STORE` holds the departure captures of the maps visited
//! since the game started, oldest dropped first when it is full.

use crate::*;

/// Capture size limit. A map that needs more is not captured and a death
/// restarts it from its entry. The card stages a save in 4 KiB with the
/// checkpoint, so this stays well under that.
pub const CAPACITY: usize = 2048;

/// Bytes kept for the departure captures of visited maps. Each entry costs its
/// capture plus a six-byte header.
const STORE_BYTES: usize = 16 * 1024;
const STORE_HEADER: usize = 6;

/// 8: the map identity (hl_format::snapshot) and the broken globals lead.
/// 9: scripted sequences, trains, where monsters and corpses stand, sprites
/// an env_render changed. Format 8 still loads (card saves).
const VERSION: u8 = 9;
const VERSION_8: u8 = 8;
const OCC_STATE: u8 = PROP_SCI_FOLLOWING
    | PROP_SCI_PROVOKED
    | PROP_SCI_PREDISASTER
    | PROP_SCRIPT_NOINTERRUPT
    | PROP_SCI_HELLO_SAID;
const NO_ROOM: u16 = u16::MAX;

/// A scripted sequence playing when the capture was taken: restoring it plays
/// it again from the start (its trigger has already fired).
const SCRIPT_IN_FLIGHT: u8 = LOGIC_STATE_GOING_UP;

/// Per-monster extra byte (flags bit 7): what follows it.
const EXT_MAKER: u8 = 1;
const EXT_POS: u8 = 2;

/// A monster closer than this to where the map placed it (sideways, in map
/// units) counts as not moved, and its position is not written.
const MOVED: i32 = 2;

/// Bytes a train takes in a capture: segment, state, wait, distance, offset.
const TRAIN_BYTES: usize = 12;

struct Slot {
    buf: [u8; CAPACITY],
    len: u16,
    tick: u16,
    room: u16,
    /// A save point (with the player's checkpoint) rather than a departure.
    save: bool,
}

static mut HERE: Slot = Slot {
    buf: [0; CAPACITY],
    len: 0,
    tick: 0,
    room: NO_ROOM,
    save: false,
};
/// Departure captures, oldest first: room u16, tick u16, length u16, bytes.
static mut STORE: [u8; STORE_BYTES] = [0; STORE_BYTES];
static mut STORE_LEN: usize = 0;
/// The checkpoint of `HERE` when it is a save point.
static mut CHECKPOINT: save::Checkpoint = save::Checkpoint::EMPTY;
/// A restore waits for the next map start.
static mut ARMED: bool = false;
/// Where the monsters and the trains sections start, found by `apply_world`.
static mut PROPS_AT: u16 = 0;
static mut TRAINS_AT: u16 = 0;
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
unsafe fn here() -> &'static mut Slot {
    &mut *core::ptr::addr_of_mut!(HERE)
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

/// Where `room`'s entry starts in the store.
#[optimize(size)]
unsafe fn store_find(room: u16) -> Option<usize> {
    let st = store();
    let mut at = 0;
    while at + STORE_HEADER <= STORE_LEN {
        if rd16(st, at) == room {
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
    st.copy_within(at + n..STORE_LEN, at);
    STORE_LEN -= n;
}

/// File `room`'s departure capture (the `HERE` bytes), newest last, dropping
/// its older one and then the oldest maps until it fits.
#[optimize(size)]
unsafe fn store_put(room: u16) {
    if let Some(at) = store_find(room) {
        store_drop(at);
    }
    let s = here();
    let n = s.len as usize;
    while STORE_LEN != 0 && STORE_LEN + STORE_HEADER + n > STORE_BYTES {
        store_drop(0);
    }
    if STORE_LEN + STORE_HEADER + n > STORE_BYTES {
        return;
    }
    let st = store();
    let at = STORE_LEN;
    wr16(st, at, room);
    wr16(st, at + 2, s.tick);
    wr16(st, at + 4, n as u16);
    st[at + STORE_HEADER..at + STORE_HEADER + n].copy_from_slice(&s.buf[..n]);
    STORE_LEN += STORE_HEADER + n;
}

/// Bytes the store holds (captures and headers), for the probe build.
#[cfg(feature = "interaction-probe")]
pub unsafe fn store_len() -> usize {
    STORE_LEN
}

/// Breakables that carry a `globalname` and have been broken, newest last
/// (a ring: only the neighbouring maps' copies ever ask).
const DEAD_CAP: usize = 16;
static mut DEAD: [u16; DEAD_CAP] = [0; DEAD_CAP];
static mut DEAD_N: u8 = 0;

/// What a map entry started with, so a death that restarts the map from its
/// entry also takes the globals back to that moment.
struct Entry {
    dead: [u16; DEAD_CAP],
    dead_n: u8,
    hash: [u16; 32],
    on: [bool; 32],
    count: usize,
}
static mut ENTRY: Entry = Entry {
    dead: [0; DEAD_CAP],
    dead_n: 0,
    hash: [0; 32],
    on: [false; 32],
    count: 0,
};

#[inline(always)]
#[optimize(size)]
unsafe fn dead_ids() -> &'static mut [u16; DEAD_CAP] {
    &mut *core::ptr::addr_of_mut!(DEAD)
}

#[optimize(size)]
pub unsafe fn is_dead(id: u16) -> bool {
    let n = (DEAD_N as usize).min(DEAD_CAP);
    dead_ids()[..n].contains(&id)
}

#[optimize(size)]
pub unsafe fn mark_dead(id: u16) {
    if !is_dead(id) {
        dead_ids()[DEAD_N as usize % DEAD_CAP] = id;
        DEAD_N = DEAD_N.wrapping_add(1);
        if DEAD_N as usize >= 2 * DEAD_CAP {
            DEAD_N -= DEAD_CAP as u8;
        }
    }
}

/// A fresh game forgets every broken global.
#[optimize(size)]
pub unsafe fn reset_dead() {
    DEAD_N = 0;
}

/// A broken breakable (`brush`): mark its global id dead if it has one.
#[optimize(size)]
pub unsafe fn on_break(m: &Map, nlogic: usize, brush: u16) {
    let mut li = 0;
    while li < nlogic {
        if LOGIC_KIND[li] == map::LOGIC_GLOBAL_BREAKABLE {
            let rec = m.logic(li);
            if rec.brush == brush {
                mark_dead(rec.arg0);
                #[cfg(feature = "interaction-probe")]
                reference_trace::probe(SIM_NOW as u32, "global_dead", "", rec.arg0 as i32);
            }
        }
        li += 1;
    }
}

/// Map start: the breakables whose global id is already dead are gone.
#[optimize(size)]
#[link_section = ".text.overlay.load.remove_dead"]
pub unsafe fn remove_dead(m: &Map, nlogic: usize, nents: usize) {
    let mut li = 0;
    while li < nlogic {
        if LOGIC_KIND[li] == map::LOGIC_GLOBAL_BREAKABLE {
            let rec = m.logic(li);
            if is_dead(rec.arg0) {
                let mut bi = 0;
                while bi < nlogic {
                    if LOGIC_KIND[bi] == map::LOGIC_FUNC_BREAKABLE && m.logic(bi).brush == rec.brush
                    {
                        if let Some(ei) = logic_valid_brush(rec.brush, nents) {
                            ENT_ACTIVE[ei] = 0;
                        }
                        LOGIC_STATE[bi] = LOGIC_STATE_REMOVED;
                        LOGIC_BREAK_HP[bi] = 0;
                        #[cfg(feature = "interaction-probe")]
                        reference_trace::probe(0, "global_removed", "", rec.arg0 as i32);
                    }
                    bi += 1;
                }
            }
        }
        li += 1;
    }
}

/// A map starts: remember the globals it started with.
#[optimize(size)]
pub unsafe fn note_entry() {
    ENTRY.dead = *dead_ids();
    ENTRY.dead_n = DEAD_N;
    ENTRY.hash = GLOBAL_HASH;
    ENTRY.on = GLOBAL_ON;
    ENTRY.count = GLOBAL_COUNT;
}

/// Restarting a map from its entry: its globals come back too.
#[optimize(size)]
pub unsafe fn rollback_to_entry() {
    *dead_ids() = ENTRY.dead;
    DEAD_N = ENTRY.dead_n;
    GLOBAL_HASH = ENTRY.hash;
    GLOBAL_ON = ENTRY.on;
    GLOBAL_COUNT = ENTRY.count;
}

/// One walker serves both directions, so the format is written once: `read`
/// loads each field from the buffer, otherwise it stores it.
struct Port {
    buf: *mut u8,
    cap: usize,
    at: usize,
    read: bool,
    over: bool,
    /// Reading a format-8 capture.
    v8: bool,
}

impl Port {
    #[optimize(size)]
    fn new(buf: *mut u8, cap: usize, at: usize, read: bool) -> Port {
        Port {
            buf,
            cap,
            at,
            read,
            over: false,
            v8: false,
        }
    }
    #[inline(never)]
    #[optimize(size)]
    unsafe fn b(&mut self, v: *mut u8) {
        if self.at >= self.cap {
            self.over = true;
            if self.read {
                *v = 0;
            }
        } else if self.read {
            *v = *self.buf.add(self.at);
        } else {
            *self.buf.add(self.at) = *v;
        }
        self.at += 1;
    }
    #[inline(never)]
    #[optimize(size)]
    unsafe fn w(&mut self, v: *mut u16) {
        let mut lo = *v as u8;
        let mut hi = (*v >> 8) as u8;
        self.b(&mut lo);
        self.b(&mut hi);
        if self.read {
            *v = u16::from(lo) | (u16::from(hi) << 8);
        }
    }
    /// A map position, three signed words.
    #[optimize(size)]
    unsafe fn pos(&mut self, pos: &mut [i32; 3]) {
        let mut k = 0;
        while k < 3 {
            let mut v = pos[k] as u16;
            self.w(&mut v);
            pos[k] = v as i16 as i32;
            k += 1;
        }
    }
}

const SKIP: u8 = 1;
const COUNTED: u8 = 2;
const HP: u8 = 4;

/// What a restore does with a logic kind: nothing for static records, sound
/// and music and the machinery kept elsewhere or restarted with the level
/// (SKIP); a counter too for what is left to make or give and for a
/// breakable's health. Format 8 kept no scripted sequence, nor the weaponbox
/// (kind 64, which it mistook for the scripted-sequence flag of that value).
#[inline(always)]
#[optimize(size)]
fn class(kind: u8, v8: bool) -> u8 {
    match kind {
        map::LOGIC_MAP_FLAGS
        | map::LOGIC_MAP_SOUND
        | map::LOGIC_AMBIENT
        | map::LOGIC_SPEAKER
        | map::LOGIC_CDTRACK
        | map::LOGIC_ENV_SOUND
        | map::LOGIC_MONSTER_TRIGGER
        | map::LOGIC_BIGMOMMA_NODE
        | map::LOGIC_FUNC_TRAIN
        | map::LOGIC_FUNC_TRACKTRAIN
        | map::LOGIC_MONSTERCLIP
        | map::LOGIC_INFO_LANDMARK
        | map::LOGIC_TRIGGER_CHANGELEVEL
        | map::LOGIC_TRIGGER_TRANSITION
        | map::LOGIC_GLOBAL_PUSHABLE
        | map::LOGIC_GLOBAL_BREAKABLE => SKIP,
        map::LOGIC_SCRIPTED | map::LOGIC_WEAPONBOX if v8 => SKIP,
        map::LOGIC_FUNC_BREAKABLE | map::LOGIC_FUNC_GUNTARGET => COUNTED | HP,
        map::LOGIC_TRIGGER_COUNTER
        | map::LOGIC_MONSTERMAKER
        | map::LOGIC_HEALTH_CHARGER
        | map::LOGIC_HEV_CHARGER => COUNTED,
        _ => 0,
    }
}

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
/// events still pending (their deadlines are absolute ticks) and the trains.
/// `dead` says whether to take the broken globals back (a save point) or keep
/// the live ones (walking back into a map).
#[inline(never)]
#[optimize(size)]
unsafe fn walk_world(p: &mut Port, nlogic: usize, nents: usize, dead: bool) {
    let mut ver = VERSION;
    p.b(&mut ver);
    if p.read && ver != VERSION {
        if ver != VERSION_8 {
            p.over = true;
            return;
        }
        p.v8 = true;
    }
    // The map this was taken on. The broken globals are game-wide (keyed by
    // global name, not by position) and are kept even when the map is not.
    let mut id = MAP_ID;
    p.w(&mut id);
    let mut n = (DEAD_N as usize).min(DEAD_CAP) as u8;
    p.b(&mut n);
    let mut d = 0;
    while d < (n as usize).min(DEAD_CAP) {
        let mut gid = dead_ids()[d];
        p.w(&mut gid);
        if p.read && dead {
            dead_ids()[d] = gid;
        }
        d += 1;
    }
    if p.read && dead {
        DEAD_N = n.min(DEAD_CAP as u8);
    }
    if p.read && !hl_format::snapshot::applies(id, MAP_ID) {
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
        if class(LOGIC_KIND[li], p.v8) & SKIP == 0 {
            let at = core::ptr::addr_of_mut!(LOGIC_STATE[li]);
            if p.read {
                if run == 0 {
                    let mut b = 0;
                    p.b(&mut b);
                    if b & 0x80 != 0 && b != LOGIC_STATE_REMOVED {
                        run = b & 0x7f;
                    } else {
                        *at = b;
                    }
                }
                if run != 0 {
                    *at = 0;
                    run -= 1;
                }
            } else if *at == 0 && run < 126 {
                run += 1;
            } else {
                if run != 0 {
                    let mut b = 0x80 | run;
                    p.b(&mut b);
                }
                run = (*at == 0) as u8;
                if *at != 0 {
                    p.b(at);
                }
            }
        }
        li += 1;
    }
    if !p.read && run != 0 {
        let mut b = 0x80 | run;
        p.b(&mut b);
    }
    li = 0;
    while li < nlogic {
        let c = class(LOGIC_KIND[li], p.v8);
        if c & COUNTED != 0 {
            p.w(core::ptr::addr_of_mut!(LOGIC_COUNTER[li]).cast());
            if c & HP != 0 {
                p.w(core::ptr::addr_of_mut!(LOGIC_BREAK_HP[li]));
            }
        }
        li += 1;
    }
    let mut ei = 0;
    while ei < nents {
        let mut bits = 0u8;
        if !p.read {
            let mut k = 0;
            while k < 8 && ei + k < nents {
                bits |= ((ENT_ACTIVE[ei + k] != 0) as u8) << k;
                k += 1;
            }
        }
        p.b(&mut bits);
        if p.read {
            let mut k = 0;
            while k < 8 && ei + k < nents {
                ENT_ACTIVE[ei + k] = (bits >> k) & 1;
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
            if p.read {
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
            let mut moved = if !p.read && o[0].abs().max(o[1].abs()).max(o[2].abs()) > 8 {
                0xFF
            } else {
                0
            };
            p.b(&mut moved);
            if moved != 0 {
                p.pos(&mut o);
                if p.read {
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
    if p.read {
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
        if !p.read {
            while !logic_state::event_active(LOGIC_EVENTS[e].meta) {
                e += 1;
            }
        }
        let ev = &mut LOGIC_EVENTS[if p.read { slot } else { e }];
        let ev = ev as *mut LogicEvent;
        p.w(core::ptr::addr_of_mut!((*ev).at));
        p.w(core::ptr::addr_of_mut!((*ev).target));
        p.w(core::ptr::addr_of_mut!((*ev).killtarget));
        p.w(core::ptr::addr_of_mut!((*ev).meta));
        e += 1;
        slot += 1;
    }
    if !p.v8 {
        walk_sprite_render(p);
        // The trains are laid over after the map starts them
        // (`apply_trains`); reading here only steps past them.
        if p.read {
            TRAINS_AT = p.at as u16;
            let mut n = 0u8;
            p.b(&mut n);
            p.at += n as usize * TRAIN_BYTES;
            if p.at > p.cap {
                p.over = true;
            }
        } else {
            walk_trains(p);
        }
    }
    if p.read {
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

/// The monsters: who is alive, dead or gone, their health, the flags a
/// talker carries and, for one that has died or moved, where it stands.
#[inline(never)]
#[optimize(size)]
unsafe fn walk_props(p: &mut Port, m: Option<&Map>, tick: u16) {
    // Only what the map placed: an actor that came in with the player is the
    // transition's, laid in again by it.
    let nprops = PROP_COUNT.min(CARRY_MAILBOX_FIRST).min(PLACED.n);
    let mut count = nprops as u8;
    p.b(&mut count);
    let mut pi = 0;
    while pi < count as usize {
        let live = pi < nprops;
        let row = pi.min(LIVE_PROPS - 1);
        // bit 0 active, bit 1 alive, bits 2-6 the talker flags, bit 7 more
        // follows (format 8: the monstermaker bytes; 9: a byte saying what).
        let mut flags = 0u8;
        let mut ext = 0u8;
        // The ext byte and what it announces follow an active prop only.
        if !p.read && PROP_ACTIVE[pi] != 0 {
            if PROP_DORMANT[pi] | PROP_MAKER[pi] != 0 {
                ext |= EXT_MAKER;
            }
            if position_kept(pi) {
                ext |= EXT_POS;
            }
        }
        if !p.read {
            flags = (PROP_ACTIVE[pi] != 0) as u8
                | ((PROP_HEALTH[pi] != 0) as u8) << 1
                | (PROP_OCC_VIS[pi] & OCC_STATE)
                | ((ext != 0) as u8) << 7;
        }
        p.b(&mut flags);
        if flags & 0x81 == 0x81 {
            if p.v8 {
                ext = EXT_MAKER;
            } else {
                p.b(&mut ext);
            }
        } else if p.read {
            ext = 0;
        }
        let mut dormant = PROP_DORMANT[row];
        let mut maker = PROP_MAKER[row];
        if ext & EXT_MAKER != 0 {
            p.b(&mut dormant);
            p.b(&mut maker);
        } else if p.read {
            dormant = 0;
            maker = 0;
        }
        let mut health = if p.read { 0 } else { PROP_HEALTH[pi] };
        if flags & 2 != 0 {
            p.b(&mut health);
        }
        let mut pos = PROP_POS[row];
        let mut yaw = prop_yaw_value(PROP_YAW[row]);
        // Format 8 kept a following talker's position and whole yaw.
        let placed = if p.v8 {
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
        if p.read && live {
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

/// Mark (or, with `on` false, unmark) every scripted sequence whose actor is
/// playing it, so a capture can tell it from one waiting for its trigger.
#[optimize(size)]
unsafe fn mark_scripts_in_flight(on: bool) {
    let n = PROP_COUNT.min(CARRY_MAILBOX_FIRST);
    let mut pi = 0;
    while pi < n {
        if PROP_ACTIVE[pi] != 0
            && PROP_SCRIPT_LI[pi] != u16::MAX
            && !scientist_logic::script_is_primed(PROP_SCRIPT_MODE[pi])
        {
            let li = prop_script_li(pi);
            if li < MAX_LOGIC && LOGIC_KIND[li] == map::LOGIC_SCRIPTED {
                let (from, to) = if on {
                    (LOGIC_STATE_BOTTOM, SCRIPT_IN_FLIGHT)
                } else {
                    (SCRIPT_IN_FLIGHT, LOGIC_STATE_BOTTOM)
                };
                if LOGIC_STATE[li] == from {
                    LOGIC_STATE[li] = to;
                }
            }
        }
        pi += 1;
    }
}

/// Capture the running map into `HERE`. False when it does not fit.
#[inline(never)]
#[optimize(size)]
unsafe fn capture_here(room: u16, save: bool) -> bool {
    let (nlogic, nents, tick) = DIMS;
    let s = here();
    let mut p = Port::new(s.buf.as_mut_ptr(), CAPACITY, 0, false);
    mark_scripts_in_flight(true);
    walk_world(&mut p, nlogic as usize, nents as usize, false);
    mark_scripts_in_flight(false);
    walk_props(&mut p, None, tick);
    #[cfg(feature = "interaction-probe")]
    reference_trace::probe(tick as u32, "capture", "", p.at as i32);
    if p.over {
        s.room = NO_ROOM;
        s.len = 0;
        return false;
    }
    s.len = p.at as u16;
    s.tick = tick;
    s.room = room;
    s.save = save;
    true
}

/// Capture the map as it stands and keep it, with the player's checkpoint, as
/// the map's latest save point (a manual save or a trigger_autosave).
#[optimize(size)]
pub unsafe fn keep_now(cp: &save::Checkpoint) -> bool {
    let ok = capture_here(cp.room_id, true);
    if ok {
        CHECKPOINT = *cp;
    }
    ok
}

/// Leaving `room` by changelevel: file the map as it stands for a return.
#[optimize(size)]
pub unsafe fn depart(room: u16) {
    if capture_here(room, false) {
        store_put(room);
    } else if let Some(at) = store_find(room) {
        // Too big to keep: an older capture would bring back a stale map.
        store_drop(at);
    }
    #[cfg(feature = "interaction-probe")]
    reference_trace::probe(0, "store", "", STORE_LEN as i32);
}

/// A new map starts (`id`: its `Map::snapshot_id`). A capture `HERE` holds
/// for it (a save point to die back to, a card load) stays; otherwise the
/// map's departure capture from the store, when it was visited before,
/// restores the world on entry.
#[optimize(size)]
pub unsafe fn arrive(m: &Map, room: u16, id: u16) {
    MAP_ID = id;
    PLACED = m.prop_table();
    let s = here();
    if s.room == room {
        if !s.save && s.len != 0 {
            ARMED = true;
        }
        return;
    }
    s.room = NO_ROOM;
    s.len = 0;
    ARMED = false;
    if let Some(at) = store_find(room) {
        let st = store();
        let n = rd16(st, at + 4) as usize;
        if n <= CAPACITY {
            s.buf[..n].copy_from_slice(&st[at + STORE_HEADER..at + STORE_HEADER + n]);
            s.len = n as u16;
            s.tick = rd16(st, at + 2);
            s.room = room;
            s.save = false;
            ARMED = true;
        }
    }
}

/// The map has started with the capture laid over it.
#[optimize(size)]
pub unsafe fn consume() {
    ARMED = false;
}

/// A fresh game or chapter jump: no capture of an earlier session applies.
#[optimize(size)]
pub unsafe fn invalidate() {
    here().room = NO_ROOM;
    STORE_LEN = 0;
    ARMED = false;
}

/// The player is dead: if this map has a capture, restore it on the next
/// start instead of the level entry. True when armed.
#[optimize(size)]
pub unsafe fn arm_for_death(room: u16) -> bool {
    let s = here();
    if s.room != room || s.len == 0 {
        return false;
    }
    ARMED = true;
    true
}

/// A save was read from the card: hold its payload for the map start. The
/// card keeps only that map, so the other visited maps start fresh again.
#[optimize(size)]
pub unsafe fn arm_from_card(room: u16, cp: save::Checkpoint, payload: &[u8], tick: u16) {
    ARMED = false;
    STORE_LEN = 0;
    let s = here();
    if payload.is_empty() || payload.len() > CAPACITY {
        s.room = NO_ROOM;
        return;
    }
    s.buf[..payload.len()].copy_from_slice(payload);
    s.len = payload.len() as u16;
    s.tick = tick;
    s.room = room;
    s.save = true;
    CHECKPOINT = cp;
    ARMED = true;
}

/// What a pending restore replays for `room`: the start tick, and the
/// player's checkpoint when it is a save point.
#[optimize(size)]
pub unsafe fn pending(room: u16) -> Option<(Option<save::Checkpoint>, u16)> {
    let s = here();
    if ARMED && s.room == room && s.len != 0 {
        Some((if s.save { Some(CHECKPOINT) } else { None }, s.tick))
    } else {
        None
    }
}

/// The captured bytes of the save point just kept, for the card.
#[optimize(size)]
pub unsafe fn bytes() -> &'static [u8] {
    let s = here();
    if s.room == NO_ROOM || !s.save {
        return &[];
    }
    &s.buf[..s.len as usize]
}

#[optimize(size)]
pub unsafe fn tick() -> u16 {
    here().tick
}

/// Lay the world of the pending capture over a freshly started map, then
/// its monsters. Runs before the carried doors, trains and pushables are laid
/// over it, so what crossed the transition wins, and before the scripted
/// sequences take their actors, so a dead one is not taken.
#[optimize(size)]
pub unsafe fn apply_world(m: &Map, nlogic: usize, nents: usize) {
    let s = here();
    let mut p = Port::new(s.buf.as_mut_ptr(), s.len as usize, 0, true);
    walk_world(&mut p, nlogic, nents, s.save);
    if p.over {
        ARMED = false;
        return;
    }
    let v8 = p.v8;
    let mut p = Port::new(s.buf.as_mut_ptr(), s.len as usize, PROPS_AT as usize, true);
    p.v8 = v8;
    walk_props(&mut p, Some(m), s.tick);
    if v8 {
        TRAINS_AT = u16::MAX;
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
            if LOGIC_STATE[l] != 0 && class(LOGIC_KIND[l], v8) & SKIP == 0 {
                vals[k] = l as i32;
                vals[k + 1] = LOGIC_STATE[l] as i32;
                k += 2;
            }
            l += 1;
        }
        reference_trace::probe_vals(s.tick as u32, "restore", &vals);
    }
}

/// Lay the trains of the pending capture over the ones the map just started.
#[optimize(size)]
pub unsafe fn apply_trains(m: &Map) {
    let s = here();
    if TRAINS_AT == u16::MAX || TRAINS_AT as usize >= s.len as usize {
        return;
    }
    let mut p = Port::new(s.buf.as_mut_ptr(), s.len as usize, TRAINS_AT as usize, true);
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

/// The scripted sequences of a restored map: one that has played (removed) no
/// longer takes its actor; one caught playing, or waiting for its actor,
/// starts again. The rest are primed as on a fresh start.
#[inline(always)]
pub unsafe fn script_restart(li: usize) -> bool {
    if LOGIC_STATE[li] == SCRIPT_IN_FLIGHT || LOGIC_STATE[li] == LOGIC_STATE_WAITING {
        LOGIC_STATE[li] = LOGIC_STATE_BOTTOM;
        return true;
    }
    false
}
