# Parity with the original game, segment by segment

This directory is the full-game parity ledger for the port. It was started on main b3a64f2 (2026-10-23) and is
meant to be extended one segment at a time.

## The standard

Every original segment (one retail map: 96 campaign maps and 7 Hazard Course maps) must

1. exist in the port,
2. be playable from the previous segment's end state with the normal controller, and
3. have a deterministic `psoxide-gate` journey that is part of one full-game journey chained from the title, and
4. have a parity report: what differs from the original, with a repro or a `LIMITS-*.md` entry that proves a PS1
   hardware limit. A difference with neither is a bug.

The full-game journey is complete only when it is green on CPU1, HW1 and HW3 with labelled diffs and 1:1 crop review.

## What is here

| file | content |
|---|---|
| [SEGMENTS.md](SEGMENTS.md) | the 103 segments in play order with exits, content counts and the journey that covers each |
| [20 December map audit](first-journey-20.md) | 5,983 entities, four unsupported keys and 61 partial entries from Inbound to Office Complex arrival |
| [black-mesa-inbound.md](black-mesa-inbound.md) | c0a0 to c0a0e (tram ride and walk to the test chamber) |
| [anomalous-materials.md](anomalous-materials.md) | c1a0, c1a0d, c1a0a, c1a0b, c1a0e |
| [unforeseen-consequences.md](unforeseen-consequences.md) | all seven maps, including the return to c1a1c and arrival in Office Complex |
| [hazard-course.md](hazard-course.md) | t0a0 to t0a0d |

Every segment section has the same parts: position and exits, what the retail map contains, the journey evidence,
the static entity contract for that map (`hl-census map <name>`), and the behaviours the 10-15 inventory first meets
in that map with their state on main. The state vocabulary is in each chapter file.

## Continuous New Game route

The controller route traverses 18 distinct maps from the title, visits c1a1c twice, and checks arrival in c1a2 (Office Complex). The [Chapter 3 replay record](unforeseen-consequences.md) identifies the disc tested and the outstanding checks. Regenerate the journey from [the route](../../tests/chain/inbound-anomalous.route) with the link map of the disc under test. The controller checkpoints and map addresses depend on the build.

### Evidence gaps recorded at c84818f

- The chain's checkpoints are liveness checks (`golden = false`: not flat, card unchanged, suit and health words,
  cart position). No frame of the chain is compared with a retail reference image.
- The full renderer matrix is not green. The same chain run without `--no-hw` (CPU1, HW1, HW3, 91 checks) passes the 54
  CPU-side checks and fails all 37 hardware comparisons: at 19 checkpoints HW1 differs from CPU1 in 27 to 6,315 pixels
  of 76,800 and HW3 in 594 to 159,957, none of it classified as 2D or 3D, so the strict comparison has nothing to
  relax. The failure is on every checkpoint including the title, so it is the fleet-wide strict-hardware gate issue
  (see the campaign registry), not a chapter-specific finding. It still blocks completion.
- There is no single `LIMITS.md`. The limits live in `LIMITS-L3.md` (world logic and movement), `LIMITS-L5.md` (decals
  and light styles) and `LIMITS-monsters.md`. The 10-15 inventory marks 49 further differences as PS1 limits that
  appear in none of them (31 with a code comment, 18 with no record at all); each counts as a bug until written down
  with evidence.
- The 10-15 inventory (`behaviour inventory, 666 rows`) predates about 200 commits (it was written on 2026-10-15). Rows its authors fixed are marked
  `fixed` in the chapter files with the commit; the rest are marked `open` and have not been re-verified on this build.
  A row becomes a bug report only with a repro; apart from the two c1a0c rows in the table below, none of the `open` rows has one yet.

## Parity findings that matter most for the first chapters

Row 2 retains its original replay evidence. Rows 1 and 3 through 14 were rechecked on 20 December against the supplied game, the current port and its cooked outputs. Older chapter tables are historical findings. Source inspection alone cannot establish console parity.

| # | difference | first seen | evidence | state |
|---|---|---|---|---|
| 1 | The west corridor pipes now clear with a plain jump | c1a0c | `parity-pipes.route` and `c1a0c_fallen_pipes_clear_with_a_standing_jump` | Fixed for the reference approach. The full route still uses a crouch jump |
| 2 | c1a0c, elevator `ele_2`: not a port bug. The cab does start at its authored position (phase 4096); the journey's own extra `use` called it away before the player boarded | c1a0c | `lift-called`, `lift-top` checkpoints (player rides to z -100 in 120 ticks, as retail) | closed, route error |
| 3 | Scientists and Barney can turn their heads toward a target | c0a0 | `head_turn_decode`, `sched::look_at`, cooked `head_turn.txt` | Idle G-Man also follows the player in c0a0d. The scripted gesture takes priority. Exact rotation and gaze timing still need an original comparison. |
| 4 | Sequence changes can blend for 0.2 s | c0a0 | `crossfade_prepare`, four simulation ticks | Six concurrent blends, limited to half the pose scratch per actor. Large models need review |
| 5 | Seated scientists have separate sitting, speaking and looking behavior | c0a0 | `seat_play`, `seat_look_side`, `sched::seat_head` | Inspect each scripted interruption in a replay |
| 6 | Scientists can cry on injury and death | c1a0 | `monster_voice::cue`, `SCI_PAIN` | The opening c1a0 bank contains sci_pain1. Other variants and banks need review |
| 7 | Door health and healthvalue are separate keys | 79 maps | In the supplied doors.cpp, shooting a door open is an editor comment. The class has no corresponding damage handler. healthvalue controls healing, and no supplied door sets a nonzero value | No demonstrated difference for these fields |
| 8 | Breakable and pushable gib direction | 89 maps | In func_break.cpp, only the string `directed` sets directed velocity. All 1,937 breakable and 291 pushable explosion keys on the 103 supplied maps are numeric 0 or 1 | Both numeric forms select random debris. No directed shot is missing on those maps |
| 9 | Spark intervals and toggle controls | c0a0a | `LOGIC_ENV_SPARK` stores MaxDelay. `spark_starts_running`, `spark_after_use` and `spark_gap_ticks` handle the timers | Implemented. Particle behavior is a separate comparison |
| 10 | Hurt triggers check client exclusions and apply damage to monsters | c0a0e | `hurt_touches` and `hurt_fires_target`, both player and monster branches | Damage-type coverage remains open |
| 11 | Doors default to zero wait and zero lip | c1a0a | The BSP cooker uses both defaults. Buttons and platforms apply their own values | Review blocked movement separately |
| 12 | Scripted movement groups can wait for each other | c0a0 | `scientist_logic` implements DelayStart for paired walks and runs | Verify interruption of one member in a running scene |
| 13 | Scripted speech checks speaker availability, retries and resolves listeners | c0a0e | `find_sentence_speaker` and `sentence_listener`. The 85 supplied listener fields contain 77 player references and eight named actors | G-Man head tracking remains open |
| 14 | The map inventory now classifies every entry | all | [20 December census](first-journey-20.md) | Of 1,176 entries, 38 are marked unsupported. Only 100 cite a behavior test. |

Fixed on main since the inventory (commit or CHANGELOG entry): scientist heal, Barney fights back and his pistol
damage, follower speeds, turret tracking, blast line of sight, barnacle club kill, leech swimming, map decals (1,320 of
1,542), switchable and flickering lights, autosave points and walking back to a visited map, death flow, trigger hints,
changelevel ordering, jump press rule, explosion magnitudes. Monster senses, hearing, relationships and the alien
attacks are recorded in `LIMITS-monsters.md`.

## Tools

- `tests/chain/hlroute.rs`: compiles a text route into poll-bound tapes and a `psoxide-gate` journey. Added in this
  work: `prologue=hazard` (title, Hazard Course row, map list; `hazard_row=N` picks the map), `prologue=segment`
  (the Debug page's Segment select, authoring only), `@face YAW right|left` (turn until the yaw word is in a 60-unit
  band) and `@probe` (print position and yaw at a checkpoint).
- `tests/chain/segments.rs`: the segment table (see SEGMENTS.md).
- `hl-census map <name[,name...]|all>`: the per-map gap table from `host/hl-content/entity-contract.txt`.

### Authoring a segment route

1. Read the map: `LOGIC_PLAYER_POS` is (x, up, y) in GoldSrc units, `LOGIC_PLAYER_YAW` is 0..4095 with 0 facing +y and
   1024 facing +x. One tick of `t127` turns about 127 units, `t60` about 61, `t30` about 30.
2. Prefer closed loops to timed runs: `@hold f127 until sym=LOGIC_PLAYER_POS size=4 signed=true offset=8 op=ge value=...`
   waits for a door as well as walking to it. A run that depends on how long a door took is a flaky journey.
3. Pedestals with buttons stand in the middle of corridors (Hazard Course): strafe round them. `use` needs the button
   inside the cone in front of the eye, so look down (`l-127`) first.
4. Run one segment fast through the Debug page's Segment select (`prologue=segment segment_row=N`, N is the play-order
   row), then chain it: a segment is not done until the route works from the previous segment's end state.
5. Regenerate the journey for every build (`--map .hlpsx/hl-psx.map`), and keep the symbols the journey reads in
   `[addr]`.
