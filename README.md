# hl-psx

> **Largely written with agentic coding.** I direct the agents and test their work in two places: PSoXide's emulator, which profiles every cycle, and a real PlayStation, which shows me where the emulator is wrong. Working between them is where the accuracy and the speed come from. [How PSoXide is built](https://ebonura.github.io/PSoXide/how-its-built/)

Half-Life for the original PlayStation, built in Rust on the
[PSoXide](https://github.com/EBonura/PSoXide) SDK.

HL-PSX is a bring-your-own-assets port. The build reads maps, models, sprites,
sounds, dialogue, music, and UI resources from your own Half-Life installation
and converts them into data suitable for the PlayStation. Valve assets and
generated disc images are not distributed by this repository.

> [!IMPORTANT]
> HL-PSX is a noncommercial, source-only compatibility project. Building it
> requires a lawfully obtained local Half-Life installation. Generated data and
> BIN/CUE images are local outputs and must not be redistributed as project
> releases. See [LICENSING.md](LICENSING.md),
> [PROVENANCE.md](PROVENANCE.md), and
> [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Status

HL-PSX is under active development and is tested in both PSoXide and on
original PlayStation hardware.

| Area | Current state |
| --- | --- |
| Content | The campaign and Hazard Course pipeline cooks and audits all 103 runtime maps. |
| Gameplay | GoldSrc-style movement, weapons, damage, scripted entities, doors, trains, NPCs, map transitions, saves, and menus are implemented. |
| Presentation | PlayStation-native world/model rendering, animated models, HUD, sprites, dialogue, sound effects, and CD audio are supported. |
| Target | 320×240 output with a 20 fps simulation target on original hardware. |
| Distribution | Source only. No original or converted Valve assets and no generated disc image are included. |

This is not a finished retail-quality release. Compatibility, visual accuracy,
performance, and real-hardware behaviour continue to be improved.

See [CHANGELOG.md](CHANGELOG.md) for recent performance measurements
and fixes.

## Build from source

### 1. Check your copy of Half-Life

Install the original [Half-Life on Steam](https://store.steampowered.com/app/70/HalfLife/)
(GoldSrc, app 70). The reference build used the base game from Steam, build
15961492, on macOS. Other editions may have different files. Half-Life: Source,
expansions and mods cannot substitute for the base game.

Keep the complete installation in place. The builder reads loose files under
`Half-Life/valve/`, including maps for the campaign and Hazard Course, models,
textures, sounds, music and the startup movie. A retail disc or a PAK file
alone won't work. Other retail installations are unverified.
[The source-only policy](LICENSING.md) applies to the converted assets and
the disc you build. Keep both local.

### 2. Get the tools and source

Install Git, [rustup](https://rustup.rs/), a host C/C++ toolchain with a linker
(such as Xcode Command Line Tools on macOS) and [FFmpeg](https://ffmpeg.org/download.html).
The default build uses `ffmpeg` to decode the startup movie. Check that
`ffmpeg -version` works in the terminal you'll use for the build.

Run these commands in a terminal with internet access. Rustup reads
`rust-toolchain.toml` to select the pinned nightly and its components. The
builder fetches the pinned PSoXide sources automatically.

```sh
git clone https://github.com/EBonura/hl-psx.git
cd hl-psx
cargo hl-build check
cargo hl-build build
```

Use a full Git clone. The optimizer reads earlier source versions from Git
when it binds the saved profile. A ZIP or shallow clone can pass the asset
check and still fail at the link step. For an existing shallow clone, run
`git fetch --unshallow origin main` and repeat the build.

Run the Cargo commands from the repository root, where the `hl-build` alias
is defined. The builder searches the standard Steam locations on macOS,
Linux and Windows. For a custom library, pass the installation directory or
its `valve` subdirectory to **both** commands. This example uses the default
macOS path. Replace it with your own and keep the quotes.

```sh
cargo hl-build check --half-life "$HOME/Library/Application Support/Steam/steamapps/common/Half-Life"
cargo hl-build build --half-life "$HOME/Library/Application Support/Steam/steamapps/common/Half-Life"
```

`check` looks for `maps/c0a0.bsp`, `models/v_crowbar.mdl` and `sound` under
`valve` and prints file counts. A count of zero PAK files is normal on Steam.
The full build reads the game data, converts all 103 runtime maps,
compiles the PlayStation executable and packs the disc.

### 3. Open the disc

Open **`dist/hl-psx.cue`** and keep **`dist/hl-psx.bin`** beside it.
The build writes converted assets under `data/` and working files and reports
under `.hlpsx/`. Building leaves your emulator library untouched.

### If the build stops

- **Game or asset missing** — In Steam, open Half-Life's properties and use
  Installed Files to browse the game directory or verify file integrity.
  Check the path above, including letter case, then rerun both commands.
- **Movie or FFmpeg missing** — Check `valve/media/StartupVids.txt`, the file
  it names and `ffmpeg -version`. To deliberately skip the movie, run
  `cargo hl-build build --without-intro`. Add `--half-life` as needed.
- **Stale cooked assets** — After changing source, SDK or original game files,
  run the full `cargo hl-build build` command again from the same checkout.
  Keep the pinned inputs together and leave the provenance checks enabled.

### The startup movie

The disc opens with Half-Life's own startup movie (the one named in your
install's `media/StartupVids.txt`), skippable with Start or Cross. The game
image has no RAM to spare for a video player, so a small boot program plays the
movie and then enters the game's executable, which sits on the disc as the file
`HLGAME.EXE`. Every program on the disc runs on the SDK's resident scene core
(8 KiB at the top of RAM, `psx-core`): the intro enters the game with a core
program switch, the game reads the CD through the core, and the pre-play title
menu is a volatile overlay (`MENU.OVL`) the core reads into the world arena
before every menu entry. A disc without the intro boots the game as `PSX.EXE`
on the same core.

The movie is cooked from your install at build time, from the `valve.webm` the
install names, by the SDK's own movie encoder (`psx-str-cook`, used as a
library by `host/hl-intro-cook`). The movie is VP9 video and Opus sound in a
WebM, which the encoder does not read, so the build decodes it first with
`ffmpeg`, which must be on your `PATH`: the one outside tool. Without `ffmpeg`,
or without a startup movie in your install, the build stops with a message
naming it: a disc is never made without the intro by accident. `--without-intro`
(`--no-intro`) leaves the stage off on purpose; `stack`, `regress`, `pgo` data
collection and the journeys use such a disc because they replay input from boot.
The default build stages the converted movie in `.hlpsx/intro/` before
packing it.

The cook also fits the sound to the player. The CD sound loses 0.9 dB of loudness
in the 37.8 to 44.1 kHz conversion on its way to the output (the level assumes
the SPU main volume at 0x3FFF is applied at unity, as PSX-SPX and DuckStation
do), so the cook measures the movie's integrated loudness (EBU R128, in Rust, no
external meter), raises the sound by that much before it is encoded, through a
look-ahead limiter that holds the stream under -1 dBFS (the movie's own
peak is 2.5 dB under full scale, so it does nothing here). It also starts the
sound 24 sectors (160 ms) into the stream, later than the encoder would,
which is the time the picture waits for its last sector and for the player's
five VBlanks of decoder headroom, so that sound and picture meet.

## Run

Open `dist/hl-psx.cue` in PSoXide or another compatible PlayStation emulator,
or use a suitable development or homebrew loader on original hardware.

The generated image does not include a licensed Sony system area. Hardware
boot methods may require an appropriate loader or a separately supplied system
area.

## Controls

| Input | Action |
| --- | --- |
| Left stick / D-pad | Move |
| Right stick | Look |
| Cross | Jump |
| Triangle | Duck |
| Square | Use |
| R2 | Primary attack |
| L2 | Secondary attack |
| Circle | Reload |
| R1 / L1 | Next / previous weapon |
| L3 | Flashlight |
| Start / Select | Pause |

In menus, use the D-pad to navigate, Cross or Start to confirm, and Circle or
Select to go back.

## Other commands

```sh
cargo hl-build check                  # locate Half-Life and check a few required files
cargo hl-build sdk                    # hydrate the pinned PSoXide SDK
cargo hl-build assets                 # recook all derived assets
cargo hl-build models                 # recook and audit models
cargo hl-build audit                  # audit map and transition residency
cargo hl-build compile                # rebuild the PS1 executable
cargo hl-build pack                   # rebuild the executable and disc
cargo hl-build install --games-dir "DESTINATION_FOLDER" # copy the built disc and its link map
cargo hl-build regress --psoxide "PATH_TO_PSOXIDE"      # test matrix
cargo hl-build ram                    # free RAM, and where the rest went
cargo hl-build stack                  # stack watermarks and bound against game/stack-reserve
cargo hl-build pgo --tape "RECORDING.pxtape"           # profile-guided disc
cargo hl-build --help                 # show every option
```

Every disc lays `WORLD.PAK` out in room clusters (`host/hl-build/pack_order.rs`): each map's
cluster carries its own copy of the shared chunks its load reads, in read order, so a level
change seeks once and reads on. The copies make the disc larger.

Before `pgo` or `regress`, set `HLPSX_FRONTEND` to the retained emulator
frontend and `HLPSX_FRONTEND_SHA256` to its verified build receipt's digest.
Both commands check that artifact before changing build or profile outputs.
Use the same verified frontend for every paired measurement. The driver
never builds an emulator frontend.

`pgo` builds the disc twice. The first build replays a PSoXide input recording
in the retained emulator, which counts every instruction the game executes;
the second is compiled around those counts. On the chapter-two recording it
is 6% faster than `pack`, and 4% faster on a route the recording never
visits. It takes about four minutes. It also writes the profile and the
inlining threshold it linked at to `game/pgo/`. The threshold comes from the SDK's
`psoxide-pgo ladder`: it finds the highest thresholds on a 50-unit grid (1000 down to
250) whose link keeps `game/ram-budget`'s floor and leaves a safe stack, meaning at
least 18,790 B between `.bss` and the initial stack pointer (the deepest stack the
shipping link can reach, 15,032 B by `cargo hl-build stack`, plus a 25% margin;
`game/stack-reserve`, 19 KiB, alone covers it), then benches the four highest
distinct images with `scripts/pgo-rung-bench.sh` (an I-cache layout collected on each,
then c0a0, c0a0c, c1a1b, c4a3 and two windows of the Hazard Course chain).
The menu runs check the loaded room against the linked overlay and the chain
must pass all its controller checkpoints before the bench prints any scores.
The ladder ships the best by geometric mean,
ties going to more free RAM. A candidate more than 1% under the scores in
`game/pgo/bench-scores.txt` (the build being replaced) on any window is not eligible.
The per-rung table goes to `game/pgo/ladder.txt`; quote it in the commit message.
`HLPSX_LADDER_CANDIDATES=1` takes the highest fit with no bench, for quick local runs
(the full ladder costs about four layout collections and benches).
`HLPSX_PGO_THRESHOLD=N` skips the ladder and links at rung N, to refresh a profile without
changing the rung. The free RAM
`pgo` prints for the rung it ships is measured on the link that ships, and the build
stops with both figures if the shipped link leaves a different amount. Plain builds
link at exactly the committed threshold and fail, naming the stale profile, if that
no longer links with a safe stack.
The profiling build
itself links with a smaller stack reserve than the shipped one (it only runs
on the tapes), shrinking it by whatever its link overflows RAM by, down to the
deepest stack the profiling tapes have written (17,760 B) plus a 2 KB margin,
rounded up to 256 B (0x4E00). It also sizes its map staging window and arena
for the maps the profiling tapes load (`PGO_COLLECT_MAPS` in
`host/hl-build/main.rs`: maps 6, 7, 9 and 10 for the chapter-two and chapter-three
recordings) instead of the largest map; set `HLPSX_COLLECT_MAPS=N,N,...` to
profile a recording that visits others. Every other build links with
that committed profile, because HL-PSX no longer fits in RAM without one, so
commit `game/pgo/` after a `pgo` run to make it the default.

Add `--polls FROM..TO` after a `--tape`, the gameplay window of that recording
in port-1 polls (`1200..5900` for the chapter-two one), and `pgo` also collects an
instruction-cache layout: it counts every instruction word the window runs and
saves that as `game/pgo/hl-psx.layout`. The R3000's 4 KB instruction cache is
direct-mapped, so which functions share a cache set decides how often hot code
evicts itself. Every later build places the functions with that layout and
links twice (the code is identical, only its addresses move); a layout that no
longer binds to the code fails the build, naming the unbound functions (the SDK's
`psoxide-pgo place` gate: 98% of the profile bound and no single function over 1%
left out). Collect it again whenever the profile or the code changes. The shipped layout
comes from `scripts/collect-layout.sh` over eleven maps: a layout from the chapter-two
tape alone made c1a2b 14% slower when it bound, so do not pass `--polls` unless
the layout is collected over several maps.

`scripts/collect-layout.sh MAP...` collects the same layout from scripted maps instead of a
tape (all maps in one layout, so none is favoured); see the header of the script. Redo it
after any code change or `pgo` run: a layout that no longer binds fails the build.

`--script PLAY_ORDER:POLLS` (repeatable, with `HLPSX_COLLECT_MAPS` set to the
maps' room ids so the collect build holds them) profiles a map entered through
the title menu with controller pulses, for that many port-1 polls, beside or
instead of a tape. The recipe the shipped profile came from:

```sh
HLPSX_COLLECT_MAPS=0,6,7,9,10,20,94 cargo hl-build pgo \
  --tape chapter-two.pxtape --script 0:3400 --script 6:3400 \
  --script 20:3400 --script 94:3400
```

`pgo` keeps only the hottest functions of what it collected (the ones holding
750/1000 of the samples outside the CD and loader code, `HLPSX_PGO_COVERAGE` to
change it): everything it does not name stays small, and the unpruned profile
grew `.text` by 47 KB for +19..29% frame rate where this one costs about 1 KB
for +7..16%. The ladder never picks a rung under
`game/ram-budget`'s floor, so raising the floor reserves RAM for unmerged work and
buys back less inlining.

`HL_DIR`, `PSOXIDE`, and `GAMES_DIR` are accepted as environment defaults.
Normal builds hydrate the exact SDK, emulator support crates, and editor/engine
revisions in `components.lock.json`, verifying imported file hashes before reuse.
The SDK helper dependencies resolve the same SDK revision as that lock. Source owners are
[the SDK](https://github.com/EBonura/PSoXide) and
[the editor/engine](https://github.com/EBonura/PSoXide-editor). Contributors
can test a bootstrapped editor checkout with
`--psoxide "PATH_TO_PSOXIDE_EDITOR"`; an SDK-only checkout does not contain
the required engine/cookers. Such overrides change the effective build input
and must be revalidated. The standalone emulator is maintained in
[PSoXide-emulator](https://github.com/EBonura/PSoXide-emulator).

## PlayStation design

HL-PSX reshapes GoldSrc data around the original console rather than treating
the PlayStation as a smaller PC:

- GoldSrc BSP visibility and room-local streaming keep world data bounded.
- World, brush, actor, and viewmodel projection use the Geometry
  Transformation Engine.
- Textures are converted into compact PlayStation-native pages and managed
  through explicit VRAM checkpoints.
- Animated models use map-local clip sets and fixed-point bone palettes.
- Maps, models, dialogue, sprites, and sound banks are streamed from CD as
  needed.
- A sector-aware packing policy compresses a chunk only when it saves disc
  sectors and passes its runtime-capacity checks.
- Build-time audits cover model RAM, animation mappings, entity support,
  transition residency, texture capacity, and disc packing.

The deterministic regression suite combines fixed visual probes, recorded
input routes, frame telemetry, and repeat renders. Original hardware remains
the final authority for timing, audio, controller, and CD-loading behaviour.

## Repository layout

| Path | Contents |
| --- | --- |
| `game/` | The `no_std` PlayStation game crate |
| `host/hl-build/` | End-to-end build orchestration (`cargo hl-build`), its own workspace |
| `host/hl-content/` | Menu, audio, sprite, and manifest compiler |
| `host/hl-bsp/` | GoldSrc BSP and studio-model cooker |
| `intro/` | The disc's boot program: SDK splash, startup movie, then the game through the scene core (own workspace) |
| `host/hl-intro-cook/` | Encodes the install's startup movie for `intro/` |
| `host/hl-logic-tests/` | Host-side gameplay and entity tests |
| `shared/hl-format/` | Formats shared by host tools and the game |
| `regression/` | Deterministic emulator scenarios and expectations |

## Validation

Useful source checks for contributors:

```sh
bash scripts/check-source-only.sh
cargo fmt --manifest-path host/hl-build/Cargo.toml --package hl-psx-build -- --check
cargo test --manifest-path host/hl-build/Cargo.toml --locked
cargo test --manifest-path host/hl-bsp/Cargo.toml --locked
cargo test --manifest-path host/hl-content/Cargo.toml --locked
cargo test --manifest-path host/hl-logic-tests/Cargo.toml --locked
cargo test --manifest-path shared/hl-format/Cargo.toml
```

The full content and hardware validation passes require a local Half-Life
installation and a suitable PSoXide or PlayStation test setup.

## Licensing

Code that the project author is entitled to license is offered under
GPL-2.0-or-later. The project also contains an attributed adaptation of
Quake's GPL-licensed recursive hull trace, links to PSoXide's
GPL-2.0-or-later SDK, and includes compatibility code informed by Valve's
public Half-Life 1 SDK.

No original or converted Valve binary game assets are tracked or distributed.
The project licence does not grant rights in Valve, Sony, or other third-party
names or material. Half-Life is a trademark of Valve Corporation. PlayStation
is a trademark or registered trademark of Sony Interactive Entertainment Inc.
HL-PSX is unofficial and is not affiliated with or endorsed by Valve or Sony.

See [LICENSING.md](LICENSING.md) for the complete distribution policy and
primary licence links.

## Recent changes

Source snapshot **2026.09.05.1** removes two unused renderer experiments.
The previous snapshot improved actor depth ordering and rectangular wall grids.
See the [changelog](CHANGELOG.md) for details and download availability.
