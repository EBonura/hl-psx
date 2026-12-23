# Through the end of Office Complex

| Question | 20 December review | What still needs work |
|---|---|---|
| How much did we check? | 7,360 original entities on 23 maps. All have entries in the map inventory. | A placement count cannot prove a complete game. Monster decisions, weapons and pick-ups have separate contracts. |
| What do the missing keys mean? | Four distinct unsupported keys occur on these maps. All 111 path corner turn rates are zero. None of the three water brushes with movement settings has a target name. | Moving water elsewhere needs work. A separate dry-surface bug showed why the raw key list alone misses gameplay defects. |
| What remains approximate? | 61 distinct entries have a recorded deviation. Every map has at least one. | Compare the actual visuals, room acoustics, damage types, scripted speech and head movement on the same route as the reference. |
| What has shipped? | These are local checks on the 2 MiB port. | The release still needs [the three approved emulator comparisons](README.md#the-standard) and console verification. |

[1. Map inventory](#map-inventory) · [2. Source checks](#source-checks) · [3. Remaining risks](#remaining-risks) · [4. Reproduce](#reproduce)

## Combat changes on the local 2 MiB build

The following local builds passed focused emulator checks on a 2 MiB memory budget. Console verification is pending.

| Build | What changed | Evidence |
|---|---|---|
| `2fc9b01` | [Barney carries his speech history across a level boundary](../../tests/chain/parity-guard-landmark.route) and a manual save. The [dying guard](../../tests/chain/parity-dying-window.route) now holds his scripted line. | 108 checks. The prior conversation kept its exact age of 327 ticks and the saved speech count remained one. |
| `3e099f4` | [The suit announces a major fracture](../../tests/chain/parity-office-fracture.route). [Save after a guard notices a body](../../tests/chain/parity-guard-memory.route) and his one-minute cooldown survives. | 50 checks on the local emulator disc. 568 bytes free above the RAM gate. |
| `a4a0190` | [Barney notices the body](../../tests/chain/parity-guard-smell.route) after being dismissed. [A scientist hit three times](../../tests/chain/parity-scientist-pain.route) gives one pitched cry. | 61 checks across two emulator scenes. The new recordings use silent tails in two speech windows, leaving 664 bytes above the RAM gate. |
| `1d0e577` | [The barnacle lifts the scientist](../../tests/chain/parity-barnacle-scientist.route), lighting pulses, embedded fragments move into open space and dead players no longer roll on landing. | 96 checks across six scenes. All seven shelf fragments spawned in open space. Both live drops retained a 70-unit roll. The final guest had 152 bytes of resident space remaining. |
| `f7cf7fb` | Two extra spark sounds in Office A and B. | 32 checks. The same 95 events used three original recordings 31, 28 and 36 times. All 114 previous sample slots resolved to identical clips. |
| `e1f33b9` | [G-Man faces his listener](../../tests/chain/lobby-argument.route) during the argument. | 45 checks. His gesture takes precedence and his gaze returns to Gordon when free. |
| `a383fe4` | Barney’s helmet and G-Man now give a brief ricochet. | 56 checks. The same Glock shots hit studio boxes 20 and 4, each producing a two-tick flash and one ricochet sound. The 103-room build had 40 bytes above its RAM limit. |
| `d9df366` | Water currents move a swimmer, an airborne bite announces a wound, and sparks use more sound variations. | 88 checks. The same dive was 27 units deeper at tick 425. The suit announced the wound at 70 health. The two revised sound banks played all three variations. |

<details><summary>Earlier combat and frame timing checks</summary>

The [monster notes](../../LIMITS-monsters.md#combat-contacts) cover intervening bodies, bite and tail impulses, stance and kick timing. On the ordered build at commit `2c4725c`, the Office Complex duct bite lowered health from 100 to 90 and did not repeat during the same contact. In the canal fight two spit hits lowered health from 87 to 67. Gordon used eight rounds, reloaded twelve from reserve and killed the squid on the next shot. These two focused e87 emulator checks passed 86 assertions. They establish normal contact and reload behaviour. Host tests cover the collision boundaries.

That build packed all 103 rooms with 1,528 bytes of resident RAM free. The four profiled windows were the tram, scanner, Vortigaunt and vent. All 843 ordered functions landed as predicted. During simulation ticks 330 through 406 of the canal fight, the earlier and revised ordered builds each presented 34 frames. The window spans just under four seconds and cannot establish a campaign frame rate.

</details>

## Map inventory

<details><summary>All 23 rooms in play order</summary>

The first number counts placements in the original map. The other columns count distinct class and key pairs on that map. A class can occur many times. Totals across rooms therefore count a key more than once.

| Map | Entities | Unsupported | Partial | Cosmetic |
|---|---:|---:|---:|---:|
| c0a0 | 231 | 0 | 11 | 29 |
| c0a0a | 163 | 0 | 18 | 48 |
| c0a0b | 168 | 0 | 13 | 43 |
| c0a0c | 397 | 1 | 14 | 43 |
| c0a0d | 145 | 0 | 15 | 47 |
| c0a0e | 115 | 1 | 16 | 41 |
| c1a0 | 252 | 0 | 20 | 45 |
| c1a0d | 268 | 0 | 18 | 50 |
| c1a0a | 208 | 0 | 15 | 44 |
| c1a0b | 248 | 0 | 27 | 54 |
| c1a0e | 491 | 3 | 39 | 62 |
| c1a0c | 511 | 1 | 38 | 61 |
| c1a1 | 378 | 1 | 38 | 66 |
| c1a1a | 314 | 0 | 20 | 54 |
| c1a1f | 512 | 0 | 34 | 63 |
| c1a1b | 433 | 0 | 36 | 59 |
| c1a1c | 462 | 4 | 40 | 71 |
| c1a1d | 67 | 0 | 10 | 24 |
| c1a2 | 620 | 2 | 38 | 65 |
| c1a2a | 436 | 0 | 28 | 51 |
| c1a2b | 573 | 0 | 31 | 59 |
| c1a2c | 291 | 1 | 19 | 42 |
| c1a2d | 77 | 0 | 13 | 16 |

</details>

<details><summary>Scope of the full-game census</summary>

The census finds 32,936 entities in 103 campaign and training maps. Of 168 classes, 45 belong to other contracts. The remaining classes have 1,176 entries. Of these, 683 are supported including 99 partial, 175 are cosmetic, 280 are classified as ignored by the original, and 38 are marked unsupported. There are no unclassified entries. Only 108 entries carry a behavior-test reference in the census.

This corrects an earlier count of 415 unreviewed entries. Some old rows still describe previous revisions. For example, the original map contract labels weapon boxes absent while the current port implements them in `game/src/weaponbox.rs`. Each of the 38 needs a check against the current code and the source map before it can count as a missing behavior.

</details>

## Source checks

Seven brushes used a constant blend even though the source animates them. Two lab walls in c1a0a use a wide, slow pulse and five rotating lights in c1a1c use a narrower additive pulse. The host tests check both brightness ranges. The PS1 uses the brush number to offset their timing, so phase can differ from the original. These two rules moved from cosmetic to partial. This explains the increase from 59 to 61.

<details><summary>All 119 occurrences of unsupported keys on the first 23 maps</summary>

- All 111 explicit `path_corner.yaw_speed` values are zero. The supplied `CPathCorner::KeyValue` handles the wait time. The train selects its speed from its current target. There is no observed turn-rate difference tied to these entries.
- Three `func_water` brushes have a speed and a lip, and two also have a wait time. They have no target name, their skins make them non-solid, and none has the start-open flag. The missing door motion would matter for targeted water later in the game, including c2a1a and c2a5.
- c1a0e model 66 has skin −1. The supplied server leaves these non-solid, empty-content brushes out of the point-contents query. World leaf 627 is empty at the player's feet during the alien platform visit. A rendered surface and liquid contents are independent. The c1a1c and c1a2 water brushes have skin −3 and must remain wet.

</details>

<details><summary>Why the control-room damage figures differ</summary>

The 52 c1a0c beams have zero direct damage. Three matching trigger volumes use 15 damage per second and apply half-second pulses. The three explosions with the same names have damage disabled. The door shatter includes a separate damaging explosion of magnitude 70. An earlier continuous emulator run took five hits of seven, including one before the control-room checkpoint. The route waits away from the final blast. A different path that takes the blast cannot establish a discrepancy in the damage formula by comparing the final health alone.

</details>

<details><summary>Three interactions changed after this review</summary>

- During the tram ride, the visitor at the window now looks toward the player on his idle frame. His scripted jacket gesture takes precedence. The original uses controller 0 with a range of 60 degrees on either side. The [tram test](../../tests/chain/parity-inbound-brush.route) checks the turn, reset and recovery. Exact pose matching still needs reference footage.
- When a laser passes 48 units above the floor, its ray now hits a standing player and clears a crouching one. The same half height also controls entry into triggers and level transitions. The player still has a box collider for this test. Comparing precise animated hit regions requires more work.
- The Xen platform during the resonance cascade retains its water surface but leaves Gordon dry. The [continuous test](../../tests/chain/inbound-anomalous.route) checks for water level zero at player height 2,868. With the earlier map cook this check returned one. Rebuilding just this brush changes its entity kind and the map identity used by saves.

</details>

<details>
<summary>What the new guard and scientist lines prove</summary>

In c1a1, the guard shoots a zombie. He originally stood 469 units from the body, outside the 384-unit scent radius. He followed the player to within 253 units and stopped following at tick 806. At tick 905 line 120 played on SPU voice 15, with both channels audible. The older build stayed silent. The two tests use developer flight to place the player and ordinary inputs for the interactions.

The two speech windows reuse complete digital-zero blocks after SC_HELLO3, preserving the audible greeting and its scheduled duration. The cooker leaves two complete silent blocks and a valid end marker. The recordings are BA_SMELL2 in c1a0c and BA_SMELL1 in c1a1. The latter has a direct playback check. Other variants, ungagged guards outside these banks and different source audio still need review. The scientist sound mask excludes scents even though its schedule calls TrySmellTalk.

The scientist lost health on the same simulation ticks in both discs, reaching 10, 5 and 0 at ticks 214, 220 and 224. The old disc played the same sample twice. The new disc played it once at 11,574 Hz from an 11,025 Hz source. Separate actor timers let another NPC cry without resetting this one. Barney's distinct death cry remains independent. This checks the timing and pitch of a single banked sample, leaving the complete sample selection open.

The 103-map cook and its 237 transition budgets passed. Both speech slots and the existing reverb capacity survived the 103 combined-bank checks. The ordered build bound all 562 profiled functions and placed all 827 ordered functions at the expected addresses.

</details>

<details><summary>Office suit tones and guard memory</summary>

A 40-point fall in c1a2 leaves Gordon at 60 health. The old disc skipped HEV_DMG5. The new one keys three high tones at simulation ticks 145, 154 and 163, then plays the major fracture recording at 172. The automedic and morphine messages still follow. In c1a2 and c1a2b both pitches use the same boop recording with SPU pitches 340 and 297. The middle map c1a2a keeps its two recordings. All three use only digital silence at the end of a scientist greeting, saving 3,552, 4,320 and 3,552 bytes. The scripted greeting durations remain unchanged.

In c1a1 a guard spoke at tick 905. After loading a manual emulator card at 921 the earlier build immediately repeated the same line. This build preserved the original timestamp and used a different line. The save carries the five one-time injury remarks in the upper five bits of the actor clock. The low bits hold either the scientist healing delay or the guard scent delay. Host tests cover all 32 combinations of remarks across clock wrap. These are emulator checks with developer flight for placement. Guards in the three unstaged Office banks still need their scent recordings.

</details>

<details><summary>Conversation memory and the Office vent</summary>

The guard commented on a body at tick 905 and followed Gordon to the next room 327 ticks later. The new room kept that elapsed time. The card stored a speech count of one, which had previously reset to zero. The dying guard’s dialogue timer used to expire before his line began. Its new maximum is 27 minutes and 16 seconds. The source uses 9,999 seconds, beyond the signed range of the port’s clock. Normal room sentences last at most 600 ticks in the original 103 maps. If a custom sentence runs longer than 1,023 ticks, the save keeps its remaining duration in preference to the number of earlier ambient conversations. The only longer original sentence belongs to a gagged guard who does not start ambient conversations.

</details>

## Remaining risks

- Of 83 spark emitters, 66 have three sound variations loaded. The original chooses among six.
- 675 decal placements carry the partial tag. These can render with visible differences in coverage, light and clipping. Many other partial keys describe blending and opacity.
- The original room type is only approximated for 110 ambient sound entities. Speaker priority and 31 scripted listener entries still deserve direct comparisons.
- Effects remain approximate on 57 explosion records and 25 camera shakes. The weapon now moves slightly against the shaking view and its muzzle flash follows bob, kick and shake. The relative movement uses a projected shift at a representative depth. Compare the waveform and the actual motion against a reference capture.
- The standing jump over the pipes now succeeds from the recorded approach. Seventeen of 126 adjacent, valid start and direction combinations still failed to cross in a host sweep. There is no matched original trace for those 17.
- The runtime uses a player hull for beams. Animated studio hitboxes, low-rate continuous beam damage and later moving water remain outside this proof.

## Reproduce

<details><summary>Run on a private checkout with the original game installed</summary>

Run the following from the repository root. Supply the Half-Life installation path in `HL_DIR` when it is outside the standard location.

```sh
cargo run --locked --manifest-path host/hl-census/Cargo.toml -- check --repo .
cargo run --locked --manifest-path host/hl-census/Cargo.toml -- report --repo .
cargo run --locked --manifest-path host/hl-census/Cargo.toml -- map all --repo .
```

Read the map blocks in the order above. Count each gap or partial item only once across all 23 for the distinct totals. Inspect original BSP entity values for the key audit. Follow the [controller replay instructions](../../tests/chain/README.md) to compare the ordinary jump in `parity-pipes.route` with the crouching input in `inbound-anomalous.route`.

</details>
