# PS1 limits: the register

The standard for this port is that it matches the original as closely as PlayStation hardware allows. A
difference from the original is therefore one of three things: fixed, recorded here with evidence that the
hardware forces it, or a bug. A difference that claims to be a PS1 limit without evidence is a bug until the
evidence exists. This file is the single place that says which is which.

It does three jobs:

1. Index the limit files that already exist.
2. State the hardware envelope the evidence is measured against.
3. Register every claimed limit that none of those files covers, with the evidence the tree holds today or the
   word **unproven**.

Parity differences found by playing (as opposed to claimed limits) are in `docs/parity/`. A difference there with
no entry here is a bug.

## 1. The limit files

| file | covers |
|---|---|
| [LIMITS-L3.md](LIMITS-L3.md) | world logic and movement: delayed-output queue, global-state table, carried entities, ledge braking, ladders, door crush, split doors, track speed |
| [LIMITS-L5.md](LIMITS-L5.md) | map-painted decals and light styles, with the cost of the resident decal pack |
| [LIMITS-monsters.md](LIMITS-monsters.md) | monster behaviour: the simulation budget, think cadence, schedule engine, navigation, bosses, monster sound |

Those three files were written by the audit lanes of 2026-10-15 and each entry in them names its inventory row and its
evidence. They are taken as written here; the register below only points at them.

## 2. The hardware envelope

These are properties of the console, not measurements of this port. A claimed limit is **bound** when one of them
is the resource it runs out of and the tree names the cap. It is **proven** only when, in addition, the next unit
of the thing demonstrably does not fit (or the cap is shown never to be reached by the retail content).

| resource | figure |
|---|---|
| main RAM | 2 MiB |
| VRAM | 1 MiB |
| SPU RAM | 512 KiB |
| SPU voices | 24 |
| memory card block | 8 KiB |
| CPU | R3000A, no FPU, no 64-bit arithmetic |
| GPU blending | four fixed semi-transparency functions per primitive, vertex colour modulation, no per-pixel lighting |
| CD | data reads and CD-DA playback exclude each other (silicon test v1.28 of this campaign) |

## 3. Verdicts

- **recorded**: written up in one of the three files above.
- **proven**: bound, and the evidence shows the cap is the right one.
- **bound**: a hardware resource is named and a cap constant or build message exists in the tree, but nobody has
  shown the cap could not be higher. Counts as a bug until that is shown, but a cheap one to close.
- **unproven**: the claim has no evidence in the tree.
- **not a limit**: the hardware can do it; the difference is a choice or a gap.

Row ids are those of the 10-15 behaviour inventory (appendix letter and id, or the row title).

## 4. The register

### Player, input and UI (appendix A)

| row | difference | evidence in the tree | verdict |
|---|---|---|---|
| A8 | a jump press is queued up to 2 ticks before landing (retail has no buffer) | `JUMP_BUFFER_TICKS` was an input-feel choice per its own comment; no hardware reason | not a limit. Retail behaviour is pogo-free (fixed in e7594b1); the buffer stays a deliberate difference that needs a decision |
| A17 | GoldSrc ladder side speed. A two-unit mount tolerance and axis-aligned surfaces remain | [Movement](game/src/phys.rs) uses `goldsrc_velocity_q6` plus the existing small-tangent lock and vertical retry | Compare attachment and slides at the edge of the brush |
| A19 | [Material families](game/src/player_rules.rs) for metal, dirt, vent, grate, tile, slosh, wade and ladder plus concrete | The [map bank](game/src/setpiece_sfx.rs) can carry two samples per family. The resident concrete pair plays when a family is absent | GoldSrc draws from more variants and has a rare extra tile sound |
| B14 | Underwater view | `underwater_warp`, `water_fog_rgb_word`, `draw_screen_fx` and `player_rules::Breath` | The view scales on two axes. Water fog comes from the map, with a cool overlay when no fog is defined. The breath timer has no O2 bar. The cost of full screen refraction remains unproven. |
| C4 | damage arrows: the four `320_pain.spr` edge arrows are drawn as one Gouraud quad and three flat quads each (gradient 11 to 239, outline 151, tint (255,16,16)), not as the sprite; the faint 5-pixel serifs at the outer corners are left out | `draw_damage_compass` in `main.rs`; the sprite is four frames (64x24, 24x64, 64x24, 24x64) = 6,144 texels at 4 bits, and the largest free block of the 256x248 HUD page is 96x40 = 3,840 texels (u 160..255, v 208..247; the damage icons use 96x32 of it); the other gaps are a 100x12 strip and 16-pixel slivers | bound (HUD VRAM page). Shape, position, colour and fade match the original frame (`review/hud-damage-*`); only the serifs differ |
| C11 | one pain grunt | `audio.rs` core bank | bound (SPU RAM), cost not computed |
| D1 | save is one checkpoint in one 8 KiB card block | `save.rs` module doc: the payload is a few hundred bytes and stages through projection scratch so it costs no resident RAM | bound (card block 8 KiB is a hardware figure; a save may span blocks, so the one-block design is a choice made to avoid RAM) |
| D2 | a save restores what a changelevel carries, not every entity | `save.rs`: "no more, and no less"; CHANGELOG: map progress is kept | map progress fixed. Full-entity restore: unproven (not costed) |
| D7, E "Actor carry" | 15 carried records, 113 live props | `CARRY_CAPACITY` comment: the mailbox borrows unused prop-neighbour rows; LIMITS-L3 "Carried entities across a changelevel, 15" | recorded. The maps that exceed 15 (c1a3, c2a4 per the inventory) are not counted, so the shortfall is unproven |
| D8, E "env_global" | 32 global slots keyed by a 16-bit hash | LIMITS-L3: the 103 maps use 15 distinct names with no hash collision | recorded and proven (the cap is never reached) |
| F2 | on maps where mandatory dialogue fills the SPU, the suit logon falls back to the short line | the cooker prints "full HEV logon cannot fit beside mandatory map audio; using resident pickup line" (`audio.rs`) | bound (SPU RAM, decided per map by the cooker). The list of affected maps is in the cook log, not in this file |
| F3 | HEV damage reports: each map carries only the sentences its 44 KB suit block holds (6 or 7 of the 37, all words at the 3,200 Hz floor), so most maps lack some reports; burn and shock reports are not spoken, as in the original | `game/src/hev.rs` (TakeDamage's choice of sentence, SetSuitUpdate's queue of four and per-sentence no-repeat times, CheckSuitUpdate's 0.1 s and 3.5 s spacing); `host/hl-content/src/hev.rs` (`wanted`, `BLOCK_CAP`); the cook log's `suit voice: N sentences, B SPU bytes, kept [...] dropped [...]` line per map | bound (SPU RAM, per map). The reports themselves are done: fractures from falls and crushes, lacerations from claws and bites, blood loss from bullets and hornets over 5 damage, internal bleeding from a major houndeye or stomp hit, toxins, chemicals (the Gonarch's mortar, acid trigger_hurt), biohazard and radiation from hazards, automedic and morphine on the first major hit from 75 health or more, health critical below 20 and near death below 6 after a non-trivial hit below 75, seek medical attention on a 1-in-4 roll below 50, health dropping for time-based damage, only while the suit is worn. The original's TakeDamage has no sentence for DMG_BURN or DMG_SHOCK (HEV_FIRE and HEV_SHOCK are in sentences.txt but unused), and DMG_CLUB only reports on a major hit, which no club attack deals at any skill, so club hits count as generic. Each map takes its sentences in priority order (near death, health critical, then the kinds its monsters and trigger_hurts can cause, then fracture, automedic, morphine, ammo depleted, battery levels, the rest) until the block reaches `BLOCK_CAP`; a map whose own audio cannot keep the base disc's rates beside the block gives up its last sentence (c1a0e drops HEV_AMO0) and the cooker logs it. On c1a4, c1a4f, c3a2c, c4a1b and c4a2 the kind sentences push out automedic or morphine. A larger cap would come from the spare SPU many maps keep after the bank (13 KB to 219 KB on 39 of the 103 maps), which the optional room effect's workspace uses; not tried |
| F9 | flashlight is a screen-space cone, minimum reach 512 | comments near the flashlight shading in `main.rs` | bound (no per-pixel dynamic light on the GPU; vertex lighting is the available mechanism). The 512 reach is a tuning choice, unproven |
| G8 | pickup history | `hud.rs` `history_add` | fixed: weapons (icon, red when they came without ammo), ammo (count then icon) and items (battery, health kit, long jump), four rows, five seconds, fading. The suit pickup has no row of its own (the original shows none either) |
| I3 | weapon menu: R1/L1 step through the owned weapons in bucket order and switch at once; there is no confirm step | `main.rs` `Arsenal::cycle`, `hud.rs` `draw_weapon_selection` | not a limit: the list itself is drawn like the original (bucket numbers, a box per weapon of a closed bucket, icon, frame and ammo bars in the open one, red when empty) but it closes 1.5 s after the last step (`WEAPON_ICON_TICKS`) where the original keeps it open until fire or another slot (12 s and more in the reference run). Bucket keys have no pad equivalent without a confirm button |
| C4b | Seven damage icons including poison and nerve gas, refreshed together on each hit. The game has no cold damage kind. | `hud.rs` and `host/hl-content/src/menu.rs` use three 32x32 cells on the HUD page and four above the title in its existing 128x64 atlas slot. | The 33,508-byte HUD payload holds all seven cells without growing either VRAM allocation. Cold damage and simultaneous multi-kind hits remain unverified. |
| J5, E "Ambient sound concurrency" | 7 map-loop voices, 15 pooled one-shots, 1 dialogue, 1 charger | `hsfx.rs` (engine crate `psx-goldsrc`): one-shot pool voices 0 to 14 (`VOICE_POOL` 15), `DIALOGUE_VOICE` 15, `CHARGER_VOICE` 16, map loops 17 to 23 (`MAP_LOOP_VOICE_COUNT` 7), `AUTHORED_LOOP_CAPACITY` 32; 15 + 1 + 1 + 7 = 24 | proven for the total (24 SPU voices, all assigned). The split between pool and loops is an allocation choice, unproven |
| J7 | positional sound | World and map one-shots pan at key-on in `game/src/sfx.rs`. Loops and dialogue update each tick. | A one-shot keeps its initial balance as the player turns. Loop sources beyond the 32 tracked owners remain centred. |
| J8 | per-map sound bank with a rate ladder, set-piece sounds dropped when over budget | `audio.rs` (`CORE_LEVEL_*`, `CORE_RAISE_CAP`, per-map messages) | bound (SPU RAM). The audit counted 45 maps dropping effects, a later row says it was not reproduced; no current list exists. Unproven count |
| J11, E "env_sound room effect" | 29 DSP presets approximated with SPU reverb parameters | `env_sound_audio.rs` header: modulation, low-pass and stereo parity open | bound (the SPU reverb is one fixed algorithm). What the 29 presets could still gain is unproven |
| J14, E "trigger_cdaudio" | music is XA on the data track, suspended while data streams | `music.rs` module doc; silicon test v1.28: CD-DA dies on any read, about a second each way between music and data | proven (hardware behaviour measured on the console) |
| K2 | brightness is a DEFAULT/DARKER/BRIGHTER stepper | `settings.rs` | not a gameplay difference: the PC has gamma cvars, the console has none, the stepper replaces them |

### Weapons, projectiles and effects (appendix B)

| row | difference | evidence in the tree | verdict |
|---|---|---|---|
| bullet and scorch decals | hits use the shot family and explosions use the scorch family | `spawn_impact_mark` and `scorch_mark` | material-specific differences need comparison |
| per-material impact sounds | surface sound plus a possible ricochet when the surface did not already ring | `play_texture_sound` and `bullet_ricochet` | sample variety depends on the room bank |
| spent shells | a double shotgun blast ejects two red shells with separate trajectories. Pistol, MP5 and shotgun inherit player movement | `proj_logic::shell_motion` and `eject_casings` | simplified shapes and shared bounce sound |
| explosion showers | a dry weapon blast or enabled scripted blast throws zero to three moving emitters that spark every 0.1 seconds | `explosion_sparks`, `tick_debris` | shared 64-slot pool. Underwater explosions still need a delayed bubble burst |
| empty and not-empty reload and fire animations, idle variety, swing variants, loaded and unloaded variants, empty-gun fidgets (five rows) | one clip per state | `host/hl-build/main.rs` `WEAPON_MODELS`: clips are resampled to a stated number of poses and each mesh is decimated to the lowest ratio whose worst pose changes at most 200 px of the 320 by 240 coverage and whose mean pose changes at most 60 px | bound (RAM per weapon) with a stated quality criterion. The hl-cd-stream lane changes this budget by streaming viewmodels; re-judge after it lands |
| viewmodel pose sampling | decimated key poses per clip | same `WEAPON_MODELS` criterion | bound, measured criterion; same re-judging |
| hit sounds | one sample instead of two or three | `audio.rs` | bound (SPU RAM), cost not computed |
| rocket flight loop, smoke trail, light | a lit rocket carries an orange flame glow and leaves smoke puffs (`proj_fx.rs`, 20 puffs, 24 ticks each); no motor light on the walls, no flight sound loop | `proj_fx::tick`, `proj_fx::queue` | trail and flame: done. Motor light: not a limit (cheap to draw), not done. Sound: bound (SPU voices), cost not computed |
| gibbing | a kill more than 30 points past the last hit point bursts the body (`ShouldGibMonster`: health under -30), and so does a kill by damage that always gibs; damage that never gibs leaves the corpse. Only kinds that bleed and start with at most 100 health burst (`prop_can_gib`: the bosses and machines have no gibs to throw). Health stays a `u8`: the overkill is counted as the damage past the last hit point, which is the same number | `damage_prop` (`dmg - health_before > 30`), `gib_prop`, `prop_can_gib` in `main.rs` | implemented; not a limit |
| damage-class tags to big monsters | `DMG_HEAVY` and `DMG_BLAST` set for egon and explosions; monster-side tables unread | `damage_prop` scaling comments | unproven (the inventory itself marks it unverified) |
| weapon sound set and variety | every weapon has its own sounds: the held weapon's shot, reload and charge (`shared/hl-format/src/weapon_audio.rs`) ride in a bank chunk of 1.6 to 15 KB streamed when the weapon is drawn into a reserved core region (largest bank: shotgun 15,008 B; the pistol's reload stays resident so a map load reads no bank); the mine, snark, hornet, rocket motor, bolt and bounce sounds are resident ids 70..88 (21.7 KB) | the weapon event table and `bank_weapon_sounds` in `audio.rs` | bound: the core is 10,208 B smaller on 90 maps, 3,376 B on the 5 Hazard Course maps and the same on the 8 narrative maps, and every map-audio sample of the base disc keeps its rate (`host/hl-content/base-disc/voices-e03e9bc.tsv`, checked by the cooker: 0 missing, 0 slower, 367 faster over 103 maps); the Hazard Course's core region holds the MP5's bank only, so only the crowbar and the MP5 have their own sounds there (the cooker fails if a training map places another banked weapon); the Tau Cannon's charge is `ambience/pulsemachine.wav` looped on the bank's voice until the charge ends (5 kHz); not in the original: the Gluon Gun's windup, run and off are cut to 1.3 s, 2.1 s and 1.0 s, the mine's charge-up hum and the pitch changes (`EMIT_SOUND_DYN` pitch) are absent (the SPU table has one rate per sample) |
| projectiles as models with trails | the player's placed tripmine and thrown snark are drawn from their retail models (`proj_fx::draw_bodies`, types 57 and 58 kept resident on every map from the weapon's first); rocket, grenade, M203 round, satchel, bolt and hornet are small flat-shaded solids built from rings of 3 to 6 sides (the shapes of the retail models, not the models); trails only on the rocket | `proj_fx.rs` `Body` table | unproven for the rest (a resident model per projectile kind needs new roster types and pool bytes per map, not computed); the model pool holds 26 slots (c3a2d's roster with the mine and the snark needs all 26; the model audit fails on any room that drops one of them) |
| Gluon Gun beam | two `xbeam1.spr` ribbons (a wide one that wanders sideways, a narrow bright one), a glow at the gun and the `XSpark1` flare animated at the end; no screen shake, no second noise beam entity | `proj_fx::egon_beam` | bound: the effect sprites are one resident pack (sprites 1.. of the explosion pack, chunk 3002, 9,940 B on disc in all, 9 frame textures in VRAM, one read) |
| projectile pool | 12 live projectiles, a full pool recycles slot 0 | `MAX_PROJECTILES` 12, no comment | unproven (per-projectile RAM not given) |

### Monsters and NPC speech (appendices C and D)

| row | difference | evidence in the tree | verdict |
|---|---|---|---|
| F01 think cadence | AI on alternate ticks, line-of-sight every 4th | comment above `AI_REACQUIRE_INTERVAL`: tracing the unchanged target every tick was over half of c2a4e's actor-update cost | recorded (LIMITS-monsters "Simulation rate and activity"); evidence is a measured CPU share |
| F17 | gibbing is implemented (see "gibbing"); health has no negative range, the overkill is counted from the killing hit instead | `u8` health, `gib_prop` | not a limit |
| F33 | at most four copies stocked per maker, extra spawns reuse dead children | comment in the monstermaker code; `MAX_PROPS` 128 | bound (actor arrays). 36 retail makers exceed four spawns; the effect is visible only as reused corpses vanishing. Unproven that more would not fit |
| F34 | c2a5f stocks eight of its nine snark copies (the last `snark_vent_wall` maker keeps one of its two) | `collect_props` in `host/hl-bsp` gives up the last snark stock copies when a room would pass `LIVE_PROPS` 113: c2a5f has 105 actors, the nine snarks make 114. The maker remakes a dead child when its stock runs short (`maker_make`), so its second snark appears after the first has died | budget, not hardware: one more actor row costs the per-prop arrays (about 24 B of room data plus the runtime rows) against 5,644 B free RAM; not measured, not tried. Snarks, baby headcrabs (c4a2b, 30 copies) and the .357 box (c2a1, c2a1a) otherwise spawn since the monstermaker landings |
| F35 | the tentacle has no fidgets, flies or squirm loops, and does not hit other monsters; the nihilanth costs 0.29% more on the c4a3 bench; tentacle clips cost c4a1b 42.9 KB of model RAM (10,980 B of it the rear turns) and c1a4i's thrash clips 8,428 B more | `game/src/tentacle.rs`; `game/src/species.rs` (TentacleWorld::sound, tentacle_use, tentacle_slot); `host/hl-bsp/src/main.rs` (tentacle_max_yaw); `host/hl-content/model-roster.txt` (tentacle2, 19 clips); `host/hl-build/model_variants.rs` (c1a4i: 24) | partly a limit. The tentacle waits in its pit, hears the player's footsteps and shots, rises to one of four levels by the sound's height, taps and strikes inside its sweep arc (claw damage 200 on the killing swing), and sinks to heal when worn down to 1 health, as CTentacle does. Its sounds follow its sequence events: the claw's bang (event 1) at full volume and the light taps and scrapes (events 2 and 6) at 0.4, te_strike2 where its `sound` keyvalue is 0 (c1a4i, shared with an ambient_generic, 0 B) and pl_dirt1 where it is 1 (c2a5x, c4a1b, a capped tier-3 cue); settled at a level with nothing heard it sings te_sing1, then not for 10 to 20 s. The song is spare SPU only: c2a5x holds it (spare 161,032 -> 124,584 B with pl_dirt1), c1a4i (64 B spare) and c4a1b (40 -> 16 B) cannot (7,696 B at its lowest rate). te_strike1, pl_dirt2-4 and te_sing2 are not carried (one sample per cry). Toggled by a trigger (c1a4i's `tentacle_thrash`, 8 s into the engine burn) it thrashes as DieThink does: deaf, it climbs to level 3 at 1.5 speed, takes Lev3_to_Engine and loops Engine_Sway, Swat (with its bang) and Bob turned half round, until `tentacle_die`. Only c1a4i cooks the five engine clips (model slack 247,748 -> 239,320 B); a toggle on another map would find no engine clip. Differences: it turns at its normal 18, not 24, while thrashing; `tentacle_die` plays the death at once rather than after the sequence playing; taps sound at its ear (pit base + level height), not at the claw tip or the traced tap radius. The roar, move and search cues are events of the fidget sequences, which are not cooked, so they stay silent with the fidgets. The flies and squirm loops (about 12,000 and 7,100 B at their lowest rate) do not fit c1a4i's or c4a1b's bank, and on c2a5x the loop would need code the shipping executable has no RAM for. Its `sweeparc` keyvalue is cooked per tentacle as half the arc, the most it turns either side of its spawn heading: c2a5x's 360 turns it all the way round, c4a1b's 130 and 50 hold two of its four to 65 and 25 degrees, and the rest (and c1a4i's) take the default 130. It rides in the prop record's carry word, which a tentacle never uses because it does not cross transitions, so it costs no cooked or static bytes. A noise more than 30 degrees outside the arc gets a tap; one past twice the arc turns it to the rear as CTentacle does: `*_Rotate` then `*_Rear` to `*_Rear_Idle` at the noise's level (all four levels, both reversible, back out the same way when the noise is gone), its heading kept at least the arc's width off its spawn heading while it faces the rear. The 12 rear clips are cooked at 4 samples (6 for the 31-frame `*_Rear` of levels 0 to 2) and cost 10,980 B of model RAM on each tentacle map (c1a4i, c2a5x, c4a1b). Its fidgets are not cooked (10 clips, about 17.6 KB, past c4a1b's slack), and their roar and move cues do not fit c1a4i's or c4a1b's sound bank; hits on other monsters are not done. With all 31 clips c4a1b, the tightest map, keeps 3,304 B of model slack (14,284 B with 19 clips after the 256-word map window cut, 47,240 B before the tentacle). The apache, nihilanth and tentacle are drawn at their authored height. The nihilanth's cost: in the c4a3 window his body hangs inside the view frustum behind the cave walls, so `draw_model` retires 2.2% more instructions and `insert_model_depth_stream` 65% more, all painted over; his simulation is unchanged |
| IC01, GA07 | Hard health (200/400/800/1000) scaled onto `u8` | `garg.rs` `scale_damage` comment | unproven. The scaling preserves the ratio only to rounding, which is not bounded here |
| S5 | one use-reply sentence per map | `audio.rs` defaults | bound (per-map voice budget, inferred, not computed) |
| S17, S27, B12, B14 (Barney) | no scream or fear sentences, no post-disaster idle talk, Barney silent, one pain and one death sound | `audio.rs` | bound (SPU RAM), inferred and not computed |
| S26 | idle chatter variants capped per map | comment at the idle speech table in `scientist_logic.rs`: five idle, two question, two answer lines per map | bound (SPU residency cap), cost per line not given |
| S28 | one speaker at a time | the dialogue voice count is 1 of 24 (`hsfx.rs`) | bound (all 24 voices assigned, see J5); the allocation is a choice |

### Systems (appendix E)

| row | difference | evidence in the tree | verdict |
|---|---|---|---|
| sequence aliasing | several retail sequences share one baked pose clip | comment at the scripted-sequence aux token and `entity-support.txt` | bound (RAM for pose clips). The audit "confirmed the clip-slot limits"; the figures are not in the tree. Unproven |
| func_breakable shards | one shard per 432 square units, capped at 40 (client uses up to 100) | comment at the shard spawn | unproven (draw-packet cost not given) |
| func_pushable | only the player moves a cart; buoyancy eased | comment at `pushable_float_step` | not a limit for monsters pushing (logic); buoyancy: unproven |
| env_sprite and env_glow | framerate kept in 2 fps steps up to 62 (none is a still frame); rendermode, renderamt and rendercolor drawn (tint = rendercolor times renderamt in every mode but normal; glow keeps a constant screen size and dims with distance), renderfx 14 (no dissipation) honoured, other renderfx values and the glow occlusion test not; caps of 12 sprites, 49 frames, 160 instances | `sprite.rs` header: the full campaign peaks at 49 frame textures and the audited VRAM peak still fits | caps: bound (VRAM). Render keys: implemented (`sprite_tint`, `Map::sprite_render`, cook `sprite_render_word`) |
| bullet, blood and scorch decals | 24 marks. The oldest yields to a new mark, with preference for replacing older gib blood when adding gib blood | `MAX_IMPACT_MARKS`, `impact_mark_slot` | bounded pool |
| Water surface and far view | `sway_uv`, `FAR_VIEW`, `FOG_START` in `main.rs` | Liquid texture coordinates oscillate by up to four texels. The world now reaches 4,096 units. Outside water the fade starts at 4,095. See B14 for refraction. | Surface motion and far plane restored. Visual matching remains open. |
| brush render modes and renderfx | four classes; intermediate renderamt, rendercolor, renderfx ignored | `brush_render_class`; `entity-contract.txt` | bound for arbitrary alpha (four fixed blend functions). Tint and pulse: not a limit |
| studio model lighting | one flat shade for every model | `MODEL_SHADE` 110 | unproven (the GTE does vertex lighting; the cost was not weighed) |
| lightstyles 1 to 12 | animated lights baked at the pattern average | CHANGELOG: lights switch and flicker; LIMITS-L5 | recorded |
| map-logic nesting | a use or break that would nest below the logic stack floor is dropped and counted (`HLPSX_LOGIC_NEST_DROPS`); GoldSrc nests FireTargets, CMultiSource::Use, CEnvExplosion::Use and CBreakable::Die with no cap (dlls/subs.cpp, buttons.cpp, explode.cpp, func_break.cpp) | `shared/logic_nest.rs`; hl-build derives the floor from the stack reserve and the linked frame costs and fails the build if the bound misses the reserve; the cook lists every map's chains (`.hlpsx/reports/logic-chains.txt`) and the build fails if any chain, priced with the linked frame costs, exceeds the floor | bound (2 MB RAM, 19 KiB stack reserve). No shipped map reaches the floor; the deepest chain is c2a2e's 12 steps |
| trace depth | a trace walk deeper than 84 nodes fails open | `shared/trace_depth.rs`; the cook refuses a deeper map (c2a4a's hull 1 is the deepest at 84) | bound (stack reserve: open levels sit in a fixed array). No shipped map reaches it |

## 5. How to close a row

A row leaves this table in one of three ways:

- the difference is fixed, with a journey or a parity note that shows it;
- the hardware bound is demonstrated: the next unit does not fit, shown by a build that fails to link, a measured
  frame time over budget, or a retail content count that stays under the cap; the row moves to a LIMITS file with
  that evidence;
- the row is accepted as a deliberate deviation by a decision that is written down with its date.

Until then every row marked bound, unproven or not a limit is on the bug list.
