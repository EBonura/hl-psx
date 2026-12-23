mod radio;
use crate::generators::bsp_entities;
use crate::Result;
use hl_format::music;
use hl_format::weapon_audio;
use psx_audio_cook::resample::Sinc;
use psx_audio_cook::xa;
use psx_audio_cook::{CookOptions, Looping, Wav};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

const HL_CD_PLAYLIST: [&str; 27] = [
    "Half-Life01.mp3",
    "Prospero01.mp3",
    "Half-Life12.mp3",
    "Half-Life07.mp3",
    "Half-Life10.mp3",
    "Suspense01.mp3",
    "Suspense03.mp3",
    "Half-Life09.mp3",
    "Half-Life02.mp3",
    "Half-Life13.mp3",
    "Half-Life04.mp3",
    "Half-Life15.mp3",
    "Half-Life14.mp3",
    "Half-Life16.mp3",
    "Suspense02.mp3",
    "Half-Life03.mp3",
    "Half-Life08.mp3",
    "Prospero02.mp3",
    "Half-Life05.mp3",
    "Prospero04.mp3",
    "Half-Life11.mp3",
    "Half-Life06.mp3",
    "Prospero03.mp3",
    "Half-Life17.mp3",
    "Prospero05.mp3",
    "Suspense05.mp3",
    "Suspense07.mp3",
];

fn decode_mp3(path: &Path) -> Result<(u32, usize, Vec<i16>)> {
    let source = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let format_options = FormatOptions {
        // Match normal media decoders (including the old afconvert path): do
        // not emit the MP3 encoder delay or end padding as audible CDDA data.
        enable_gapless: true,
        ..FormatOptions::default()
    };
    let probed = symphonia::default::get_probe().format(
        &hint,
        stream,
        &format_options,
        &MetadataOptions::default(),
    )?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| format!("{} has no default audio track", path.display()))?;
    let track_id = track.id;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(44_100);
    let mut channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2);
    let mut samples = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(error) => return Err(error.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        rate = decoded.spec().rate;
        channels = decoded.spec().channels.count();
        let mut buffer = SampleBuffer::<i16>::new(decoded.capacity() as u64, *decoded.spec());
        buffer.copy_interleaved_ref(decoded);
        samples.extend_from_slice(buffer.samples());
    }
    if samples.is_empty() || channels == 0 {
        return Err(format!("{} decoded no PCM", path.display()).into());
    }
    Ok((rate, channels, samples))
}

/// The XA format every music file uses: 37.8 kHz stereo, read at single speed,
/// four songs interleaved (`hl_format::music::SONGS_PER_FILE`).
const MUSIC_FORMAT: xa::Format = xa::Format {
    stereo: true,
    rate: xa::SampleRate::Hz37800,
};

/// One song as the planes the XA encoder takes, resampled to the file's rate.
fn music_planes(media: &Path, name: &str) -> Result<Vec<Vec<f64>>> {
    let (rate, channels, decoded) = decode_mp3(&media.join(name))?;
    let planes: Vec<Vec<f64>> = (0..channels.min(2))
        .map(|c| {
            decoded
                .iter()
                .skip(c)
                .step_by(channels)
                .map(|&v| v as f64)
                .collect()
        })
        .collect();
    Ok(xa::prepare_pcm(MUSIC_FORMAT, rate, &planes, None))
}

/// Cook the CD music as XA-ADPCM files, one per `hl_format::music::FILES` row,
/// named as `FILE_NAMES` says. Every channel of a file is as long as its
/// longest song (shorter songs end in silence).
pub fn build_music(valve: &Path, output: &Path) -> Result<()> {
    let media = valve.join("media");
    if !media.is_dir() {
        eprintln!("no media dir at {}; skipping music", media.display());
        return Ok(());
    }
    let missing: Vec<&str> = HL_CD_PLAYLIST
        .iter()
        .copied()
        .filter(|name| !media.join(name).is_file())
        .collect();
    if !missing.is_empty() {
        return Err(format!("missing Half-Life CD tracks: {}", missing.join(", ")).into());
    }
    fs::create_dir_all(output)?;
    // Earlier cooks wrote CD-DA tracks here; a stale one must not reach the disc.
    for entry in fs::read_dir(output)? {
        let path = entry?.path();
        let stale = path.extension().is_some_and(|e| e == "cdda")
            || path.file_name().is_some_and(|n| n == "tracks.txt");
        if stale {
            fs::remove_file(path)?;
        }
    }
    let mut total_sectors = 0usize;
    for (file, tracks) in music::FILES.iter().enumerate() {
        let mut planes = Vec::new();
        let mut names = Vec::new();
        for &track in tracks.iter().filter(|&&t| t != 0) {
            let name = HL_CD_PLAYLIST[(track - music::FIRST_TRACK) as usize];
            planes.push(music_planes(&media, name)?);
            names.push((track, name));
        }
        let sectors = planes
            .iter()
            .map(|p| xa::sector_count(MUSIC_FORMAT, p.iter().map(Vec::len).max().unwrap_or(0)))
            .max()
            .unwrap_or(1);
        let encoded: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = planes
                .iter()
                .map(|p| scope.spawn(move || xa::encode(MUSIC_FORMAT, p, sectors)))
                .collect();
            jobs.into_iter()
                .map(|j| j.join().expect("XA encode panicked"))
                .collect()
        });
        let packed = xa::interleave(
            MUSIC_FORMAT,
            xa::DriveSpeed::Single,
            music::file_number(file),
            &encoded,
        )?;
        fs::write(output.join(music::FILE_NAMES[file]), &packed.bytes)?;
        total_sectors += packed.sector_count as usize;
        for (channel, ((track, name), song)) in names.iter().zip(&encoded).enumerate() {
            let decoded = xa::decode(MUSIC_FORMAT, song);
            let snr: Vec<String> = planes[channel]
                .iter()
                .zip(&decoded)
                .map(|(want, got)| {
                    let n = want.len().min(got.len());
                    let want = psx_audio_cook::resample::to_i16(&want[..n]);
                    format!("{:.1}", psx_audio_cook::metrics::snr_db(&want, &got[..n]))
                })
                .collect();
            println!(
                "  track {track:2} = {name} -> {} channel {channel}, SNR {} dB",
                music::FILE_NAMES[file],
                snr.join("/")
            );
        }
    }
    println!(
        "music -> {} ({} XA files, {} MB)",
        output.display(),
        music::FILE_COUNT,
        total_sectors * 2352 / (1 << 20)
    );
    Ok(())
}

/// A sound to cook: mono samples at the authored rate, plus whether the WAV
/// itself declares a loop (GoldSrc's rule for hardware repeats).
#[derive(Clone)]
pub(crate) struct Source {
    pub(crate) wav: Wav,
    pub(crate) has_loop_metadata: bool,
}

impl Source {
    fn seconds(&self) -> f64 {
        self.wav.samples.len() as f64 / self.wav.rate.max(1) as f64
    }
}

/// GoldSrc leaves physical sample wrapping to the WAV. An ambient entity can
/// retain looping/toggle state without its waveform containing a loop, so the
/// entity spawnflags alone must never manufacture a hardware repeat.
fn wav_chunk_declares_loop(id: &[u8], payload: &[u8]) -> bool {
    if id == b"cue " {
        return payload
            .get(..4)
            .and_then(|count| count.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0)
            != 0;
    }
    if id == b"smpl" {
        return payload
            .get(28..32)
            .and_then(|count| count.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0)
            != 0;
    }
    false
}

fn wav_declares_loop(data: &[u8]) -> bool {
    let mut cursor = 12usize;
    let mut found = false;
    while cursor + 8 <= data.len() {
        let id = &data[cursor..cursor + 4];
        let len = u32::from_le_bytes([
            data[cursor + 4],
            data[cursor + 5],
            data[cursor + 6],
            data[cursor + 7],
        ]) as usize;
        cursor += 8;
        let end = cursor.saturating_add(len).min(data.len());
        found |= wav_chunk_declares_loop(id, &data[cursor..end]);
        cursor = end + (len & 1);
    }
    found
}

fn read_source(path: &Path) -> Result<Source> {
    let data = fs::read(path)?;
    let wav = psx_audio_cook::wav::read(&data).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Source {
        has_loop_metadata: wav_declares_loop(&data),
        wav,
    })
}

/// A core sound's source: the WAV, cut short where `CORE_TRIMS` says, with a
/// 60 ms fade over the cut.
fn read_core_source(path: &Path, id: &str) -> Result<Source> {
    let mut source = read_source(path)?;
    if let Some(&(_, ms)) = CORE_TRIMS.iter().find(|(name, _)| *name == id) {
        let keep = (source.wav.rate as usize * ms / 1000).min(source.wav.samples.len());
        let fade = (source.wav.rate as usize * 60 / 1000).min(keep);
        source.wav.samples.truncate(keep);
        for (i, v) in source.wav.samples[keep - fade..].iter_mut().enumerate() {
            *v *= 1.0 - (i + 1) as f64 / fade as f64;
        }
    }
    Ok(source)
}

fn looping_mode(looping: bool) -> Looping {
    if looping {
        Looping::Whole
    } else {
        Looping::None
    }
}

/// Cook one sound with the shared SDK encoder (psx-audio-cook): windowed-sinc
/// resampling, pre-emphasis for the SPU's Gaussian interpolation, trellis
/// ADPCM, peak 0.9 as before. A loop repeats the whole sample, rounded to
/// whole ADPCM blocks so no padding plays at the seam.
pub(crate) fn cook_psau(source: &Source, rate: u32, looping: bool) -> Vec<u8> {
    let mut options = CookOptions::one_shot(rate);
    options.looping = looping_mode(looping);
    let cooked = psx_audio_cook::cook(&source.wav, &options);
    psx_audio_cook::psau(rate, cooked.pcm.len(), &cooked.adpcm)
}

/// Exact size of [`cook_psau`]'s output: 32 header bytes plus the blocks.
fn psau_size(source: &Source, rate: u32, looping: bool) -> usize {
    32 + psx_audio_cook::adpcm_bytes(psx_audio_cook::cooked_len(
        &source.wav,
        rate,
        looping_mode(looping),
    ))
}

/// Cook `jobs` (source, rate, looping) on every core; output order matches.
fn cook_parallel(jobs: &[(&Source, u32, bool)]) -> Vec<Vec<u8>> {
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Vec<u8>>> = jobs.iter().map(|_| Mutex::new(Vec::new())).collect();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(jobs.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(source, rate, looping)) = jobs.get(index) else {
                    break;
                };
                let blob = cook_psau(source, rate, looping);
                *results[index].lock().expect("cook worker") = blob;
            });
        }
    });
    results
        .into_iter()
        .map(|slot| slot.into_inner().expect("cook worker"))
        .collect()
}

fn hsfx(blobs: &[Vec<u8>]) -> Vec<u8> {
    let mut output = Vec::new();
    output.extend_from_slice(b"HSFX");
    output.extend_from_slice(&(blobs.len() as u32).to_le_bytes());
    let mut offset = 8 + blobs.len() * 8;
    for blob in blobs {
        output.extend_from_slice(&(offset as u32).to_le_bytes());
        output.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        offset += blob.len();
    }
    for blob in blobs {
        output.extend_from_slice(blob);
    }
    output
}

/// Core ids whose sound moved to the suit voice block of each map's chunk.
const RETIRED_TO_SUIT_VOICE: [&str; 3] = ["hev_bell", "hev_health_crit", "hev_near_death"];

const SOUNDS: [(&str, &str); 90] = [
    ("glock", "weapons/pl_gun3.wav"),
    ("mp5", "weapons/hks1.wav"),
    ("shotgun", "weapons/sbarrel1.wav"),
    ("python", "weapons/357_shot1.wav"),
    ("xbow", "weapons/xbow_fire1.wav"),
    ("gauss", "weapons/gauss2.wav"),
    ("rpg", "weapons/rocketfire1.wav"),
    ("cbar_miss", "weapons/cbar_miss1.wav"),
    ("cbar_hit", "weapons/cbar_hit1.wav"),
    ("explode", "weapons/explode3.wav"),
    ("ric", "weapons/ric1.wav"),
    ("electro", "weapons/electro4.wav"),
    ("pain", "player/pl_pain6.wav"),
    ("bodydrop", "common/bodydrop3.wav"),
    // Legacy id slots stay stable, but mover audio is now authored and
    // streamed per map. Null placeholders recover the long door beds without
    // renumbering every runtime id. Keep one tiny resident button fallback for
    // non-BSP interactions (tram controls, mounted guns, scripted panels).
    ("door_move", "common/null.wav"),
    ("door_stop", "common/null.wav"),
    ("button", "buttons/button3.wav"),
    ("pickup", "items/gunpickup2.wav"),
    ("suit", "items/suitchargeok1.wav"),
    ("hc_attack", "headcrab/hc_attack1.wav"),
    ("zo_attack", "zombie/zo_attack1.wav"),
    ("he_blast", "houndeye/he_blast1.wav"),
    ("glass_break", "debris/bustglass1.wav"),
    ("wood_break", "debris/bustcrate1.wav"),
    ("medshot", "items/medshot4.wav"),
    ("step1", "player/pl_step1.wav"),
    ("step2", "player/pl_step2.wav"),
    ("reload", "weapons/reload1.wav"),
    ("dry", "common/wpn_denyselect.wav"),
    ("zo_pain", "zombie/zo_pain2.wav"),
    ("hc_pain", "headcrab/hc_pain1.wav"),
    ("hc_die", "headcrab/hc_die1.wav"),
    ("gr_pain", "hgrunt/gr_pain3.wav"),
    ("gr_die", "hgrunt/gr_die1.wav"),
    ("ba_pain", "barney/ba_pain1.wav"),
    ("ba_die", "barney/ba_die1.wav"),
    ("he_pain", "houndeye/he_pain3.wav"),
    ("he_die", "houndeye/he_die1.wav"),
    ("slv_pain", "aslave/slv_pain2.wav"),
    ("slv_die", "aslave/slv_die1.wav"),
    ("bc_pain", "bullchicken/bc_pain1.wav"),
    ("bc_die", "bullchicken/bc_die1.wav"),
    ("hev_bell", "fvox/bell.wav"),
    ("geiger", "player/geiger1.wav"),
    ("hev_activate", "fvox/powerarmor_on.wav"),
    ("hev_health_crit", "fvox/health_critical.wav"),
    ("hev_near_death", "fvox/near_death.wav"),
    // Dedicated wall-charger loops retain runtime ids 47/48. The runtime
    // patches their cooked one-shot ADPCM end flags into hardware loops and
    // owns them through a reserved SPU voice rather than the rotating SFX pool.
    ("charger_health_loop", "items/medcharge4.wav"),
    ("charger_hev_loop", "items/suitcharge1.wav"),
    ("flashlight", "items/flashlight1.wav"),
    ("m203", "weapons/glauncher.wav"),
    ("shotgun_double", "weapons/dbarrel1.wav"),
    ("gauss_charge", "ambience/pulsemachine.wav"),
    // Compact, resident gameplay feedback restored by the sound sweep. These
    // are shared across the campaign, so keeping one low-rate SPU copy is much
    // cheaper than repeating them in all 96 per-map banks.
    ("ammo_pickup", "items/9mmclip1.wav"),
    ("healthkit", "items/smallmedkit1.wav"),
    ("health_deny", "items/medshotno1.wav"),
    ("suit_deny", "items/suitchargeno1.wav"),
    ("reload_357", "weapons/357_reload1.wav"),
    ("reload_xbow", "weapons/xbow_reload1.wav"),
    ("mp5_clip_release", "items/cliprelease1.wav"),
    ("mp5_clip_insert", "items/clipinsert1.wav"),
    ("reload_glock", "items/9mmclip2.wav"),
    ("reload_shotgun_alt", "weapons/reload3.wav"),
    ("shotgun_pump", "weapons/scock1.wav"),
    ("barney_attack", "barney/ba_attack2.wav"),
    // Half-Life's tiny 46 ms menu tick gives both boot and pause menus feedback
    // before any per-map bank exists. Navigation and confirm intentionally
    // share it: c3a2d leaves no SPU space for a second resident UI sample.
    ("menu_move", "common/menu1.wav"),
    // TEXTURETYPE_PlaySound CHAR_TEX_FLESH pair (dlls/sound.cpp): bullets
    // striking a living target thud instead of ricocheting. Crowbar keeps its
    // own cbar_hit sound, matching the SDK's crowbar exclusion.
    ("bullet_hit1", "weapons/bullet_hit1.wav"),
    ("bullet_hit2", "weapons/bullet_hit2.wav"),
    // The generic cbar_hit remains the quiet tool strike. GoldSrc layers this
    // material thump when TRACE_TEXTURE resolves CHAR_TEX_WOOD.
    ("wood_impact", "debris/wood1.wav"),
    // CCrowbar::Swing plays cbar_hitbod1-3 when the swing lands on anything
    // whose Classify() is neither CLASS_NONE nor CLASS_MACHINE -- the wet
    // thwack, never the metal dong the world hit uses.
    ("cbar_hitbod", "weapons/cbar_hitbod1.wav"),
    // The weapons' own sounds (ids 70..): what the tripmine, snark, hive hand,
    // Gluon Gun, rocket, crossbow bolt and thrown bodies play in the SDK
    // (tripmine.cpp, squeakgrenade.cpp, hornet.cpp, egon.cpp, rpg.cpp,
    // crossbow.cpp, ggrenade.cpp, satchel.cpp, handgrenade event). They sit at
    // the end so no earlier id moves, and `weapon_sound_owner` lets a map that
    // cannot hold the weapon yet give the bytes back to its own bank.
    ("mine_deploy", "weapons/mine_deploy.wav"),
    ("mine_activate", "weapons/mine_activate.wav"),
    ("sqk_hunt1", "squeek/sqk_hunt1.wav"),
    ("sqk_hunt2", "squeek/sqk_hunt2.wav"),
    ("sqk_hunt3", "squeek/sqk_hunt3.wav"),
    ("sqk_bite", "squeek/sqk_deploy1.wav"),
    ("sqk_blast", "squeek/sqk_blast1.wav"),
    ("egon_windup", "weapons/egon_windup2.wav"),
    ("egon_run", "weapons/egon_run3.wav"),
    ("egon_off", "weapons/egon_off1.wav"),
    ("hornet_fire", "agrunt/ag_fire1.wav"),
    ("hornet_buzz", "hornet/ag_buzz1.wav"),
    ("hornet_hit", "hornet/ag_hornethit1.wav"),
    ("rocket_fly", "weapons/rocket1.wav"),
    ("xbow_hit", "weapons/xbow_hit1.wav"),
    ("xbow_hitbod", "weapons/xbow_hitbod1.wav"),
    ("grenade_hit", "weapons/grenade_hit1.wav"),
    ("satchel_bounce", "weapons/g_bounce2.wav"),
    ("grenade_pin", "weapons/gren_cock1.wav"),
    // The HUD's selection click (cl_dll ammo.cpp: the attack that confirms a pick in
    // the weapon menu); L1/R1 pick and confirm in one press.
    ("wpn_select", "common/wpn_select.wav"),
];

/// How long a sound may run, in milliseconds, where the original is longer than
/// the SPU RAM is worth (the tails of three long, fading sounds). The cut
/// fades out over its last 60 ms.
const CORE_TRIMS: [(&str, usize); 3] = [
    ("egon_windup", 1300),
    ("egon_off", 1000),
    ("rocket_fly", 1300),
];

/// Core sounds from before the weapons' own (ids 0..69): the reference the
/// previous cooker's budgets are measured against.
const PREVIOUS_CORE_IDS: usize = 70;

/// Viewmodels whose banks the Hazard Course can need: its weapons are the
/// crowbar (no bank) and the MP5.
const TRAINING_VIEWMODELS: [usize; 1] = [2];

/// Move each weapon's own sounds (`hl_format::weapon_audio`) out of the core
/// blobs into one bank chunk per viewmodel, leaving a one-block silence at the
/// moved ids (the numbering is stable), and return the SPU bytes the bank
/// region must hold: the largest bank, and the largest of the Hazard Course's.
fn bank_weapon_sounds(blobs: &mut [Vec<u8>], dir: &Path) -> Result<(usize, usize)> {
    let silence = cook_psau(&silent_source(), 5_000, false);
    let (mut full, mut training) = (0usize, 0usize);
    for (wm, ids) in weapon_audio::BANK_IDS.iter().enumerate() {
        if ids.is_empty() {
            continue;
        }
        let bank: Vec<Vec<u8>> = ids.iter().map(|&id| blobs[id as usize].clone()).collect();
        let bytes: usize = bank
            .iter()
            .map(|b| weapon_audio::spu_bytes(b.len() - 32))
            .sum();
        full = full.max(bytes);
        if TRAINING_VIEWMODELS.contains(&wm) {
            training = training.max(bytes);
        }
        let chunk = weapon_audio::BANK_CHUNK_BASE as usize + wm;
        let pack = hsfx(&bank);
        fs::write(dir.join(format!("chunk_{chunk}.psxa")), &pack)?;
        println!(
            "sfx bank: viewmodel {wm}: ids {ids:?}, {bytes} B of SPU RAM, {} B -> chunk_{chunk}",
            pack.len()
        );
    }
    for ids in weapon_audio::BANK_IDS {
        for &id in ids {
            blobs[id as usize] = silence.clone();
        }
    }
    Ok((full, training))
}

/// The core's last entry: `bytes` of SPU RAM the weapon banks stream into.
fn region_blob(bytes: usize) -> Vec<u8> {
    let blocks = bytes / 16;
    psx_audio_cook::psau(5_000, blocks * 28, &vec![0u8; blocks * 16])
}

/// Resident rate per core id. These are the rates the core has always used;
/// the encoder change keeps every core size the same and only changes how
/// the bytes are spent.
fn resident_rate(id: &str, source_rate: u32) -> u32 {
    if matches!(
        id,
        "wood_impact" | "wood_break" | "cbar_hitbod" | "cbar_hit"
    ) {
        // Short noisy transients (wood splinter, both crowbar impacts)
        // remain clear at 4 kHz. Keeping them there is the smallest
        // quality-neutral saving that leaves c3a2d's full mandatory
        // dialogue bank inside physical SPU RAM -- adding cbar_hitbod at
        // any higher tier pushes that map over its budget. Buttons and the
        // two continuous chargers retain 5 kHz.
        4_000
    } else if matches!(
        id,
        "sqk_bite" | "egon_windup" | "egon_run" | "egon_off" | "rocket_fly" | "grenade_pin"
    ) {
        // Long, soft or rumbling: 4 kHz keeps the body of them.
        4_000
    } else if matches!(
        id,
        "sqk_hunt1"
            | "sqk_hunt2"
            | "sqk_hunt3"
            | "hornet_buzz"
            | "hornet_hit"
            | "grenade_hit"
            | "satchel_bounce"
    ) {
        // Short squeaks, buzzes and knocks.
        5_000
    } else if matches!(id, "sqk_blast" | "hornet_fire" | "xbow_hitbod") {
        6_000
    } else if matches!(id, "mine_deploy" | "mine_activate" | "xbow_hit") {
        // Clicks and thuds with some top to them.
        8_000
    } else if id == "gauss_charge" {
        // A low hum that loops for as long as the charge is held: 5 kHz keeps
        // all of it in about 5 KB of the weapon's bank.
        5_000
    } else if id.starts_with("charger_") || id == "button" {
        // The two continuous charger beds are long enough that the ordinary
        // SFX rate would crowd the largest per-map dialogue bank out of SPU
        // RAM. Their mechanical/noise character survives 5 kHz cleanly.
        5_000
    } else if matches!(
        id,
        "ammo_pickup"
            | "healthkit"
            | "health_deny"
            | "suit_deny"
            | "reload_357"
            | "reload_xbow"
            | "mp5_clip_release"
            | "mp5_clip_insert"
            | "reload_glock"
            | "reload_shotgun_alt"
            | "shotgun_pump"
            | "barney_attack"
            | "menu_move"
            | "bullet_hit1"
            | "bullet_hit2"
            | "dry"
            | "flashlight"
            | "wpn_select"
    ) {
        // These short, noisy/mechanical cues tolerate the same compact
        // rate as the charger beds. This saves enough resident SPU RAM for
        // c3a2d's unusually large dialogue roster without dropping a line.
        5_000
    } else if source_rate >= 22_050 {
        11_025
    } else {
        8_000
    }
}

/// Level (dB) a core sound may lose to its resident rate's low-pass before
/// the rate counts as erasing it.
pub(crate) const CORE_LEVEL_LIMIT_DB: f64 = -6.0;
/// Highest and lowest rate a suit voice word is cooked at (the lowest that keeps
/// the recording's energy wins).
pub(crate) const HEV_RATE_TOP: u32 = 8_000;
pub(crate) const HEV_RATE_FLOOR: u32 = 3_200;
/// Level a raised core sound is brought back to.
const CORE_LEVEL_TARGET_DB: f64 = -3.0;
/// Highest rate a core sound is raised to (the core's own top rate).
const CORE_RAISE_CAP: u32 = 11_025;

/// Energy (dB) of `source` that survives the resampler's low-pass at each
/// of `rates`: the power spectrum weighted by the filter's passband, rolloff
/// and stop, over the whole sound.
fn levels_kept_db(source: &Source, rates: &[u32]) -> Vec<f64> {
    let wav = &source.wav;
    let frame = ((wav.rate as f64 * 0.023).max(64.0).round() as usize).next_power_of_two();
    let mut power = vec![0.0f64; frame / 2 + 1];
    for spectrum in psx_audio_cook::metrics::stft_power(&wav.samples, frame) {
        for (sum, p) in power.iter_mut().zip(&spectrum) {
            *sum += p;
        }
    }
    let total: f64 = power.iter().sum();
    rates
        .iter()
        .map(|&rate| {
            if rate >= wav.rate || total <= 0.0 {
                return 0.0;
            }
            let nyq = rate as f64 / 2.0;
            let pass = nyq * psx_audio_cook::resample::ROLLOFF;
            let kept: f64 = power
                .iter()
                .enumerate()
                .map(|(k, p)| {
                    let f = k as f64 * wav.rate as f64 / frame as f64;
                    let h = if f <= pass {
                        1.0
                    } else if f >= nyq {
                        0.0
                    } else {
                        (nyq - f) / (nyq - pass)
                    };
                    p * h * h
                })
                .sum();
            10.0 * (kept.max(1e-12) / total).log10()
        })
        .collect()
}

/// Level (dB) of `source` cooked at `rate` and played through the SPU model,
/// against the same cook at the source's own rate (RMS over one pass; the
/// encoder's gain follows the source's peak, so it cancels).
fn played_level_db(source: &Source, rate: u32, looping: bool) -> f64 {
    let rms_at = |rate: u32| {
        let mut options = CookOptions::one_shot(rate);
        options.looping = looping_mode(looping);
        let played = psx_audio_cook::playback(&psx_audio_cook::cook(&source.wav, &options));
        (played.iter().map(|v| v * v).sum::<f64>() / played.len().max(1) as f64).sqrt()
    };
    let (a, b) = (rms_at(rate), rms_at(source.wav.rate));
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    20.0 * (a / b).log10()
}

pub(crate) fn level_kept_db(source: &Source, rate: u32) -> f64 {
    levels_kept_db(source, &[rate])[0]
}

/// The rate a core sound is cooked at: its resident rate, unless that rate's
/// low-pass removes most of the sound. The resident rates were chosen for
/// the old nearest-sample cook, which folded a sound's highs back into the
/// band, so a click stayed as loud (at the wrong pitch); band-limited, the
/// same rate can leave little of it. A sound whose resident rate keeps less
/// than `CORE_LEVEL_LIMIT_DB` of its energy moves to the lowest rate that
/// keeps `CORE_LEVEL_TARGET_DB`, at most `CORE_RAISE_CAP` (the SPU RAM comes
/// out of the per-map banks, whose allocator absorbs it).
fn core_rate(source: &Source, resident: u32) -> u32 {
    if level_kept_db(source, resident) >= CORE_LEVEL_LIMIT_DB {
        return resident;
    }
    let cap = CORE_RAISE_CAP.min(source.wav.rate);
    psx_audio_cook::rate::LADDER
        .iter()
        .rev()
        .copied()
        .filter(|&rate| rate > resident && rate <= cap)
        .find(|&rate| level_kept_db(source, rate) >= CORE_LEVEL_TARGET_DB)
        .unwrap_or(cap.max(resident))
}

/// Size of a core chunk (3000, 3050 or 3051) as the previous cooker built
/// it: every kept sound at its resident rate, the rest one silent block.
/// That is the budget the previous cooker left the per-map banks, and so the
/// budget of the no-regression reference, not the current core, which grows
/// where `core_rate` raises a sound.
fn previous_core_bytes(sound: &Path, chunk: u32) -> Result<usize> {
    let mut bytes = 8 + PREVIOUS_CORE_IDS * 8;
    for (index, (id, relative)) in SOUNDS.iter().enumerate().take(PREVIOUS_CORE_IDS) {
        let kept = match chunk {
            3050 => light_profile_keeps(index),
            3051 => training_weapon_profile_keeps(index),
            _ => true,
        };
        bytes += if kept {
            let source = read_source(&sound.join(relative))?;
            psau_size(
                &source,
                resident_rate(id, source.wav.rate),
                id.starts_with("charger_"),
            )
        } else {
            psau_size(&silent_source(), 5_000, false)
        };
    }
    Ok(bytes)
}

/// One silent block: what a profile keeps for a core sound it cannot emit.
fn silent_source() -> Source {
    Source {
        wav: Wav {
            rate: 5_000,
            samples: vec![0.0; 28],
            loop_start: None,
            loop_end: None,
            bits: 16,
        },
        has_loop_metadata: false,
    }
}

pub fn build_sfx(sound: &Path, output: &Path) -> Result<()> {
    let sources: Vec<Source> = SOUNDS
        .iter()
        .map(|(id, relative)| read_core_source(&sound.join(relative), id))
        .collect::<Result<_>>()?;
    let rates: Vec<u32> = SOUNDS
        .iter()
        .zip(&sources)
        .map(|((id, _), source)| {
            let resident = resident_rate(id, source.wav.rate);
            let rate = core_rate(source, resident);
            if rate != resident {
                println!(
                    "sfx core: {id} raised {resident} -> {rate} Hz (keeps {:.1} dB of its energy at {resident}, {:.1} at {rate})",
                    level_kept_db(source, resident),
                    level_kept_db(source, rate)
                );
            }
            rate
        })
        .collect();
    let jobs: Vec<(&Source, u32, bool)> = SOUNDS
        .iter()
        .zip(&sources)
        .zip(&rates)
        .map(|(((id, _), source), &rate)| {
            (
                source,
                rate,
                // The runtime owns the charger beds through a reserved voice
                // and needs them as hardware loops; the Tau Cannon's charge hum
                // (pulsemachine, a whole-sample loop in the original) holds the
                // bank's voice the same way until it is stopped.
                id.starts_with("charger_") || *id == "gauss_charge",
            )
        })
        .collect();
    let mut blobs = cook_parallel(&jobs);
    // The suit's bell, "health critical" and "near death" were resident in
    // every map. The suit voice block (hev.rs) speaks the last two, from the
    // per-map chunk and at a rate that fits it, so the ids stay (stable
    // numbering) but hold one silent block.
    let retired = cook_psau(&silent_source(), 5_000, false);
    for (index, (id, _)) in SOUNDS.iter().enumerate() {
        if RETIRED_TO_SUIT_VOICE.contains(id) {
            blobs[index] = retired.clone();
        }
    }
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    let dir = output.parent().unwrap_or_else(|| Path::new("."));
    let (region_full, region_training) = bank_weapon_sounds(&mut blobs, dir)?;
    assert_eq!(blobs.len(), weapon_audio::REGION_ENTRY);
    blobs.push(region_blob(region_full));
    let pack = hsfx(&blobs);
    fs::write(output, &pack)?;
    println!(
        "sfx pack: {} samples, {} bytes -> {}",
        blobs.len(),
        pack.len(),
        output.display()
    );

    // The complete combat bank remains the default. Anomalous Materials and
    // Hazard Course cannot emit most of it, so loading all 284 KB there merely
    // forces narration into telephone-rate ADPCM. Keep the 68 stable runtime
    // ids, replacing unreachable entries with a one-block silent PSAU.
    let silence = cook_psau(&silent_source(), 5_000, false);
    let anomalous: Vec<Vec<u8>> = blobs
        .iter()
        .enumerate()
        .map(|(id, blob)| {
            if light_profile_keeps(id) {
                blob.clone()
            } else {
                silence.clone()
            }
        })
        .collect();
    let training: Vec<Vec<u8>> = blobs
        .iter()
        .enumerate()
        .map(|(id, blob)| {
            if training_weapon_profile_keeps(id) {
                blob.clone()
            } else {
                silence.clone()
            }
        })
        .collect();
    let (mut anomalous, mut training) = (anomalous, training);
    // The lightweight profile holds no weapon, so its bank region is one block;
    // the Hazard Course's holds the MP5's bank.
    // Entries past the original ids (the weapons' own, which need no bank here)
    // stay out of both packs, and the Hazard Course's ends in its region.
    anomalous.truncate(weapon_audio::CORE_IDS);
    training.truncate(weapon_audio::CORE_IDS);
    training.push(region_blob(region_training));
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    for (chunk, label, profile) in [
        (3050, "narrative/lightweight", anomalous),
        (3051, "Hazard Course weapons", training),
    ] {
        let profile = hsfx(&profile);
        let path = parent.join(format!("chunk_{chunk}.psxa"));
        fs::write(&path, &profile)?;
        println!(
            "sfx profile: {label}: {} bytes -> {}",
            profile.len(),
            path.display()
        );
    }
    Ok(())
}

fn light_profile_keeps(id: usize) -> bool {
    matches!(
        id,
        9 | 10
            | 12
            | 13
            | 16..=19
            | 22..=26
            | 28
            | 30
            | 31
            | 34
            | 35
            | 43
            | 45..=49
            | 53..=56
            | 64..=67
    )
}

fn training_weapon_profile_keeps(id: usize) -> bool {
    light_profile_keeps(id) || matches!(id, 1 | 7 | 8 | 27 | 50 | 59 | 60 | 63 | 68)
}

/// The core profile a map loads. Black Mesa Inbound (0..=5) and Anomalous
/// Materials (6..=11) come before the first weapon, so neither carries the
/// combat bank.
fn resident_core_chunk(map_index: usize) -> u32 {
    if map_index <= 11 || (96..=97).contains(&map_index) {
        3050
    } else if map_index >= 98 {
        3051
    } else {
        3000
    }
}

/// The core the previous cooker loaded on a map, whose budget the no-regression
/// reference is measured against (the tram maps then held the combat bank).
fn reference_core_chunk(map_index: usize) -> u32 {
    if (6..=11).contains(&map_index) || (96..=97).contains(&map_index) {
        3050
    } else if map_index >= 98 {
        3051
    } else {
        3000
    }
}

/// Whether a sentence's `_comma`/`_period` pauses are banked. Off: with them the
/// suit logon (HEV_AAx, nine pauses) costs c1a0d about 10 KB, which took four of
/// its step and fear samples (voice cook g1v3, 12-01). Manny's sound rule: a new
/// sound does not cut the others, so its cost is recorded instead.
const VOX_PAUSES: bool = false;

/// sentences.txt as VOX reads it, pause words included, or `None` when the
/// install has none.
pub(crate) fn original_sentences(valve: &Path) -> Result<Option<HashMap<String, Vec<String>>>> {
    let path = valve.join("sound/sentences.txt");
    if !path.exists() {
        return Ok(None);
    }
    let text: String = fs::read(path)?.iter().map(|&b| b as char).collect();
    Ok(Some(parse_sentences(&text)))
}

/// A sentence word in one spelling: its path below `sound/` and its VOX
/// parameters, if any, as [`parse_sentences`] writes them.
pub(crate) fn canonical_word(word: &str) -> String {
    format!(
        "{}{}",
        normalized_sound_path(word),
        VoxParams::of_word(word).suffix()
    )
}

fn load_sentences(valve: &Path) -> Result<HashMap<String, Vec<String>>> {
    let path = valve.join("sound/sentences.txt");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let text: String = fs::read(path)?.iter().map(|&b| b as char).collect();
    let mut sentences = parse_sentences(&text);
    // A pause word plays nothing where its directory has no `_comma`/`_period`.
    // The pauses are left out of the banks for now ([`VOX_PAUSES`]).
    let sound = valve.join("sound");
    for words in sentences.values_mut() {
        words.retain(|w| {
            let file = normalized_sound_path(w);
            let pause = file.rsplit('/').next().is_some_and(|f| f.starts_with('_'));
            !pause || (VOX_PAUSES && sound.join(&file).is_file())
        });
    }
    Ok(sentences)
}

/// A sentence word's playback parameters (GoldSrc VOX: `(p102)` pitch,
/// `(v60)` volume, `(s10)` start and `(e95)` end in percent of the word,
/// `(t30)` time compression in percent).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct VoxParams {
    pitch: u32,
    volume: u32,
    start: u32,
    end: u32,
    time: u32,
}

const VOX_DEFAULT: VoxParams = VoxParams {
    pitch: 100,
    volume: 100,
    start: 0,
    end: 100,
    time: 0,
};

impl VoxParams {
    /// Apply the commands of one `( ... )` group over `self`.
    fn read(mut self, group: &str) -> Self {
        let bytes = group.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let command = bytes[i];
            i += 1;
            if !matches!(command, b'p' | b'v' | b's' | b'e' | b't') {
                continue;
            }
            let digits = bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits == 0 {
                continue;
            }
            let n: u32 = group[i..i + digits].parse().unwrap_or(0);
            i += digits;
            match command {
                b'p' => self.pitch = n.clamp(1, 65_535),
                b'v' => self.volume = n.min(65_535),
                b's' => self.start = n.min(100),
                b'e' => self.end = n.min(100),
                _ => self.time = n.min(100),
            }
        }
        self
    }

    /// The suffix a word path carries for these parameters (none at the default).
    fn suffix(&self) -> String {
        if *self == VOX_DEFAULT {
            return String::new();
        }
        format!(
            "#p{},v{},s{},e{},t{}",
            self.pitch, self.volume, self.start, self.end, self.time
        )
    }

    /// The parameters of a word path written by [`parse_sentences`].
    fn of_word(word: &str) -> Self {
        word.split_once('#')
            .map_or(VOX_DEFAULT, |(_, params)| VOX_DEFAULT.read(params))
    }
}

/// sentences.txt as GoldSrc's VOX reads it: one directory per sentence (up to
/// the last `/`, `vox/` when there is none), words split at spaces, commas and
/// periods; a comma or period inside the line is a `_comma` / `_period` pause
/// word from the same directory (left out when that directory has none, see
/// [`concat_sources`]); a `( ... )` group attached to a word sets that word's
/// parameters over the current defaults, a group on its own sets new defaults
/// for the words after it. A word with parameters keeps them as a `#` suffix on
/// its path ([`VoxParams::suffix`]).
fn parse_sentences(text: &str) -> HashMap<String, Vec<String>> {
    let mut result = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let Some((name, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let rest = rest.trim().trim_start_matches('/');
        let (dir, body) = match rest.rfind('/') {
            Some(at) => (&rest[..=at], &rest[at + 1..]),
            None => ("vox/", rest),
        };
        let mut defaults = VOX_DEFAULT;
        let mut wavs = Vec::new();
        let bytes = body.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            // One token: a word with an optional attached group, or a group alone.
            let start = i;
            while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'.' | b',' | b'(') {
                i += 1;
            }
            let word = &body[start..i];
            let mut params = defaults;
            if i < bytes.len() && bytes[i] == b'(' {
                let close = body[i..].find(')').map_or(bytes.len(), |c| i + c);
                params = defaults.read(&body[i + 1..close]);
                i = (close + 1).min(bytes.len());
            }
            if word.is_empty() {
                defaults = params;
            } else {
                wavs.push(format!("{dir}{word}.wav{}", params.suffix()));
            }
            // A comma or period before more text is a pause word.
            if i < bytes.len() && matches!(bytes[i], b'.' | b',') && i + 1 < bytes.len() {
                let pause = if bytes[i] == b'.' {
                    "_period"
                } else {
                    "_comma"
                };
                wavs.push(format!("{dir}{pause}.wav{}", defaults.suffix()));
            }
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'.' | b',') {
                i += 1;
            }
        }
        if !wavs.is_empty() {
            result.insert(name.to_ascii_uppercase(), wavs);
        }
    }
    result
}

fn push_voice_key(
    result: &mut Vec<MapAudioKey>,
    seen: &mut HashSet<String>,
    key: String,
    wavs: Vec<String>,
    class: MapAudioClass,
) {
    if seen.insert(key.clone()) {
        result.push(MapAudioKey { key, wavs, class });
    } else if class == MapAudioClass::Dialogue {
        // An authored line can share a sentence with autonomous chatter. It
        // must inherit authored priority so the allocator never sacrifices a
        // scripted sequence merely because the same key was discovered first.
        if let Some(existing) = result.iter_mut().find(|entry| entry.key == key) {
            existing.class = MapAudioClass::Dialogue;
        }
    }
}

fn spawnflags(entity: &HashMap<String, String>) -> u32 {
    entity
        .get("spawnflags")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0)
}

fn has_value(entity: &HashMap<String, String>, key: &str) -> bool {
    entity
        .get(key)
        .is_some_and(|value| !value.trim().is_empty())
}

/// Names something in the map can fire (lower case): every keyvalue of every
/// entity but its own `targetname`, and every multi_manager key less its `#n`
/// suffix. Wider than what fires (a `killtarget` counts), so a sound it lets
/// through may still be unreachable, never the other way round.
fn fired_names(entities: &[HashMap<String, String>], events: &HashSet<String>) -> HashSet<String> {
    let mut out = events.clone();
    for entity in entities {
        let manager = entity.get("classname").map(String::as_str) == Some("multi_manager");
        for (key, value) in entity {
            if key != "targetname" {
                out.insert(value.trim().to_ascii_lowercase());
            }
            if manager {
                let name = key.split('#').next().unwrap_or(key);
                out.insert(name.trim().to_ascii_lowercase());
            }
        }
    }
    out
}

/// Whether an entity that plays when it is triggered can ever be triggered: it
/// has a name something fires.
fn is_fired(entity: &HashMap<String, String>, fired: &HashSet<String>) -> bool {
    entity
        .get("targetname")
        .map(|name| name.trim().to_ascii_lowercase())
        .is_some_and(|name| !name.is_empty() && fired.contains(&name))
}

/// Whether the map can make this entity's sound play at all (the bank audit:
/// a sample only something that never plays asks for is not banked).
/// CAmbientGeneric::Spawn starts a looping sound that is not start-silent (16);
/// anything else plays on a trigger. CScriptedSentence::Spawn runs a sentence
/// without a name by itself, a named one on a trigger.
fn entity_sound_can_play(entity: &HashMap<String, String>, fired: &HashSet<String>) -> bool {
    match entity.get("classname").map(String::as_str) {
        Some("ambient_generic") => {
            let flags = spawnflags(entity);
            (flags & 32 == 0 && flags & 16 == 0) || is_fired(entity, fired)
        }
        Some("scripted_sentence") => !has_value(entity, "targetname") || is_fired(entity, fired),
        _ => true,
    }
}

fn voice_keys(
    _valve: &Path,
    map: &Path,
    map_index: u16,
    sentences: &HashMap<String, Vec<String>>,
    audit: Option<&HashSet<String>>,
) -> Result<Vec<MapAudioKey>> {
    const VOICE_DIRS: [&str; 8] = [
        "barney/",
        "scientist/",
        "gman/",
        "hgrunt/",
        "tride/",
        "vox/",
        "fvox/",
        "holo/",
    ];
    let entities = bsp_entities(map)?;
    let fired = fired_names(&entities, audit.unwrap_or(&HashSet::new()));
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    prepend_use_replies(&entities, sentences, &mut seen, &mut result)?;
    // Extra refusals travel with the room. Preserve all original HSFX IDs
    // and allocation floors, including the autonomous speech prefix.
    result.retain(|entry| !entry.key.contains(":decline:"));
    // Hazard Course narration is the primary information channel. Generic
    // predisaster small talk otherwise forces t0a0 down to the 2.4 kHz
    // emergency profile even though that chatter is not part of the course.
    let is_training = map
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.starts_with("t0"));
    if !is_training {
        let mut chatter = Vec::new();
        prepend_scientist_dialogue_keys(&entities, map_index, sentences, &mut seen, &mut chatter);
        result.extend(chatter.into_iter().map(|(key, wavs)| MapAudioKey {
            key,
            wavs,
            class: MapAudioClass::Chatter,
        }));
    }
    // CItemSuit::MyTouch emits one of these sentence definitions directly;
    // it is not authored as a scripted_sentence entity, so discover it from
    // the pickup itself. Keeping the concatenated sentence in this map's
    // streamed voice bank avoids approximating the logon with two resident
    // fragments (and avoids spending scarce resident SPU RAM campaign-wide).
    for entity in &entities {
        let class = entity.get("classname").map(String::as_str);
        let is_suit = class == Some("item_suit")
            || (class == Some("world_items")
                && entity.get("type").map(String::as_str) == Some("45"));
        if !is_suit {
            continue;
        }
        let short = entity
            .get("spawnflags")
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(0)
            & 1
            != 0;
        let key = if short { "HEV_A0" } else { "HEV_AAX" };
        if let Some(wavs) = sentences.get(key) {
            push_voice_key(
                &mut result,
                &mut seen,
                key.to_string(),
                wavs.clone(),
                MapAudioClass::Dialogue,
            );
        }
    }
    for entity in entities {
        if audit.is_some() && !entity_sound_can_play(&entity, &fired) {
            continue;
        }
        match entity.get("classname").map(String::as_str) {
            Some("scripted_sentence") => {
                let key = entity
                    .get("sentence")
                    .map(|s| s.trim_start_matches('!').to_ascii_uppercase())
                    .unwrap_or_default();
                if let Some(wavs) = sentences.get(&key) {
                    push_voice_key(
                        &mut result,
                        &mut seen,
                        key,
                        wavs.clone(),
                        MapAudioClass::Dialogue,
                    );
                }
            }
            Some("ambient_generic") | Some("speaker") => {
                let message = entity.get("message").cloned().unwrap_or_default();
                if let Some(sentence) = message.strip_prefix('!') {
                    let key = sentence.to_ascii_uppercase();
                    if let Some(wavs) = sentences.get(&key) {
                        push_voice_key(
                            &mut result,
                            &mut seen,
                            key,
                            wavs.clone(),
                            MapAudioClass::Dialogue,
                        );
                    }
                    continue;
                }
                let normalized = normalized_sound_path(&message);
                if normalized.ends_with(".wav")
                    && VOICE_DIRS
                        .iter()
                        .any(|prefix| normalized.starts_with(prefix))
                {
                    push_voice_key(
                        &mut result,
                        &mut seen,
                        normalized.clone(),
                        vec![normalized],
                        MapAudioClass::Dialogue,
                    );
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

const BUTTON_SOUNDS: [&str; 26] = [
    "common/null.wav",
    "buttons/button1.wav",
    "buttons/button2.wav",
    "buttons/button3.wav",
    "buttons/button4.wav",
    "buttons/button5.wav",
    "buttons/button6.wav",
    "buttons/button7.wav",
    "buttons/button8.wav",
    "buttons/button9.wav",
    "buttons/button10.wav",
    "buttons/button11.wav",
    "buttons/latchlocked1.wav",
    "buttons/latchunlocked1.wav",
    "buttons/lightswitch2.wav",
    "buttons/button9.wav",
    "buttons/button9.wav",
    "buttons/button9.wav",
    "buttons/button9.wav",
    "buttons/button9.wav",
    "buttons/button9.wav",
    "buttons/lever1.wav",
    "buttons/lever2.wav",
    "buttons/lever3.wav",
    "buttons/lever4.wav",
    "buttons/lever5.wav",
];

const DOOR_MOVE_SOUNDS: [&str; 11] = [
    "common/null.wav",
    "doors/doormove1.wav",
    "doors/doormove2.wav",
    "doors/doormove3.wav",
    "doors/doormove4.wav",
    "doors/doormove5.wav",
    "doors/doormove6.wav",
    "doors/doormove7.wav",
    "doors/doormove8.wav",
    "doors/doormove9.wav",
    "doors/doormove10.wav",
];

const DOOR_STOP_SOUNDS: [&str; 9] = [
    "common/null.wav",
    "doors/doorstop1.wav",
    "doors/doorstop2.wav",
    "doors/doorstop3.wav",
    "doors/doorstop4.wav",
    "doors/doorstop5.wav",
    "doors/doorstop6.wav",
    "doors/doorstop7.wav",
    "doors/doorstop8.wav",
];

const PLAT_MOVE_SOUNDS: [&str; 14] = [
    "common/null.wav",
    "plats/bigmove1.wav",
    "plats/bigmove2.wav",
    "plats/elevmove1.wav",
    "plats/elevmove2.wav",
    "plats/elevmove3.wav",
    "plats/freightmove1.wav",
    "plats/freightmove2.wav",
    "plats/heavymove1.wav",
    "plats/rackmove1.wav",
    "plats/railmove1.wav",
    "plats/squeekmove1.wav",
    "plats/talkmove1.wav",
    "plats/talkmove2.wav",
];

const PLAT_STOP_SOUNDS: [&str; 9] = [
    "common/null.wav",
    "plats/bigstop1.wav",
    "plats/bigstop2.wav",
    "plats/freightstop1.wav",
    "plats/heavystop2.wav",
    "plats/rackstop1.wav",
    "plats/railstop1.wav",
    "plats/squeekstop1.wav",
    "plats/talkstop1.wav",
];

const TRACKTRAIN_SOUNDS: [&str; 7] = [
    "common/null.wav",
    "plats/ttrain1.wav",
    "plats/ttrain2.wav",
    "plats/ttrain3.wav",
    "plats/ttrain4.wav",
    "plats/ttrain6.wav",
    "plats/ttrain7.wav",
];

const FAN_SOUNDS: [&str; 6] = [
    "common/null.wav",
    "fans/fan1.wav",
    "fans/fan2.wav",
    "fans/fan3.wav",
    "fans/fan4.wav",
    "fans/fan5.wav",
];

/// CBreakable::Die's first sample per Materials value, as hl-bsp's table: none for
/// unbreakable glass (7) and matNone (9), rocks (8) as cinder block.
const BREAK_SOUNDS: [&str; 10] = [
    "debris/bustglass1.wav",
    "debris/bustcrate1.wav",
    "debris/bustmetal1.wav",
    "debris/bustflesh1.wav",
    "debris/bustconcrete1.wav",
    "debris/bustceiling.wav",
    "debris/bustmetal1.wav",
    "common/null.wav",
    "debris/bustconcrete1.wav",
    "common/null.wav",
];

/// The Materials value CBreakable::KeyValue keeps: anything outside 0..=9 is wood.
fn breakable_material(entity: &HashMap<String, String>) -> usize {
    let i = entity
        .get("material")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .map_or(0, |v| v.round() as i32);
    if (0..=9).contains(&i) {
        i as usize
    } else {
        1
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MapAudioClass {
    Dialogue,
    Chatter,
    OneShot,
    Loop,
}

struct MapAudioKey {
    key: String,
    wavs: Vec<String>,
    class: MapAudioClass,
}

fn normalized_sound_path(path: &str) -> String {
    // A sentence word's VOX parameters ride after `#` (parse_sentences).
    let path = path.split_once('#').map_or(path, |(file, _)| file);
    path.trim()
        // GoldSrc accepts both a leading slash and the `*` streaming marker
        // on ambient voice samples. Both refer to the same file below sound/.
        .trim_start_matches(['/', '\\', '*'])
        .to_ascii_lowercase()
}

fn is_voice_sound_path(path: &str) -> bool {
    let path = normalized_sound_path(path);
    path.ends_with(".wav")
        && [
            "barney/",
            "scientist/",
            "gman/",
            "hgrunt/",
            "tride/",
            "vox/",
            "fvox/",
            "holo/",
        ]
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

fn push_map_sound(
    result: &mut Vec<MapAudioKey>,
    seen: &mut HashSet<String>,
    path: &str,
    class: MapAudioClass,
) {
    let path = normalized_sound_path(path);
    if path.is_empty() || path == "common/null.wav" || !path.ends_with(".wav") {
        return;
    }
    let mode = if class == MapAudioClass::Loop {
        "loop"
    } else {
        "shot"
    };
    let key = format!("sfx:{mode}:{path}");
    if seen.insert(key.clone()) {
        result.push(MapAudioKey {
            key,
            wavs: vec![path],
            class,
        });
    }
}

fn prepend_use_replies(
    entities: &[HashMap<String, String>],
    sentences: &HashMap<String, Vec<String>>,
    seen: &mut HashSet<String>,
    result: &mut Vec<MapAudioKey>,
) -> Result<()> {
    // Keep direct-use replies ahead of autonomous chatter. Stable alias keys
    // let the runtime use the actual cooked ids, including authored overrides.
    for (class, tag, defaults) in [
        (
            "monster_barney",
            "barney",
            ["BA_OK0", "BA_WAIT4", "BA_POK2"],
        ),
        (
            "monster_scientist",
            "scientist",
            ["SC_OK7", "SC_WAIT6", "SC_POK1"],
        ),
    ] {
        let Some(actor) = entities
            .iter()
            .find(|entity| entity.get("classname").map(String::as_str) == Some(class))
        else {
            continue;
        };
        for (index, action) in ["start", "stop", "decline"].iter().enumerate() {
            let eligible = entities.iter().any(|entry| {
                entry.get("classname").map(String::as_str) == Some(class)
                    && (entry
                        .get("spawnflags")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(0)
                        & 256
                        != 0)
                        == (index == 2)
            });
            if !eligible {
                continue;
            }
            let authored = match index {
                0 => actor.get("UseSentence"),
                1 => actor.get("UnUseSentence"),
                _ => None,
            };
            let group = authored.map(|s| s.trim_start_matches('!').to_ascii_uppercase());
            let key = group
                .as_deref()
                .filter(|key| sentences.contains_key(*key))
                .map(str::to_owned)
                .or_else(|| {
                    group
                        .map(|group| format!("{group}0"))
                        .filter(|key| sentences.contains_key(key))
                })
                .unwrap_or_else(|| defaults[index].to_string());
            let alias = format!("use:{tag}:{action}");
            let mut add = |alias: String, key: &str| -> Result<()> {
                let wavs = sentences
                    .get(key)
                    .ok_or_else(|| format!("missing NPC use sentence {key}"))?;
                push_voice_key(result, seen, alias, wavs.clone(), MapAudioClass::Dialogue);
                Ok(())
            };
            add(alias.clone(), &key)?;
            if index == 2 {
                // Keep the base-disc line first, then the rest of the POK group.
                let (prefix, count) = if tag == "barney" {
                    ("BA_POK", 4)
                } else {
                    ("SC_POK", 5)
                };
                let mut offset = 1;
                for n in 0..count {
                    let variant = format!("{prefix}{n}");
                    if variant != key {
                        add(format!("{alias}:{offset}"), &variant)?;
                        offset += 1;
                    }
                }
            }
        }
    }
    Ok(())
}

fn stage_replies(
    valve: &Path,
    map: &Path,
    index: u16,
    sentences: &HashMap<String, Vec<String>>,
    planned: &[Planned<'_>],
    blobs: &mut [Vec<u8>],
    suit_bytes: usize,
) -> Result<Option<Vec<u8>>> {
    use hl_format::voice_window::EXTRA;
    let ids = |keep: fn(&str) -> bool| -> Vec<usize> {
        (0..planned.len())
            .filter(|&id| keep(&planned[id].entry.key))
            .collect()
    };
    let actors = bsp_entities(map)?;
    let mut base = ids(|key| key.ends_with(":decline"));
    if base.is_empty() {
        let name = map.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let Some(&(_, most_bytes)) = POST_TALK_MAPS.iter().find(|(map, _)| *map == name) else {
            return Ok(None);
        };
        base = ids(|key| key.starts_with("use:"));
        let incoming = post_talk_lines(valve, index, &actors, sentences, planned)?;
        if base.is_empty() || incoming.is_empty() {
            return Ok(None);
        }
        let mut staged = stage_lines(
            map, index, 2, 8_000, most_bytes, &base, incoming, planned, blobs,
        )?;
        // What the cap leaves, and on a map whose suit words ride in the room no more
        // than their allowance leaves, goes to the rest of the follow and stay groups,
        // at the rate the window's lines got and no longer than its slots.
        let mut room = most_bytes - staged.data.len();
        if let Some(&(_, allowance)) = SUIT_SPLIT_MAPS
            .iter()
            .chain(&SUIT_ROOM_MAPS)
            .find(|(map, _)| *map == name)
        {
            room = room.min(allowance.saturating_sub(SUIT_ROOM_OVERHEAD + suit_bytes));
        }
        reply_space::compact(index, name, &mut staged, blobs, &mut room);
        let members = reply_members(&actors, sentences);
        let mut sources: [Vec<Source>; REPLY_GROUPS] = Default::default();
        for (group, keys) in members.iter().enumerate() {
            for key in keys {
                sources[group].push(
                    concat_sources(valve, &sentences[key])?
                        .ok_or_else(|| format!("missing {key}"))?,
                );
            }
        }
        let sizes = sources.each_ref().map(|group| {
            group
                .iter()
                .map(|s| psau_size(s, staged.hz, false))
                .collect::<Vec<_>>()
        });
        let taken = fit_replies(&sizes, staged.slot_bytes + 16, room);
        let clips = std::array::from_fn(|group| {
            taken[group]
                .iter()
                .map(|&n| cook_psau(&sources[group][n], staged.hz, false))
                .collect::<Vec<_>>()
        });
        let before = staged.data.len();
        let mut data = crate::voice_window::append_replies(staged.data, &clips);
        smell::stage(valve, sentences, index, &mut data, staged.slot_bytes)?;
        for group in 0..REPLY_GROUPS {
            if members[group].is_empty() {
                continue;
            }
            let names: Vec<_> = taken[group]
                .iter()
                .map(|&n| members[group][n].as_str())
                .collect();
            let left: Vec<_> = (0..members[group].len())
                .filter(|n| !taken[group].contains(n))
                .map(|n| format!("{} {} B", members[group][n], sizes[group][n]))
                .collect();
            println!(
                "  room {index}: reply group {group} at {} Hz, staged {names:?}, no room for {left:?}",
                staged.hz
            );
        }
        println!(
            "  room {index}: further replies take {} B of the {room} B the cap and the suit leave, {} arena bytes",
            data.len() - before,
            data.len()
        );
        return Ok(Some(data));
    }
    let speakers = actors
        .iter()
        .filter(|a| {
            spawnflags(a) & 256 != 0
                && matches!(
                    a.get("classname").map(String::as_str),
                    Some("monster_scientist" | "monster_barney")
                )
        })
        .count();
    let mut replies = Vec::new();
    prepend_use_replies(&actors, sentences, &mut HashSet::new(), &mut replies)?;
    let mut incoming = Vec::new();
    for r in replies {
        if let Some((class, suffix)) = r.key.split_once(":decline:") {
            let group = usize::from(class == "use:scientist");
            let id = usize::from(EXTRA[group]) + suffix.parse::<usize>()? - 1;
            incoming.push((
                id,
                concat_sources(valve, &r.wavs)?.ok_or_else(|| format!("missing {}", r.key))?,
            ));
        }
    }
    // The final room and its kit are checked together by model_audit
    // after the BSP cook. Do not trust a previous build's arena margins.
    stage_lines(
        map,
        index,
        speakers,
        11_025,
        usize::MAX,
        &base,
        incoming,
        planned,
        blobs,
    )
    .map(|staged| Some(staged.data))
}

const REPLY_GROUPS: usize = hl_format::voice_window::reply::GROUPS;

/// The sentences of the groups a map's talk monsters answer +use from, less the one line
/// the map already has (`prepend_use_replies`): Barney's follow and stay, then the
/// scientist's (`hl_format::voice_window::reply`). CTalkMonster::PlaySentence draws from
/// the whole group (SENTENCEG_PlayRndSz) unless the map names one sentence with `!`.
fn reply_members(
    entities: &[HashMap<String, String>],
    sentences: &HashMap<String, Vec<String>>,
) -> [Vec<String>; REPLY_GROUPS] {
    let mut members: [Vec<String>; REPLY_GROUPS] = Default::default();
    for (speaker, class, groups, defaults) in [
        (
            0,
            "monster_barney",
            ["BA_OK", "BA_WAIT"],
            ["BA_OK0", "BA_WAIT4"],
        ),
        (
            1,
            "monster_scientist",
            ["SC_OK", "SC_WAIT"],
            ["SC_OK7", "SC_WAIT6"],
        ),
    ] {
        let of_class = |entity: &&HashMap<String, String>| {
            entity.get("classname").map(String::as_str) == Some(class)
        };
        let Some(actor) = entities.iter().find(of_class) else {
            continue;
        };
        // Only a talker who may follow answers with these (SF_MONSTER_PREDISASTER declines).
        if !entities
            .iter()
            .filter(of_class)
            .any(|entity| spawnflags(entity) & 256 == 0)
        {
            continue;
        }
        for (action, field) in ["UseSentence", "UnUseSentence"].iter().enumerate() {
            let authored = actor.get(*field);
            if authored.is_some_and(|name| name.starts_with('!')) {
                continue;
            }
            let group =
                authored.map_or(groups[action].to_string(), |name| name.to_ascii_uppercase());
            // The line the bank has: the group itself or its first member where the map
            // names one, else the port's default member.
            let resident = if authored.is_none() {
                defaults[action].to_string()
            } else if sentences.contains_key(&group) {
                continue;
            } else {
                format!("{group}0")
            };
            members[speaker * 2 + action] = (0..)
                .map(|n| format!("{group}{n}"))
                .take_while(|key| sentences.contains_key(key))
                .filter(|key| *key != resident)
                .collect();
        }
    }
    members
}

/// Which of each group's further members (`sizes`, complete PSAU bytes) the room takes:
/// none longer than a window slot's clip (`longest`), at most `reply::MOST` a group, and
/// all of them with the block's header within `room`. The groups take turns, the
/// scientist's first, each taking its shortest member not yet in, so every group gains a
/// second line before any gains a third. The result lists members in sentence order.
fn fit_replies(
    sizes: &[Vec<usize>; REPLY_GROUPS],
    longest: usize,
    room: usize,
) -> [Vec<usize>; REPLY_GROUPS] {
    use hl_format::voice_window::reply;
    let mut taken: [Vec<usize>; REPLY_GROUPS] = Default::default();
    let mut used = reply::HEADER;
    let mut open = [true; REPLY_GROUPS];
    while open.contains(&true) {
        for group in [2, 3, 0, 1] {
            let next = (0..sizes[group].len())
                .filter(|n| !taken[group].contains(n))
                .min_by_key(|&n| (sizes[group][n], n));
            match next {
                Some(n)
                    if open[group]
                        && taken[group].len() < usize::from(reply::MOST)
                        && sizes[group][n] <= longest
                        && used + sizes[group][n] <= room =>
                {
                    used += sizes[group][n];
                    taken[group].push(n);
                }
                _ => open[group] = false,
            }
        }
    }
    for group in &mut taken {
        group.sort_unstable();
    }
    taken
}

/// A room's speech window, the rate its lines were cooked at and the clip bytes (less
/// the PSAU's 16 beyond a slot) one of its SPU slots holds.
struct Staged {
    data: Vec<u8>,
    hz: u32,
    slot_bytes: usize,
}

/// The opening's maps after the disaster whose talk monsters bring their own lines
/// (`voice_window::talk`), and the most room arena those may take: what speech at 5500 Hz
/// needs, under the spare space the model audit reports (c1a1b 129 KB, c1a1f 182 KB).
/// Later rooms have to show the space first. c1a1b is held to 106 KB: the audit's
/// c1a1f->c1a1b row (actors carried in from c1a1f) leaves the weapon cache 888 B short
/// once the room takes a sixteenth reply (114464 B); fifteen (108272 B) fit.
/// Maps whose suit words are staged in the room arena (hev.rs), and the most arena
/// they may take: the room grows by that much, and every byte comes off the arena
/// tail the studio actors' packet stream borrows (main.rs, the actor pass), so the
/// allowance keeps that tail at or above the whole packet buffer (1432 slots of 14
/// words, 80192 B) and actors can never get less room than without it. The tail is
/// the model audit's weapon-cache margin less the face region's unused bytes, at
/// its smallest over the map's own load and every transition into it (model audit
/// with transitions, 16 Dec): c1a0d 214620 B (from c1a0), c1a0e 224876 B (from
/// c1a0b), c1a1a 352468 B (from c1a1), c1a1c 189968 B (from c1a1b), c1a2c 280868 B
/// (its own load and both ways in from c1a2b). The model audit checks the rule again on the cooked rooms. c1a0c
/// (79824 B), c1a2 (44312 B) and c1a2a (6852 B) are under the packet buffer, so
/// they stage nothing until their actor load is measured. c1a1 (102828 B) would
/// allow 22636 B, less than the words of the 9 sentences its SPU block keeps today,
/// so it keeps both stores (SUIT_SPLIT_MAPS).
/// Maps whose actor tail allows less than every wanted sentence's words: the words
/// an unstaged block keeps stay in SPU RAM, the rest are staged (`hev::split`), with
/// the same allowance rule. c1a1: 102828 B (its own load, model audit 16 Dec).
const SUIT_SPLIT_MAPS: [(&str, usize); 1] = [("c1a1", 102_828 - 80_192)];
const SUIT_ROOM_MAPS: [(&str, usize); 5] = [
    ("c1a0d", 214_620 - 80_192),
    ("c1a0e", 224_876 - 80_192),
    ("c1a1a", 352_468 - 80_192),
    ("c1a1c", 189_968 - 80_192),
    ("c1a2c", 280_868 - 80_192),
];
/// The window's table and footer, and the padding before the window and after
/// the words (each under 16 B), out of the allowance.
const SUIT_ROOM_OVERHEAD: usize =
    hl_format::voice_window::TABLE + hl_format::voice_window::FOOTER + 32;
const POST_TALK_MAPS: [(&str, usize); 4] = [
    ("c1a0c", 176 << 10),
    ("c1a1", 176 << 10),
    ("c1a1b", 106 << 10),
    ("c1a1f", 170 << 10),
];
/// Only the groups' shorter lines: they end within their speaker's 2.8 to 3.2 s, and more
/// of them fit.
const POST_TALK_SECONDS: f64 = 2.6;

/// The lines of the map's scientists and Barneys after the disaster. SENTENCEG_PlayRndSz
/// draws from the whole group; a map holds a few of each, and the next map the next few.
fn post_talk_lines(
    valve: &Path,
    index: u16,
    actors: &[HashMap<String, String>],
    sentences: &HashMap<String, Vec<String>>,
    planned: &[Planned<'_>],
) -> Result<Vec<(usize, Source)>> {
    use hl_format::voice_window::talk;
    let mut lines = Vec::new();
    for (speaker, class, tag) in [
        (0, "monster_scientist", "SC"),
        (talk::SPEAKER, "monster_barney", "BA"),
    ] {
        if !actors.iter().any(|a| {
            a.get("classname").map(String::as_str) == Some(class) && spawnflags(a) & 256 == 0
        }) {
            continue;
        }
        let mut add = |at: u8, key: &str, longest: f64| -> Result<bool> {
            let wavs = sentences
                .get(key)
                .ok_or_else(|| format!("missing sentence {key}"))?;
            let source = concat_sources(valve, wavs)?.ok_or_else(|| format!("missing {key}"))?;
            let fits = source.seconds() <= longest;
            if fits {
                lines.push((usize::from(talk::FIRST + speaker + at), source));
            }
            Ok(fits)
        };
        for (at, key) in [
            (talk::PLAYER_HURT, "CUREA"),
            (talk::PLAYER_HURT + 1, "CUREB"),
            (talk::PLAYER_HURT + 2, "CUREC"),
            (talk::WOUND, "WOUND0"),
            (talk::WOUND + 1, "MORTAL0"),
            (talk::STARE, "STARE1"),
        ] {
            add(at, &format!("{tag}_{key}"), f64::INFINITY)?;
        }
        let own: &[(u8, &str)] = if tag == "SC" {
            &[
                (talk::STOP, "STOP0"),
                (talk::SCARED, "PLFEAR0"),
                (talk::HEAL, "HEAL0"),
            ]
        } else {
            &[
                (talk::STOP, "STOP0"),
                (talk::SCARED, "SCARED0"),
                (talk::KILL, "KILL0"),
                (talk::HELLO, "HELLO0"),
                (talk::SHOT, "SHOT0"),
                (talk::MAD, "MAD0"),
            ]
        };
        for &(at, key) in own {
            let key = format!("{tag}_{key}");
            let wavs = sentences
                .get(&key)
                .ok_or_else(|| format!("missing sentence {key}"))?;
            if !planned.iter().any(|p| p.entry.wavs == *wavs) {
                add(at, &key, f64::INFINITY)?;
            }
        }
        for (at, wanted, group) in [
            (talk::IDLE, talk::IDLES, "IDLE"),
            (talk::QUESTION, talk::QUESTIONS, "QUESTION"),
            (talk::ANSWER, talk::ANSWERS, "ANSWER"),
        ] {
            let count = (0..)
                .take_while(|n| sentences.contains_key(&format!("{tag}_{group}{n}")))
                .count();
            let mut taken = 0;
            for n in 0..count {
                let n = (usize::from(index) * 5 + n) % count;
                if taken < wanted
                    && add(at + taken, &format!("{tag}_{group}{n}"), POST_TALK_SECONDS)?
                {
                    taken += 1;
                }
            }
            if taken < wanted {
                return Err(format!("{tag}_{group} has too few short lines").into());
            }
        }
    }
    Ok(lines)
}

/// Move the `base` lines and the `incoming` ones into the room's speech appendix, at the
/// best rate up to `best_hz` whose lines fit the sound memory `base` gives back and
/// `most_bytes` of the room's arena.
fn stage_lines(
    map: &Path,
    index: u16,
    speakers: usize,
    best_hz: u32,
    most_bytes: usize,
    base: &[usize],
    incoming: Vec<(usize, Source)>,
    planned: &[Planned<'_>],
    blobs: &mut [Vec<u8>],
) -> Result<Staged> {
    let lengths: Vec<_> = base.iter().map(|&i| blobs[i].len()).collect();
    let optional: Vec<_> = planned
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let e = p.entry;
            (i + 1 < blobs.len()
                && (e.class == MapAudioClass::Chatter
                    || (e.class == MapAudioClass::Dialogue && e.key.starts_with("HOLO_"))))
            .then_some((i, blobs[i].len()))
        })
        .collect();
    for hz in RATE_LADDER
        .into_iter()
        .filter(|r| (2400..=best_hz).contains(r))
    {
        let sizes: Vec<_> = incoming
            .iter()
            .map(|(_, s)| psau_size(s, hz, false))
            .collect();
        if let Some(pool) =
            crate::voice_window::plan(speakers, &lengths, &sizes, &optional, most_bytes)
        {
            let extra: Vec<_> = incoming
                .iter()
                .map(|(id, s)| (*id, cook_psau(s, hz, false)))
                .collect();
            let data = crate::voice_window::pack(index, &pool, blobs, base, &extra, region_blob);
            println!("  room {index}: {} staged replies at {hz} Hz, {} x {} B, {} SPU bytes recovered, {} arena bytes, moved {:?}",
                extra.len(), pool.slots, pool.slot_bytes, pool.freed - pool.slots * pool.slot_bytes, data.len(), pool.moved);
            return Ok(Staged {
                data,
                hz,
                slot_bytes: pool.slot_bytes,
            });
        }
    }
    Err(format!("{}: no speech window fits", map.display()).into())
}

fn map_audio_keys(
    valve: &Path,
    map: &Path,
    map_index: u16,
    sentences: &HashMap<String, Vec<String>>,
    audit: Option<&HashSet<String>>,
) -> Result<Vec<MapAudioKey>> {
    let mut result = voice_keys(valve, map, map_index, sentences, audit)?;
    let mut seen: HashSet<String> = result.iter().map(|entry| entry.key.clone()).collect();
    let entities = bsp_entities(map)?;
    let fired = fired_names(&entities, audit.unwrap_or(&HashSet::new()));
    let audit = audit.is_some();
    for entity in entities {
        let class = entity.get("classname").map(String::as_str).unwrap_or("");
        if audit && !entity_sound_can_play(&entity, &fired) {
            continue;
        }
        // The audit's lock rule: CBaseButton plays its locked sound only while a
        // master holds it; CBaseDoor::DoorTouch also when the door is named (a
        // button's target) and touchable (not SF_DOOR_USE_ONLY, 256).
        let is_door = matches!(class, "func_door" | "func_door_rotating" | "momentary_door");
        let locked_plays = !audit
            || has_value(&entity, "master")
            || (is_door && has_value(&entity, "targetname") && spawnflags(&entity) & 256 == 0);
        let locked = |table: &'static [&'static str]| -> &'static str {
            if locked_plays {
                ordinal_sound(&entity, "locked_sound", table)
            } else {
                "common/null.wav"
            }
        };
        // CBreakable::Die has no sound for unbreakable glass (7) or none (9), and a
        // func_pushable dies only when it is breakable (128).
        let material = breakable_material(&entity);
        let dies = !audit
            || (!matches!(material, 7 | 9)
                && (class == "func_breakable" || spawnflags(&entity) & 128 != 0));
        match class {
            "env_beverage" => push_map_sound(
                &mut result,
                &mut seen,
                "weapons/g_bounce3.wav",
                MapAudioClass::OneShot,
            ),
            "func_button" | "func_rot_button" | "momentary_rot_button" => {
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "sounds", &BUTTON_SOUNDS),
                    MapAudioClass::OneShot,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    locked(&BUTTON_SOUNDS),
                    MapAudioClass::OneShot,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "unlocked_sound", &BUTTON_SOUNDS),
                    MapAudioClass::OneShot,
                );
            }
            "func_door" | "func_door_rotating" | "momentary_door" => {
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "movesnd", &DOOR_MOVE_SOUNDS),
                    MapAudioClass::Loop,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "stopsnd", &DOOR_STOP_SOUNDS),
                    MapAudioClass::OneShot,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    locked(&BUTTON_SOUNDS),
                    MapAudioClass::OneShot,
                );
                // CBaseDoor::DoorActivate plays it each time the door opens.
                if class != "momentary_door" {
                    push_map_sound(
                        &mut result,
                        &mut seen,
                        ordinal_sound(&entity, "unlocked_sound", &BUTTON_SOUNDS),
                        MapAudioClass::OneShot,
                    );
                }
            }
            "func_plat" | "func_platrot" | "func_train" => {
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "movesnd", &PLAT_MOVE_SOUNDS),
                    MapAudioClass::Loop,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "stopsnd", &PLAT_STOP_SOUNDS),
                    MapAudioClass::OneShot,
                );
            }
            "func_tracktrain" => {
                push_map_sound(
                    &mut result,
                    &mut seen,
                    "plats/ttrain_start1.wav",
                    MapAudioClass::OneShot,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    ordinal_sound(&entity, "sounds", &TRACKTRAIN_SOUNDS),
                    MapAudioClass::Loop,
                );
                push_map_sound(
                    &mut result,
                    &mut seen,
                    "plats/ttrain_brake1.wav",
                    MapAudioClass::OneShot,
                );
            }
            "func_rotating" => {
                let path = entity
                    .get("message")
                    .filter(|value| !value.is_empty())
                    .map(String::as_str)
                    .unwrap_or_else(|| ordinal_sound(&entity, "sounds", &FAN_SOUNDS));
                push_map_sound(&mut result, &mut seen, path, MapAudioClass::Loop);
            }
            "func_breakable" | "func_pushable" if dies => {
                push_map_sound(
                    &mut result,
                    &mut seen,
                    BREAK_SOUNDS[material],
                    MapAudioClass::OneShot,
                );
            }
            "env_spark" | "env_debris" => push_map_sound(
                &mut result,
                &mut seen,
                "buttons/spark1.wav",
                MapAudioClass::OneShot,
            ),
            "ambient_generic" => {
                let path = entity.get("message").map(String::as_str).unwrap_or("");
                if !is_voice_sound_path(path) {
                    let spawnflags = entity
                        .get("spawnflags")
                        .and_then(|value| value.parse::<u32>().ok())
                        .unwrap_or(0);
                    let class = if spawnflags & 32 != 0 {
                        MapAudioClass::OneShot
                    } else {
                        MapAudioClass::Loop
                    };
                    push_map_sound(&mut result, &mut seen, path, class);
                }
            }
            _ => {}
        }
    }
    Ok(result)
}

fn ordinal_sound<'a>(entity: &HashMap<String, String>, key: &str, table: &'a [&str]) -> &'a str {
    let ordinal = entity
        .get(key)
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    table
        .get(ordinal)
        .copied()
        .unwrap_or_else(|| table.last().copied().unwrap_or("common/null.wav"))
}

fn count_sound(
    counts: &mut BTreeMap<String, (usize, HashSet<String>)>,
    family: &str,
    path: &str,
    map: &str,
) {
    if path.is_empty() || path.eq_ignore_ascii_case("common/null.wav") {
        return;
    }
    let entry = counts
        .entry(format!("{family:<16} {path}"))
        .or_insert_with(|| (0, HashSet::new()));
    entry.0 += 1;
    entry.1.insert(map.to_string());
}

/// Enumerate every map-authored mechanical and ambient sound selection in the
/// shipped campaign. This deliberately uses the same Rust BSP entity parser as
/// the production cooker, so the report also guards the extraction path.
pub fn audit_map_sounds(valve: &Path, map_list: &str) -> Result<()> {
    let mut counts = BTreeMap::<String, (usize, HashSet<String>)>::new();
    let mut per_map = BTreeMap::<String, (HashSet<String>, HashSet<String>)>::new();
    let mut entities_seen = 0usize;
    for map in map_list.split_whitespace() {
        let bsp = valve.join("maps").join(format!("{map}.bsp"));
        if !bsp.is_file() {
            continue;
        }
        for entity in bsp_entities(&bsp)? {
            entities_seen += 1;
            let class = entity.get("classname").map(String::as_str).unwrap_or("");
            match class {
                "func_button" | "func_rot_button" | "momentary_rot_button" => count_sound(
                    &mut counts,
                    "button",
                    ordinal_sound(&entity, "sounds", &BUTTON_SOUNDS),
                    map,
                ),
                "func_door" | "func_door_rotating" | "momentary_door" => {
                    count_sound(
                        &mut counts,
                        "door-move",
                        ordinal_sound(&entity, "movesnd", &DOOR_MOVE_SOUNDS),
                        map,
                    );
                    count_sound(
                        &mut counts,
                        "door-stop",
                        ordinal_sound(&entity, "stopsnd", &DOOR_STOP_SOUNDS),
                        map,
                    );
                }
                "func_plat" | "func_platrot" | "func_train" => {
                    count_sound(
                        &mut counts,
                        "plat-move",
                        ordinal_sound(&entity, "movesnd", &PLAT_MOVE_SOUNDS),
                        map,
                    );
                    count_sound(
                        &mut counts,
                        "plat-stop",
                        ordinal_sound(&entity, "stopsnd", &PLAT_STOP_SOUNDS),
                        map,
                    );
                }
                "func_tracktrain" => {
                    count_sound(
                        &mut counts,
                        "tracktrain",
                        ordinal_sound(&entity, "sounds", &TRACKTRAIN_SOUNDS),
                        map,
                    );
                    count_sound(&mut counts, "track-start", "plats/ttrain_start1.wav", map);
                    count_sound(&mut counts, "track-brake", "plats/ttrain_brake1.wav", map);
                }
                "func_rotating" => {
                    let path = entity
                        .get("message")
                        .filter(|value| !value.is_empty())
                        .map(String::as_str)
                        .unwrap_or_else(|| ordinal_sound(&entity, "sounds", &FAN_SOUNDS));
                    count_sound(&mut counts, "fan", path, map);
                }
                "ambient_generic" => {
                    let path = entity.get("message").map(String::as_str).unwrap_or("");
                    if path.to_ascii_lowercase().ends_with(".wav") {
                        let spawnflags = entity
                            .get("spawnflags")
                            .and_then(|value| value.parse::<u32>().ok())
                            .unwrap_or(0);
                        let family = if spawnflags & 32 != 0 {
                            "ambient-shot"
                        } else {
                            "ambient-loop"
                        };
                        count_sound(&mut counts, family, path, map);
                        let entry = per_map.entry(map.to_string()).or_default();
                        let normalized = path.trim_start_matches('/').to_ascii_lowercase();
                        if spawnflags & 32 != 0 {
                            entry.0.insert(normalized);
                        } else {
                            entry.1.insert(normalized);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    println!("GoldSrc sound audit: {entities_seen} entities");
    for (sound, (uses, maps)) in &counts {
        println!("{uses:4} uses  {:3} maps  {sound}", maps.len());
    }
    println!("{} distinct authored sound/family pairs", counts.len());
    let mut busiest: Vec<_> = per_map
        .iter()
        .map(|(map, (shots, loops))| (shots.len() + loops.len(), shots.len(), loops.len(), map))
        .collect();
    busiest.sort_unstable_by(|a, b| b.cmp(a));
    println!("busiest ambient maps (total / one-shot / loop):");
    for (total, shots, loops, map) in busiest.into_iter().take(20) {
        println!("  {map:<8} {total:3} / {shots:3} / {loops:3}");
    }
    Ok(())
}

#[inline]
fn predisaster_idle_variant(map_index: u16, actor_index: usize) -> usize {
    let actor = actor_index % 5;
    (actor * actor * 9 + actor * 7 + map_index as usize * 3 + 1) % 11
}

#[inline]
fn predisaster_question_variant(map_index: u16, actor_index: usize) -> usize {
    let parity_bias = if actor_index & 1 == 0 { 14 } else { 7 };
    (map_index as usize * 12 + parity_bias) % 18
}

#[inline]
fn scientist_answer_variant(map_index: u16, actor_index: usize) -> usize {
    let parity_bias = if actor_index & 1 == 0 { 2 } else { 13 };
    (map_index as usize * 3 + parity_bias) % 30
}

/// Prefix only the deterministic variants this map's standing scientists can
/// actually choose, in scientist entity order. The runtime derives the same
/// first-occurrence ids by scanning its existing prop roster. Pre-disaster
/// small talk is bounded to five idle statements, two questions, and two
/// answers per map so authored dialogue retains its SPU budget.
fn prepend_scientist_dialogue_keys(
    entities: &[HashMap<String, String>],
    map_index: u16,
    sentences: &HashMap<String, Vec<String>>,
    seen: &mut HashSet<String>,
    result: &mut Vec<(String, Vec<String>)>,
) {
    prepend_scientist_lines(entities, map_index, sentences, seen, result, true);
}

/// The lines only the seated scientists bring to `map`: what its pack gives up first when
/// the map's own audio cannot keep its floors (the manifest then says `seated:off`).
fn seated_only_keys(
    map: &Path,
    map_index: u16,
    sentences: &HashMap<String, Vec<String>>,
) -> Result<HashSet<String>> {
    let entities = bsp_entities(map)?;
    let (mut all, mut standing) = (Vec::new(), Vec::new());
    prepend_scientist_lines(
        &entities,
        map_index,
        sentences,
        &mut HashSet::new(),
        &mut all,
        true,
    );
    prepend_scientist_lines(
        &entities,
        map_index,
        sentences,
        &mut HashSet::new(),
        &mut standing,
        false,
    );
    Ok(all
        .into_iter()
        .map(|(key, _)| key)
        .filter(|key| !standing.iter().any(|(k, _)| k == key))
        .collect())
}

fn prepend_scientist_lines(
    entities: &[HashMap<String, String>],
    map_index: u16,
    sentences: &HashMap<String, Vec<String>>,
    seen: &mut HashSet<String>,
    result: &mut Vec<(String, Vec<String>)>,
    with_seated: bool,
) {
    let scientists: Vec<(usize, bool)> = entities
        .iter()
        .filter(|entity| entity.get("classname").map(String::as_str) == Some("monster_scientist"))
        .enumerate()
        .map(|(scientist_index, entity)| {
            let spawnflags = entity
                .get("spawnflags")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            (scientist_index, spawnflags & 256 != 0)
        })
        .collect();

    for &(scientist_index, predisaster) in &scientists {
        let variant = if predisaster {
            (map_index as usize * 5 + scientist_index * 2 + 5) % 7
        } else {
            (map_index as usize * 7 + scientist_index * 3 + 3) % 9
        };
        let prefix = if predisaster { "SC_PHELLO" } else { "SC_HELLO" };
        let key = format!("{prefix}{variant}");
        if let Some(wavs) = sentences.get(&key) {
            if seen.insert(key.clone()) {
                result.push((key, wavs.clone()));
            }
        }
    }

    for (prefix, variant) in [
        (
            "SC_PIDLE",
            predisaster_idle_variant as fn(u16, usize) -> usize,
        ),
        ("SC_PQUEST", predisaster_question_variant),
        ("SC_ANSWER", scientist_answer_variant),
    ] {
        for &(scientist_index, predisaster) in &scientists {
            if !predisaster {
                continue;
            }
            let key = format!("{prefix}{}", variant(map_index, scientist_index));
            if let Some(wavs) = sentences.get(&key) {
                if seen.insert(key.clone()) {
                    result.push((key, wavs.clone()));
                }
            }
        }
    }

    if !with_seated {
        return;
    }
    // Seated scientists (CSittingScientist, always pre-disaster) greet, talk and answer
    // too: their lines follow, in the same four groups, numbered on from the standing.
    let first_seated = scientists.len();
    let seated: Vec<usize> = entities
        .iter()
        .filter(|entity| {
            entity.get("classname").map(String::as_str) == Some("monster_sitting_scientist")
        })
        .enumerate()
        .map(|(j, _)| first_seated + j)
        .collect();
    let mut keys: Vec<String> = seated
        .iter()
        .map(|&index| format!("SC_PHELLO{}", (map_index as usize * 5 + index * 2 + 5) % 7))
        .collect();
    for (prefix, variant) in [
        (
            "SC_PIDLE",
            predisaster_idle_variant as fn(u16, usize) -> usize,
        ),
        ("SC_PQUEST", predisaster_question_variant),
        ("SC_ANSWER", scientist_answer_variant),
    ] {
        keys.extend(
            seated
                .iter()
                .map(|&index| format!("{prefix}{}", variant(map_index, index))),
        );
    }
    for key in keys {
        if let Some(wavs) = sentences.get(&key) {
            if seen.insert(key.clone()) {
                result.push((key, wavs.clone()));
            }
        }
    }
}

/// Quiet level a cut word edge may move over (16-bit scale), and how far.
const VOX_TRIM_QUIET: f64 = 512.0;
const VOX_TRIM_SCAN: usize = 255;

/// One word as VOX plays it: `start`/`end` cut the word at those percentages
/// (each cut edge then moves past up to 255 quiet samples, so it does not
/// click), `time` drops that share of the word in short slices spread over it
/// (the pitch stays), `volume` scales it, `pitch` plays it that much faster
/// and higher. The defaults leave the source untouched.
fn apply_vox_params(source: &mut Source, p: VoxParams) {
    if p == VOX_DEFAULT {
        return;
    }
    let rate = source.wav.rate.max(1);
    let x = &source.wav.samples;
    let n = x.len();
    if p.start > 0 || p.end < 100 {
        let mut s = (p.start as usize * n + 50) / 100;
        let mut e = if p.end <= p.start {
            n
        } else {
            (p.end as usize * n + 50) / 100
        };
        if p.start > 0 {
            let stop = (s + VOX_TRIM_SCAN).min(e);
            while s < stop && x[s].abs() <= VOX_TRIM_QUIET {
                s += 1;
            }
        }
        if e < n {
            let stop = e.saturating_sub(VOX_TRIM_SCAN).max(s);
            while e > stop && x[e - 1].abs() <= VOX_TRIM_QUIET {
                e -= 1;
            }
        }
        source.wav.samples = source.wav.samples[s.min(e)..e].to_vec();
    }
    if p.time > 0 {
        // Slices of 20 ms; slice i is kept while the kept share stays under 1 - t.
        let slice = (rate as usize / 50).max(1);
        let keep = 100 - p.time.min(99) as usize;
        let mut out = Vec::with_capacity(source.wav.samples.len() * keep / 100 + slice);
        for (i, chunk) in source.wav.samples.chunks(slice).enumerate() {
            if (i + 1) * keep / 100 > i * keep / 100 {
                out.extend_from_slice(chunk);
            }
        }
        source.wav.samples = out;
    }
    if p.volume != 100 {
        let gain = p.volume as f64 / 100.0;
        for v in &mut source.wav.samples {
            *v = (*v * gain).clamp(-32768.0, 32767.0);
        }
    }
    if p.pitch != 100 {
        let from = (rate as u64 * p.pitch as u64 / 100).max(1) as u32;
        source.wav.samples = Sinc::new().resample(&source.wav.samples, from, rate);
    }
    source.wav.loop_start = None;
    source.wav.loop_end = None;
}

/// A sentence's WAVs joined at the highest of their authored rates, each word
/// first shaped by its VOX parameters ([`apply_vox_params`]).
pub(crate) fn concat_sources(valve: &Path, wavs: &[String]) -> Result<Option<Source>> {
    let mut parts = Vec::with_capacity(wavs.len());
    for relative in wavs {
        let path = valve.join("sound").join(normalized_sound_path(relative));
        if !path.exists() {
            return Ok(None);
        }
        let mut part = read_source(&path)?;
        apply_vox_params(&mut part, VoxParams::of_word(relative));
        parts.push(part);
    }
    if parts.len() == 1 {
        return Ok(parts.pop());
    }
    let rate = parts.iter().map(|p| p.wav.rate).max().unwrap_or(11_025);
    let sinc = Sinc::new();
    let mut samples = Vec::new();
    let mut has_loop_metadata = false;
    for part in &parts {
        has_loop_metadata |= part.has_loop_metadata;
        if part.wav.rate == rate {
            samples.extend_from_slice(&part.wav.samples);
        } else {
            samples.extend(sinc.resample(&part.wav.samples, part.wav.rate, rate));
        }
    }
    Ok(Some(Source {
        wav: Wav {
            rate,
            samples,
            loop_start: None,
            loop_end: None,
            bits: 16,
        },
        has_loop_metadata,
    }))
}

/// Candidate rates, high to low. The allocator picks one per sample.
const RATE_LADDER: [u32; 18] = [
    11_025, 10_000, 9_000, 8_000, 7_000, 6_000, 5_500, 5_000, 4_500, 4_000, 3_600, 3_200, 2_800,
    2_400, 2_000, 1_800, 1_600, 1_400,
];

/// Highest and lowest rate a class may take.
fn class_range(class: MapAudioClass) -> (u32, u32) {
    match class {
        MapAudioClass::Dialogue => (11_025, 2_400),
        MapAudioClass::Chatter => (8_000, 2_400),
        MapAudioClass::OneShot => (11_025, 2_400),
        MapAudioClass::Loop => (8_000, 1_400),
    }
}

/// The rates `entry` may take: the class range, never above the source rate.
fn entry_ladder(class: MapAudioClass, source_rate: u32) -> Vec<u32> {
    let (top, floor) = class_range(class);
    let top = top.min(source_rate);
    let mut ladder: Vec<u32> = RATE_LADDER
        .iter()
        .copied()
        .filter(|&rate| rate < top && rate >= floor)
        .collect();
    ladder.insert(0, top);
    ladder
}

/// Monster vocalisations that are not under a speech directory but are the
/// Nihilanth's voice, weighted like speech.
fn is_monster_voice(path: &str) -> bool {
    let path = normalized_sound_path(path);
    [
        "nihilanth/",
        "x/x_pain",
        "x/x_laugh",
        "x/x_recharge",
        "x/x_attack",
        "x/x_die",
        "x/nih_die",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
}

/// How much a second of lost quality in `entry` matters to the allocator.
/// Speech carries the story, a monster's voice or attack cue carries gameplay,
/// ambient beds matter least.
fn class_weight(entry: &MapAudioKey) -> f64 {
    match entry.class {
        MapAudioClass::Dialogue => 4.0,
        MapAudioClass::Chatter => 2.0,
        MapAudioClass::OneShot if entry.wavs.iter().any(|w| is_monster_voice(w)) => 4.0,
        MapAudioClass::OneShot => 1.5,
        MapAudioClass::Loop => 1.0,
    }
}

/// The player's step families a map can play (hl_format::setpiece_audio
/// STEP_*): `@step_<family>` for every non-concrete materials.txt type on a face
/// a player can stand on (normal within 45 degrees of up; PM_CatagorizeTextureType
/// reads the texture straight below), and `@step_water` when a face is a water
/// surface (a `!` texture that is not lava or slime). Wood, computer and glass
/// floors step as concrete (PM_MapTextureTypeStepType's default).
fn step_classes(map: &Path) -> Result<HashSet<String>> {
    let data = fs::read(map)?;
    let rd = |o: usize| -> Option<[u8; 4]> { data.get(o..o + 4)?.try_into().ok() };
    let i32_at = |o: usize| rd(o).map_or(0, i32::from_le_bytes);
    let f32_at = |o: usize| rd(o).map_or(0.0, f32::from_le_bytes);
    let u16_at = |o: usize| {
        data.get(o..o + 2)
            .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    };
    let lump = |i: usize| (i32_at(4 + i * 8) as usize, i32_at(8 + i * 8) as usize);
    let mut materials: HashMap<String, u8> = HashMap::new();
    if let Some(valve) = map.parent().and_then(Path::parent) {
        if let Ok(text) = fs::read_to_string(valve.join("sound/materials.txt")) {
            for raw in text.lines() {
                let line = raw.split("//").next().unwrap_or("").trim();
                let mut fields = line.split_whitespace();
                let (Some(kind), Some(name)) = (fields.next(), fields.next()) else {
                    continue;
                };
                let key: String = name.chars().take(12).flat_map(char::to_uppercase).collect();
                materials.insert(key, kind.as_bytes()[0].to_ascii_uppercase());
            }
        }
    }
    let (tex_off, _) = lump(2);
    let n_tex = i32_at(tex_off).max(0) as usize;
    let tex_name = |t: usize| -> String {
        if t >= n_tex {
            return String::new();
        }
        let at = tex_off + i32_at(tex_off + 4 + t * 4) as usize;
        let raw = data.get(at..at + 16).unwrap_or(&[]);
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..end]).to_string()
    };
    let (planes, _) = lump(1);
    let (texinfo, _) = lump(6);
    let (faces, faces_len) = lump(7);
    let mut out = HashSet::new();
    for f in 0..faces_len / 20 {
        let at = faces + f * 20;
        let plane = u16_at(at) as usize;
        let side = u16_at(at + 2);
        let ti = u16_at(at + 10) as usize;
        let name = tex_name(i32_at(texinfo + ti * 40 + 32).max(0) as usize);
        let lower = name.to_ascii_lowercase();
        if lower.starts_with('!') && !lower.contains("lava") && !lower.contains("slime") {
            out.insert("@step_water".to_string());
            continue;
        }
        let nz = f32_at(planes + plane * 20 + 8) * if side != 0 { -1.0 } else { 1.0 };
        if nz < 0.7 {
            continue;
        }
        // The same name clean-up as PM_CatagorizeTextureType: `-0`/`+0` animation
        // prefixes, then one of `{ ! ~` or a space.
        let mut clean = name.as_str();
        if clean.starts_with('-') || clean.starts_with('+') {
            clean = clean.get(2..).unwrap_or("");
        }
        if clean
            .as_bytes()
            .first()
            .is_some_and(|b| matches!(*b, b'{' | b'!' | b'~' | b' '))
        {
            clean = clean.get(1..).unwrap_or("");
        }
        let key: String = clean
            .chars()
            .take(12)
            .flat_map(char::to_uppercase)
            .collect();
        let family = match materials.get(&key).copied() {
            Some(b'M') => "metal",
            Some(b'D') => "dirt",
            Some(b'V') => "vent",
            Some(b'G') => "grate",
            Some(b'T') => "tile",
            Some(b'S') => "slosh",
            _ => continue,
        };
        out.insert(format!("@step_{family}"));
    }
    Ok(out)
}

/// The breakable sound families (hl_format::setpiece_audio `@break_*` and
/// `@bust_*`) a func_breakable, or a breakable func_pushable, can play. Materials
/// as CBreakable::KeyValue (0..8, anything else wood). DamageSound: computer is
/// glass or metal, unbreakable glass takes no damage, ceiling tile has no shard
/// sound; Die's second sample: computer is metal, unbreakable glass never dies.
/// A trigger-only breakable takes no damage but still dies.
fn breakable_sound_classes(entity: &HashMap<String, String>) -> Vec<&'static str> {
    let flags = entity
        .get("spawnflags")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let damaged = match entity.get("classname").map(String::as_str) {
        Some("func_breakable") => flags & 1 == 0,
        Some("func_pushable") if flags & 128 != 0 => true,
        _ => return Vec::new(),
    };
    let material = entity
        .get("material")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map_or(0, |v| v.round() as i32);
    let (hit, bust): (&[&'static str], Option<&'static str>) = match material {
        0 => (&["@break_glass"], Some("@bust_glass")),
        2 => (&["@break_metal"], Some("@bust_metal")),
        3 => (&["@break_flesh"], Some("@bust_flesh")),
        4 | 8 => (&["@break_concrete"], Some("@bust_concrete")),
        6 => (&["@break_glass", "@break_metal"], Some("@bust_metal")),
        5 | 7 | 9 => (&[], None),
        _ => (&["@break_wood"], Some("@bust_wood")),
    };
    let mut out: Vec<&'static str> = bust.into_iter().collect();
    if damaged {
        out.extend_from_slice(hit);
    }
    out
}

/// Set-piece sounds (hl_format::setpiece_audio) whose class this map places
/// directly or through a monstermaker, as (slot, bank key).
/// The pseudo-class whose set-piece lines a talker of `class` plays once the disaster has
/// happened (hl_format::setpiece_audio BA_* and SC_*).
fn talker_post_class(class: &str) -> Option<&'static str> {
    match class.to_ascii_lowercase().as_str() {
        "monster_barney" => Some("@barney_post"),
        "monster_scientist" => Some("@scientist_post"),
        _ => None,
    }
}

fn setpiece_candidates(map: &Path) -> Result<Vec<(usize, MapAudioKey)>> {
    let mut classes = step_classes(map)?;
    // The player's own cues (the fall cry) belong to every map.
    classes.insert("@player".to_string());
    for entity in bsp_entities(map)? {
        if let Some(class) = entity.get("classname") {
            classes.insert(class.to_ascii_lowercase());
            match class.as_str() {
                "func_ladder" => classes.insert("@step_ladder".to_string()),
                "func_water" => classes.insert("@step_water".to_string()),
                _ => false,
            };
        }
        if entity.get("classname").map(String::as_str) == Some("monstermaker") {
            if let Some(kind) = entity.get("monstertype") {
                classes.insert(kind.to_ascii_lowercase());
                if let Some(post) = talker_post_class(kind) {
                    classes.insert(post.to_string());
                }
            }
        }
        // A talker that is not pre-disaster (SF_MONSTER_PREDISASTER) brings its own lines.
        if let Some(post) = entity.get("classname").and_then(|c| talker_post_class(c)) {
            if spawnflags(&entity) & 256 == 0 {
                classes.insert(post.to_string());
            }
        }
        // A tentacle's taps are the sample its `sound` keyvalue names (CTentacle:
        // 0 or absent the silo, 1 dirt, 2 water, -1 none). No retail map uses water.
        if entity.get("classname").map(String::as_str) == Some("monster_tentacle") {
            match entity.get("sound").map(|v| v.trim()).unwrap_or("0") {
                "0" => classes.insert("@tentacle_silo".to_string()),
                "1" => classes.insert("@tentacle_dirt".to_string()),
                _ => false,
            };
        }
        // A scripted sequence's clips bring the samples their studio sound events play.
        if entity.get("classname").map(String::as_str) == Some("scripted_sequence") {
            for key in ["m_iszPlay", "m_iszIdle"] {
                if let Some(clip) = entity.get(key) {
                    classes.insert(format!("@seq:{}", clip.trim().to_ascii_lowercase()));
                }
            }
        }
        // SF_BUTTON_SPARK_IF_OFF: a resting button or valve sparks.
        if matches!(
            entity.get("classname").map(String::as_str),
            Some("func_button" | "func_rot_button")
        ) && entity
            .get("spawnflags")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
            & 64
            != 0
        {
            classes.insert("@button_spark".to_string());
        }
        for class in breakable_sound_classes(&entity) {
            classes.insert(class.to_string());
        }
        // An env_shooter's gibs sound their material on a bounce (CGib::BounceGibTouch,
        // CBreakable::MaterialSoundRandom): the breakable shard families.
        if entity.get("classname").map(String::as_str) == Some("env_shooter") {
            let family = match entity.get("shootsounds").map(|v| v.trim()) {
                Some("0") => Some("@break_glass"),
                Some("1") => Some("@break_wood"),
                Some("2") => Some("@break_metal"),
                Some("3") => Some("@break_flesh"),
                Some("4") => Some("@break_concrete"),
                _ => None,
            };
            if let Some(family) = family {
                classes.insert(family.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for (slot, sound) in hl_format::setpiece_audio::SOUNDS.iter().enumerate() {
        if !sound.class.split(',').any(|c| classes.contains(c)) {
            continue;
        }
        let class = if sound.looping {
            MapAudioClass::Loop
        } else {
            MapAudioClass::OneShot
        };
        let mode = if sound.looping { "loop" } else { "shot" };
        out.push((
            slot,
            MapAudioKey {
                key: format!("sfx:{mode}:{}", sound.path),
                wavs: vec![sound.path.to_string()],
                class,
            },
        ));
    }
    Ok(out)
}

/// One bank entry ready for allocation.
/// Order in which the set-piece sounds that only take spare SPU claim a staged
/// suit's room: attacks, cries, pain and fear (0) before idle noises (1) before
/// footsteps (2).
fn spare_rank(wav: &str) -> u8 {
    let player_step = wav.starts_with("player/pl_") && !wav.contains("pain");
    if wav.contains("step") || player_step {
        2
    } else if wav.contains("idle") || wav.starts_with("debris/") || !wav.contains('/') {
        1
    } else {
        0
    }
}

#[derive(Clone)]
struct Planned<'a> {
    entry: &'a MapAudioKey,
    source: Source,
    looping: bool,
    ladder: Vec<u32>,
    bytes: Vec<usize>,
    /// Set when the class range erases the sound and the ladder climbed
    /// above it: the step (0, the rate that keeps its level) it must not
    /// fall below.
    climbed: bool,
    /// Source samples [`trim_tail`] cut off (0 for speech and true loops).
    trimmed: usize,
}

impl Planned<'_> {
    /// The key the per-source caches use: a cut tail is a different source.
    fn cache_key(&self) -> String {
        let key = self.entry.wavs.join("|");
        if self.trimmed == 0 {
            key
        } else {
            format!("{key}|tail")
        }
    }
}

/// How far under its own peak a one-shot's tail may fall before it is cut.
const TAIL_DB: f64 = -48.0;
/// What is kept past the last sample above the threshold.
const TAIL_KEEP_MS: usize = 5;

/// Cut what a one-shot plays after its last sample within [`TAIL_DB`] of its
/// peak (for an 8-bit recording, also above one step of its quantisation, so
/// a dithered silence is not taken for sound): the SPU stores every sample at
/// the same 16 bytes per 28 whether anyone can hear it or not. Returns the
/// samples removed.
fn trim_tail(source: &mut Source) -> usize {
    let samples = &source.wav.samples;
    let peak = samples.iter().fold(0.0f64, |m, &x| m.max(x.abs()));
    if peak == 0.0 {
        return 0;
    }
    let mut floor = peak * 10f64.powf(TAIL_DB / 20.0);
    if source.wav.bits <= 8 {
        floor = floor.max(256.0);
    }
    let Some(last) = samples.iter().rposition(|&x| x.abs() > floor) else {
        return 0;
    };
    let keep = (last + 1 + source.wav.rate as usize * TAIL_KEEP_MS / 1000).min(samples.len());
    let cut = samples.len() - keep;
    source.wav.samples.truncate(keep);
    cut
}

fn plan_entry<'a>(valve: &Path, entry: &'a MapAudioKey) -> Result<Planned<'a>> {
    let mut source = concat_sources(valve, &entry.wavs)?
        .ok_or_else(|| format!("missing map-audio source for {}", entry.key))?;
    let looping = entry.class == MapAudioClass::Loop && source.has_loop_metadata;
    // Speech keeps its length (the mouth follows it); a sound that plays once
    // loses its inaudible tail.
    let speech = matches!(
        entry.class,
        MapAudioClass::Dialogue | MapAudioClass::Chatter
    );
    let trimmed = if looping || speech {
        0
    } else {
        trim_tail(&mut source)
    };
    let mut ladder = entry_ladder(entry.class, source.wav.rate);
    let mut climbed = false;
    // A sound whose class top rate already erases it (a tripmine's beep, a
    // cricket's chirp: tones high in the band) may climb above the class
    // range, up to its source rate, until it keeps CORE_LEVEL_TARGET_DB. Near
    // the top of the band the SPU's Gaussian interpolation takes more than
    // the low-pass does, so the level there is measured on a real cook.
    if level_kept_db(&source, ladder[0]) < -1.0
        && played_level_db(&source, ladder[0], looping) < CORE_LEVEL_LIMIT_DB
    {
        for &rate in psx_audio_cook::rate::LADDER.iter().rev() {
            if rate <= ladder[0] || rate > source.wav.rate {
                continue;
            }
            ladder.insert(0, rate);
            climbed = true;
            if played_level_db(&source, rate, looping) >= CORE_LEVEL_TARGET_DB {
                break;
            }
        }
    }
    let bytes = ladder
        .iter()
        .map(|&rate| psau_size(&source, rate, looping))
        .collect();
    Ok(Planned {
        entry,
        source,
        looping,
        ladder,
        bytes,
        climbed,
        trimmed,
    })
}

/// Energy (dB) a looping bed may lose against its base-disc rate before the drop
/// counts as audible. Below it the low-pass only takes a sliver of top end off a
/// bed that is already band-limited, so the base disc's rate stops being a floor.
const LOOP_INAUDIBLE_DB: f64 = 0.25;

/// The lowest rate `p` may take against the base disc's `base`: `base` itself,
/// except for a loop, which may go down its ladder while it keeps all but
/// [`LOOP_INAUDIBLE_DB`] of the energy it has at `base`.
fn base_floor(p: &Planned<'_>, base: u32) -> u32 {
    if p.entry.class != MapAudioClass::Loop {
        return base;
    }
    let mut rates = vec![base];
    rates.extend(p.ladder.iter().copied().filter(|&r| r < base));
    let kept = levels_kept_db(&p.source, &rates);
    let limit = kept[0] - LOOP_INAUDIBLE_DB;
    rates
        .iter()
        .zip(&kept)
        .take_while(|(_, &level)| level >= limit)
        .map(|(&rate, _)| rate)
        .min()
        .unwrap_or(base)
}

/// The last step of `p`'s ladder at or above its rate in the pre-cue cook
/// ([`PRE_CUE_REFERENCE`]), if that cook had it.
fn pre_cue_step(p: &Planned<'_>, pre_cue: &HashMap<&str, u32>) -> Option<usize> {
    let &rate = pre_cue.get(p.entry.key.as_str())?;
    Some(p.ladder.iter().rposition(|&r| r >= rate).unwrap_or(0))
}

/// The most a sample's rate may fall below its pre-cue rate to make room for the
/// player's steps, in percent.
const STEP_ROOM_MAX_DROP_PERCENT: u32 = 15;

/// Floors for the steps' last resort (Manny 12-01: only where a map's step
/// families do not fit at the pre-cue rates): a map loop or effect may go one
/// step down [`RATE_LADDER`] from its pre-cue rate when that step is at most
/// [`STEP_ROOM_MAX_DROP_PERCENT`] lower, and never under the lowest rate its
/// class (loops, effects) had in the map at the pre-cue cook. Speech (dialogue,
/// small talk, voice samples) keeps its floor.
fn relaxed_floors(pre_cue: &HashMap<&'static str, u32>) -> HashMap<&'static str, u32> {
    let class_of = |key: &str| -> Option<&'static str> {
        let (class, path) = if let Some(path) = key.strip_prefix("sfx:loop:") {
            ("loop", path)
        } else if let Some(path) = key.strip_prefix("sfx:shot:") {
            ("shot", path)
        } else {
            return None;
        };
        (!is_voice_sound_path(path)).then_some(class)
    };
    let mut class_min: HashMap<&'static str, u32> = HashMap::new();
    for (&key, &rate) in pre_cue {
        let class = if key.starts_with("sfx:loop:") {
            "loop"
        } else if key.starts_with("sfx:shot:") {
            "shot"
        } else {
            continue;
        };
        let entry = class_min.entry(class).or_insert(rate);
        *entry = (*entry).min(rate);
    }
    pre_cue
        .iter()
        .map(|(&key, &rate)| {
            let floor = class_of(key)
                .and_then(|class| {
                    let below = RATE_LADDER.iter().copied().find(|&r| r < rate)?;
                    (below * 100 >= rate * (100 - STEP_ROOM_MAX_DROP_PERCENT))
                        .then(|| below.max(class_min[class]))
                })
                .unwrap_or(rate);
            (key, floor)
        })
        .collect()
}

/// `psx_audio_cook::rate::allocate` with a highest rate per sample: the rate in
/// `ceiling` for a key it lists, the ladder's lowest step for one it does not
/// (never under the sample's own floor, `max_step`). The steps above a ceiling
/// are priced out of reach (the allocator descends through them first and never
/// climbs back); the candidates the caller keeps are not changed.
fn capped_allocate(
    planned: &[Planned<'_>],
    cands: &[psx_audio_cook::rate::Candidate],
    ceiling: Option<&HashMap<String, u32>>,
    overhead: usize,
    budget: usize,
) -> Option<Vec<usize>> {
    let Some(ceiling) = ceiling else {
        return psx_audio_cook::rate::allocate(cands, overhead, budget);
    };
    let mut capped = cands.to_vec();
    for (p, c) in planned.iter().zip(capped.iter_mut()) {
        let last = p.ladder.len() - 1;
        let top = ceiling
            .get(&p.entry.key)
            .map_or(last, |&rate| {
                p.ladder.iter().position(|&r| r <= rate).unwrap_or(last)
            })
            .min(c.max_step);
        for bytes in &mut c.bytes[..top] {
            *bytes = budget + 1;
        }
    }
    psx_audio_cook::rate::allocate(&capped, overhead, budget)
}

/// The suit sentence on trial costs the map more than its rates above the base
/// disc can give: it leaves the block and is not tried again.
fn reject_trial(map_name: &str, extra: &mut Vec<u8>, rejected: &mut Vec<u8>) {
    let s = extra.pop().expect("trial sentence");
    rejected.push(s);
    println!(
        "  {map_name}: suit sentence {} not kept, the map's own audio needs its SPU",
        crate::hev::sentence_name(s)
    );
}

/// The sentences of every sentence-group `speaker` in a map (CSpeaker: its
/// `preset`, or a `message` without `!` naming the group), keyed
/// `spk:<sentence>` in the group's order. SENTENCEG groups a sentence by its
/// name less the trailing number.
fn speaker_keys(
    entities: &[crate::generators::Entity],
    sentences: &HashMap<String, Vec<String>>,
) -> Vec<MapAudioKey> {
    let mut groups: Vec<String> = Vec::new();
    for entity in entities {
        if entity.get("classname").map(String::as_str) != Some("speaker") {
            continue;
        }
        let preset = entity
            .get("preset")
            .and_then(|v| v.trim().parse::<u8>().ok())
            .unwrap_or(0);
        let message = entity.get("message").map(|m| m.trim()).unwrap_or("");
        let group = match hl_format::ambient::speaker_preset_group(preset) {
            Some(group) => group.to_string(),
            None if !message.is_empty() && !message.starts_with('!') => {
                message.to_ascii_uppercase()
            }
            None => continue,
        };
        if !groups.contains(&group) {
            groups.push(group);
        }
    }
    let mut keys = Vec::new();
    for group in groups {
        let mut members: Vec<(u32, &String)> = sentences
            .keys()
            .filter_map(|name| {
                let n = name.strip_prefix(group.as_str())?;
                (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| (n.parse().unwrap_or(u32::MAX), name))
            })
            .collect();
        members.sort();
        members.truncate(hl_format::ambient::SPEAKER_MAX_LINES);
        keys.extend(members.into_iter().map(|(_, name)| MapAudioKey {
            key: format!("{}{name}", hl_format::ambient::SPEAKER_KEY),
            wavs: sentences[name].clone(),
            class: MapAudioClass::Dialogue,
        }));
    }
    keys
}

/// Lowest rate a speaker's announcement is banked at: under it the radio voice
/// stops being words.
const SPEAKER_RATE_FLOOR: u32 = 4_000;

/// Bank a map's speaker sentences into `left` spare SPU bytes, after the suit:
/// every line at the highest rate (to the source, not under
/// [`SPEAKER_RATE_FLOOR`]) at which all of them fit, else as many as fit at the
/// floor, in the group's order. Returns (lines banked, rate, bytes taken).
#[allow(clippy::too_many_arguments)]
fn place_speaker<'a>(
    valve: &Path,
    speaker: &'a [MapAudioKey],
    planned: &mut Vec<Planned<'a>>,
    steps: &mut Vec<usize>,
    candidates: &mut Vec<psx_audio_cook::rate::Candidate>,
    left: usize,
    room: usize,
) -> Result<(usize, u32, usize)> {
    if speaker.is_empty() {
        return Ok((0, 0, 0));
    }
    // A line whose words this install lacks is left out.
    let mut lines = Vec::with_capacity(speaker.len());
    for key in speaker {
        if concat_sources(valve, &key.wavs)?.is_some() {
            lines.push(plan_entry(valve, key)?);
        }
    }
    let size =
        |p: &Planned<'_>, rate: u32| psau_size(&p.source, rate.min(p.source.wav.rate), false) + 8;
    let top = lines
        .iter()
        .map(|p| p.source.wav.rate)
        .max()
        .unwrap_or(11_025)
        .min(11_025);
    let rates: Vec<u32> = RATE_LADDER
        .iter()
        .copied()
        .filter(|&r| r <= top && r >= SPEAKER_RATE_FLOOR)
        .collect();
    let mut pick = None;
    for &rate in &rates {
        let total: usize = lines.iter().map(|p| size(p, rate)).sum();
        if total <= left && lines.len() <= room {
            pick = Some((rate, lines.len()));
            break;
        }
    }
    let (rate, count) = pick.unwrap_or_else(|| {
        let rate = *rates.last().unwrap_or(&SPEAKER_RATE_FLOOR);
        let (mut total, mut n) = (0, 0);
        while n < lines.len().min(room) && total + size(&lines[n], rate) <= left {
            total += size(&lines[n], rate);
            n += 1;
        }
        (rate, n)
    });
    let mut taken = 0;
    for mut p in lines.into_iter().take(count) {
        let rate = rate.min(p.source.wav.rate);
        let bytes = psau_size(&p.source, rate, false);
        let loss =
            psx_audio_cook::rate::band_loss(&p.source.wav.samples, p.source.wav.rate, &[rate]);
        taken += bytes + 8;
        p.ladder = vec![rate];
        p.bytes = vec![bytes];
        candidates.push(psx_audio_cook::rate::Candidate {
            bytes: vec![bytes],
            loss,
            weight: class_weight(p.entry) * p.source.seconds(),
            max_step: 0,
        });
        steps.push(0);
        planned.push(p);
    }
    Ok((count, rate, taken))
}

/// Highest rate the spare pass may give a sample (psx_audio_cook's ladder top).
const SPARE_RATE_TOP: u32 = 22_050;

/// Spend `left` SPU bytes the bank and the suit block leave over on rates:
/// every sample may climb above its class top toward its own source rate (to
/// [`SPARE_RATE_TOP`]), never below the rate it has, where the allocator finds
/// the most band bought back per byte. Each raised sample's ladder, bytes and
/// step are rewritten in place. Returns the count raised and the bytes added.
fn raise_into_spare(
    planned: &mut [Planned<'_>],
    steps: &mut [usize],
    candidates: &mut [psx_audio_cook::rate::Candidate],
    left: usize,
) -> (usize, usize) {
    if left < 64 {
        return (0, 0);
    }
    let used: usize = planned
        .iter()
        .zip(steps.iter())
        .map(|(p, &s)| p.bytes[s])
        .sum();
    let mut extended: Vec<(Vec<u32>, psx_audio_cook::rate::Candidate)> = Vec::new();
    for (i, p) in planned.iter().enumerate() {
        let top = p.source.wav.rate.min(SPARE_RATE_TOP);
        let ups: Vec<u32> = psx_audio_cook::rate::LADDER
            .iter()
            .copied()
            .filter(|&r| r > p.ladder[0] && r <= top)
            .collect();
        let mut loss =
            psx_audio_cook::rate::band_loss(&p.source.wav.samples, p.source.wav.rate, &ups);
        let mut bytes: Vec<usize> = ups
            .iter()
            .map(|&r| psau_size(&p.source, r, p.looping))
            .collect();
        let mut ladder = ups;
        let below = ladder.len();
        ladder.extend_from_slice(&p.ladder);
        bytes.extend_from_slice(&p.bytes);
        loss.extend_from_slice(&candidates[i].loss);
        extended.push((
            ladder,
            psx_audio_cook::rate::Candidate {
                bytes,
                loss,
                weight: class_weight(p.entry) * p.source.seconds(),
                max_step: below + steps[i],
            },
        ));
    }
    let overhead = pack_overhead(planned.len());
    let cands: Vec<_> = extended.iter().map(|(_, c)| c.clone()).collect();
    let Some(pick) = psx_audio_cook::rate::allocate(&cands, overhead, overhead + used + left)
    else {
        return (0, 0);
    };
    let (mut raised, mut added) = (0, 0);
    for (i, (ladder, cand)) in extended.into_iter().enumerate() {
        let before = planned[i].ladder[steps[i]];
        if ladder[pick[i]] <= before {
            continue;
        }
        added += cand.bytes[pick[i]] - planned[i].bytes[steps[i]];
        raised += 1;
        planned[i].bytes = cand.bytes.clone();
        planned[i].ladder = ladder;
        candidates[i] = cand;
        steps[i] = pick[i];
    }
    (raised, added)
}

fn pack_overhead(entries: usize) -> usize {
    8 + entries * 8 // HSFX header + sample table
}

fn minimum_pack_size(planned: &[Planned<'_>]) -> usize {
    pack_overhead(planned.len())
        + planned
            .iter()
            .map(|p| *p.bytes.last().expect("non-empty ladder"))
            .sum::<usize>()
}

/// Core ids only particular entities can emit, from the runtime's call sites
/// (game/src/main.rs: `prop_voice` per prop kind, the houndeye blast and the
/// wall chargers). Everything else in the core (weapons, player, items, HEV,
/// impacts, the headcrab-family attack bark some leapers share) is always
/// reachable, and so are Barney's sounds: a following guard can be carried
/// through any number of changelevels.
const CORE_EMITTERS: [(&[usize], &[&str]); 9] = [
    (&[30, 31], &["monster_headcrab"]),
    (&[20, 29], &["monster_zombie"]),
    (&[21, 36, 37], &["monster_houndeye"]),
    (&[40, 41], &["monster_bullchicken", "monster_ichthyosaur"]),
    (&[32, 33], &["monster_human_grunt"]),
    (
        &[38, 39],
        &[
            "monster_alien_slave",
            "monster_alien_grunt",
            "monster_alien_controller",
        ],
    ),
    (&[24, 47, 55], &["func_healthcharger"]),
    (&[48, 56], &["func_recharge"]),
    // The suit's power-on line stands in for the full logon where the map's bank
    // cannot hold it: only picking up the suit plays it (CItemSuit::MyTouch).
    (&[44], &["item_suit"]),
];

/// Chunk of the per-map core table the runtime reads at boot.
const CORE_TABLE_CHUNK: usize = 3052;
/// Chunk ids available to deduplicated core profiles.
const CORE_PROFILE_CHUNKS: std::ops::RangeInclusive<usize> =
    3053..=weapon_audio::OFFICE_TURRET as usize - 1;

/// Entity classes a map places, directly or through a monstermaker.
fn map_classes(map: &Path) -> Result<HashSet<String>> {
    let mut classes = HashSet::new();
    for entity in bsp_entities(map)? {
        if let Some(class) = entity.get("classname") {
            classes.insert(class.to_ascii_lowercase());
        }
        if entity.get("classname").map(String::as_str) == Some("monstermaker") {
            if let Some(kind) = entity.get("monstertype") {
                classes.insert(kind.to_ascii_lowercase());
            }
        }
    }
    Ok(classes)
}

/// Core ids none of the map's entities can emit.
fn unreachable_core_ids(classes: &HashSet<String>) -> Vec<usize> {
    let mut ids: Vec<usize> = CORE_EMITTERS
        .iter()
        .filter(|(_, emitters)| !emitters.iter().any(|class| classes.contains(*class)))
        .flat_map(|(ids, _)| ids.iter().copied())
        .collect();
    ids.sort_unstable();
    ids
}

fn hsfx_entries(pack: &[u8]) -> Result<Vec<Vec<u8>>> {
    if pack.len() < 8 || &pack[..4] != b"HSFX" {
        return Err("core SFX pack is not HSFX".into());
    }
    let word = |at: usize| -> Result<usize> {
        Ok(u32::from_le_bytes(pack.get(at..at + 4).ok_or("short HSFX")?.try_into()?) as usize)
    };
    (0..word(4)?)
        .map(|i| {
            let (offset, len) = (word(8 + i * 8)?, word(12 + i * 8)?);
            Ok(pack
                .get(offset..offset + len)
                .ok_or("HSFX entry out of range")?
                .to_vec())
        })
        .collect()
}

/// The core bank each map loads: its chapter profile (3000/3050/3051) with
/// the sounds its entities cannot emit replaced by one silent block, so ids
/// stay stable and the SPU RAM goes to the map's own bank. Identical
/// profiles share a chunk, so walking between maps with the same census does
/// not reload the core. Writes the profiles and the table into `sfx_dir` and
/// returns (chunk id, bytes) per map index.
fn build_core_profiles(
    valve: &Path,
    map_list: &str,
    sfx_dir: &Path,
) -> Result<Vec<(usize, usize)>> {
    for entry in fs::read_dir(sfx_dir)? {
        let path = entry?.path();
        let chunk = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("chunk_"))
            .and_then(|s| s.strip_suffix(".psxa"))
            .and_then(|s| s.parse::<usize>().ok());
        if chunk.is_some_and(|c| c == CORE_TABLE_CHUNK || CORE_PROFILE_CHUNKS.contains(&c)) {
            fs::remove_file(path)?;
        }
    }
    let silence = cook_psau(&silent_source(), 5_000, false);
    let mut bases: HashMap<usize, Vec<Vec<u8>>> = HashMap::new();
    let maps: Vec<&str> = map_list.split_whitespace().collect();
    // Per map: the classes it can hold, its own plus those of every map one
    // changelevel away in either direction (monsters standing in a
    // transition volume are carried across it).
    let mut own: Vec<HashSet<String>> = Vec::with_capacity(maps.len());
    let mut links: Vec<HashSet<String>> = Vec::with_capacity(maps.len());
    for map_name in &maps {
        let bsp = valve.join("maps").join(format!("{map_name}.bsp"));
        if !bsp.exists() {
            own.push(HashSet::new());
            links.push(HashSet::new());
            continue;
        }
        own.push(map_classes(&bsp)?);
        links.push(
            bsp_entities(&bsp)?
                .iter()
                .filter(|e| e.get("classname").map(String::as_str) == Some("trigger_changelevel"))
                .filter_map(|e| e.get("map").map(|m| m.to_ascii_lowercase()))
                .collect(),
        );
    }
    let census: Vec<HashSet<String>> = (0..maps.len())
        .map(|i| {
            let mut classes = own[i].clone();
            for (j, name) in maps.iter().enumerate() {
                if links[i].contains(&name.to_ascii_lowercase())
                    || links[j].contains(&maps[i].to_ascii_lowercase())
                {
                    classes.extend(own[j].iter().cloned());
                }
            }
            classes
        })
        .collect();
    // Per map: its chapter base and the core ids it could silence.
    let mut wants: Vec<(usize, Vec<usize>)> = Vec::with_capacity(maps.len());
    for (map_index, map_name) in maps.iter().enumerate() {
        let base = resident_core_chunk(map_index) as usize;
        let base_path = sfx_dir.join(format!("chunk_{base}.psxa"));
        let bsp = valve.join("maps").join(format!("{map_name}.bsp"));
        if !bsp.exists() || !base_path.exists() {
            wants.push((base, Vec::new()));
            continue;
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = bases.entry(base) {
            slot.insert(hsfx_entries(&fs::read(&base_path)?)?);
        }
        let entries = &bases[&base];
        let unreachable = unreachable_core_ids(&census[map_index]);
        let silenced = unreachable
            .into_iter()
            .filter(|&id| {
                entries
                    .get(id)
                    .is_some_and(|blob| blob.len() > silence.len())
            })
            .collect();
        wants.push((base, silenced));
    }
    let saved = |base: usize, ids: &[usize]| -> usize {
        ids.iter()
            .map(|&id| bases[&base][id].len() - silence.len())
            .sum()
    };
    // Candidate profiles are the distinct masks. A map may use any profile of
    // its base that silences a subset of what it can silence; keep the
    // profiles that save the most bytes summed over the maps that could use
    // them, as many as there are chunk ids.
    let mut candidates: Vec<(usize, Vec<usize>)> = Vec::new();
    for want in &wants {
        if !want.1.is_empty() && !candidates.contains(want) {
            candidates.push(want.clone());
        }
    }
    let usable = |profile: &(usize, Vec<usize>), want: &(usize, Vec<usize>)| {
        profile.0 == want.0 && profile.1.iter().all(|id| want.1.contains(id))
    };
    let mut value: Vec<(usize, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let maps_using = wants.iter().filter(|w| usable(c, w)).count();
            (saved(c.0, &c.1) * maps_using, i)
        })
        .collect();
    value.sort_by(|a, b| b.cmp(a));
    let chosen: Vec<(usize, Vec<usize>)> = value
        .iter()
        .take(CORE_PROFILE_CHUNKS.clone().count())
        .map(|&(_, i)| candidates[i].clone())
        .collect();
    let mut written: Vec<Option<(usize, usize)>> = vec![None; chosen.len()];
    let mut table = Vec::with_capacity(maps.len());
    for (map_index, want) in wants.iter().enumerate() {
        let base = want.0;
        let base_bytes = fs::metadata(sfx_dir.join(format!("chunk_{base}.psxa")))
            .map(|m| m.len() as usize)
            .unwrap_or(414 * 1024);
        let best = chosen
            .iter()
            .enumerate()
            .filter(|(_, c)| usable(c, want))
            .max_by_key(|(i, c)| (saved(c.0, &c.1), std::cmp::Reverse(*i)));
        let Some((slot, profile)) = best else {
            table.push((base, base_bytes));
            continue;
        };
        if written[slot].is_none() {
            let chunk = CORE_PROFILE_CHUNKS
                .clone()
                .nth(slot)
                .expect("chosen fits the id range");
            let blobs: Vec<Vec<u8>> = bases[&base]
                .iter()
                .enumerate()
                .map(|(id, blob)| {
                    if profile.1.contains(&id) {
                        silence.clone()
                    } else {
                        blob.clone()
                    }
                })
                .collect();
            let pack = hsfx(&blobs);
            fs::write(sfx_dir.join(format!("chunk_{chunk}.psxa")), &pack)?;
            println!(
                "  core profile {chunk} (from {base}, first {}): {} B, silences ids {:?}",
                maps[map_index],
                pack.len(),
                profile.1
            );
            written[slot] = Some((chunk, pack.len()));
        }
        table.push(written[slot].expect("written above"));
    }
    let mut bytes = Vec::with_capacity(8 + table.len() * 2);
    bytes.extend_from_slice(b"HCPT");
    bytes.extend_from_slice(&(table.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    for (chunk, _) in &table {
        bytes.extend_from_slice(&(*chunk as u16).to_le_bytes());
    }
    fs::write(
        sfx_dir.join(format!("chunk_{CORE_TABLE_CHUNK}.psxa")),
        bytes,
    )?;
    Ok(table)
}

/// The previous cooker's per-class ladders, kept only to compute the
/// no-regression reference below.
fn previous_class_rates(class: MapAudioClass) -> &'static [u32] {
    match class {
        MapAudioClass::Dialogue => &[11_025, 8_000, 6_000, 5_000, 4_000, 3_200, 2_800, 2_400],
        MapAudioClass::Chatter | MapAudioClass::OneShot => {
            &[8_000, 6_000, 5_000, 4_000, 3_200, 2_800, 2_400]
        }
        MapAudioClass::Loop => &[
            5_000, 4_000, 3_500, 3_000, 2_500, 2_000, 1_800, 1_600, 1_400,
        ],
    }
}

/// The rate each entry would have had under the previous cooker (hl-psx
/// final-5/final-6): same budget rule, per-class ladders, and "largest
/// saving first, loops then shots then chatter then dialogue". Sizes only,
/// nothing is encoded. `None` when that cooker could not fit the entries.
fn previous_rates(planned: &[&Planned<'_>], budget: usize) -> Option<Vec<u32>> {
    let size = |p: &Planned<'_>, rate: u32| {
        let count = (p.source.wav.samples.len() as u64 * rate as u64
            / p.source.wav.rate.max(1) as u64)
            .max(1) as usize;
        32 + count.div_ceil(28) * 16
    };
    let ladders: Vec<&[u32]> = planned
        .iter()
        .map(|p| previous_class_rates(p.entry.class))
        .collect();
    let mut steps = vec![0usize; planned.len()];
    let total = |steps: &[usize]| -> usize {
        pack_overhead(planned.len())
            + planned
                .iter()
                .zip(steps)
                .zip(&ladders)
                .map(|((p, &s), l)| size(p, l[s]))
                .sum::<usize>()
    };
    while total(&steps) > budget {
        let mut selected = None;
        for class in [
            MapAudioClass::Loop,
            MapAudioClass::OneShot,
            MapAudioClass::Chatter,
            MapAudioClass::Dialogue,
        ] {
            let mut best_saving = 0usize;
            for (i, p) in planned.iter().enumerate() {
                if p.entry.class != class || steps[i] + 1 >= ladders[i].len() {
                    continue;
                }
                let saving =
                    size(p, ladders[i][steps[i]]).saturating_sub(size(p, ladders[i][steps[i] + 1]));
                if saving > best_saving {
                    best_saving = saving;
                    selected = Some(i);
                }
            }
            if selected.is_some() {
                break;
            }
        }
        steps[selected?] += 1;
    }
    Some(
        planned
            .iter()
            .enumerate()
            .map(|(i, _)| ladders[i][steps[i]])
            .collect(),
    )
}

/// fwSNRseg (psx_audio_cook::metrics) of `source` played back after cooking
/// at `rate`, by the previous pipeline (`legacy`) or the current one. Loops
/// are measured as one-shots (a whole loop is stretched by under half a
/// block, which only misaligns it against the reference).
fn playback_quality(source: &Source, rate: u32, legacy: bool) -> f64 {
    let wav = &source.wav;
    let cooked = if legacy {
        let pcm: Vec<i16> = wav
            .samples
            .iter()
            .map(|&v| v.round().clamp(-32_768.0, 32_767.0) as i16)
            .collect();
        let (pcm, adpcm) = psx_audio_cook::legacy::hl_cook(&pcm, wav.rate, rate, 0.9);
        psx_audio_cook::Cooked {
            rate,
            pcm,
            adpcm,
            loop_block: None,
        }
    } else {
        psx_audio_cook::cook(wav, &CookOptions::one_shot(rate))
    };
    let reference = psx_audio_cook::reference_44k(wav);
    let played = psx_audio_cook::playback(&cooked);
    let n = reference.len().min(played.len());
    psx_audio_cook::metrics::fw_snr_seg_db(
        &reference[..n],
        &played[..n],
        (wav.rate as f64 / 2.0).min(11_025.0),
    )
}

/// Lowest rate on `p`'s ladder whose measured playback quality is at least
/// the previous pipeline's at `previous` Hz (the previous rate itself when
/// none is). A rate, not a step: one sound can sit on different ladders in
/// different maps (a loop in one, a one-shot in another).
fn no_regression_rate(p: &Planned<'_>, previous: u32) -> u32 {
    let target = playback_quality(&p.source, previous, true);
    // Start at the lowest ladder rate at or above the previous one: a
    // previous rate the ladder lacks (3,500 and 2,500 Hz loops) must not
    // start the search below it unmeasured. Climb if even that falls short.
    let mut floor = p
        .ladder
        .iter()
        .rposition(|&rate| rate >= previous)
        .unwrap_or(0);
    while floor > 0 && playback_quality(&p.source, p.ladder[floor], false) < target {
        floor -= 1;
    }
    while floor + 1 < p.ladder.len()
        && playback_quality(&p.source, p.ladder[floor + 1], false) >= target
    {
        floor += 1;
    }
    p.ladder[floor]
}

/// Viewmodel (`weapon_audio::BANK_IDS` index) of each pickup class a map can place.
const PICKUP_VIEWMODELS: [(&str, usize); 14] = [
    ("weapon_9mmhandgun", 0),
    ("weapon_357", 1),
    ("weapon_9mmar", 2),
    ("weapon_crossbow", 3),
    ("weapon_crowbar", 4),
    ("weapon_egon", 5),
    ("weapon_gauss", 6),
    ("weapon_handgrenade", 7),
    ("weapon_hornetgun", 8),
    ("weapon_rpg", 9),
    ("weapon_satchel", 10),
    ("weapon_shotgun", 12),
    ("weapon_snark", 13),
    ("weapon_tripmine", 14),
];

/// The Hazard Course's core region holds the bank of `TRAINING_VIEWMODELS` only (the
/// profile has no room for more), so a weapon with a bank of its own that a training
/// map places and the region cannot hold would be silent there. Fails the cook then.
fn check_training_banks(valve: &Path, map_list: &str) -> Result<()> {
    for map_name in map_list
        .split_whitespace()
        .filter(|m| m.starts_with("t0a0"))
    {
        let bsp = valve.join("maps").join(format!("{map_name}.bsp"));
        if !bsp.exists() {
            continue;
        }
        for entity in bsp_entities(&bsp)? {
            let Some(class) = entity.get("classname") else {
                continue;
            };
            let Some(&(_, wm)) = PICKUP_VIEWMODELS
                .iter()
                .find(|(name, _)| class.eq_ignore_ascii_case(name))
            else {
                continue;
            };
            if !weapon_audio::BANK_IDS[wm].is_empty() && !TRAINING_VIEWMODELS.contains(&wm) {
                return Err(format!(
                    "{map_name} places {class}, whose sounds are in viewmodel {wm}'s bank; the Hazard Course core region holds only viewmodels {TRAINING_VIEWMODELS:?}"
                )
                .into());
            }
        }
    }
    Ok(())
}

/// Every map-audio sample of the base disc (hl-psx e03e9bc) and the rate it was cooked at,
/// one `map TAB key TAB Hz` row each. Regenerated from that disc's `rates.txt`, never
/// edited: it is the floor the cooker holds every later cook to (`build_voices`).
const VOICE_REFERENCE: &str = include_str!("../base-disc/voices-e03e9bc.tsv");

/// Every map-audio sample of the cook before the player's step cues and the breakable
/// noises joined the banks (hl-psx 9ed02a6) and the rate it was cooked at, rows as in
/// [`VOICE_REFERENCE`], regenerated from that cook's `rates.txt`, never edited. Until the
/// trade is decided, those cues and the suit sentences past the block cap take only what
/// these rates leave: every sample listed keeps at least its rate here (`build_voices`).
const PRE_CUE_REFERENCE: &str = include_str!("../base-disc/voices-9ed02a6.tsv");

/// The base disc's rate of each of `map`'s samples, by key.
fn voice_reference(map: &str) -> HashMap<&'static str, u32> {
    reference_rates(VOICE_REFERENCE, map)
}

/// The rate of each of `map`'s samples in a `map TAB key TAB Hz` table, by key.
fn reference_rates(table: &'static str, map: &str) -> HashMap<&'static str, u32> {
    table
        .lines()
        .filter_map(|line| {
            let mut field = line.split('\t');
            let (row_map, key, rate) = (field.next()?, field.next()?, field.next()?);
            if row_map != map {
                return None;
            }
            Some((key, rate.parse().ok()?))
        })
        .collect()
}

mod airlock;
mod impacts;
mod office;
mod office_suit;
mod office_words;
mod reply_space;
mod smell;
mod sparks;
mod use_click;

// Tim's checktie event names the WAV, while the room already carries it as
// one unmodified sentence. A window slot can be silent or reused for another
// line after staging, so only bind the actual resident recording.
fn checktie_recording(entry: &MapAudioKey, resident: &[u8], encoded: &[u8]) -> bool {
    entry.class == MapAudioClass::Chatter
        && entry.key == "SC_PIDLE1"
        && entry.wavs == ["scientist/weartie.wav"]
        && resident == encoded
}

pub fn build_voices(valve: &Path, map_list: &str, output: &Path) -> Result<()> {
    cook_voices(valve, map_list, output, |_| true)
}

fn cook_voices(
    valve: &Path,
    map_list: &str,
    output: &Path,
    include: impl Fn(usize) -> bool,
) -> Result<()> {
    const RUNTIME_MAX_MAP_AUDIO: usize = 96;
    fs::create_dir_all(output)?;
    for entry in fs::read_dir(output)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let listing = matches!(name, "manifest.txt" | "rates.txt" | "unbanked.txt");
        if name.starts_with("chunk_") || listing {
            fs::remove_file(path)?;
        }
    }
    // Speech windows are per-map outputs, just like the chunk files. An old
    // tram window would otherwise look like a second producer in this cook.
    // Keep the collision check in stage_scientist for actual conflicts.
    for map in 0..map_list.split_whitespace().count() {
        if !include(map) {
            continue;
        }
        let path = output.join(format!("window_{map}.hvw"));
        if path.try_exists()? {
            if !path.symlink_metadata()?.is_file()
                || !matches!(
                    hl_format::voice_window::split(&fs::read(&path)?, u16::try_from(map)?),
                    Some((_, Some(_)))
                )
            {
                return Err(format!("unexpected staged voice data at {}", path.display()).into());
            }
            fs::remove_file(path)?;
        }
    }
    check_training_banks(valve, map_list)?;
    let sfx_dir = output.parent().unwrap_or(output).join("sfx");
    let core_profiles = build_core_profiles(valve, map_list, &sfx_dir)?;
    let mut previous_core: HashMap<u32, usize> = HashMap::new();
    for chunk in [3000, 3050, 3051] {
        let bytes = previous_core_bytes(&valve.join("sound"), chunk)?;
        println!("  previous cooker's core {chunk}: {bytes} B");
        previous_core.insert(chunk, bytes);
    }
    let hev_words = crate::hev::Cooked::new(valve)?;
    let sentences = load_sentences(valve)?;
    // Targets and samples studio events can fire (the bank audit counts them as reachable).
    let event_targets = crate::generators::all_event_targets(&valve.join("models"))?;
    // Maps are independent of each other: only the memoised band losses, blobs and
    // floors are shared, and they depend on the source alone. Each worker thread
    // takes a contiguous run of maps (neighbouring maps share sounds) with its own
    // caches, and the per-map rows are joined in map order, so the output is the
    // same for any thread count (HL_VOICES_THREADS, default 1).
    let all_maps: Vec<(usize, &str)> = map_list
        .split_whitespace()
        .enumerate()
        .filter(|(index, _)| include(*index))
        .collect();
    let threads = std::env::var("HL_VOICES_THREADS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 16);
    let per_thread = all_maps.len().div_ceil(threads).max(1);
    type Part = (Vec<String>, Vec<String>, Vec<String>);
    let parts: Vec<std::result::Result<Part, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = all_maps
            .chunks(per_thread)
            .map(|run| {
                let (valve, output, sentences, hev_words, core_profiles, previous_core, event_targets) = (
                    valve,
                    output,
                    &sentences,
                    &hev_words,
                    &core_profiles,
                    &previous_core,
                    &event_targets,
                );
                scope.spawn(move || -> std::result::Result<Part, String> {
                    (|| -> Result<Part> {
    let mut manifest = Vec::new();
    let mut rates_report: Vec<String> = Vec::new();
    let mut unbanked: Vec<String> = Vec::new();
    // Band loss depends only on the source, and blobs only on (source, rate,
    // loop); many maps share both.
    let mut loss_cache: HashMap<String, Vec<(u32, f64)>> = HashMap::new();
    let mut blob_cache: HashMap<(String, u32, bool), Vec<u8>> = HashMap::new();
    let mut floor_cache: HashMap<(String, u32), u32> = HashMap::new();
    // Energy each source keeps at each rate of its ladder (levels_kept_db),
    // per (source, ladder): one sound can be a loop in one map and a shot in
    // another.
    let mut kept_cache: HashMap<String, Vec<(u32, f64)>> = HashMap::new();
    'maps: for &(map_index, map_name) in run {
        let bsp = valve.join("maps").join(format!("{map_name}.bsp"));
        if !bsp.exists() {
            continue;
        }
        // The bank audit (Manny 12-01: load only what the map needs): a sample only an
        // entity that can never play asks for is not banked. A sample a studio event can
        // play stays (a scripted clip binds its sound events to the bank by path).
        let mut keys = map_audio_keys(valve, &bsp, map_index as u16, &sentences, None)?;
        let audited = map_audio_keys(valve, &bsp, map_index as u16, &sentences, Some(event_targets))?;
        let unreachable: Vec<String> = keys
            .iter()
            .map(|entry| entry.key.clone())
            .filter(|key| !audited.iter().any(|entry| &entry.key == key))
            .filter(|key| {
                let path = key
                    .strip_prefix("sfx:shot:")
                    .or_else(|| key.strip_prefix("sfx:loop:"))
                    .unwrap_or(key);
                !event_targets.contains(&format!("*snd:{path}"))
            })
            .collect();
        keys.retain(|entry| !unreachable.contains(&entry.key));
        unbanked.extend(unreachable.iter().map(|key| format!("{map_index}|{key}")));
        if !unreachable.is_empty() {
            println!(
                "  {map_name}: bank audit removed {} sample(s) nothing in the map can play: {}",
                unreachable.len(),
                unreachable.join(", ")
            );
        }
        // A sentence-group speaker's announcements take only what the rest leaves.
        let speaker = speaker_keys(&bsp_entities(&bsp)?, &sentences);
        // The reference cooks' floors cover only what the map can still play.
        let mut reference = voice_reference(map_name);
        let mut pre_cue = reference_rates(PRE_CUE_REFERENCE, map_name);
        reference.retain(|key, _| !unreachable.iter().any(|k| k == key));
        pre_cue.retain(|key, _| !unreachable.iter().any(|k| k == key));
        // A map sound no entity asks for any more (an unbreakable-glass breakable
        // once banked bustglass1) has no floor either.
        let setpiece_keys: Vec<String> =
            setpiece_candidates(&bsp)?.into_iter().map(|(_, e)| e.key).collect();
        let asked = |key: &str| {
            !key.starts_with("sfx:")
                || keys.iter().any(|e| e.key == key)
                || setpiece_keys.iter().any(|k| k == key)
        };
        reference.retain(|key, _| asked(key));
        pre_cue.retain(|key, _| asked(key));
        let pre_cue_relaxed = relaxed_floors(&pre_cue);
        let reference_relaxed: HashMap<&'static str, u32> = reference
            .iter()
            .map(|(&key, &rate)| (key, pre_cue_relaxed.get(key).map_or(rate, |&r| rate.min(r))))
            .collect();
        // The suit's own sentences, from what this map can make it say.
        let hev_wanted = crate::hev::wanted(map_name, &bsp_entities(&bsp)?, &map_classes(&bsp)?);
        // A map with room arena to spare stages the suit's words there and keeps
        // only a slot in SPU RAM: every sentence the arena holds, by priority.
        let suit_room = SUIT_ROOM_MAPS
            .iter()
            .find(|(map, _)| *map == map_name)
            .map(|&(_, bytes)| bytes - SUIT_ROOM_OVERHEAD);
        // A map with less arena than that keeps both stores: the words of the
        // sentences an unstaged block would keep (less a slot) stay in SPU RAM and
        // the next sentences by priority bring their other words from the room.
        let suit_split = SUIT_SPLIT_MAPS
            .iter()
            .find(|(map, _)| *map == map_name)
            .map(|&(_, bytes)| bytes - SUIT_ROOM_OVERHEAD);
        // The map is planned as if the suit kept its block in SPU RAM, so every
        // other sound gets the rate and the place it has without staging; the
        // sentences the room holds and the SPU the move frees are settled after
        // the plan (`suit_staged_set`, below).
        let mut suit_staged_set: Vec<u8> = Vec::new();
        if let Some(cap) = suit_room {
            let kept = hev_words.ram_fit(&hev_wanted, cap);
            println!(
                "  {map_name}: suit words staged in the room, {} of {} B arena, {}",
                hev_words.ram_cost(&kept),
                cap,
                crate::hev::describe(&hev_wanted, &kept)
            );
            suit_staged_set = kept;
        }
        let mut suit_resident: Vec<u8> = Vec::new();
        if let Some(cap) = suit_split {
            let slot = hev_words.slot_bytes(&hev_wanted);
            suit_resident = hev_words.fit(&hev_wanted, crate::hev::BLOCK_CAP.saturating_sub(slot));
            let kept = hev_words.split_fit(&hev_wanted, &suit_resident, cap);
            println!(
                "  {map_name}: suit words split, {} resident, {} staged in {} B arena, {}",
                suit_resident.len(),
                kept.len() - suit_resident.len(),
                cap,
                crate::hev::describe(&hev_wanted, &kept)
            );
            suit_staged_set = kept;
        }
        let suit_block = |chosen: &[u8]| -> (Vec<u8>, u32, Vec<u8>) {
            let (block, spu) = hev_words.block(chosen);
            (block, spu, Vec::new())
        };
        // The map's own audio comes first: when it cannot keep the base
        // disc's rates beside the suit block, the block gives up its last
        // sentence and the map is planned again.
        let mut hev_keep = usize::MAX;
        // Sentences past the block cap that the map's rates above the base disc pay
        // for, one on trial at a time (see the trial below).
        let mut hev_extra: Vec<u8> = Vec::new();
        let mut hev_rejected: Vec<u8> = Vec::new();
        let mut hev_trial: Option<(usize, usize, Vec<(String, u32)>)> = None;
        // Floors of the sentence on trial, and of the last accepted state (the final
        // plan keeps them, so it is the plan that was accepted).
        let mut hev_floor: HashMap<String, u32> = HashMap::new();
        let mut hev_floor_kept: HashMap<String, u32> = HashMap::new();
        // A suit sentence on trial is planned at the relaxed floors (Manny 12-01: one
        // ladder step, at most 15 %, speech never lower), every sample capped at its
        // rate in the plan before the trial; once one is kept, the map stays there.
        let mut suit_relaxed = false;
        let mut suit_ceilings: HashMap<String, u32> = HashMap::new();
        // Set when a new map sample did not fit in what the bank and the grown suit
        // block left: the map is planned again with that block fixed and the new
        // samples among the cues, so they get the relaxed floors and never the suit.
        let mut late_in_bank = false;
        // The rates that replan may not go under: each sample of the plan before it one
        // ladder step down where that is at most 15 %, speech not at all.
        let mut late_floor: HashMap<String, u32> = HashMap::new();
        let (mut seated_off, mut seated_tried) = (false, false);
        'hev: loop {
        let mut hev_chosen = hev_words.fit(&hev_wanted, crate::hev::BLOCK_CAP);
        hev_chosen.extend(hev_extra.iter().copied());
        hev_chosen.truncate(hev_keep);
        let (hev_block, hev_spu, hev_room) = if hev_chosen.is_empty() {
            (Vec::new(), 0, Vec::new())
        } else {
            suit_block(&hev_chosen)
        };
        if keys.is_empty() {
            assert!(hev_room.is_empty(), "{map_name}: staged suit words need a voice chunk with a bank");
            if !hev_block.is_empty() {
                // No dialogue or loops, but the suit still speaks.
                let chunk = 3100 + map_index;
                let mut bytes = hsfx(&[]);
                let at = bytes.len() as u32;
                bytes.extend_from_slice(&hev_block);
                bytes.extend_from_slice(&at.to_le_bytes());
                fs::write(output.join(format!("chunk_{chunk}.psxa")), &bytes)?;
                println!(
                    "  {map_name} (idx {map_index}, chunk {chunk}): suit voice only, {} sentences, {} SPU bytes, {}",
                    hev_chosen.len(),
                    hev_spu,
                    crate::hev::describe(&hev_wanted, &hev_chosen)
                );
            }
            continue 'maps;
        }
        if keys.len() > RUNTIME_MAX_MAP_AUDIO {
            return Err(format!(
                "{map_name}: {} map-audio samples exceed runtime maximum {RUNTIME_MAX_MAP_AUDIO}",
                keys.len()
            )
            .into());
        }
        let (core_chunk, core_bytes) = core_profiles[map_index];
        let budget = 512 * 1024 - 0x1010 - core_bytes - 4096 - hev_spu as usize;
        let mut planned: Vec<Planned<'_>> = Vec::new();
        for entry in &keys {
            let present = entry.wavs.iter().all(|relative| {
                valve
                    .join("sound")
                    .join(normalized_sound_path(relative))
                    .is_file()
            });
            if present {
                planned.push(plan_entry(valve, entry)?);
            }
        }
        if planned.is_empty() {
            return Err(format!("{map_name}: no map-audio samples could be encoded").into());
        }
        // Map samples the pre-cue cook did not have (a sentence it could not read, a
        // door's unlocked sound) join after the bank like the new cues: only into
        // what the floors leave, and at the relaxed floors as the last resort. A new
        // line of speech is not banked under SPEAKER_RATE_FLOOR.
        let late: Vec<Planned<'_>> = if pre_cue.is_empty() {
            Vec::new()
        } else {
            let mut late = Vec::new();
            let mut at = 0;
            while at < planned.len() {
                let key = planned[at].entry.key.as_str();
                let is_late = !pre_cue.contains_key(key)
                    && !reference.contains_key(key)
                    && !key.starts_with("use:")
                    && !matches!(key, "HEV_AAX" | "HEV_A0")
                    && planned[at].entry.class != MapAudioClass::Chatter;
                if is_late {
                    let mut p = planned.remove(at);
                    if p.entry.class == MapAudioClass::Dialogue {
                        while p.ladder.len() > 1 && *p.ladder.last().unwrap() < SPEAKER_RATE_FLOOR {
                            p.ladder.pop();
                            p.bytes.pop();
                        }
                    }
                    late.push(p);
                } else {
                    at += 1;
                }
            }
            late
        };
        let late_keys: Vec<String> = late.iter().map(|p| p.entry.key.clone()).collect();
        if !late.is_empty() {
            println!("  {map_name}: new map sample(s) after the bank: {}", late_keys.join(", "));
        }
        if keys
            .iter()
            .filter(|entry| entry.key.starts_with("use:"))
            .count()
            != planned
                .iter()
                .filter(|p| p.entry.key.starts_with("use:"))
                .count()
        {
            return Err(format!("{map_name}: missing audio for an NPC use reply").into());
        }

        // The complete HEV logon is deliberately preferred where it fits,
        // but some combat maps combine spare suits with far more mandatory
        // authored dialogue than the SPU can hold. Only omit the logon when
        // the pack would exceed the budget even with every sample at its
        // minimum rate; the runtime then uses its resident activation line.
        if minimum_pack_size(&planned) > budget {
            if let Some(index) = planned
                .iter()
                .position(|p| matches!(p.entry.key.as_str(), "HEV_AAX" | "HEV_A0"))
            {
                println!(
                    "  {map_name}: full HEV logon cannot fit beside mandatory map audio; using resident pickup line"
                );
                planned.remove(index);
            }
        }

        // Direct-use replies must remain available. On the few maps whose
        // mandatory speech already fills SPU RAM, omit autonomous small talk
        // before sacrificing a scripted line or an interaction response.
        if minimum_pack_size(&planned) > budget {
            planned.retain(|p| p.entry.class != MapAudioClass::Chatter);
            println!(
                "  {map_name}: reserving speech bank for authored and player-triggered dialogue"
            );
        }

        // Set-piece monster sounds all join the bank and compete for rate
        // like everything else. One is dropped only when the bank cannot hold
        // it even with every sample at its lowest rate, the highest tier (the
        // least gameplay information) first.
        let setpiece = setpiece_candidates(&bsp)?;
        let mut setpiece_kept: Vec<String> = Vec::new();
        let mut setpiece_dropped: Vec<String> = Vec::new();
        let mut joined: Vec<(u8, String)> = Vec::new();
        let mut cue_keys: Vec<String> = Vec::new();
        for (slot, entry) in setpiece.iter() {
            let path = &entry.wavs[0];
            if planned.iter().any(|p| p.entry.key == entry.key) {
                setpiece_kept.push(format!("{path} (shared)"));
                continue;
            }
            if !valve
                .join("sound")
                .join(normalized_sound_path(path))
                .is_file()
            {
                setpiece_dropped.push(format!("{path} (missing)"));
                continue;
            }
            let mut cue = plan_entry(valve, entry)?;
            // A sample the base disc placed keeps its own ladder: its base rate is a floor
            // the cap could put it under (c0a0's steps were spare-only at 11,025 Hz).
            if *slot >= hl_format::setpiece_audio::FIRST_CUE
                && hl_format::setpiece_audio::SOUNDS[*slot].tier == 3
                && !reference.contains_key(entry.key.as_str())
            {
                // A cue that competes for rate is cooked no higher than the cap, so it
                // takes little from the sounds it shares the bank with.
                let cap = hl_format::setpiece_audio::CUE_CAP_HZ;
                let from = cue.ladder.iter().position(|&r| r <= cap).unwrap_or(0);
                cue.ladder.drain(..from);
                cue.bytes.drain(..from);
                // A talker's line is speech: like a late sentence, never banked under
                // SPEAKER_RATE_FLOOR.
                if (hl_format::setpiece_audio::BA_HELLO as usize
                    ..hl_format::setpiece_audio::LINES_END as usize)
                    .contains(slot)
                {
                    while cue.ladder.len() > 1 && *cue.ladder.last().unwrap() < SPEAKER_RATE_FLOOR {
                        cue.ladder.pop();
                        cue.bytes.pop();
                    }
                }
                cue_keys.push(entry.key.clone());
            }
            planned.push(cue);
            joined.push((
                hl_format::setpiece_audio::SOUNDS[*slot].tier,
                entry.key.clone(),
            ));
        }
        // Tier 4 (hl_format::setpiece_audio) is spare SPU RAM only: those samples
        // stay out of the allocation, so every other sound gets exactly the rate
        // it would get without them, and they take what is left afterwards.
        let mut spare: Vec<Planned<'_>> = Vec::new();
        // The set-piece samples this plan leaves out: a staged suit's freed SPU
        // brings them back (below).
        let mut dropped_planned: Vec<Planned<'_>> = Vec::new();
        // A sample the base disc (hl-psx e03e9bc) also placed is never spare: it keeps
        // its rate floor, so it joins the allocation like the rest of the map's sounds.
        let spare_keys: Vec<String> = joined
            .iter()
            .filter(|(tier, key)| *tier >= 4 && !reference.contains_key(key.as_str()))
            .map(|(_, key)| key.clone())
            .collect();
        for key in &spare_keys {
            if let Some(i) = planned.iter().position(|p| &p.entry.key == key) {
                spare.push(planned.remove(i));
            }
        }
        joined.retain(|(tier, key)| *tier < 4 || reference.contains_key(key.as_str()));
        // The capped tier-3 cues are allocated against everything else only if that leaves
        // the map's speech at the rates it has without them (see below).
        let mut cues: Vec<Planned<'_>> = Vec::new();
        for key in &cue_keys {
            if let Some(i) = planned.iter().position(|p| &p.entry.key == key) {
                cues.push(planned.remove(i));
            }
        }
        // The cues from STEP_METAL on (the player's steps and fall cry, breakable noises)
        // came after the pre-cue cook; they join last, on their own terms (below).
        let cue_slot = |p: &Planned<'_>| -> usize {
            setpiece
                .iter()
                .find(|(_, e)| e.key == p.entry.key)
                .map_or(0, |(slot, _)| *slot)
        };
        let first_new = cues
            .iter()
            .position(|p| cue_slot(p) >= hl_format::setpiece_audio::STEP_METAL as usize)
            .unwrap_or(cues.len());
        let new_cues: Vec<Planned<'_>> = cues.split_off(first_new);
        while minimum_pack_size(&planned) > budget || planned.len() > RUNTIME_MAX_MAP_AUDIO {
            let Some(victim) = joined
                .iter()
                .enumerate()
                .filter(|(_, (_, key))| !reference.contains_key(key.as_str()))
                .max_by_key(|(order, (tier, _))| (*tier, *order))
                .map(|(order, _)| order)
            else {
                break;
            };
            let (_, key) = joined.remove(victim);
            if let Some(index) = planned.iter().position(|p| p.entry.key == key) {
                setpiece_dropped.push(planned[index].entry.wavs[0].clone());
                planned.remove(index);
            }
        }
        for (_, key) in &joined {
            if let Some(p) = planned.iter().find(|p| &p.entry.key == key) {
                setpiece_kept.push(p.entry.wavs[0].clone());
            }
        }

        // Rates: minimise the time-weighted quality loss for the SPU bytes
        // available (psx_audio_cook::rate::allocate). Each sample's loss per
        // rate comes from its own spectrum, so a deep voice or a rumble goes
        // low before a sibilant line or a hiss does, and long lines are not
        // starved to save the most bytes per step.
        // The previous cooker left the full HEV logon out of maps whose other
        // speech filled the bank. Keep that choice when including it would
        // push the map's other sounds below their previous quality.
        // Set while the player's steps take the last resort (relaxed_floors).
        let relax = std::cell::Cell::new(false);
        // The SPU the allocation may fill (below `budget` only while the room a
        // moved core gave is held for the set-piece cues).
        let alloc_budget = std::cell::Cell::new(budget);
        // Rates no sample may go above while it is set: the plan before the last resort
        // (a step that joins there is held at its lowest rate), so the relaxed floors
        // only take what the steps need and nothing is raised with it.
        let ceilings = std::cell::RefCell::new(HashMap::<String, u32>::new());
        if hev_trial.is_some() || suit_relaxed {
            relax.set(true);
            *ceilings.borrow_mut() = suit_ceilings.clone();
        }
        let mut allocate =|planned: &mut Vec<Planned<'_>>| -> Result<(
            Vec<psx_audio_cook::rate::Candidate>,
            Option<Vec<usize>>,
            Vec<MapAudioClass>,
        )> {
        Ok(loop {
            let (reference, pre_cue) = if relax.get() {
                (&reference_relaxed, &pre_cue_relaxed)
            } else {
                (&reference, &pre_cue)
            };
            let ceiling = relax.get().then(|| ceilings.borrow());
            let mut candidates = Vec::with_capacity(planned.len());
            for p in planned.iter() {
                let cache_key = p.cache_key();
                let losses = loss_cache.entry(cache_key).or_insert_with(|| {
                    let rates: Vec<u32> = RATE_LADDER
                        .iter()
                        .copied()
                        .chain(std::iter::once(p.source.wav.rate.min(11_025)))
                        .collect();
                    let loss = psx_audio_cook::rate::band_loss(
                        &p.source.wav.samples,
                        p.source.wav.rate,
                        &rates,
                    );
                    rates.into_iter().zip(loss).collect()
                });
                let loss: Vec<f64> = p
                    .ladder
                    .iter()
                    .map(|rate| {
                        losses
                            .iter()
                            .find(|(r, _)| r == rate)
                            .map(|(_, l)| *l)
                            .unwrap_or(0.0)
                    })
                    .collect();
                candidates.push(psx_audio_cook::rate::Candidate {
                    bytes: p.bytes.clone(),
                    loss,
                    weight: class_weight(p.entry) * p.source.seconds(),
                    max_step: p.ladder.len() - 1,
                });
            }
            // Nothing erased: band-limiting a tone or a hiss above a rate's
            // Nyquist removes it (the old nearest-sample cook folded it back
            // in, so it stayed as loud at the wrong pitch). Each entry's
            // lowest rate is the lowest that keeps CORE_LEVEL_LIMIT_DB of its
            // energy, as for the core. If those floors cannot all fit, they
            // are dropped loops first, then chatter, effects, speech.
            let mut erase_relaxed = Vec::new();
            {
                for (p, c) in planned.iter().zip(candidates.iter_mut()) {
                    let key = format!("{}|{:?}", p.cache_key(), p.ladder);
                    let kept = kept_cache.entry(key).or_insert_with(|| {
                        let rates = p.ladder.clone();
                        let kept = levels_kept_db(&p.source, &rates);
                        rates.into_iter().zip(kept).collect()
                    });
                    let keeps = |rate: u32| {
                        kept.iter()
                            .find(|(r, _)| *r == rate)
                            .map_or(0.0, |(_, l)| *l)
                            >= CORE_LEVEL_LIMIT_DB
                    };
                    c.max_step = if p.climbed {
                        0
                    } else {
                        p.ladder.iter().rposition(|&r| keeps(r)).unwrap_or(0)
                    };
                }
                let overhead = pack_overhead(planned.len());
                for class in [
                    MapAudioClass::Loop,
                    MapAudioClass::Chatter,
                    MapAudioClass::OneShot,
                    MapAudioClass::Dialogue,
                ] {
                    if capped_allocate(planned, &candidates, ceiling.as_deref(), overhead, alloc_budget.get()).is_some() {
                        break;
                    }
                    for (p, c) in planned.iter().zip(candidates.iter_mut()) {
                        if p.entry.class == class {
                            c.max_step = p.ladder.len() - 1;
                        }
                    }
                    erase_relaxed.push(class);
                }
            }
            if !erase_relaxed.is_empty() {
                println!(
                    "  {map_name}: erase floors dropped for {} class(es)",
                    erase_relaxed.len()
                );
            }
            // The base disc's rate of each sample is a hard floor, applied after the
            // class relaxations above so no later step can take it back: the lowest
            // ladder step that is not below that rate is the last this entry may take.
            for (p, c) in planned.iter().zip(candidates.iter_mut()) {
                if let Some(&rate) = reference.get(p.entry.key.as_str()) {
                    let rate = base_floor(p, rate);
                    let step = p.ladder.iter().rposition(|&r| r >= rate).unwrap_or(0);
                    c.max_step = c.max_step.min(step);
                }
            }
            // A suit sentence on trial: dialogue, cues and set-piece sounds keep the
            // rates they had without it.
            for (p, c) in planned.iter().zip(candidates.iter_mut()) {
                if let Some(&rate) = hev_floor.get(&p.entry.key) {
                    let step = p.ladder.iter().rposition(|&r| r >= rate).unwrap_or(0);
                    c.max_step = c.max_step.min(step);
                }
                if let Some(&rate) = late_floor.get(&p.entry.key) {
                    let step = p.ladder.iter().rposition(|&r| r >= rate).unwrap_or(0);
                    c.max_step = c.max_step.min(step);
                }
            }
            // Every sample the pre-cue cook had keeps at least its rate there: a hard
            // floor, which no relaxation below takes back.
            let pre_steps: Vec<Option<usize>> =
                planned.iter().map(|p| pre_cue_step(p, &pre_cue)).collect();
            for (c, step) in candidates.iter_mut().zip(&pre_steps) {
                if let Some(step) = *step {
                    c.max_step = c.max_step.min(step);
                }
            }
            // No regressions: an entry the previous cooker also placed keeps at
            // least the playback quality it had there (measured, both pipelines,
            // only for entries the allocation would put below their previous
            // rate). The reference is the previous policy without set pieces
            // (final-5) for the map's own sounds, and with its tier-1 set pieces
            // (final-6) for those. Floors that cannot all fit are relaxed loops
            // first, then chatter, then effects; speech keeps its floor longest.
            let is_setpiece = |p: &Planned<'_>| joined.iter().any(|(_, key)| key == &p.entry.key);
            let own: Vec<&Planned<'_>> = planned.iter().filter(|p| !is_setpiece(p)).collect();
            let tier1: Vec<&Planned<'_>> = planned
                .iter()
                .filter(|p| {
                    !is_setpiece(p)
                        || joined
                            .iter()
                            .any(|(tier, key)| *tier == 1 && key == &p.entry.key)
                })
                .collect();
            let previous_core = previous_core[&reference_core_chunk(map_index)];
            let base_budget = 512 * 1024 - 0x1010 - previous_core - 4096;
            let mut previous: Vec<Option<u32>> = vec![None; planned.len()];
            for (subset, only_setpieces) in [(&own, false), (&tier1, true)] {
                // The previous cooker dropped the HEV logon, then chatter, from
                // maps it could not otherwise fit; so does its reference.
                let mut subset: Vec<&Planned<'_>> = subset.to_vec();
                let mut rates = previous_rates(&subset, base_budget);
                if rates.is_none() {
                    subset.retain(|p| !matches!(p.entry.key.as_str(), "HEV_AAX" | "HEV_A0"));
                    rates = previous_rates(&subset, base_budget);
                }
                if rates.is_none() {
                    subset.retain(|p| p.entry.class != MapAudioClass::Chatter);
                    rates = previous_rates(&subset, base_budget);
                }
                let subset = &subset;
                if let Some(rates) = rates {
                    for (p, rate) in subset.iter().zip(rates) {
                        if is_setpiece(p) == only_setpieces {
                            let i = planned
                                .iter()
                                .position(|q| std::ptr::eq(q, *p))
                                .expect("member");
                            previous[i] = Some(base_floor(&planned[i], rate));
                        }
                    }
                }
            }
            let overhead = pack_overhead(planned.len());
            let mut floors: Vec<Option<usize>> = vec![None; planned.len()];
            let mut steps = capped_allocate(planned, &candidates, ceiling.as_deref(), overhead, alloc_budget.get());
            let mut relaxed = Vec::new();
            while let Some(current) = steps.clone() {
                let mut added = false;
                for i in 0..planned.len() {
                    if let (None, Some(prev)) = (floors[i], previous[i]) {
                        if planned[i].ladder[current[i]] < prev {
                            let key = (planned[i].cache_key(), prev);
                            let rate = *floor_cache
                                .entry(key)
                                .or_insert_with(|| no_regression_rate(&planned[i], prev));
                            let step = planned[i]
                                .ladder
                                .iter()
                                .position(|&r| r <= rate)
                                .unwrap_or(planned[i].ladder.len() - 1);
                            floors[i] = Some(step);
                            added = true;
                        }
                    }
                }
                if !added {
                    break;
                }
                let mut attempt = candidates.clone();
                for (c, floor) in attempt.iter_mut().zip(&floors) {
                    if let Some(f) = floor {
                        c.max_step = c.max_step.min(*f);
                    }
                }
                let mut result = capped_allocate(planned, &attempt, ceiling.as_deref(), overhead, alloc_budget.get());
                for class in [
                    MapAudioClass::Loop,
                    MapAudioClass::Chatter,
                    MapAudioClass::OneShot,
                    MapAudioClass::Dialogue,
                ] {
                    if result.is_some() {
                        break;
                    }
                    for (i, c) in attempt.iter_mut().enumerate() {
                        if planned[i].entry.class == class {
                            c.max_step = pre_steps[i].unwrap_or(planned[i].ladder.len() - 1);
                            floors[i] = Some(c.max_step);
                        }
                    }
                    relaxed.push(class);
                    result = capped_allocate(planned, &attempt, ceiling.as_deref(), overhead, alloc_budget.get());
                }
                steps = result;
            }
            let logon = planned
                .iter()
                .position(|p| matches!(p.entry.key.as_str(), "HEV_AAX" | "HEV_A0"));
            if let (false, Some(i)) = (relaxed.is_empty(), logon) {
                if previous[i].is_none() {
                    println!(
                        "  {map_name}: full HEV logon would cost other lines their quality; using resident pickup line"
                    );
                    planned.remove(i);
                    continue;
                }
            }
            break (candidates, steps, relaxed);
        })
        };
        // First without the cues, then with them. If the cues cost any dialogue line rate
        // (a line the map's story has at one rate without them and a lower one with), they
        // go back to the spare-only list instead: authored speech never pays for a cry.
        // Small talk (chatter), loops and effects may give up a step.
        let speech_rates = |planned: &[Planned<'_>], steps: &Option<Vec<usize>>| -> Vec<(String, u32)> {
            steps
                .iter()
                .flatten()
                .zip(planned)
                .filter(|(_, p)| p.entry.class == MapAudioClass::Dialogue)
                .map(|(&s, p)| (p.entry.key.clone(), p.ladder[s]))
                .collect()
        };
        let mut base = allocate(&mut planned)?;
        if !cues.is_empty() {
            let before = speech_rates(&planned, &base.1);
            let kept_len = planned.len();
            let fits = {
                let cue_min: usize = cues.iter().map(|c| *c.bytes.last().unwrap()).sum();
                minimum_pack_size(&planned) + cue_min + pack_overhead(planned.len() + cues.len()) - pack_overhead(planned.len()) <= budget
                    && planned.len() + cues.len() <= RUNTIME_MAX_MAP_AUDIO
            };
            let _ = (kept_len, fits);
            // The cues join in slot order (earlier slots carry more gameplay): the
            // longest leading run that leaves every dialogue line its rate is kept,
            // found by bisection (all of them first, the usual case).
            let n_cues = cues.len();
            let mut trial_with = |k: usize| -> Result<bool> {
                let cue_min: usize = cues[..k].iter().map(|c| *c.bytes.last().unwrap()).sum();
                if minimum_pack_size(&planned) + cue_min + pack_overhead(planned.len() + k)
                    - pack_overhead(planned.len())
                    > budget
                    || planned.len() + k > RUNTIME_MAX_MAP_AUDIO
                {
                    return Ok(false);
                }
                planned.extend(cues.drain(..k));
                let trial = allocate(&mut planned)?;
                let after = speech_rates(&planned, &trial.1);
                let intact = trial.1.is_some()
                    && before.iter().all(|(key, rate)| {
                        after.iter().find(|(a, _)| a == key).is_none_or(|(_, r)| r >= rate)
                    });
                // Hand the cues back in their order for the caller to decide.
                let mut back = Vec::new();
                let mut at = planned.len();
                while at > 0 {
                    at -= 1;
                    if cue_keys.contains(&planned[at].entry.key) {
                        back.push(planned.remove(at));
                    }
                }
                back.reverse();
                back.extend(cues.drain(..));
                cues = back;
                Ok(intact)
            };
            let mut kept = 0usize;
            if base.1.is_some() {
                let (mut lo, mut hi) = (0usize, n_cues);
                if trial_with(hi)? {
                    lo = hi;
                } else {
                    // lo keeps speech intact (none added), hi does not.
                    while hi - lo > 1 {
                        let mid = (lo + hi) / 2;
                        if trial_with(mid)? {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                }
                kept = lo;
            }
            if kept > 0 {
                planned.extend(cues.drain(..kept));
                base = allocate(&mut planned)?;
            }
            // The cues that did not make it compete as spare-only samples instead.
            spare.extend(cues.drain(..));
        }
        // The cues the pre-cue cook did not have take only what its rates leave (the
        // floor in `allocate`): each joins if the bank still fits with no dialogue line
        // slower and no more floors relaxed, at the rate the allocator gives it within
        // its own ladder. The player's steps come first, the first sample of every
        // family before any second one (Manny 12-01: steps per surface the map has,
        // one sample for both feet where a pair does not fit); then the rest in slot
        // order. A sample whose family's previous slot stayed out stays out too: a
        // step family is its pair, or its first sample alone (both feet), or the
        // resident concrete pair; a breakable family is a leading run. Steps that do
        // not join at the pre-cue floors get one more pass at `relaxed_floors` (map
        // loops and effects one ladder step down, at most 15 %, no class under its
        // pre-cue low end; speech never lower). A cue that does not join is dropped,
        // not spare: the spare bytes are the floors'.
        let step_slots = hl_format::setpiece_audio::STEP_METAL as usize
            ..hl_format::setpiece_audio::FALLPAIN as usize;
        // The fall cry comes after the steps and before the breakable noises, the new
        // map samples (in a replan) after every cue; like the steps they get the
        // relaxed floors' pass.
        let fallpain = hl_format::setpiece_audio::FALLPAIN as usize;
        // The new map samples and the casing go last of all: into what the bank and
        // the suit block leave (below), so they never cost a sound or a suit
        // sentence the map had.
        let shell = hl_format::setpiece_audio::SHELL as usize;
        let mut after_suit: Vec<Planned<'_>> = Vec::new();
        let mut pending = Vec::new();
        if late_in_bank {
            pending.extend(late);
        } else {
            after_suit.extend(late);
        }
        for cue in new_cues {
            if cue_slot(&cue) == shell {
                after_suit.push(cue);
            } else {
                pending.push(cue);
            }
        }
        pending.sort_by_key(|c| {
            let slot = cue_slot(c);
            if late_keys.contains(&c.entry.key) {
                (3, 0, 0)
            } else if step_slots.contains(&slot) {
                ((slot - step_slots.start) % 2, slot, 0)
            } else {
                (2, slot, 0)
            }
        });
        for pass in 0..2 {
            if pending.is_empty() {
                break;
            }
            if pass == 1 {
                // A suit sentence on trial never gets the steps' room.
                if hev_trial.is_some() {
                    break;
                }
                let Some(steps) = base.1.as_ref() else { break };
                *ceilings.borrow_mut() = planned
                    .iter()
                    .zip(steps)
                    .map(|(p, &s)| (p.entry.key.clone(), p.ladder[s]))
                    .collect();
                relax.set(true);
                base = allocate(&mut planned)?;
            }
            let mut before = speech_rates(&planned, &base.1);
            // A map whose core moved to a smaller profile this cook (the tram's) gives
            // the room it gained to its cues first: the dialogue rates held against
            // them are those of a plan that leaves every pending cue its floor, so
            // the extra room does not raise speech and then keep the cues out.
            if reference_core_chunk(map_index) != resident_core_chunk(map_index) && !pending.is_empty() {
                let reserve: usize = pending.iter().map(|c| c.bytes.last().copied().unwrap_or(0)).sum::<usize>()
                    + pack_overhead(planned.len() + pending.len())
                    - pack_overhead(planned.len());
                alloc_budget.set(budget.saturating_sub(reserve));
                let mut scratch = planned.clone();
                let held = allocate(&mut scratch)?;
                alloc_budget.set(budget);
                if held.1.is_some() && scratch.len() == planned.len() {
                    let held = speech_rates(&scratch, &held.1);
                    for (key, rate) in &mut before {
                        if let Some((_, r)) = held.iter().find(|(k, _)| k == key) {
                            *rate = (*rate).min(*r);
                        }
                    }
                }
            }
            let relaxed_before = base.2.len();
            let mut retry = Vec::new();
            let mut joined_here = 0usize;
            for cue in pending.drain(..) {
                let slot = cue_slot(&cue);
                let sounds = &hl_format::setpiece_audio::SOUNDS;
                let after_gap = slot > 0
                    && sounds[slot - 1].class == sounds[slot].class
                    && !setpiece.iter().any(|(s, e)| {
                        *s == slot - 1 && planned.iter().any(|p| p.entry.key == e.key)
                    });
                // The least the bank can take with every floored sample at its floor.
                let floors = if relax.get() { &pre_cue_relaxed } else { &pre_cue };
                let floored_min = pack_overhead(planned.len() + 1)
                    + cue.bytes.last().copied().unwrap_or(0)
                    + planned
                        .iter()
                        .map(|p| p.bytes[pre_cue_step(p, floors).unwrap_or(p.ladder.len() - 1)])
                        .sum::<usize>();
                let fits = !after_gap
                    && base.1.is_some()
                    && floored_min <= budget
                    && planned.len() < RUNTIME_MAX_MAP_AUDIO;
                // Why a cue stays out, for the cook report.
                let mut refused = if after_gap {
                    "the line before it is out"
                } else if planned.len() >= RUNTIME_MAX_MAP_AUDIO {
                    "the map has no sample slot left"
                } else {
                    "no room at the floors"
                };
                let cue = if fits {
                    let count = planned.len();
                    planned.push(cue);
                    let trial = allocate(&mut planned)?;
                    let after = speech_rates(&planned, &trial.1);
                    // At the relaxed floors a no-regression class may give way: the
                    // relaxed floor is the bound there.
                    let intact = trial.1.is_some()
                        && (pass == 1 || trial.2.len() <= relaxed_before)
                        && planned.len() == count + 1
                        && before.iter().all(|(key, rate)| {
                            after.iter().find(|(a, _)| a == key).is_none_or(|(_, r)| r >= rate)
                        });
                    if intact {
                        base = trial;
                        joined_here += 1;
                        continue;
                    }
                    refused = if trial.1.is_none() {
                        "no plan with it"
                    } else if pass == 0 && trial.2.len() > relaxed_before {
                        "it relaxes a no-regression floor"
                    } else {
                        "it lowers a dialogue line's rate"
                    };
                    planned.pop().expect("trial cue")
                } else {
                    cue
                };
                let is_late = late_keys.contains(&cue.entry.key);
                if pass == 0 && (step_slots.contains(&slot) || slot == fallpain || is_late) {
                    retry.push(cue);
                } else {
                    let why = if pass == 1 { "relaxed rates" } else { "pre-cue rates" };
                    // What it would take: its size at the lowest rate it may have.
                    let name = if is_late { &cue.entry.key } else { &cue.entry.wavs[0] };
                    setpiece_dropped.push(format!(
                        "{name} ({why}, {refused}, needs {} B at {} Hz)",
                        cue.bytes.last().copied().unwrap_or(0),
                        cue.ladder.last().copied().unwrap_or(0)
                    ));
                    dropped_planned.push(cue);
                }
            }
            if pass == 1 && joined_here == 0 && !suit_relaxed {
                relax.set(false);
            }
            if pass == 1 && joined_here > 0 {
                println!("  {map_name}: {joined_here} late sample(s) joined at the relaxed floors");
            }
            // Settle on what joined (a rejected trial may have changed the plan).
            base = allocate(&mut planned)?;
            pending = retry;
        }
        for cue in pending {
            let name = if late_keys.contains(&cue.entry.key) { &cue.entry.key } else { &cue.entry.wavs[0] };
            setpiece_dropped.push(format!(
                "{name} (pre-cue rates, needs {} B at {} Hz)",
                cue.bytes.last().copied().unwrap_or(0),
                cue.ladder.last().copied().unwrap_or(0)
            ));
            dropped_planned.push(cue);
        }
        for p in planned.iter().filter(|p| cue_keys.contains(&p.entry.key)) {
            setpiece_kept.push(format!("{} (cue)", p.entry.wavs[0]));
        }
        for p in planned.iter().filter(|p| late_keys.contains(&p.entry.key)) {
            setpiece_kept.push(format!("{} (new)", p.entry.key));
        }
        let (candidates, steps, relaxed) = base;
        if !relaxed.is_empty() {
            println!(
                "  {map_name}: no-regression floors relaxed for {} class(es)",
                relaxed.len()
            );
        }
        let Some(steps) = steps else {
            if hev_trial.take().is_some() {
                hev_floor = hev_floor_kept.clone();
                reject_trial(map_name, &mut hev_extra, &mut hev_rejected);
                continue 'hev;
            }
            // The seated scientists' own lines go before a suit sentence or the map.
            if !seated_tried {
                seated_tried = true;
                let only = seated_only_keys(&bsp, map_index as u16, &sentences)?;
                let seated = |k: &MapAudioKey| k.class == MapAudioClass::Chatter && only.contains(&k.key);
                if keys.iter().any(seated) {
                    keys.retain(|k| !seated(k));
                    seated_off = true;
                    println!("  {map_name}: seated scientists' lines dropped, the map's own audio needs their SPU");
                    continue 'hev;
                }
            }
            if let Some(&last) = hev_chosen.last() {
                hev_keep = hev_chosen.len() - 1;
                println!(
                    "  {map_name}: suit sentence {} dropped, the map's own audio needs its SPU",
                    crate::hev::sentence_name(last)
                );
                continue 'hev;
            }
            let class_bytes = |class| {
                planned
                    .iter()
                    .filter(|p| p.entry.class == class)
                    .map(|p| *p.bytes.last().unwrap())
                    .sum::<usize>()
            };
            return Err(format!(
                "{map_name}: map-audio pack is {} bytes at minimum per-sample rates; SPU budget is {budget} (dialogue {}, chatter {}, shots {}, loops {})",
                minimum_pack_size(&planned),
                class_bytes(MapAudioClass::Dialogue),
                class_bytes(MapAudioClass::Chatter),
                class_bytes(MapAudioClass::OneShot),
                class_bytes(MapAudioClass::Loop),
            )
            .into());
        };
        let mut candidates = candidates;
        let mut steps = steps;
        // Place the spare-only samples in the bytes the allocation left over, each at
        // the highest rate of its ladder that still fits (and under the entry cap).
        for p in spare {
            let used = pack_overhead(planned.len())
                + planned
                    .iter()
                    .zip(&steps)
                    .map(|(q, &s)| q.bytes[s])
                    .sum::<usize>();
            let grown = pack_overhead(planned.len() + 1) + used - pack_overhead(planned.len());
            let fit = (0..p.ladder.len()).find(|&s| grown + p.bytes[s] <= budget);
            match fit {
                Some(step) if planned.len() < RUNTIME_MAX_MAP_AUDIO => {
                    let cache_key = p.cache_key();
                    let losses = loss_cache.entry(cache_key).or_insert_with(|| {
                        let rates: Vec<u32> = RATE_LADDER
                            .iter()
                            .copied()
                            .chain(std::iter::once(p.source.wav.rate.min(11_025)))
                            .collect();
                        let loss = psx_audio_cook::rate::band_loss(
                            &p.source.wav.samples,
                            p.source.wav.rate,
                            &rates,
                        );
                        rates.into_iter().zip(loss).collect()
                    });
                    let loss: Vec<f64> = p
                        .ladder
                        .iter()
                        .map(|rate| {
                            losses
                                .iter()
                                .find(|(r, _)| r == rate)
                                .map(|(_, l)| *l)
                                .unwrap_or(0.0)
                        })
                        .collect();
                    setpiece_kept.push(format!("{} (spare)", p.entry.wavs[0]));
                    candidates.push(psx_audio_cook::rate::Candidate {
                        bytes: p.bytes.clone(),
                        loss,
                        weight: 0.0,
                        max_step: p.ladder.len() - 1,
                    });
                    steps.push(step);
                    planned.push(p);
                }
                _ => {
                    setpiece_dropped.push(format!(
                        "{} (no spare SPU: needs {} B at its lowest rate, {} B left)",
                        p.entry.wavs[0],
                        p.bytes.last().copied().unwrap_or(0),
                        budget.saturating_sub(used)
                    ));
                    dropped_planned.push(p);
                }
            }
        }
        let spare_after = budget.saturating_sub(
            pack_overhead(planned.len())
                + planned
                    .iter()
                    .zip(&steps)
                    .map(|(q, &s)| q.bytes[s])
                    .sum::<usize>(),
        );
        println!("  {map_name}: spare SPU {spare_after} B of {budget} after the bank");
        if !setpiece_kept.is_empty() || !setpiece_dropped.is_empty() {
            println!(
                "  {map_name}: set-piece audio kept [{}] dropped [{}]",
                setpiece_kept.join(", "),
                setpiece_dropped.join(", ")
            );
        }

        let rates: Vec<u32> = planned
            .iter()
            .zip(&steps)
            .map(|(p, &step)| p.ladder[step])
            .collect();
        let tails: usize = planned
            .iter()
            .zip(&rates)
            .map(|(p, &rate)| p.trimmed * rate as usize / p.source.wav.rate.max(1) as usize * 16 / 28)
            .sum();
        if tails > 0 {
            println!("  {map_name}: one-shot tails cut, {tails} B at the bank's rates");
        }
        // Nothing the base disc had may be missing or slower. The floors above are
        // soft when the allocation cannot meet them, so the result is checked (against
        // the relaxed floors where the steps took them).
        let (reference_floor, pre_cue_floor) = if relax.get() {
            (&reference_relaxed, &pre_cue_relaxed)
        } else {
            (&reference, &pre_cue)
        };
        let mut lost: Vec<String> = reference_floor
            .iter()
            .filter(|(key, _)| !planned.iter().any(|p| p.entry.key == **key))
            .map(|(key, rate)| format!("{key} ({rate} Hz) missing"))
            .collect();
        lost.extend(planned.iter().zip(&rates).filter_map(|(p, &rate)| {
            let base = *reference_floor.get(p.entry.key.as_str())?;
            (rate < base_floor(p, base)).then(|| format!("{} {base} -> {rate} Hz", p.entry.key))
        }));
        // Nor anything slower than the pre-cue cook (the floor is hard; this is the proof).
        lost.extend(planned.iter().zip(&rates).filter_map(|(p, &rate)| {
            let floor = *pre_cue_floor.get(p.entry.key.as_str())?;
            (rate < floor).then(|| format!("{} {floor} -> {rate} Hz (pre-cue)", p.entry.key))
        }));
        let pre_cue_missing: Vec<&str> = pre_cue
            .keys()
            .copied()
            .filter(|key| !planned.iter().any(|p| p.entry.key == *key))
            .collect();
        if !pre_cue_missing.is_empty() && hev_trial.is_none() {
            println!(
                "  {map_name}: pre-cue samples not in the bank: {}",
                pre_cue_missing.join(", ")
            );
        }
        if !lost.is_empty() {
            if hev_trial.take().is_some() {
                hev_floor = hev_floor_kept.clone();
                reject_trial(map_name, &mut hev_extra, &mut hev_rejected);
                continue 'hev;
            }
            // The seated scientists' own lines go before a suit sentence or the map.
            if !seated_tried {
                seated_tried = true;
                let only = seated_only_keys(&bsp, map_index as u16, &sentences)?;
                let seated = |k: &MapAudioKey| k.class == MapAudioClass::Chatter && only.contains(&k.key);
                if keys.iter().any(seated) {
                    keys.retain(|k| !seated(k));
                    seated_off = true;
                    println!("  {map_name}: seated scientists' lines dropped, the map's own audio needs their SPU");
                    continue 'hev;
                }
            }
            if let Some(&last) = hev_chosen.last() {
                hev_keep = hev_chosen.len() - 1;
                println!(
                    "  {map_name}: suit sentence {} dropped, the map's own audio needs its SPU",
                    crate::hev::sentence_name(last)
                );
                continue 'hev;
            }
            lost.sort();
            return Err(format!(
                "{map_name}: {} sample(s) of the base disc lost or slower: {}",
                lost.len(),
                lost.join(", ")
            )
            .into());
        }
        // A suit sentence the block cap left out may still be paid for by the map's
        // rates above the base disc: it is tried, and kept only when no set-piece
        // sound is lost to it, no dialogue line, monster cue or set-piece sound
        // loses rate and no class needs its previous-cooker floor relaxed (a lost
        // base-disc sample or no allocation at all rejects it above). Loops,
        // effects and small talk above their base-disc rates pay.
        let speech: Vec<(String, u32)> = planned
            .iter()
            .zip(&rates)
            .filter(|(p, _)| {
                p.entry.class == MapAudioClass::Dialogue
                    || cue_keys.contains(&p.entry.key)
                    || late_keys.contains(&p.entry.key)
                    || spare_keys.contains(&p.entry.key)
                    || joined.iter().any(|(_, key)| key == &p.entry.key)
            })
            .map(|(p, &r)| (p.entry.key.clone(), r))
            .collect();
        if let Some((dropped, soft, before)) = hev_trial.take() {
            let slower = before.iter().any(|(key, rate)| {
                speech.iter().find(|(k, _)| k == key).is_none_or(|(_, r)| r < rate)
            });
            if setpiece_dropped.len() > dropped || relaxed.len() > soft || slower {
                hev_floor = hev_floor_kept.clone();
                reject_trial(map_name, &mut hev_extra, &mut hev_rejected);
                continue 'hev;
            }
            println!(
                "  {map_name}: suit sentence {} kept, paid for by rates above the relaxed floors",
                crate::hev::sentence_name(*hev_extra.last().expect("trial sentence"))
            );
            hev_floor_kept = hev_floor.clone();
            suit_relaxed = true;
        }
        if hev_keep == usize::MAX {
            // The most loops, effects and small talk could give up: each down to the
            // lowest rate its floors allow. A sentence that costs more than that and
            // the spare is not tried, since no trial could keep it.
            let headroom: usize = planned
                .iter()
                .zip(&steps)
                .zip(&candidates)
                .filter(|((p, _), _)| !speech.iter().any(|(k, _)| k == &p.entry.key))
                .map(|((p, &s), c)| {
                    // The relaxed floor may sit a step under the floors of this plan
                    // (an estimate: it only decides whether a trial is worth running).
                    let floor = pre_cue_step(p, &pre_cue_relaxed).map_or(c.max_step, |r| r.max(c.max_step));
                    p.bytes[s].saturating_sub(p.bytes[floor.max(s)])
                })
                .sum();
            while let Some(s) = hev_wanted.iter().copied().find(|&s| {
                !hev_chosen.contains(&s) && !hev_rejected.contains(&s) && hev_words.sentence_ready(s)
            }) {
                let mut with = hev_chosen.clone();
                with.push(s);
                let cost = suit_block(&with).1.saturating_sub(hev_spu) as usize;
                if cost <= spare_after {
                    // Spare SPU takes it without a trial (below).
                    break;
                }
                if cost > spare_after + headroom {
                    hev_rejected.push(s);
                    println!(
                        "  {map_name}: suit sentence {} not kept, it needs {cost} B and {} B could be given up",
                        crate::hev::sentence_name(s),
                        spare_after + headroom
                    );
                    continue;
                }
                hev_floor = speech.iter().cloned().collect();
                suit_ceilings = planned
                    .iter()
                    .zip(&rates)
                    .map(|(p, &r)| (p.entry.key.clone(), r))
                    .collect();
                hev_trial = Some((setpiece_dropped.len(), relaxed.len(), speech));
                hev_extra.push(s);
                continue 'hev;
            }
        }
        let hev_spu_planned = hev_spu;
        let chosen_before_growth = hev_chosen.len();
        // SPU RAM the bank leaves over goes to the suit: the sentences the block cap
        // left out join in priority order while they fit those bytes. The bank's
        // rates are already settled, so nothing else changes.
        // The plan is settled with the suit's block in SPU RAM; now its words move
        // to the room (all of them, or those past the resident ones) and only a
        // slot stays, when that holds every sentence the block had in less SPU.
        let moved = (suit_room.is_some() || suit_split.is_some())
            .then(|| {
                if suit_split.is_some() {
                    hev_words.split(&suit_resident, &suit_staged_set)
                } else {
                    hev_words.staged(&suit_staged_set)
                }
            })
            .filter(|m| {
                m.1 <= hev_spu + spare_after as u32
                    && hev_chosen.iter().all(|s| suit_staged_set.contains(s))
            });
        let suit_moved = moved.is_some();
        let (hev_block, hev_spu, hev_room) = if let Some(moved) = moved {
            println!(
                "  {map_name}: suit words move to the room: {} sentences, SPU {} -> {} B",
                suit_staged_set.len(),
                hev_spu,
                moved.1
            );
            moved
        } else {
            let cap = hev_spu + spare_after as u32;
            let mut grown = hev_chosen.clone();
            for &s in &hev_wanted {
                if grown.contains(&s) || !hev_words.sentence_ready(s) {
                    continue;
                }
                grown.push(s);
                if suit_block(&grown).1 > cap {
                    grown.pop();
                }
            }
            if grown.len() > hev_chosen.len() {
                println!(
                    "  {map_name}: suit block grows into spare SPU: +{} sentence(s)",
                    grown.len() - hev_chosen.len()
                );
                hev_chosen = grown;
                suit_block(&hev_chosen)
            } else {
                (hev_block, hev_spu, hev_room)
            }
        };
        // The bank may grow into what the suit gave up.
        let budget = budget + hev_spu_planned.saturating_sub(hev_spu) as usize;
        // What the suit leaves goes to the speaker's announcements, then to rates
        // above the class tops.
        let mut left = (spare_after as u32 + hev_spu_planned).saturating_sub(hev_spu) as usize;
        // The SPU the suit's move frees goes first to the set-piece samples the plan
        // left out, each at its lowest accepted rate, by importance (a missing
        // sound is worse than a lower rate); every other sample keeps its rate.
        // Only the freed bytes: what the bank left before the move goes on as it
        // did (new samples, the speaker's lines, then rates).
        let mut freed = hev_spu_planned.saturating_sub(hev_spu) as usize;
        if suit_moved {
            dropped_planned.sort_by_key(|p| spare_rank(&p.entry.wavs[0]));
            let (mut back, mut out) = (Vec::new(), Vec::new());
            for p in dropped_planned.drain(..) {
                let overhead = pack_overhead(planned.len() + 1) - pack_overhead(planned.len());
                let step = p.ladder.len() - 1;
                if p.bytes[step] + overhead <= freed.min(left) && planned.len() < RUNTIME_MAX_MAP_AUDIO {
                    left -= p.bytes[step] + overhead;
                    freed -= p.bytes[step] + overhead;
                    back.push(format!("{} {} Hz {} B", p.entry.wavs[0], p.ladder[step], p.bytes[step]));
                    candidates.push(psx_audio_cook::rate::Candidate {
                        bytes: p.bytes.clone(),
                        loss: vec![0.0; p.ladder.len()],
                        weight: 0.0,
                        max_step: step,
                    });
                    steps.push(step);
                    planned.push(p);
                } else {
                    out.push(format!("{} {} B", p.entry.wavs[0], p.bytes[step] + overhead));
                }
            }
            println!(
                "  {map_name}: the suit's freed SPU brings back [{}] still out [{}], {freed} B of it left",
                back.join(", "),
                out.join(", ")
            );
        }
        // The new samples first, each at the highest rate of its ladder that fits.
        let mut late_missed = false;
        for p in after_suit {
            let overhead = pack_overhead(planned.len() + 1) - pack_overhead(planned.len());
            let name = if late_keys.contains(&p.entry.key) {
                p.entry.key.clone()
            } else {
                p.entry.wavs[0].clone()
            };
            match (0..p.ladder.len()).find(|&s| p.bytes[s] + overhead <= left) {
                Some(step) if planned.len() < RUNTIME_MAX_MAP_AUDIO => {
                    left -= p.bytes[step] + overhead;
                    println!(
                        "  {map_name}: new sample {name} banked at {} Hz ({} B) in what the bank and suit leave",
                        p.ladder[step], p.bytes[step]
                    );
                    candidates.push(psx_audio_cook::rate::Candidate {
                        bytes: p.bytes.clone(),
                        loss: vec![0.0; p.ladder.len()],
                        weight: 0.0,
                        max_step: p.ladder.len() - 1,
                    });
                    steps.push(step);
                    planned.push(p);
                }
                _ => {
                    late_missed |= late_keys.contains(&p.entry.key);
                    println!(
                        "  {map_name}: new sample {name} not banked: needs {} B at {} Hz, {left} B left by the bank and suit",
                        p.bytes.last().copied().unwrap_or(0) + overhead,
                        p.ladder.last().copied().unwrap_or(0)
                    );
                }
            }
        }
        if late_missed && !late_in_bank {
            // Plan again with the grown suit block fixed (its sentences held as
            // extras) and the new samples among the cues, for the relaxed floors.
            hev_extra.extend(hev_chosen[chosen_before_growth..].iter().copied());
            // Every sample keeps its rate in this plan, less one ladder step at most
            // 15 % (Manny 12-01); speech keeps it whole.
            late_floor = planned
                .iter()
                .zip(&rates)
                .map(|(p, &rate)| {
                    let below = RATE_LADDER.iter().copied().find(|&r| r < rate);
                    let speech = matches!(p.entry.class, MapAudioClass::Dialogue | MapAudioClass::Chatter);
                    let floor = match below {
                        Some(r) if !speech && r * 100 >= rate * (100 - STEP_ROOM_MAX_DROP_PERCENT) => r,
                        _ => rate,
                    };
                    (p.entry.key.clone(), floor)
                })
                .collect();
            late_in_bank = true;
            println!("  {map_name}: new samples planned again at the relaxed floors, suit block kept");
            continue 'hev;
        }
        let room = RUNTIME_MAX_MAP_AUDIO.saturating_sub(planned.len());
        let (lines, line_rate, taken) =
            place_speaker(valve, &speaker, &mut planned, &mut steps, &mut candidates, left, room)?;
        if !speaker.is_empty() {
            let floor: usize = speaker
                .iter()
                .map(|k| concat_sources(valve, &k.wavs).ok().flatten().map_or(0, |s| psau_size(&s, SPEAKER_RATE_FLOOR.min(s.wav.rate), false) + 8))
                .sum();
            println!(
                "  {map_name}: speaker announcements: {lines} of {} banked at {line_rate} Hz, {taken} B ({floor} B for all at {SPEAKER_RATE_FLOOR} Hz, {left} B left by the bank and suit)",
                speaker.len()
            );
        }
        let left = left - taken;
        let (raised, added) = raise_into_spare(&mut planned, &mut steps, &mut candidates, left);
        if raised > 0 {
            println!(
                "  {map_name}: {raised} sample(s) raised into the SPU left over: +{added} B, {} B still spare",
                left - added
            );
        }
        // Recomputed: the new samples and the speaker's lines joined after `rates`.
        let _ = rates;
        let rates: Vec<u32> = planned
            .iter()
            .zip(&steps)
            .map(|(p, &step)| p.ladder[step])
            .collect();
        let blob_key = |p: &Planned<'_>, rate: u32| (p.cache_key(), rate, p.looping);
        // One job per distinct (sound, rate, loop): a map can list the same
        // sound under two keys (an NPC use reply and its sentence).
        let mut wanted: Vec<((String, u32, bool), &Planned<'_>)> = Vec::new();
        for (p, &rate) in planned.iter().zip(&rates) {
            let key = blob_key(p, rate);
            if !blob_cache.contains_key(&key) && !wanted.iter().any(|(k, _)| *k == key) {
                wanted.push((key, p));
            }
        }
        let jobs: Vec<(&Source, u32, bool)> = wanted
            .iter()
            .map(|((_, rate, looping), p)| (&p.source, *rate, *looping))
            .collect();
        for ((key, _), blob) in wanted.iter().zip(cook_parallel(&jobs)) {
            blob_cache.insert(key.clone(), blob);
        }
        let mut blobs: Vec<Vec<u8>> = planned
            .iter()
            .zip(&rates)
            .map(|(p, &rate)| blob_cache[&blob_key(p, rate)].clone())
            .collect();
        for ((p, &rate), blob) in planned.iter().zip(&rates).zip(&blobs) {
            let cooked_rate = u32::from_le_bytes(blob[16..20].try_into()?);
            if cooked_rate != rate || blob.len() != psau_size(&p.source, rate, p.looping) {
                return Err(format!("{map_name}: {} cooked out of order", p.entry.key).into());
            }
        }
        let predicted = pack_overhead(planned.len())
            + planned
                .iter()
                .zip(&steps)
                .map(|(p, &s)| p.bytes[s])
                .sum::<usize>();
        let before = pack_overhead(blobs.len()) + blobs.iter().map(Vec::len).sum::<usize>();
        let mut window = stage_replies(valve, &bsp, map_index as u16, sentences, &planned, &mut blobs, hev_room.len())?;
        if !hev_room.is_empty() {
            window = Some(crate::voice_window::append_hev(window, map_index as u16, &hev_room));
        }
        // The original two groups cannot fit in SPU RAM together with this map's effects.
        // Keep every directly banked phrase. Stage the rest using reserved texture columns.
        if matches!((map_index, map_name), (7, "c1a0a") | (17, "c1a1f")) {
            let keys: Vec<_> = planned.iter().map(|p| p.entry.key.as_str()).collect();
            let mut extra = Vec::new();
            for key in &speaker[lines..] {
                let source = concat_sources(valve, &key.wavs)?.ok_or("missing PA recording")?;
                extra.push((key.key.clone(), cook_psau(&source, SPEAKER_RATE_FLOOR, false)));
            }
            let pixels = radio::assign(map_index, &keys, &mut blobs,
                window.as_mut().ok_or("missing radio speech window")?, &extra)?;
            for (i, (name, _)) in extra.iter().enumerate() {
                manifest.push(format!("{map_index}|{}|{name}", keys.len() + i));
            }
            fs::write(output.join(format!("radio_{map_index}.hpa")), &pixels)?;
            println!("  {map_name}: {} further PA announcements backed by {} VRAM bytes", extra.len(), pixels.len());
        }
        let pack = hsfx(&blobs);
        if before != predicted || pack.len() > before || before > budget {
            return Err(format!(
                "{map_name}: predicted {predicted} bytes, encoded {before}, staged {} bytes (SPU budget {budget})",
                pack.len()
            )
            .into());
        }
        let chunk = 3100 + map_index;
        if let Some(data) = window {
            fs::write(output.join(format!("window_{map_index}.hvw")), data)?;
            manifest.push(format!("{map_index}|255|window:1"));
        }
        let mut chunk_bytes = pack.clone();
        if !hev_block.is_empty() {
            // The suit block, then its offset as the chunk's last word.
            chunk_bytes.extend_from_slice(&hev_block);
            chunk_bytes.extend_from_slice(&(pack.len() as u32).to_le_bytes());
        }
        fs::write(output.join(format!("chunk_{chunk}.psxa")), &chunk_bytes)?;
        manifest.extend(
            planned
                .iter()
                .enumerate()
                .map(|(id, p)| format!("{map_index}|{id}|{}", p.entry.key)),
        );
        const TIE: &str = "sfx:shot:scientist/weartie.wav";
        if map_name == "c1a0d"
            && event_targets.contains("*snd:scientist/weartie.wav")
            && !planned.iter().any(|p| p.entry.key == TIE)
        {
            if let Some(id) = planned.iter().enumerate().position(|(i, p)| {
                checktie_recording(p.entry, &blobs[i], &blob_cache[&blob_key(p, rates[i])])
            }) {
                manifest.push(format!("{map_index}|{id}|{TIE}"));
            }
        }
        if seated_off {
            manifest.push(format!("{map_index}|255|seated:off"));
        }
        // A new sample that did not fit is listed with the audited ones: its entity
        // still cooks, silent, so the map's logic is the same whether it fits or not.
        unbanked.extend(
            late_keys
                .iter()
                .filter(|key| !planned.iter().any(|p| &p.entry.key == *key))
                .map(|key| format!("{map_index}|{key}")),
        );
        for (id, ((p, &rate), (c, &step))) in planned
            .iter()
            .zip(&rates)
            .zip(candidates.iter().zip(&steps))
            .enumerate()
        {
            let class = match p.entry.class {
                MapAudioClass::Dialogue => "dialogue",
                MapAudioClass::Chatter => "chatter",
                MapAudioClass::OneShot => "shot",
                MapAudioClass::Loop => "loop",
            };
            rates_report.push(format!(
                "{map_name}|{id}|{}|{class}|{rate}|{}|{:.2}|{:.2}|{}",
                p.entry.key,
                c.bytes[step],
                p.source.seconds(),
                c.loss[step],
                p.entry.wavs.join("+")
            ));
        }
        let count = |class| planned.iter().filter(|p| p.entry.class == class).count();
        let range = |class| {
            let mut class_rates = planned
                .iter()
                .zip(&rates)
                .filter(|(p, _)| p.entry.class == class)
                .map(|(_, &rate)| rate);
            let Some(first) = class_rates.next() else {
                return String::from("-");
            };
            let (mut lo, mut hi) = (first, first);
            for rate in class_rates {
                lo = lo.min(rate);
                hi = hi.max(rate);
            }
            if lo == hi {
                format!("{lo}")
            } else {
                format!("{lo}-{hi}")
            }
        };
        println!(
            "  {map_name} (idx {map_index}, chunk {chunk}, core {core_chunk}): {} dialogue @{} + {} chatter @{} + {} shot @{} + {} loop @{} Hz, {} KB",
            count(MapAudioClass::Dialogue),
            range(MapAudioClass::Dialogue),
            count(MapAudioClass::Chatter),
            range(MapAudioClass::Chatter),
            count(MapAudioClass::OneShot),
            range(MapAudioClass::OneShot),
            count(MapAudioClass::Loop),
            range(MapAudioClass::Loop),
            pack.len() / 1024,
        );
        if hev_spu > 0 {
            println!(
                "    suit voice: {} sentences, {} SPU bytes, {}",
                hev_chosen.len(),
                hev_spu,
                crate::hev::describe(&hev_wanted, &hev_chosen)
            );
        }
        break 'hev;
        }
    }
                    Ok((manifest, rates_report, unbanked))
                    })()
                    .map_err(|e| e.to_string())
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("voice cooking thread"))
            .collect()
    });
    let mut manifest = Vec::new();
    let mut rates_report = vec![String::from(
        "map|id|key|class|rate_hz|bytes|seconds|predicted_loss_db|wavs",
    )];
    let mut unbanked = Vec::new();
    for part in parts {
        let (m, r, u) = part?;
        manifest.extend(m);
        unbanked.extend(u);
        rates_report.extend(r);
    }
    airlock::restore(
        valve,
        map_list,
        &sfx_dir,
        output,
        &mut manifest,
        &mut unbanked,
        &mut rates_report,
    )?;
    use_click::restore(&sfx_dir, output, &manifest)?;
    if map_list.split_whitespace().nth(10) == Some("c1a0d")
        && event_targets.contains("*snd:buttons/latchunlocked2.wav")
    {
        use_click::restore_latch(valve, &sfx_dir, output, &mut manifest, &mut rates_report)?;
    }
    office::restore(valve, map_list, &sfx_dir)?;
    impacts::restore(
        valve,
        map_list,
        &sfx_dir,
        output,
        &mut manifest,
        &mut rates_report,
    )?;
    office_suit::restore(
        valve,
        map_list,
        output,
        &hev_words,
        &manifest,
        &mut rates_report,
    )?;
    office_words::restore(
        valve,
        map_list,
        &sfx_dir,
        output,
        &hev_words,
        &mut manifest,
        &mut rates_report,
    )?;
    sparks::restore(
        valve,
        map_list,
        &sfx_dir,
        output,
        &mut manifest,
        &mut rates_report,
    )?;
    fs::write(output.join("manifest.txt"), manifest.join("\n") + "\n")?;
    // What the bank audit left out, so the map cook keeps those entities (silent) and
    // the map's logic, and with it its saved-progress identity, does not change.
    let unbanked: String = unbanked.iter().map(|line| format!("{line}\n")).collect();
    fs::write(output.join("unbanked.txt"), unbanked)?;
    fs::write(output.join("rates.txt"), rates_report.join("\n") + "\n")?;
    println!(
        "map audio -> {} ({} samples across maps)",
        output.display(),
        manifest.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checktie_needs_the_exact_resident_line() {
        let mut entry = MapAudioKey {
            key: "SC_PIDLE1".into(),
            class: MapAudioClass::Chatter,
            wavs: vec!["scientist/weartie.wav".into()],
        };
        assert!(checktie_recording(&entry, b"clip", b"clip"));
        assert!(!checktie_recording(&entry, b"pool", b"clip"));
        entry.wavs.push("other.wav".into());
        assert!(!checktie_recording(&entry, b"clip", b"clip"));
        entry.wavs = vec!["scientist/weartie.wav#p120".into()];
        assert!(!checktie_recording(&entry, b"clip", b"clip"));
    }

    #[test]
    fn a_staged_suit_s_room_goes_to_cries_before_idles_before_steps() {
        let mut wavs = [
            "common/npc_step1.wav",
            "headcrab/hc_idle1.wav",
            "scientist/nooo.wav",
            "headcrab/hc_headbite.wav",
        ];
        wavs.sort_by_key(|w| spare_rank(w));
        assert_eq!(
            &wavs[2..],
            ["headcrab/hc_idle1.wav", "common/npc_step1.wav"]
        );
        assert_eq!(spare_rank("scientist/sci_fear1.wav"), 0);
        assert_eq!(spare_rank("player/pl_metal1.wav"), 2);
        assert_eq!(spare_rank("player/pl_fallpain3.wav"), 0);
    }

    #[test]
    #[ignore = "set HL_VALVE and run on the retained rates and arena audit before recooking"]
    fn budget_decline_windows() -> Result<()> {
        let valve = std::env::var_os("HL_VALVE").expect("HL_VALVE");
        let valve = Path::new(&valve);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let rates = fs::read_to_string(root.join("data/voices/rates.txt"))?;
        let audit = fs::read_to_string(root.join(".hlpsx/reports/weapon-cache-ram.csv"))?;
        let sentences = load_sentences(valve)?;
        let mut checked = 0;
        let mut banks = BTreeMap::new();
        for line in rates.lines().skip(1) {
            let fields: Vec<_> = line.split('|').collect();
            banks.entry(fields[0]).or_insert_with(Vec::new).push(fields);
        }
        for (map, rows) in banks {
            if !rows.iter().any(|f| f[2].ends_with(":decline")) {
                continue;
            }
            assert!(
                !rows.iter().any(|f| f[2].contains(":decline:")),
                "use a pre-expansion bank"
            );
            let actors = bsp_entities(&valve.join(format!("maps/{map}.bsp")))?;
            let speakers = actors
                .iter()
                .filter(|a| {
                    spawnflags(a) & 256 != 0
                        && matches!(
                            a.get("classname").map(String::as_str),
                            Some("monster_scientist" | "monster_barney")
                        )
                })
                .count();
            let mut replies = Vec::new();
            prepend_use_replies(&actors, &sentences, &mut HashSet::new(), &mut replies)?;
            let extra = replies
                .iter()
                .filter(|r| r.key.contains(":decline:"))
                .map(|r| concat_sources(valve, &r.wavs).map(|s| s.expect("decline source")))
                .collect::<Result<Vec<_>>>()?;
            let margin = audit
                .lines()
                .skip(1)
                .filter_map(|line| {
                    let f: Vec<_> = line.split(',').collect();
                    (f[1] == map).then(|| f[6].parse::<usize>().unwrap())
                })
                .min()
                .expect("audited destination");
            let mut base = Vec::new();
            let mut optional = Vec::new();
            for f in &rows {
                let bytes = f[5].parse::<usize>()?;
                if f[2].ends_with(":decline") {
                    base.push(bytes);
                } else if f[3] == "chatter" || (f[3] == "dialogue" && f[2].starts_with("HOLO_")) {
                    optional.push((f[1].parse()?, bytes));
                }
            }
            let (hz, p) = RATE_LADDER
                .iter()
                .copied()
                .filter(|&hz| (2400..=11025).contains(&hz))
                .find_map(|hz| {
                    let sizes: Vec<_> = extra.iter().map(|s| psau_size(s, hz, false)).collect();
                    crate::voice_window::plan(speakers, &base, &sizes, &optional, margin)
                        .map(|p| (hz, p))
                })
                .unwrap_or_else(|| panic!("{map}: no safe speech window"));
            println!("{map} hz={hz} slots={} bytes={} remaining_spu={} arena={} remaining_ram={} moved={:?}",
                p.slots, p.slot_bytes, p.freed - p.slots * p.slot_bytes, p.arena, margin - p.arena, p.moved);
            checked += 1;
        }
        assert_eq!(checked, 9);
        Ok(())
    }

    #[test]
    fn break_sound_follows_cbreakable_die() {
        let ent = |m: &str| -> HashMap<String, String> {
            [("classname", "func_breakable"), ("material", m)]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let sound = |m: &str| BREAK_SOUNDS[breakable_material(&ent(m))];
        assert_eq!(sound("8"), "debris/bustconcrete1.wav");
        assert_eq!(sound("4"), "debris/bustconcrete1.wav");
        assert_eq!(sound("12"), "debris/bustcrate1.wav");
        assert_eq!(sound("-1"), "debris/bustcrate1.wav");
        assert_eq!(sound("6"), "debris/bustmetal1.wav");
        assert_eq!(sound("7"), "common/null.wav");
        assert_eq!(sound("9"), "common/null.wav");
    }

    #[test]
    fn breakables_bring_their_material_sound_families() {
        let ent = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let glass = ent(&[("classname", "func_breakable")]);
        assert_eq!(
            breakable_sound_classes(&glass),
            ["@bust_glass", "@break_glass"]
        );
        let computer = ent(&[("classname", "func_breakable"), ("material", "6")]);
        assert_eq!(
            breakable_sound_classes(&computer),
            ["@bust_metal", "@break_glass", "@break_metal"]
        );
        // Trigger-only: dies, takes no damage.
        let trigger = ent(&[
            ("classname", "func_breakable"),
            ("material", "1"),
            ("spawnflags", "1"),
        ]);
        assert_eq!(breakable_sound_classes(&trigger), ["@bust_wood"]);
        let unbreakable = ent(&[("classname", "func_breakable"), ("material", "7")]);
        assert!(breakable_sound_classes(&unbreakable).is_empty());
        let odd = ent(&[("classname", "func_breakable"), ("material", "12")]);
        assert_eq!(breakable_sound_classes(&odd), ["@bust_wood", "@break_wood"]);
        let pushable = ent(&[("classname", "func_pushable"), ("material", "4")]);
        assert!(breakable_sound_classes(&pushable).is_empty());
        let breakable_crate = ent(&[("classname", "func_pushable"), ("spawnflags", "128")]);
        assert_eq!(
            breakable_sound_classes(&breakable_crate),
            ["@bust_glass", "@break_glass"]
        );
        // Every family named here has slots in the set-piece table.
        for class in ["glass", "metal", "wood", "concrete", "flesh"] {
            for prefix in ["@break_", "@bust_"] {
                let name = format!("{prefix}{class}");
                assert!(hl_format::setpiece_audio::SOUNDS
                    .iter()
                    .any(|s| s.class == name));
            }
        }
    }

    #[test]
    fn a_followers_reply_groups_bring_their_other_members() {
        let mut sentences: HashMap<String, Vec<String>> = HashMap::new();
        for (group, count) in [
            ("SC_OK", 9),
            ("SC_WAIT", 7),
            ("BA_OK", 7),
            ("BA_WAIT", 6),
            ("BA_HAZ_OK", 3),
        ] {
            for n in 0..count {
                sentences.insert(format!("{group}{n}"), vec![format!("{group}{n}.wav")]);
            }
        }
        sentences.insert("SC_ONE".into(), vec!["one.wav".into()]);
        let actor = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|&(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        // A scientist who may follow: the whole of both groups less the bank's line.
        let members = reply_members(&[actor(&[("classname", "monster_scientist")])], &sentences);
        assert!(members[0].is_empty() && members[1].is_empty());
        assert_eq!(
            members[2],
            ["SC_OK0", "SC_OK1", "SC_OK2", "SC_OK3", "SC_OK4", "SC_OK5", "SC_OK6", "SC_OK8"]
        );
        assert_eq!(
            members[3],
            ["SC_WAIT0", "SC_WAIT1", "SC_WAIT2", "SC_WAIT3", "SC_WAIT4", "SC_WAIT5"]
        );
        // Before the disaster nobody follows, so nobody answers from these groups.
        let before = [
            actor(&[("classname", "monster_scientist"), ("spawnflags", "256")]),
            actor(&[("classname", "monster_barney"), ("spawnflags", "256")]),
        ];
        assert!(reply_members(&before, &sentences).iter().all(Vec::is_empty));
        // An authored group is drawn from whole; one sentence named with `!` stands alone.
        let authored = [actor(&[
            ("classname", "monster_barney"),
            ("UseSentence", "BA_HAZ_OK"),
            ("UnUseSentence", "!SC_ONE"),
        ])];
        let members = reply_members(&authored, &sentences);
        assert_eq!(members[0], ["BA_HAZ_OK1", "BA_HAZ_OK2"]);
        assert!(members[1].is_empty());
        let members = reply_members(&[actor(&[("classname", "monster_barney")])], &sentences);
        assert_eq!(
            members[0],
            ["BA_OK1", "BA_OK2", "BA_OK3", "BA_OK4", "BA_OK5", "BA_OK6"]
        );
        assert_eq!(
            members[1],
            ["BA_WAIT0", "BA_WAIT1", "BA_WAIT2", "BA_WAIT3", "BA_WAIT5"]
        );
    }

    #[test]
    fn further_replies_fill_exactly_what_the_room_leaves() {
        use hl_format::voice_window::reply;
        let sizes: [Vec<usize>; REPLY_GROUPS] = [
            vec![2000, 900],
            vec![],
            vec![3000, 1600, 1700, 9000],
            vec![1700, 1650],
        ];
        // Nothing fits under the shortest member plus the header.
        assert!(fit_replies(&sizes, 8000, reply::HEADER + 899)
            .iter()
            .all(Vec::is_empty));
        assert_eq!(fit_replies(&sizes, 8000, reply::HEADER + 900)[0], [1]);
        // The scientist's groups first, a second line each before any third.
        let taken = fit_replies(&sizes, 8000, reply::HEADER + 1600 + 1650);
        assert_eq!(taken, [vec![], vec![], vec![1], vec![1]]);
        let taken = fit_replies(
            &sizes,
            8000,
            reply::HEADER + 1600 + 1650 + 900 + 1700 + 1700,
        );
        assert_eq!(taken, [vec![1], vec![], vec![1, 2], vec![0, 1]]);
        // One byte less and the last of them stays out.
        let taken = fit_replies(
            &sizes,
            8000,
            reply::HEADER + 1600 + 1650 + 900 + 1700 + 1699,
        );
        assert_eq!(taken, [vec![1], vec![], vec![1, 2], vec![1]]);
        // A member longer than a slot never goes in, whatever the room.
        let taken = fit_replies(&sizes, 8000, usize::MAX / 2);
        assert_eq!(taken, [vec![0, 1], vec![], vec![0, 1, 2], vec![0, 1]]);
        // No more than the ids a group has.
        let many: [Vec<usize>; REPLY_GROUPS] = [vec![], vec![], vec![48; 12], vec![]];
        assert_eq!(
            fit_replies(&many, 8000, usize::MAX / 2)[2].len(),
            usize::from(reply::MOST)
        );
    }

    #[test]
    fn campaign_and_training_use_replies_keep_stable_aliases() {
        let actors = vec![
            HashMap::from([
                ("classname".into(), "monster_barney".into()),
                ("UseSentence".into(), "BA_HAZ_OK".into()),
                ("UnUseSentence".into(), "BA_HAZ_WAIT".into()),
            ]),
            HashMap::from([("classname".into(), "monster_scientist".into())]),
        ];
        let sentences: HashMap<_, _> = [
            "BA_HAZ_OK0",
            "BA_HAZ_WAIT0",
            "BA_POK2",
            "SC_OK7",
            "SC_WAIT6",
            "SC_POK1",
        ]
        .into_iter()
        .map(|key| (key.to_string(), vec![format!("{key}.wav")]))
        .collect();
        let mut result = Vec::new();
        prepend_use_replies(&actors, &sentences, &mut HashSet::new(), &mut result).unwrap();
        assert_eq!(result.len(), 4);
        assert_eq!(result[0].key, "use:barney:start");
        assert_eq!(result[0].wavs, ["BA_HAZ_OK0.wav"]);
        assert_eq!(result[1].wavs, ["BA_HAZ_WAIT0.wav"]);
        assert_eq!(result[2].key, "use:scientist:start");
        assert_eq!(result[3].wavs, ["SC_WAIT6.wav"]);
    }

    #[test]
    fn predisaster_declines_keep_both_groups_contiguous_and_complete() {
        let actors = ["monster_barney", "monster_scientist"].map(|class| {
            HashMap::from([
                ("classname".into(), class.into()),
                ("spawnflags".into(), "256".into()),
            ])
        });
        let mut sentences = HashMap::new();
        for (prefix, count) in [("BA_POK", 4), ("SC_POK", 5)] {
            for n in 0..count {
                let name = format!("{prefix}{n}");
                sentences.insert(name.clone(), vec![name]);
            }
        }
        let mut result = Vec::new();
        prepend_use_replies(&actors, &sentences, &mut HashSet::new(), &mut result).unwrap();
        assert_eq!(result.len(), 9);
        for (group, tag, base) in [
            (&result[..4], "barney", "BA_POK2"),
            (&result[4..], "scientist", "SC_POK1"),
        ] {
            assert_eq!(group[0].wavs, [base]);
            for (i, entry) in group.iter().enumerate() {
                let suffix = if i == 0 {
                    String::new()
                } else {
                    format!(":{i}")
                };
                assert_eq!(entry.key, format!("use:{tag}:decline{suffix}"));
                assert!(sentences.remove(&entry.wavs[0]).is_some());
            }
        }
        assert!(sentences.is_empty());
    }

    #[test]
    fn wav_loop_metadata_requires_an_authored_loop_record() {
        let mut cue = vec![0u8; 28];
        cue[..4].copy_from_slice(&1u32.to_le_bytes());
        assert!(wav_chunk_declares_loop(b"cue ", &cue));

        let mut smpl = vec![0u8; 60];
        smpl[28..32].copy_from_slice(&1u32.to_le_bytes());
        assert!(wav_chunk_declares_loop(b"smpl", &smpl));

        assert!(!wav_chunk_declares_loop(b"LIST", b"adtlltxt"));
        assert!(!wav_chunk_declares_loop(b"cue ", &[0, 0, 0, 0]));
        assert!(!wav_chunk_declares_loop(b"smpl", &[0; 32]));
    }

    #[test]
    fn predicted_psau_size_matches_the_cooked_blob() {
        for (rate, looping) in [
            (11_025, false),
            (6_000, false),
            (1_400, true),
            (5_000, true),
        ] {
            let source = Source {
                wav: Wav {
                    rate: 22_050,
                    samples: (0..9_001)
                        .map(|i| ((i * 37) % 2_000) as f64 - 1_000.0)
                        .collect(),
                    loop_start: None,
                    loop_end: None,
                    bits: 8,
                },
                has_loop_metadata: looping,
            };
            assert_eq!(
                cook_psau(&source, rate, looping).len(),
                psau_size(&source, rate, looping)
            );
        }
    }

    #[test]
    fn map_loops_become_whole_block_hardware_loops() {
        let source = Source {
            wav: Wav {
                rate: 11_025,
                samples: (0..5_000)
                    .map(|i| ((i % 50) as f64 - 25.0) * 400.0)
                    .collect(),
                loop_start: None,
                loop_end: None,
                bits: 16,
            },
            has_loop_metadata: true,
        };
        let blob = cook_psau(&source, 1_400, true);
        let adpcm = &blob[32..];
        let blocks = adpcm.len() / 16;
        assert_eq!(adpcm[1] & 0x07, 0x04, "loop starts on the first block");
        assert_eq!(adpcm[0] >> 4, 0, "the re-entry block ignores history");
        assert_eq!(adpcm[(blocks - 1) * 16 + 1] & 0x07, 0x03);
        let count = u32::from_le_bytes(blob[20..24].try_into().unwrap()) as usize;
        assert_eq!(count, blocks * 28, "no zero padding plays at the seam");
    }

    #[test]
    fn core_rate_raises_only_sounds_their_resident_rate_would_erase() {
        let tone = |hz: f64| Source {
            wav: Wav {
                rate: 22_050,
                samples: (0..11_025)
                    .map(|i| (i as f64 * hz * std::f64::consts::TAU / 22_050.0).sin() * 9_000.0)
                    .collect(),
                loop_start: None,
                loop_end: None,
                bits: 16,
            },
            has_loop_metadata: false,
        };
        // A 4 kHz beep cannot survive a 5 kHz resident rate; it is raised,
        // never past the core's top rate.
        let raised = core_rate(&tone(4_000.0), 5_000);
        assert!(
            (9_000..=11_025).contains(&raised),
            "beep cooked at {raised} Hz"
        );
        // A 9 kHz beep keeps no level below the cap; it gets the cap.
        assert_eq!(core_rate(&tone(9_000.0), 11_025), 11_025);
        // A 400 Hz thud loses nothing at 5 kHz and keeps its resident rate.
        assert_eq!(core_rate(&tone(400.0), 5_000), 5_000);
    }

    #[test]
    fn entry_ladders_respect_class_range_and_source_rate() {
        assert_eq!(entry_ladder(MapAudioClass::Dialogue, 22_050)[0], 11_025);
        assert_eq!(
            *entry_ladder(MapAudioClass::Dialogue, 22_050)
                .last()
                .unwrap(),
            2_400
        );
        assert_eq!(entry_ladder(MapAudioClass::Loop, 11_025)[0], 8_000);
        assert_eq!(
            *entry_ladder(MapAudioClass::Loop, 11_025).last().unwrap(),
            1_400
        );
        let low = entry_ladder(MapAudioClass::OneShot, 5_512);
        assert_eq!(low[0], 5_512);
        assert!(low.windows(2).all(|w| w[0] > w[1]));
    }

    #[test]
    fn nihilanth_vocalisations_weigh_like_speech() {
        let key = |path: &str| MapAudioKey {
            key: format!("sfx:shot:{path}"),
            wavs: vec![path.to_string()],
            class: MapAudioClass::OneShot,
        };
        assert!(class_weight(&key("x/x_die1.wav")) > class_weight(&key("x/x_ballattack1.wav")));
        assert!(
            class_weight(&key("nihilanth/nil_thetruth.wav"))
                > class_weight(&key("debris/bustglass1.wav"))
        );
    }

    #[test]
    fn core_census_keeps_what_a_map_can_emit() {
        let classes: HashSet<String> = ["monster_alien_slave", "func_healthcharger"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let silenced = unreachable_core_ids(&classes);
        assert!(
            silenced.contains(&44),
            "only the suit pickup speaks the power-on line"
        );
        for kept in [24, 38, 39, 47, 55, 34, 35, 64, 0, 12, 19] {
            assert!(!silenced.contains(&kept), "id {kept} must stay");
        }
        for gone in [20, 21, 29, 30, 31, 32, 33, 36, 37, 40, 41, 48, 56] {
            assert!(silenced.contains(&gone), "id {gone} is unreachable");
        }
    }

    #[test]
    fn suit_logon_sentence_splits_attached_goldsrc_commas() {
        let sentences = parse_sentences(
            "HEV_AAx fvox/bell, HEV_logon, powerarmor_on, \
             atmospherics_on,vitalsigns_on, automedic_on, weaponselect_on, \
             munitionview_on, communications_on, safe_day",
        );
        let c = "fvox/_comma.wav";
        assert_eq!(
            sentences.get("HEV_AAX").unwrap(),
            &[
                "fvox/bell.wav",
                c,
                "fvox/HEV_logon.wav",
                c,
                "fvox/powerarmor_on.wav",
                c,
                "fvox/atmospherics_on.wav",
                c,
                "fvox/vitalsigns_on.wav",
                c,
                "fvox/automedic_on.wav",
                c,
                "fvox/weaponselect_on.wav",
                c,
                "fvox/munitionview_on.wav",
                c,
                "fvox/communications_on.wav",
                c,
                "fvox/safe_day.wav",
            ]
        );
    }

    #[test]
    fn vox_parameters_shape_the_word() {
        let word = || Source {
            wav: Wav {
                rate: 11_025,
                samples: (0..11_025)
                    .map(|i| ((i % 50) as f64 - 25.0) * 400.0)
                    .collect(),
                loop_start: None,
                loop_end: None,
                bits: 16,
            },
            has_loop_metadata: false,
        };
        let len = |p: &str| {
            let mut s = word();
            apply_vox_params(&mut s, VOX_DEFAULT.read(p));
            s.wav.samples.len()
        };
        assert_eq!(len(""), 11_025);
        // (p200): an octave up, half as long; (p50) twice as long.
        assert!((5_500..=5_525).contains(&len("p200")), "{}", len("p200"));
        assert!((22_040..=22_060).contains(&len("p50")), "{}", len("p50"));
        // (e50) and (s50): half the word (the cut moves past quiet samples only).
        assert!((5_500..=5_525).contains(&len("e50")));
        assert!((5_500..=5_525).contains(&len("s50")));
        // (t30): 30 % dropped in 20 ms slices, the rate kept.
        assert!((7_600..=7_900).contains(&len("t30")), "{}", len("t30"));
        let mut quiet = word();
        apply_vox_params(&mut quiet, VOX_DEFAULT.read("v50"));
        assert_eq!(quiet.wav.samples[0], word().wav.samples[0] * 0.5);
    }

    #[test]
    fn sentences_read_as_goldsrc_vox() {
        let s = parse_sentences(
            "NA0 access denied\n\
             NA18 (p105) no, no, and no(p80)\n\
             C1A1_2 buzwarn buzwarn (p102) warning, unauthorized biological forms\n\
             HG_GREN3 hgrunt/(p110 t40) clik(p120) get!(e78) down!(t30) clik \n\
             HEV_DMG1 fvox/(p160) boop, boop, (p100) major_lacerations\n\
             C1A1_5 buzwarn warning, sector c elevator failure. do not use.",
        );
        assert_eq!(s["NA0"], ["vox/access.wav", "vox/denied.wav"]);
        let p105 = "#p105,v100,s0,e100,t0";
        assert_eq!(
            s["NA18"],
            [
                format!("vox/no.wav{p105}"),
                format!("vox/_comma.wav{p105}"),
                format!("vox/no.wav{p105}"),
                format!("vox/_comma.wav{p105}"),
                format!("vox/and.wav{p105}"),
                "vox/no.wav#p80,v100,s0,e100,t0".to_string(),
            ]
        );
        assert_eq!(s["C1A1_2"][1], "vox/buzwarn.wav");
        assert_eq!(s["C1A1_2"][2], "vox/warning.wav#p102,v100,s0,e100,t0");
        assert_eq!(s["C1A1_2"][3], "vox/_comma.wav#p102,v100,s0,e100,t0");
        assert_eq!(
            s["HG_GREN3"],
            [
                "hgrunt/clik.wav#p120,v100,s0,e100,t40",
                "hgrunt/get!.wav#p110,v100,s0,e78,t40",
                "hgrunt/down!.wav#p110,v100,s0,e100,t30",
                "hgrunt/clik.wav#p110,v100,s0,e100,t40",
            ]
        );
        assert_eq!(s["HEV_DMG1"].last().unwrap(), "fvox/major_lacerations.wav");
        assert_eq!(s["HEV_DMG1"][1], "fvox/_comma.wav#p160,v100,s0,e100,t0");
        assert_eq!(
            s["C1A1_5"],
            [
                "vox/buzwarn.wav",
                "vox/warning.wav",
                "vox/_comma.wav",
                "vox/sector.wav",
                "vox/c.wav",
                "vox/elevator.wav",
                "vox/failure.wav",
                "vox/_period.wav",
                "vox/do.wav",
                "vox/not.wav",
                "vox/use.wav",
            ]
        );
        assert_eq!(
            VoxParams::of_word("vox/no.wav#p80,v100,s0,e100,t0").pitch,
            80
        );
        assert_eq!(
            normalized_sound_path("vox/No.wav#p80,v100,s0,e100,t0"),
            "vox/no.wav"
        );
    }

    #[test]
    fn goldsrc_sound_paths_normalize_stream_and_root_markers() {
        assert_eq!(
            normalized_sound_path("*/Scientist/C1A0_Test.WAV"),
            "scientist/c1a0_test.wav"
        );
        assert!(is_voice_sound_path("/BARNEY/BA_HELLO.WAV"));
    }

    #[test]
    fn button_sound_ordinals_keep_the_distinctive_authored_samples() {
        let mut entity = HashMap::new();
        entity.insert("sounds".to_string(), "14".to_string());
        assert_eq!(
            ordinal_sound(&entity, "sounds", &BUTTON_SOUNDS),
            "buttons/lightswitch2.wav"
        );
        entity.insert("sounds".to_string(), "21".to_string());
        assert_eq!(
            ordinal_sound(&entity, "sounds", &BUTTON_SOUNDS),
            "buttons/lever1.wav"
        );
    }

    #[test]
    fn resident_sound_ids_stay_in_runtime_order() {
        assert_eq!(SOUNDS[16].1, "buttons/button3.wav");
        assert_eq!(SOUNDS[53].1, "items/9mmclip1.wav");
        assert_eq!(SOUNDS[54].1, "items/smallmedkit1.wav");
        assert_eq!(SOUNDS[64].1, "barney/ba_attack2.wav");
        assert_eq!(SOUNDS[65].1, "common/menu1.wav");
    }

    #[test]
    fn resident_profiles_keep_stable_ids_at_chapter_boundaries() {
        assert_eq!(resident_core_chunk(0), 3050, "no weapon on the tram");
        assert_eq!(resident_core_chunk(5), 3050);
        assert_eq!(reference_core_chunk(5), 3000);
        assert_eq!(resident_core_chunk(6), 3050);
        assert_eq!(resident_core_chunk(11), 3050);
        assert_eq!(resident_core_chunk(12), 3000);
        assert_eq!(resident_core_chunk(96), 3050);
        assert_eq!(resident_core_chunk(97), 3050);
        assert_eq!(resident_core_chunk(98), 3051);

        assert!(light_profile_keeps(16), "buttons remain available");
        assert!(
            !light_profile_keeps(1),
            "the MP5 is absent before weapon training"
        );
        assert!(training_weapon_profile_keeps(1));
        assert!(
            training_weapon_profile_keeps(50),
            "M203 is taught in Hazard Course"
        );
    }

    #[test]
    fn scientist_greetings_have_stable_local_ids_before_authored_dialogue() {
        let mut sentences = HashMap::new();
        for (prefix, count) in [("SC_PHELLO", 7usize), ("SC_HELLO", 9usize)] {
            for variant in 0..count {
                let key = format!("{prefix}{variant}");
                sentences.insert(key.clone(), vec![format!("scientist/{key}.wav")]);
            }
        }
        let mut scientist0 = HashMap::new();
        scientist0.insert("classname".to_string(), "monster_scientist".to_string());
        scientist0.insert("spawnflags".to_string(), "256".to_string());
        let scientist1 = scientist0.clone();
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        prepend_scientist_dialogue_keys(
            &[scientist0, scientist1],
            7,
            &sentences,
            &mut seen,
            &mut result,
        );
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].0, "SC_PHELLO5");
        assert_eq!(result[1].0, "SC_PHELLO0");
    }

    #[test]
    fn scientist_small_talk_is_bounded_and_follows_greetings() {
        let mut sentences = HashMap::new();
        for (prefix, count) in [
            ("SC_PHELLO", 7usize),
            ("SC_PIDLE", 11usize),
            ("SC_PQUEST", 18usize),
            ("SC_ANSWER", 30usize),
        ] {
            for variant in 0..count {
                let key = format!("{prefix}{variant}");
                sentences.insert(key.clone(), vec![format!("scientist/{key}.wav")]);
            }
        }
        let scientists: Vec<_> = (0..13)
            .map(|_| {
                let mut entity = HashMap::new();
                entity.insert("classname".to_string(), "monster_scientist".to_string());
                entity.insert("spawnflags".to_string(), "256".to_string());
                entity
            })
            .collect();
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        prepend_scientist_dialogue_keys(&scientists, 6, &sentences, &mut seen, &mut result);
        let keys: Vec<_> = result.iter().map(|entry| entry.0.as_str()).collect();
        let first_small_talk = keys
            .iter()
            .position(|key| key.starts_with("SC_PIDLE"))
            .unwrap();
        assert!(keys[..first_small_talk]
            .iter()
            .all(|key| key.starts_with("SC_PHELLO")));
        assert!(
            keys.iter()
                .filter(|key| key.starts_with("SC_PIDLE"))
                .count()
                <= 5
        );
        assert!(
            keys.iter()
                .filter(|key| key.starts_with("SC_PQUEST"))
                .count()
                <= 2
        );
        assert!(
            keys.iter()
                .filter(|key| key.starts_with("SC_ANSWER"))
                .count()
                <= 2
        );
    }

    #[test]
    fn the_voice_reference_is_the_base_disc_table() {
        // 2,876 samples over 103 maps, one row each; the barnacle's bite and death
        // cries are the ones an earlier cook starved out of c2a2.
        assert_eq!(VOICE_REFERENCE.lines().count(), 2876);
        let c2a2 = voice_reference("c2a2");
        assert_eq!(c2a2["sfx:shot:barnacle/bcl_bite3.wav"], 4500);
        assert_eq!(c2a2["sfx:shot:barnacle/bcl_die1.wav"], 3200);
        assert!(voice_reference("no-such-map").is_empty());
    }

    fn entity(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn bank_audit_keeps_only_sounds_that_can_play() {
        let manager = entity(&[("classname", "multi_manager"), ("lit#1", "0.5")]);
        let relay = entity(&[("classname", "trigger_relay"), ("target", "Fired")]);
        let events: HashSet<String> = ["stomp".to_string()].into_iter().collect();
        let fired = fired_names(&[manager, relay], &events);
        let ambient = |name: &str, flags: &str| {
            entity(&[
                ("classname", "ambient_generic"),
                ("targetname", name),
                ("spawnflags", flags),
            ])
        };
        // A looping ambient that is not start-silent plays from the start.
        assert!(entity_sound_can_play(&ambient("", "2"), &fired));
        // Start-silent (16) or a one-shot (32) needs a name something fires.
        assert!(!entity_sound_can_play(&ambient("hwind1", "20"), &fired));
        assert!(!entity_sound_can_play(&ambient("", "48"), &fired));
        assert!(entity_sound_can_play(&ambient("fired", "48"), &fired));
        assert!(entity_sound_can_play(&ambient("lit", "16"), &fired));
        assert!(entity_sound_can_play(&ambient("stomp", "48"), &fired));
        // A scripted_sentence without a name runs by itself.
        let sentence =
            |name: &str| entity(&[("classname", "scripted_sentence"), ("targetname", name)]);
        assert!(entity_sound_can_play(&sentence(""), &fired));
        assert!(!entity_sound_can_play(&sentence("never"), &fired));
    }

    #[test]
    fn step_room_floors_go_one_step_down_at_most() {
        let pre_cue: HashMap<&'static str, u32> = [
            ("sfx:shot:houndeye/he_alert2.wav", 5_000),
            ("sfx:shot:buttons/blip1.wav", 3_600),
            ("sfx:loop:ambience/wind1.wav", 2_400),
            ("sfx:loop:ambience/flies.wav", 1_800),
            ("sfx:shot:scientist/nooo.wav", 6_000),
            ("SC_HELLO5", 6_000),
        ]
        .into_iter()
        .collect();
        let floors = relaxed_floors(&pre_cue);
        // 5,000 -> 4,500 Hz is 10 %.
        assert_eq!(floors["sfx:shot:houndeye/he_alert2.wav"], 4_500);
        // 3,600 Hz is the lowest effect rate the map had: no new floor under it.
        assert_eq!(floors["sfx:shot:buttons/blip1.wav"], 3_600);
        // 2,400 -> 2,000 Hz would be 17 %.
        assert_eq!(floors["sfx:loop:ambience/wind1.wav"], 2_400);
        // The loops' low end stays the low end.
        assert_eq!(floors["sfx:loop:ambience/flies.wav"], 1_800);
        // Speech keeps its rate.
        assert_eq!(floors["sfx:shot:scientist/nooo.wav"], 6_000);
        assert_eq!(floors["SC_HELLO5"], 6_000);
    }
}
