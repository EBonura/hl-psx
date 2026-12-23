# Chain journeys

[Report frame times from an existing replay](#frame-times-from-one-replay)

Journeys that play the campaign the way a person does, from the title, with controller input only:
no save is edited, no map is forced, no cheat is on. Each map's controller tape is replayed once the
map has loaded and ticked, so the next map is reached only by the game's own changelevel.

`hlroute.rs` compiles a text route into poll-bound `PXITAPE2` tapes (one stick and button state per
simulation tick) and the `psoxide-gate` journey that plays them:

    rustc --edition=2021 -O tests/chain/hlroute.rs -o /tmp/hlroute
    /tmp/hlroute build tests/chain/inbound-anomalous.route . tests/chain-new-game.toml \
        --map .hlpsx/hl-psx.map --until c1a0c
    psoxide-gate run tests/chain-new-game.toml --no-hw

Route units are the ones the game derives from a DualShock (forward, strafe, turn, look, buttons), so a
route written against the GoldSrc reference runtime (`hlroute export` writes HLINPUT1) can be tried on
both. Two controller limits are handled in the compiler and reported when they apply: a stick inside the
radial dead zone reads as nothing (the smallest real nudge is used instead), and a DualShock cannot reach
a right turn of +127 (view-angle error is tracked and corrected on the idle and turn ticks).

`map-ids.txt` lists each map's identifying word at byte 4 of its cooked header. It was read from the
HLMK headers of the installed disc image in room order. Write route checks as `sym=WORLD_ARENA offset=4
size=4` with the destination map's ID. For retail overlays, pass the disc's linker map with `--map`
and build hlroute from the same revision as the disc. The compiler uses `game/kits.txt` and
`shared/kits.rs` to skip that map's code reserve. On links with a separate overlay host or resident
code, and without a linker map, the offset stays 4.

`--map` binds symbols the gate's own loader cannot read (the linker map prints `NAME (.0)` for split
statics) as fixed addresses, so a journey is written against one build.

Routes may also close the loop where a PS1 line cannot be written open loop: `@hold <input> until
sym=... offset=N size=4 signed op=le value=V timeout=T` presses that input until a RAM word crosses
a value (a gate `hold_until`, ordinary controller input throughout), and `@wait` waits on RAM without
input. The player position is read from `LOGIC_PLAYER_POS` (x, up, y). `@stop` ends the journey.

## Regenerate per build
`inbound-anomalous.route` binds RAM symbols through `--map`, so `tests/chain-new-game.toml` is only valid for the build whose
link map it was generated from: regenerate it for every disc (`hlroute build ... --map .hlpsx/hl-psx.map`). The c1a0e cart push
is closed loop on yaw, the player's y and the cart's own x (`ENT_CACHE+1512`, entity 27 of c1a0e; Ent is 56 bytes with the origin at +0):
each `@hold` pair is a dead band (a hold whose condition already holds ends at once), so no fixed nudge depends on where a
frame happened to end a hold. Yaw is held to 1010..1038 (east is 1024; the stick's smallest turn is 29 a tick,
2.5 degrees), the player walks west along y >= 700 to the lift's west margin (x 1152..1163) and strafes south along it,
settles 8 ticks, and pushes in legs ended by the cart's x. The first leg is forward 60: a full-speed start flush
against the lift's 1-unit lip stalled 3 units short of the cart on builds before the `slide_move` fix (branch
`fix/hl-cart-push-2026-10-16`), and nothing under forward 90 stalled. Passes on integ 5dac694, b5a58b2 and 219e7ff,
and with the push perturbed by one tick of turn or strafe before the first leg.

## Timing: polls, settling and staleness

Every route time is in controller polls (simulation ticks, 20 Hz when the frame is built in time), never in
video frames. A tape sample is one poll. `@hold`, `@wait` and `@face` take `timeout=N` in polls; the compiler
writes `6 * N` gate ticks (the gate counts video frames, three per poll nominally), so a slower build still
gets its legs and a leg that has really stopped still aborts the journey with the value it held. A step that
waits on the game (map load, the scientist reaching the scanner) waits on RAM, not on a count.

A full-stick hold leaves the player sliding for tens of units after the stick is released (about 50 at full
stick), so the position read at the end of a hold is not where he stops. Where a later step depends on the
resting position (a use cone, a doorway), use `@align SAMPLE sym=.. offset=.. signed=true lo=A hi=B timeout=N`:
slow nudges with a neutral settle (25 polls by default) after each, read again, ending inside the band.
`settle=N` lengthens the neutral wait, and the sample may carry buttons (`s40+duck`). Floors under a `func_friction`
(the c1a1 pipe room from x 76 to 720) keep the player sliding much longer and by an amount that depends on the
build's tick alignment: leave such a volume with `@align ... settle=60` and never chain full-stick holds whose
end position matters. A route is robust when every stop that a later leg depends on is read from RAM (`@align`,
`@face`, `@hold until`) and none counts ticks; `chain-new-game` is kept green on both the intro and the no-intro
disc, so check both after a route edit.
Time spent in the c1a1 pipe channel costs health: the headcrab dropped by the broken pipe walks after the player and
bites for 10 (a route that settles there for a few seconds dies, one that moves through arrives with 35 of 45). Keep the
legs between the pipe trigger (x 794) and the labs1 door short and do not idle there.

`hlroute verify ROUTE REPO JOURNEY.toml --map ...` compiles the route into a scratch directory and compares the
journey and every tape with the committed ones. Run it after any route or compiler edit: a journey that no longer
matches its route fails here instead of as a red chain run (the committed journey was once a compile older than
its route and broke at a leg that the route had already fixed).

## Poll-synchronous legs: `sync=poll`

A closed-loop leg (`@hold ... until`) used to be read by the gate once per video frame, while the game ticks once per
three frames and catches up in bursts when a frame runs long (the game reads the pad once per simulation tick, one poll
a tick: `polls - SIM_NOW` is constant over a whole run). Which frame of a burst the gate saw decided when a stick was
released, so a leg ended within one tick of where its dead band expected, and the burst pattern depended on the CD and
render phase at the map's first tick. That phase moves with the disc build and with the leading wait of the prologue,
which is why `chain-new-game` and `stage-c1a2-part1` flipped between builds (`stage-c1a2-part1` passed at 2 boot waits of
12 and failed in different legs for the others; the tick logs of two waits were identical until a burst differed by one
frame, then the positions diverged).

`@journey ... sync=poll` makes the compiler write `sync = "poll"` on every step of a map block: the map-load and
first-tick waits, the controller tapes, the `@hold`/`@wait` legs and the rests inside a `@kill`/`@guard` loop (in polls,
not frames). The gate (psoxide-gate, TESTING.md "Poll-synchronous steps") then stops the CPU as each pad poll starts,
reads the condition there, and sets the stick there, so a leg ends on the poll after the one that satisfied it with no
frame phase in the loop. The prologue (boot wait, Start presses, menus) stays frame-based: it only has to reach the first
map. Measured on `stage-c1a2-part1` (library disc a608d36c6c09): the player's state sequence of two boot waits is
identical, and every boot wait 96 to 107 passes with the route unchanged; without `sync=poll` 2 of the 12 did. `chain-new-game`
(1518 checks, 104k ticks) passes at all 12 waits with `sync=poll` and its per-poll state sequence is identical at waits 96 and 99;
the route waits 200 polls before its first checkpoint, which otherwise lands on the black title card.

Needs a gate with `sync` (PSoXide-emulator f965dbbc or later; an older gate refuses the unknown key). A route without
`sync=poll` regenerates its toml byte for byte as before. The prologue's `boot_wait=N` (default 100; the gate ticks idled
before the first Start press) stays a knob for frame-based routes; with `sync=poll` its value no longer matters.
`hl-chain/sweep.sh TOML LINE DISCDIR TAG N...` still runs a toml across several waits.

## Prologues, `@face`, `@probe` and the segment table

`@journey ... prologue=new_game` presses New Game on the title. Two more prologues exist for routes that do not start
at New Game: `prologue=hazard` (the title's Hazard Course row and the map list; `hazard_row=N` moves N rows down the
list, 0 is t0a0) and `prologue=segment` (the Debug page's Segment select, `segment_row=N` rows down in play order; a
diagnostic launch for fast authoring, never part of a shipping chain, because it does not come from the previous
segment's end state).

`@face YAW right|left [timeout=N]` turns the player until `LOGIC_PLAYER_YAW` (0..4095, 0 faces +y, 1024 faces +x)
lands in a 60-unit band that one tick of a t60 turn cannot jump. A band that crosses the 4095 to 0 wrap is refused:
pick the other direction. `@probe` after a `@checkpoint` adds four assertions that always pass and print the player's
position (x, up, y) and yaw in the report, which is how a route is surveyed.

`segments.rs` prints the 103 maps in play order with chapter, exits and content counts straight from the retail BSPs
and `game/src/map_catalog.rs` (`rustc --edition=2021 -O tests/chain/segments.rs -o /tmp/segments`,
`/tmp/segments "$HL_DIR/maps" game/src/map_catalog.rs`).

## What the committed chains cover

`inbound-anomalous.route` (`tests/chain-new-game.toml`): New Game, the tram ride (c0a0 to c0a0d), the walk to the test
chamber (c0a0e), Anomalous Materials (c1a0, c1a0d, c1a0a, c1a0b, c1a0e) and Unforeseen Consequences' first map (c1a0c): the
airlock, the pump room, the pipe corridor (crouch jump here, ordinary jump in `parity-pipes.route`),
the lift, the console scientist (use him, he follows to the retinal scanner) and the control room, then c1a1 (the west detour to the north corridor, the two lasers, the crowbar and the glass window broken with crouched swings, the hall, the shaft window, the ladder and the upper level) to the arrival in c1a1a. The c1a1 legs were authored with a scratch waypoint planner and corrected by hand; the second laser's safe window is read from the live beam end (`BEAM_RAND_END`).
The c1a0c legs were derived from a trace of the retail engine and are closed loop on the player's x and y.
From c1a1a it continues through the zombie corridor into c1a1f and out of it into c1a1b (15 segments). c1a1f has no walkable standing-hull path from its arrival to its exit; the way is two crouch crawls and a crouch jump found by searching the BSP hulls (the duck hull shows the crawls): the arrival hall's outer ring to the east room, the vent hole in the inner room's east wall (y 498..530), the wall charger on the inner room's north wall (the corridor leaves 15 to 55 health), a crouch jump onto the 49 high ramp base at (-868,176) (the retail engine does it with the same input), the walkway above the hall (crouched, ceiling 46 above the floor), the crab room, the long south corridor and the exit alcove's wall hole at y -1084..-1072. Two of its holds are narrow: align x to -888..-878 with slow f38/f-38 holds before the jump (a f70 hold moves 30 units per call) and keep the alignment at the exit short (a slide zombie arrives within a few seconds at 35 health).
It then plays c1a1b and the first half of c1a1c (the chain ends on the lift, `arrive-c1a1c` to `qy1`).
Since the 11-03 splice `chain-new-game` carries on without a card: the rest of c1a1c (the vent, the floor bars, the cover, the Lower Canal door and the shaft = `stage-c1a1c-mid`; the swim, the ladder, the first aid unit, the pocket door and the ledge = `stage-c1a1c-canal`), c1a1d (`stage-c1a1d`), the walk back and the elevator (`stage-c1a1c-return`) and the changelevel into c1a2, asserted at `arrive-c1a2`. `bin/splice.py` of the hl-chain lane rebuilds the route from the stage bodies (checkpoints prefixed `m-`, `k-`, `d-`, `r-`). The ledge: dropping off the shaft fires the `squid_fodder` monstermakers, so in a continuous run four headcrabs are awake on the south platform (a card start has none); the route fights them with the crowbar (`@fight props=26,31,32,33 melee=...`, see below), then the bullsquid with the pistol. c1a1c entered again from c1a1d keeps counting `SIM_NOW` from the first visit: that block is `map c1a1c next c1a2 simwait=false` and waits on the player's position instead. Totals on library disc ab665fa49aa3 (intro) and the no-intro disc: 2151 checks, about 121,570 ticks, ending at c1a2 (2208, up -540, -869) with 80 health.
c1a1b: the airlock button (stand off it: it fires on touch and locks the view), the aira doors (a sliding cycle of about 40 ticks;
the doorway is crossed on `@wait expr="i32(ENT_PHASE[38]) < 400"`, never on a count), the corridor, two houndeyes killed with
`@kill`, the first aid unit, the door corridor, the vortigaunt (`@kill prop=12`), the 44 wide hole (crouched, aligned on x from the
north), the canal ring (planner legs), the valve, the flooded swim to the exit grate (rise only until `floor_grate2` starts, wait
for it on `TRAIN_OFF[8]`, then climb) and the changelevel. After the climb the player stands on the north lip of the hole: step
east round it before walking south. c1a1c: the planner legs to the catwalk, the clip pickup, the lever, the jump over the south
lip onto the lift, and the walk back to the deck's north edge with the magazine reloaded. The headcrab gauntlet (`@fight`, 20
crabs) is in the chain as a gate loop: the guard round is written once as a `[[block]]` and one loop step repeats it until the
lift has arrived (`TRAIN_OFF[2] >= 1890`) and no crab is in range (psoxide-gate TESTING.md, "Loops and blocks"; the same fight
unrolled was a 42 MB journey). The chain ends at the bridge approach with a game save, which is the card the stage journeys resume from.
A `@face` that has to turn through its last 59 units can stall in a chain (the single-step nudge turns nothing): use a
`@hold t60 until expr=...` with a wide window when the exact yaw does not matter.


`hazard.route` plays from the title through the first jumping and ducking lanes
in t0a0. To include the combined crouch jumps, staggered platforms and vent
into t0a0a, derive a poll-synchronous journey from that same walk. From the
repo root, with the compiler above and a matching disc, map and symbols, run

    out=$(mktemp -d)
    sh tests/chain/hazard-exit.sh > "$out/exit.route" || exit 1
    /tmp/hlroute build "$out/exit.route" . "$out/exit.toml" \
        --map "$PWD/build/ship/hl-psx.map" --disc "$PWD/build/ship/hl-psx.cue" \
        --symbols "$PWD/build/ship/hl-psx.map" --symbols "$PWD/build/ship/symbols.txt" \
        --tape-dir "$out/tapes" || exit 1
    psoxide-gate run "$out/exit.toml" --hardware real --no-hw --out "$out/report"

The route checks the 12 obstacle lights in stages, then requires the second
map’s header and full health.
Keep the frame-timed ladder and its historical scores separate from this run.

A closed-loop `@hold` that times out aborts the journey, so a leg that stops moving shows as a timeout with the value
the word held. Keep every leg's timeout generous and its target a few units short of the retail position (the player
can stop against a wall one unit short of the value the retail engine reached).

## Gate expressions and closed-loop aim

Gate requirement: a journey with `expr=` conditions (`chain-new-game.toml` and the `@aim`/`@kill` legs) needs a
`psoxide-gate` built from PSoXide-emulator 358eae9a or later, taken from `PATH` or `$PSOXIDE_GATE` (the build in
`PSoXide-emulator/target/pgo/release` after `make build-pgo`). The gate is not chosen by `components.lock.json`: the lock's
emulator revision only decides which emulator crates `.psoxide` hydrates, and it stays at 0e87b3a because 1d4f6d4e's frontend
needs the `psx-webdisc` workspace dependency, which the pinned editor component's root `Cargo.toml` does not declare
(`cargo hl-build sdk` fails on it). An older gate fails at once and says so (ABORTED, TOML parse error,
unknown field "expr", 0 checks and 0 ticks). Do not read that as a journey failure; use a newer gate.

Any `@hold`, `@wait` or `@assert` condition may be a psoxide-gate expression (`expr="..."`, integer reads of guest RAM,
`let`, `abs`, `min`/`max`, `any`/`all`/`min` over index ranges; psoxide-gate TESTING.md, "Expression conditions"). Symbols named
inside the expression are bound by `--map` like the `sym=` ones, and the text must not contain `#`. The c1a1a zombie corridor
waits for the nearest zombie (`PROP_POS` slots 3 and 4, 12 bytes each: x, up, y) to be within 150 units instead of waiting on a
position of the lead one, so the dash starts on the same gap on every build.

`@aim`, `@kill` and `@level` close the loop on a target instead of a remembered yaw: `@kill prop=N` turns (yaw from the cross and dot
product of the player's forward vector against the offset to `PROP_POS[N]`, pitch from the height difference over the horizontal
distance, eye = `LOGIC_PLAYER_POS` up + `LOGIC_PLAYER_VIEW_HEIGHT`), holds attack until `PROP_HEALTH[N]` reads 0 or the target leaves
the aim, aims again and repeats up to `rounds=` times (a round that already holds costs no ticks). `lat=`/`vlat=` are the miss in
units that still counts as on target (the angular floor is 2.9 degrees, above the 2.5 degree smallest turn). `aimup=` raises the
aim point above the prop's `PROP_POS` up. Look level again with `@level`. Use it for any fight: find the prop slot by probing
`PROP_HEALTH`/`PROP_POS` at a checkpoint, then `@kill prop=SLOT`.

`@kill` and `@aim` also take `near=R [kind=K] [below=B]` instead of `prop=N`: the target is the nearest living prop within R units
(3D, `PROP_POS` up is the feet), optionally of one `PROP_KIND` (2 is a headcrab, 6 a houndeye, 55 a zombie) and not more than B units
under the player's centre (a prop under the floor cannot be shot), and the slot is found by the expression itself, so one line serves
any slot numbering and costs no ticks while nothing is in range. `@aim rel=DX,DUP,DY [unless=R]` holds the view on a point fixed
relative to the player (a stance: where the enemies come from; `unless=R` ends it at once when a prop is within R).
`@fight near=R [kind=K] [below=B] [aimup=N] [lat=8] [stance=DX,DUP,DY] [reload=N] [for=300] [sleep=10]` is a guard for `for` polls:
each round shoots whatever is in range (`@kill near=`), sleeps, and goes back to the stance; `reload=N` reloads when the magazine
is under N, `reloadquiet=R` skips that reload while a target is within R units (a reload is about two seconds of not shooting: do it in a
lull, not with a crab on the way), and `above=A` ignores props whose feet are more than A over the player's centre (a headcrab hanging in
the ceiling is not hit by bullets until it drops, and a round spent shooting at it ends only by timeout, which aborts the journey; `@kill`
and `@aim near=` take `above=` too). Without `until` the loop is unrolled at compile time; with `until="EXPR"` the round is written once as a gate block and
repeated until EXPR holds and nothing of that kind is in range, at most `for` polls (a gate that has loops is needed: PSoXide-emulator
358eae9a or later). c1a1c uses it for the headcrab gauntlet on the lift
(`@fight near=480 kind=2 below=70 aimup=6 stance=0,-20,-300 for=1500 sleep=3 reload=6`).

Melee: `@kill` and `@fight` take `melee=R [meleeskip=28] [meleeduck=true] [meleefor=10] [meleeonly=true]` for a crowbar in hand. A target
within R units on the floor plane is swung at (crouched with `meleeduck`) for up to `meleefor` polls instead of being aimed at and shot; inside
`meleeskip` units (a crab standing on the player) the yaw is not aimed at all, because the bearing of a target that close flips with every unit of
motion and the aim loop used to spin to its timeout; the coarse turns take the short way round (a target behind the player used to cost most of a
revolution while it bit); `meleeonly=true` swings nothing at a target out of reach. `far=R` makes a hold on a target more than R away end at once (it is
not there yet). `@fight props=A,B,.. near=R` guards fixed prop slots, each engaged once it is within R: the expressions are short, so many unrolled
rounds stay small (a nearest-prop `@fight` repeats a 4 KB expression in every hold; an unrolled `near=` guard over seven legs made an 11 MB journey).
c1a1c's south platform ledge uses `@fight near=320 props=26,31,32,33 melee=56 meleeduck=true meleeonly=true for=9 sleep=2 lat=16` in 150 unit legs,
then a re-aim east (`@aim rel=1000,0,0`).

## Stages: save, load and resume

A long chain is awkward to author in one piece (the first lift is about 25 minutes of emulated play), so a route can
be cut at any point with a game save and continued from it.

`@save` pauses, opens Save Game, saves to Card 1 Manual and persists the card image (`cards/card-step-NNN.mcd`
under the run's report folder). Later checkpoints in the same journey stop asserting `card_unchanged`. A save keeps
the player's inventory, position and movement, weapon timers and the map progress store. On load, a fresh map
receives the matching snapshot, including fired triggers, turret state and active projectiles.

For a short test of a save made during a grenade throw, build and run `grenade-save.route` from the canal card.
This fixture uses the pause menu's All Weapons option to obtain a grenade. It tries to select another weapon
after pulling the pin. The throw must still happen. It saves during flight and waits for
the underwater burst. In a copy of `grenade-resume.route.in`, replace `CARD_SOURCE` with the absolute path of the
new card and `CARD_DIGEST` with its SHA-256 digest. Build that route with the same disc and start a fresh emulator.
The grenade must still be in flight after loading and produce the water effect without another attack.

The paired `dive-save.route` and `dive-resume.route.in` use the same procedure. The player has about half a
second of air left before the first drowning hit. The saved and loaded runs must reach 70 health on the way
down, surface at 55 and recover ten points. The dive uses an ordinary canal card without All Weapons.

Use `turret-armor.route` for the Office ceiling gun. Two fixed pistol shots catch an exposed
box and an armour plate. Only the first takes eight health. The second adds ten hundredths
of damage in the stationary gun's movement byte. Give `turret-resume.route.in` the saved card
and digest as above to check the fraction and target on a fresh boot.

Use `shotgun-holster.route` to put the shotgun away before the pump, then again during the next shell insert.
It checks that the pump waits for the player to switch back. It saves with the MP5 equipped. In a copy of
`shotgun-resume.route.in`, fill in `CARD_SOURCE` and `CARD_DIGEST` as for the grenade test. On a fresh boot
the shotgun must finish loading both missing shells and deduct exactly two from reserve.

Use `parity-shotgun-submerged.route` for the underwater secondary fire rule. This fixture selects All Weapons
to equip the shotgun in the canal. The player fires both barrels on dry ground and starts loading underwater.
L2 during the second shell insertion must neither spend ammo nor stop the reload. The final magazine holds
eight shells with 248 in reserve.

A stage journey starts from such a card: `@journey ... prologue=load card_fixture=tests/cards/NAME.mcd
card_sha256=SHA`. The prologue boots, skips the intro, and chooses Load game on the title; the first block's map
wait then confirms what the card restored. `card_sha256=AUTO` is replaced by the file's hash when the journey is built
with `stage.sh`-style tooling; the gate itself needs the real hash.

Cards are bound to the save format of the build that wrote them. Regenerate them by running the stage that ends in
`@save` again; do not hand-edit them. They are also bound to each map's cooked logic list: the map progress in a save
(`mapsnap`) is stored by logic index, and it carries the cook's identity of the map's logic, entity and prop lists
(`hl_format::snapshot`). A card from a cook that added or dropped a logic entity on its map (the bit-32 fans of
c1a1b and c1a1c, 11-25) loads the player, arsenal and globals but leaves that map in its fresh state, so a stage
that relies on doors or breakables the card had changed goes wrong there: regenerate the card. Cards written before
the identity (map progress format 7) always load that way. Routes that read `LOGIC_COUNTER[N]` (the charger holds)
name the same indices and move with them.

`stage-c1a1d.route` (`tests/stage-c1a1d.toml`) starts from the real arrival (card `tests/cards/c1a1d-arrival.mcd`, which `stage-c1a1c-canal` saves) and ends with an `@save` on the return to c1a1c: its card
is `tests/cards/c1a1c-return.mcd`, which `stage-c1a1c-return.route` (`tests/stage-c1a1c-return.toml`, tapes in `tapes-stage-r`) loads. That
stage walks from the c1a1d arrival to the elevator and rides it to c1a2. Bind the route with `--map` for the exact retail link.
Wait for the destination header (10037). When the kit sizes differ, the old c1a1c header (7305) can still be present after arrival.
Two things it needed that the
next maps will too: a door with no targetname opens when the player walks into it (`use` does nothing, so a "locked looking" door in a
dark passage is probably a touch door), and a button is only used when the view is on it, so aim at the button with
`@aim at=X,UP,Y` (a low or small button, here 48 above the floor and 8 wide, is missed with the view level; retail misses it too).

`stage-c1a2-part1.route` (`tests/stage-c1a2-part1.toml`, tapes in `tapes-stage-c1a2p1`) is c1a2 part 1: from the segment start (segment_row=18, the elevator) to the dark space behind cover *87 above the corridor (about 12,000 ticks, 242 checks on a disc built from 606d1b7), ending with an `@save`: its card is `tests/cards/c1a2-part1.mcd`, which the next part loads (resumed position (578,-408,-862), checked). c1a2 is cut into parts like this so a restart never replays more than one part. Order: grate *74, duct, soda room barnacle (crowbar from its tongue column), lounge switch *152, hall window *1, window to the flooded room, then the HP detour (the flooded room floor is a `trigger_hurt` named `sparks`, about 1 HP per 29 ticks: the ledge button *52 at (835,-104) switches it off, and the first aid unit *140 at (1039,14) is used from the top of the low block in front of it, aiming 14 units above its centre), vent *73 (three crabs: 30 HP), shaft, cover *87. The card ends with 70 health.

`stage-c1a2-part2.route` (`tests/stage-c1a2-part2.toml`, tapes in `tapes-stage-c1a2p2`) loads `tests/cards/c1a2-part1.mcd` and ends hidden in the duct behind the broken vent cover *88 with an `@save` (card `tests/cards/c1a2-part2.mcd`, about 7,200 ticks, 224 checks, 50 health at the end; sync=poll, passes at boot waits 96, 100 and 107). The ceiling panel breaks under the crouched player, three ceiling crabs wake at x ~475, the two crates make a stair to ladder *93, and the way off the ladder is its top: climb holding forward to up -317 (the head meets the ceiling; strafing there stops at x 142, a wall, in the retail engine too), then JUMP (a held jump is the dismount, 270 u/s away from the face; retail and PS1 both land at (146,-832,-340)) onto the ledge, walk to the dead-end corridor, break the floor hatch *89 (ENT 74) with a crouched crowbar swing straight down (`@aim at=X,UP,Y` takes UP in the middle), crawl west along the duct and break cover *88 (ENT 73). Stop there: past x -90 the security gun (prop slot 3, kind 22, 5 damage a shot, one shot every 5 ticks) sees the player and kills him in about 25 ticks at 23 health (the card from part 1 carries 70 health, the three corridor crabs cost 20: 50 at the end of part 2).

`prologue=segment ... debug=fly` switches the Debug page's Fly Mode (noclip) on before the segment launch. `dev-c1a2a-arrival.route` (`tests/dev-c1a2a-arrival.toml`, tapes in `tapes-dev-c1a2a`) uses it to fly from the c1a2 elevator to the exit changelevel and `@save` at the c1a2a arrival: the card `tests/cards/dev-c1a2a-arrival.mcd` is the real changelevel arrival (landmark `one`, (-498,-189,-540), health 100) but does not come from play. It is for authoring c1a2a while the c1a2 gun room cannot be crossed in play (the miniturret fires at once and twice as often as retail); never use it in a chain. Static planner facts for c1a2a from that card: `hlnav c1a2a hop -498 -189 -540 1100 400 --drop 200` finds a 500 leg path to the exit plane (stairs up to z -380 at y -545..-623, then on); the legs are a start only (the first run stalls at (-543,-623,-380) against a dead band).

`stage-c1a2-part3.route` (`tests/stage-c1a2-part3.toml`, tapes in `tapes-stage-c1a2p3`) loads `tests/cards/c1a2-duct.mcd` and ends with an `@save` at the real c1a2a arrival (card `tests/cards/c1a2-part3.mcd`, 5,500 ticks, 104 checks, 20 health, identical card on the intro and no-intro disc). Steps: the crab that follows the player down the duct is shot facing east at once (it bites if the turn starts later), the drop out of the duct at x -224 (the security gun deploys 41 polls after first sight, retail 42 to 49: the route is behind x -350 before that), south round crate *5, the west corridor, five fodder headcrabs killed with the crowbar in `@fight until=` blocks (a 23 MB unrolled journey became 1.4 MB), the stairs and the changelevel (the last hold waits on the map id with a long timeout because the load stops the pad polls). The gun's lever *27 and the charger *142 are behind a crate row and are not used. The c1a2a arrival of this card is (-456, -288, up -508), not the dev card's (-498,-189).

`stage-c1a1c-mid.route` (`tests/stage-c1a1c-mid.toml`, tapes in `tapes-stage-c1a1c-mid`) loads the same bridge card as `stage-c1a1c-vent`, repeats its legs under `sync=poll`, and goes on: the crouched crawl over the five floor bars, the floor cover *87 (a crouched swing from beside the plate aimed at its near edge; swinging straight down while standing on it does nothing), the drop, the Lower Canal door *46 (a touch door 48 wide: centre the hull on x -998..-986 first), the corridor, and a step west off its end that drops 304 units down the ladder shaft to the lower platform (13 health). It ends with an `@save` there: card `tests/cards/c1a1c-canal.mcd`, (-1032,-87,up -3004), 77 health, 5,173 ticks, 106 checks (the intro disc; the no-intro disc passes with a card that differs by 3 ticks). The ladder *45 was not mounted. The lower canal onward is not routed (header of the route lists the facts).

`stage-c1a1c-canal.route` (`tests/stage-c1a1c-canal.toml`, tapes in `tapes-stage-c1a1c-canal`) loads `tests/cards/c1a1c-canal.mcd` and plays the rest of c1a1c's lower canal to the changelevel into c1a1d, ending with an `@save` at the real c1a1d arrival (card `tests/cards/c1a1d-arrival.mcd`, (617,-374,up -188), 275 checks, green on the intro and no-intro discs): off the south edge of the platform into the canal (the two crates are not touched), a swim west holding forward and jump on lane y ~560 (the barnacles over y 263..608 at x -1976..-1808 hook any hull within about 24 units of their x,y, a lane through y 468 died; the pillars at x -2675..-2625 block y 490..540), the push current west of x -2688, the ladder *96, the first aid unit *95 (about 40 in all), the pocket door *3 (touch door onto a 68 wide ledge: slow, or the player slides off), the bullsquid shot from the ledge with a magazine reloaded to 17 beforehand, the ledge lane to the second door *42 (aligned on x -958..-946) and the corridor. Walkthrough: Danny Cox chapter 3, "Lower Canal to the Lift". OPEN: the four fodder headcrabs on the south platform. From the card the north lane draws 0 to 6 bites (health at the arrival 40..90); the same legs played straight after `stage-c1a1c-mid` (no card, as a chain would) get bitten to death (the crabs hatch from the monstermakers at (-1464,708) and (-1136,688) as the lane passes), and `@fight` guards on that ledge made it worse (the pistol misses a crab behind a crate and the aim loop spins on one that is on top of the player). `bin/splice.py` (lane) builds the chain with mid, canal, c1a1d and the return spliced in; it passes the swim, the ladder, the first aid unit, the doors and the squid, and dies on the platform.

## Planning legs: hlnav

`hlnav.rs` is a standalone planner over the retail BSP's standing hull (`rustc --edition=2021 -O tests/chain/hlnav.rs -o /tmp/hlnav`,
`HL_DIR` = the retail `valve` folder). `hlnav MAP walk X Y Z GX GY [GX GY ...]` plans a walk (stairs up to 18, jumps up to 40) from the
player's origin position to each goal in turn and prints closed-loop legs: one `@hold` per straight run ended on the position, and a
dead-band pair on the minor axis (the sticks assume the view faces +x, so the output starts with `@face 1018 left`), with waypoints pushed to the middle of narrow passages. `hlnav MAP hop ...` also takes jump hops over
gaps (crate to crate: `--hop 170 --drop 140`); `--models 2,3,4` makes those brush models solid (func_wall platforms and crates are not
in the static world); `hlnav MAP floors X0 X1 Y0 Y1 [STEP]` prints an ascii floor map. Doors, lifts, ladders and buttons are not modelled:
the printed legs are a starting point that is run, looked at (`@checkpoint` + `@probe` frames) and fixed by hand, as every stage route here was.

## Weapon and melee directives

`@weapon NAME [dir=prev|next] [timeout=60]` presses the cycle button once (L1 prev, R1 next: one rising edge, so one
step through the owned weapons) and holds it until `VM_LIVE_WM` reads that weapon's viewmodel, then rests 14 polls
for the deploy delay. It costs nothing if the weapon is already in hand. Read the live weapon from `VM_LIVE_WM`
(the viewmodel index of `WeaponDef::wm`: crowbar 4, glock 0), never from `CARRY_CURRENT`, which is only the snapshot a
changelevel or save writes and does not change when the player switches.

`@swing ent=N [duck=true] [pitch=P] [timeout=40]` holds attack (crouched if asked) until brush entity N is gone
(`ENT_ACTIVE[N] == 0`). `pitch=P` first brings the view to P within 48 units (crouched if asked): a crouched swing
at pitch 0 breaks a vent cover that a standing swing needs a 41 degree look down for.

`@hold SAMPLE until x>=V | x<=V | y>=V | y<=V | up>=V | up<=V timeout=N` is shorthand for a position leg:
the expression reads `LOGIC_PLAYER_POS`. A crawl is `@hold f127 duck until x<=-1004 timeout=100`.

`stage-c1a1c-vent.route` (`tests/stage-c1a1c-vent.toml`) is the first stage journey: it loads `tests/cards/c1a1c-bridge.mcd`
(a Manual save taken at the bridge approach of c1a1c, after the chain's lift ride and headcrab gauntlet), crosses the
pipes to the vent box, draws the crowbar (`@weapon crowbar`) and breaks the vent cover (`@swing ent=65`, BSP model *86),
and ends crawling into the vent. It runs in about 12 s. The card was written by the full chain with an `@save` after the
bridge approach (the gauntlet makes that route too large to commit until the gate has a loop step); when the save format
or an earlier map changes, regenerate the card from the chain and rebuild the journey. Check it with `hlroute verify tests/chain/stage-c1a1c-vent.route . tests/stage-c1a1c-vent.toml --tape-dir tests/chain/tapes-stage --map MAP`.

`stage-c1a1d.route` (`tests/stage-c1a1d.toml`, tapes in `tests/chain/tapes-stage-d`): c1a1d from the real arrival (the arrival
of the lower canal, 40 units off the Debug page's segment start) to the changelevel back to c1a1c: the sunken platforms, ladder to the lower catwalk, ladder to the upper catwalk (centre the
hull on x 1498: the hole in the catwalk is the ladder's width), the crate hops (crate to crate, each a run-up and a jump from a dead band, the landing read from the player's
position), the drop to the far floor, door, a ladder (step forward off its top, not back) and the last door. About 100 s emulated. It is a segment run (diagnostic start),
so it does not prove a chain arrival; the chain version needs the lower-canal part of c1a1c in front of it.

## Build-independence rules (11-08, hl-journeys)

A journey must give the same answer on a faster or slower build. What broke the rung 300 disc, and the rule each case gives:
- A transient (the last sound asked for, a one-poll flag) is read with `sync = "poll"`, and the shot is fired so the transient lasts several polls (crossbow: down the arrival view, not at a wall a pace away).
- A leg that ends on a position leaves a slide; the next leg reads RAM again (`@align ... settle=N`), never a dead band that is already satisfied.
- A door, charger or lift is waited on its own words (`ENT_PHASE`, `LOGIC_COUNTER`, `TRAIN_OFF`), a fight is `@kill`/`@fight`, never an open-loop aim.
- Every route sets `sync=poll`; after a load, wait a few polls before a checkpoint that judges the picture (the first frames are black).
- Fights with random outcomes (the c1a1c ledge crabs) are asserted for survival only.
The ladder compiles the frame-timed `hazard.route` into each rung's own directory
with that link's map. The standalone `tests/chain-hazard.toml` uses poll sync
and predates the jump lane correction. Keep those timings separate when
comparing with `game/pgo/bench-scores.txt`.

The 40-frame turn in the `weapons-*` journeys and the plain frame waits on menus
in `hud-*`, `skill-*`, `settings-persist`, `save-repin`, `pause-overlay` and
`intro*` also use frame timing.

### Reload a checkpoint on the same route

For a journey with a card fixture, pass `--reload-at inner-button` to
`hlroute build` or `hlroute verify` with `stage-c1a1c-return.route`.
Use a separate output directory for the generated tapes. The gate saves
inside the elevator, reboots its private card copy, selects Load Game,
waits for the same map and a living player, and repeats the position
checks before using the button. The final checkpoint must reach c1a2.
Omit the option to run the original uninterrupted route.

The argument can name any unique checkpoint on a card route. Select a
point whose assertions should survive a manual save and 30 neutral polls.

## Compare controller edits after one opening

Use `build-probe` with `psoxide-gate probe-suffix` to test several endings to
the same walk. It embeds the compensated DualShock inputs as runs of equal
poll samples. The gate can then compare the entire prefix without reopening
tapes. The journey must use poll sync. Save and reboot steps are rejected.
The diagnostic omits card observation. Keep the regular journey for the
final verdict, including the card checks.

The scanner exercise asks the scientist to follow, stop and follow again.
The single-use control takes the same path and asks once. Both check the
speaker's follow bit, the selected reply and the scanner door. The cue ID
does not verify audible playback. The two files must use the same disc,
map, symbols and checkpoint prefix. From the repo root with the shipped
build in `build/ship` and the compiler built as above, run

    out=$(mktemp -d)
    for single in 0 1; do
        awk -v single="$single" -f tests/chain/scanner.awk \
            tests/chain/inbound-anomalous.route > "$out/$single.route" || exit 1
        /tmp/hlroute build-probe "$out/$single.route" . "$out/$single.toml" \
            --map "$PWD/build/ship/hl-psx.map" --disc "$PWD/build/ship/hl-psx.cue" \
            --symbols "$PWD/build/ship/hl-psx.map" --symbols "$PWD/build/ship/symbols.txt" || exit 1
    done
    psoxide-gate probe-suffix --after console-room --through retinal-door-open \
        "$out/0.toml" "$out/1.toml"

Add `--stdin` to keep the anchor alive for further edits. The gate replays
the reference from its snapshot before accepting another file. The check
includes machine state, timing and checkpoint output. For a cold replay
with card observation, run

    /tmp/hlroute build "$out/0.route" . "$out/ordinary.toml" \
        --map "$PWD/build/ship/hl-psx.map" --disc "$PWD/build/ship/hl-psx.cue" \
        --symbols "$PWD/build/ship/hl-psx.map" --symbols "$PWD/build/ship/symbols.txt" \
        --tape-dir "$out/tapes"
    psoxide-gate run "$out/ordinary.toml" --no-hw --hardware real --out "$out/report"

## Check pre-disaster replies and lobby dialogue

The reception desk exercise shares the tram ride with the chapter route.
It asks the guard and a nearby scientist to follow. Each must decline,
remain independent, start a speech sample and use every choice in the
room's reply group before recycling it. The cue holds the base ID even
for alternative lines, so the test also checks the count of unused lines.
The two timings cover rapid interruption and waiting between requests.
Neither checks the sound of the final mix.

The lobby variant walks past all three seated speakers and stops by the
glass for three lines from the conversation behind it. It checks the
speaker's position and slot, active cue and intended listener for each.
The retry variant instead walks down the west corridor. It checks the
scientist's pending retry, the accepted line, the reply and the next
exchange. The deadlines assume the current room 12 script and 20 Hz clock.

Use the same retail disc, compiler and symbols as above. Run from the
repo root with a build that includes staged voices.

    out=$(mktemp -d)
    for variant in 0 1 lobby retry; do
        script=replies
        retry=0
        case "$variant" in
            lobby) script=lobby ;;
            retry) script=lobby; retry=1 ;;
        esac
        awk -v retry="$retry" -v spaced="$variant" -f "tests/chain/$script.awk" \
            tests/chain/inbound-anomalous.route > "$out/$variant.route" || exit 1
        /tmp/hlroute build "$out/$variant.route" . "$out/$variant.toml" \
            --map "$PWD/build/ship/hl-psx.map" --disc "$PWD/build/ship/hl-psx.cue" \
            --symbols "$PWD/build/ship/hl-psx.map" --symbols "$PWD/build/ship/symbols.txt" \
            --tape-dir "$out/tapes-$variant" || exit 1
        psoxide-gate run "$out/$variant.toml" --no-hw --hardware real \
            --out "$out/report-$variant" || exit 1
    done

## Portable retail journeys

For committed journeys, `--layout-map` reads the link map to locate each room header after
the resident kit reservation and check the stack bound. The replay resolves addresses from
the shipped map and symbols file. Use `--map` to pin addresses to a particular local link.
Omitting both uses a flat map header, which reads the wrong word on a retail overlay disc.

The two Office Complex barnacle journeys share their approach but use different tapes at
the end. Give each its own output directory so regenerating one cannot alter the other.
From the repository root with the compiler built as above, run

    for name in parity-barnacle parity-barnacle-bullets; do
        /tmp/hlroute build tests/chain/$name.route . tests/$name.toml \
            --layout-map build/ship/hl-psx.map --tape-dir tests/chain/tapes-$name
        /tmp/hlroute verify tests/chain/$name.route . tests/$name.toml \
            --layout-map build/ship/hl-psx.map --tape-dir tests/chain/tapes-$name
    done

## Frame times from one replay

`frame-times.rs` reads an existing successful cold controller run. It takes the bus cycle counter from the guest, so replay speed on the host does not affect the reported frame times. The game build and disc are unchanged.

Compile the reporter from the repository root and use the directory containing `gate.log` and `tick.csv`.

    rustc --edition=2021 -O tests/chain/frame-times.rs -o /tmp/hl-frame-times
    /tmp/hl-frame-times "$run" > "$run/frame-times.tsv"

If the run lacks these files, add the following options to the next single-journey gate invocation. Keep the ordinary disc, map, validation and hardware settings for that journey. Use a new output directory and check the gate exit status before reporting.

    --tick-log "$run/tick.csv" -v \
    --tick-log-ram SIM=SIM_NOW --tick-log-ram X=LOGIC_PLAYER_POS \
    --tick-log-ram Y=LOGIC_PLAYER_POS+8 --tick-log-ram Z=LOGIC_PLAYER_POS+4 \
    --tick-log-ram YAW=LOGIC_PLAYER_YAW > "$run/gate.log" 2>&1

| Row or field | Interpretation |
|---|---|
| `cold` | Average over the full session including startup. The movement-only fields are zero on this row. |
| `legs` | All visits from the first map load, including the tram. Each named map row combines all its visits. |
| `moving_fps` | Consecutive presentations where position or yaw changed and simulation time advanced. Time between presentations includes every elapsed tick. Transitions between visits are excluded. |
| `moving_p95ms`, `worst_tick` | Nearest-rank 95th percentile in milliseconds. The tick identifies the end of the longest moving frame. |
| `le68_pct` | Percentage of moving frames within 68 ms, about four NTSC refreshes. |
| `ge200_frames`, `ge200_time_pct`, `ge500_frames` | Frames lasting at least 200 ms, their share of moving time, and the count lasting at least half a second. |

Use the same controller route and emulator revision when comparing builds. Holds in the route end on game state, so the number of input polls can vary. Review the sample counts and individual room timings before attributing small differences to code changes.

    rustc --edition=2021 --test tests/chain/frame-times.rs -o /tmp/hl-frame-tests
    /tmp/hl-frame-tests
