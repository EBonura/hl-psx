//! The held weapon's sounds: which core ids ride in a weapon's own bank.
//!
//! A gun's fire, reload and charge sounds are only needed while it is in the
//! player's hands, so they are not resident in every map's core bank. Each
//! viewmodel with such sounds has a small bank chunk (an HSFX pack holding the
//! sounds of `BANK_IDS[wm]` in that order) that the game streams when the
//! weapon is drawn, into the fixed region the core bank reserves for it (the
//! last entry of the core pack, `region_entry`). The ids keep their meaning in
//! the shared sound table; `sfx::play(id)` routes the banked ones to the bank.

/// Viewmodels, in the game's `WEAPON_MODELS` order.
pub const VIEWMODELS: usize = 15;

/// Two Office Complex alternatives to the normal core banks. The banks
/// holding squid vocals remain on disc for incoming transition actors.
pub const OFFICE_TURRET: u16 = 3098;
pub const OFFICE_ORIGINAL: u16 = 3061;
/// Movers use per-map samples. Only the Office alternative banks reuse
/// the former common/null.wav slots for the original roach one-shots.
pub const OFFICE_SMASH: u8 = 14;
pub const OFFICE_WALK: u8 = 15;

pub const fn turret_bank(chunk: u32) -> bool {
    chunk.wrapping_sub(OFFICE_TURRET as u32) < 2
}

/// In c1a2, the optional turret alert travels after the normal HSFX
/// payload. Only select it in the staging buffer when there is no incoming
/// houndeye. Both variants use the same SPU directory and voice count.
pub const OFFICE_ALERT_SLOT: usize = 37;
pub const OFFICE_ALERT_TAG: &[u8; 4] = b"OTA1";

pub fn select_office_alert(pack: &mut [u8]) -> bool {
    const END: usize = 8 + 8 * REGION_ENTRY;
    const SLOT: usize = 8 + 8 * OFFICE_ALERT_SLOT;
    if pack.len() < END + 8 || &pack[..4] != b"HSFX" {
        return false;
    }
    let word = |at: usize| u32::from_le_bytes(pack[at..at + 4].try_into().unwrap()) as usize;
    if word(4) != REGION_ENTRY + 1 {
        return false;
    }
    let Some(header) = word(END).checked_add(word(END + 4)) else {
        return false;
    };
    let Some(tail) = pack.get(header..) else {
        return false;
    };
    if !tail.starts_with(OFFICE_ALERT_TAG) || !tail[4..].starts_with(b"PSAU") {
        return false;
    }
    let len = tail.len() - 4;
    if len < 48 || len > word(SLOT + 4) {
        return false;
    }
    // The regular bank validator still checks block count, payload and SPU fit.
    pack[SLOT..SLOT + 4].copy_from_slice(&((header + 4) as u32).to_le_bytes());
    pack[SLOT + 4..SLOT + 8].copy_from_slice(&(len as u32).to_le_bytes());
    true
}

/// Model types 7 and 19 use the squid slots. Type 6 needs its death cry.
/// Resolve all incoming actors before deciding on an alert, including when
/// a hound precedes a squid in the mailbox.
#[inline]
pub fn office_profile(id: u16, mut incoming: impl Iterator<Item = u8>) -> (u16, bool) {
    let mut hound = false;
    let id = choose_core(id, || {
        incoming.any(|kind| {
            hound |= kind == 6;
            matches!(kind, 7 | 19)
        })
    });
    (id, id == OFFICE_TURRET && !hound)
}

/// A map without a special bank never inspects the mailbox.
#[inline]
pub fn choose_core(id: u16, carries_squid: impl FnOnce() -> bool) -> u16 {
    if turret_bank(id as u32) && carries_squid() {
        id - OFFICE_TURRET + OFFICE_ORIGINAL
    } else {
        id
    }
}

/// First world-pack chunk of the banks (`BANK_CHUNK_BASE + wm`). The ids are
/// chosen so that, taken modulo 32 (the chunk streamer's persistent entry
/// cache), they never meet a viewmodel chunk's (1000..=1014).
pub const BANK_CHUNK_BASE: u32 = 3031;

/// Most ids one bank holds.
pub const BANK_MAX_IDS: usize = 4;

/// Core ids each viewmodel's bank holds, in pack order. The crowbar's sounds,
/// the thrown and placed weapons' and everything a monster also plays stay in
/// the resident core.
pub const BANK_IDS: [&[u8]; VIEWMODELS] = [
    &[], // 0  v_9mmhandgun (its reload stays resident: the pistol is what a map loads first, and loading a bank then costs a seek)
    &[3, 57], // 1  v_357: shot, reload
    &[59, 60], // 2  v_9mmar: clip release, clip insert
    &[4, 58], // 3  v_crossbow: shot, reload
    &[], // 4  v_crowbar
    &[77, 78, 79], // 5  v_egon: windup, hum, off
    &[5, 52], // 6  v_gauss: shot, charge
    &[88], // 7  v_grenade: the pin
    &[80], // 8  v_hgun: shot
    &[6], // 9  v_rpg: launch
    &[], // 10 v_satchel
    &[], // 11 v_satchel_radio
    &[27, 51, 62, 63], // 12 v_shotgun: reload, double barrel, shell, pump
    &[], // 13 v_squeak
    &[], // 14 v_tripmine
];

/// The viewmodel whose bank holds core id `id`, if any.
pub const fn bank_of(id: u8) -> Option<usize> {
    let mut wm = 0;
    while wm < VIEWMODELS {
        let ids = BANK_IDS[wm];
        let mut k = 0;
        while k < ids.len() {
            if ids[k] == id {
                return Some(wm);
            }
            k += 1;
        }
        wm += 1;
    }
    None
}

/// Bit `id` of this is set for every id a bank holds.
pub const BANKED_MASK: [u32; 3] = {
    let mut mask = [0u32; 3];
    let mut wm = 0;
    while wm < VIEWMODELS {
        let mut k = 0;
        while k < BANK_IDS[wm].len() {
            let id = BANK_IDS[wm][k] as usize;
            mask[id >> 5] |= 1 << (id & 31);
            k += 1;
        }
        wm += 1;
    }
    mask
};

/// Ids of the shared sound table's first 70 sounds, the original core. A core
/// pack of this many entries (the lightweight profile) has no bank region.
pub const CORE_IDS: usize = 70;

/// The index, in the full core pack, of the entry that reserves the bank
/// region. Every profile that has a region has it as its last entry.
pub const REGION_ENTRY: usize = 90;

/// PlayerUse shares the HUD's selection sample. A lightweight bank can
/// carry it in the former suit bell slot. Old banks have silence there.
pub const USE_CLICK_SMALL: usize = 42;
pub const USE_CLICK_FULL: usize = 89;

/// Called once on a validated core bank. Verify the encoded sample itself
/// so a missing, stale or differently assigned slot keeps the menu click.
pub fn use_click(pack: &[u8], hash: impl FnOnce(&[u8]) -> u32) -> Option<u8> {
    let word = |i| Some(u32::from_le_bytes(pack.get(i..i + 4)?.try_into().ok()?) as usize);
    let slot = match word(4)? {
        CORE_IDS => USE_CLICK_SMALL,
        n if n == REGION_ENTRY + 1 => USE_CLICK_FULL,
        _ => return None,
    };
    if word(12 + slot * 8)? != 416 {
        return None;
    }
    let at = word(8 + slot * 8)?;
    (hash(pack.get(at..at.checked_add(416)?)?) == 0xfd4c_6b5f).then_some(slot as u8)
}

/// Bytes SPU RAM one sample of `adpcm_bytes` takes in a bank or the core: the
/// ADPCM rounded up to a block, then the 16-byte parking tail.
pub const fn spu_bytes(adpcm_bytes: usize) -> usize {
    ((adpcm_bytes + 15) & !15) + 16
}

const _: () = {
    let mut wm = 0;
    while wm < VIEWMODELS {
        assert!(BANK_IDS[wm].len() <= BANK_MAX_IDS);
        let mut k = 0;
        while k < BANK_IDS[wm].len() {
            assert!((BANK_IDS[wm][k] as usize) < REGION_ENTRY);
            k += 1;
        }
        wm += 1;
    }
    // Chunk ids modulo 32 clear of the viewmodels' 1000..=1014 (24..=31 apart from 8..=22).
    let mut wm = 0;
    while wm < VIEWMODELS {
        let slot = (BANK_CHUNK_BASE + wm as u32) % 32;
        assert!(slot < 8 || slot > 22);
        wm += 1;
    }
};
