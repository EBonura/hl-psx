# Monster behaviour and remaining limits

The first release route ends at the Office Complex elevator. Its local emulator checks exercise selected encounters. They cannot establish that every placement, difficulty and return visit behaves as in the original.

| Area | Current implementation | Remaining check |
| --- | --- | --- |
| [Monster decisions](#monster-decisions) | Shared schedules plus species hooks | Compare loss of contact, squad coordination and task interruptions |
| [Movement](#movement) | Node routes, cover search and ballistic crab jumps | Compare navigation hulls, doors and landing points |
| [Turrets](#turrets) | Aiming in three dimensions, retirement and deployment | Compare fire through brief occlusions and reload during a fight |
| [Sound](#sound) | Map-specific banks, voices and running steps | Check missing variants in each bank |

## Budget

The executable, code overlays, world arena and render storage must fit in 2 MiB alongside the stack. The amount left changes with the cook, link order and selected SDK. Use the current build's RAM report and the link map's `STACK_RESERVE_OVERRIDE` for that build. The [static analysis](host/hl-build/stack_static.rs) and [stack gate](host/hl-build/stack_gate.rs) apply separately. An older build's spare bytes cannot justify skipping either check.

## Monster decisions

**C-F01.** The simulation runs at 20 Hz. `ai_reacquire` staggers scans over four ticks. A monster using [shared schedules](game/src/sched.rs) continues to maintain its tasks outside the player's potentially visible set. Sensing and enemy selection depend on visibility. Actors with a target, an active timer, certain movement or attack states, a following scientist and an open miniturret can also remain awake. See `behavior_awake` and `ai_awake` in [the actor loop](game/src/main.rs).

**C-F13–15, C-F21–23, C-HE08, C-BS06, C-HG11, C-AG05, C-VO07 and C-CO05.** [The schedule tables](game/src/sched_core.rs) define 64 schedule IDs. At most ten immediate tasks can chain in a think. The runtime's `hooks` select zombies, headcrabs and babies, bullsquids, vortigaunts, Barney, scientists including the scripted sitting type, and houndeyes. Other actors retain separate logic. A shared task's existence says little about whether a particular actor invokes it under the same conditions as the original.

<details><summary>Checks for scheduling, squads and damage</summary>

- Compare the first light hit in combat, a heavy hit during an attack, and a threat ahead of an alert monster. The table-driven flinch and cover choices are distinct from the hit-flash timer on actors outside the schedule engine.
- Check `squad_recruit`, `squad_make_enemy` and `hound_occupy_slot` with multiple living squadmates. A test for one houndeye cannot prove the HECU and alien grunt slot rules.
- [Damage flags](game/src/monster_damage.rs) and [pose variants](game/src/pose_variants.rs) include limb reactions for selected models. Check the selected activity, hit group and cooked clip together.

</details>

## Movement

**C-F27 and C-F28.** [The navigation code](game/src/main.rs) caches routes, tests node reachability, simplifies entry to a route and selects cover hidden from the threat. Audit `nav_route_fail_open` separately from successful graph paths. Original hull-specific link masks and matching detours remain comparison targets.

**C-F25 and C-Z09.** `monster_opens_door` allows an obstructed walker to open a plain touch door. A named door or a door that requires Use must wait for the appropriate button or trigger.

**C-HC03.** [The headcrab leap](game/src/monsterjump.rs) computes a three-axis impulse in sixteenths of a unit per tick, uses gravity of 800 units per second squared and caps the total speed at 650 units per second. The [schedule](game/src/sched.rs) launches the leap and checks contact with the player's standing or crouching hull. NPC impacts now require contact with the target’s three-dimensional collision bounds. The baby crab uses the same 24-unit box as the adult. A crab can bite an intervening actor even after losing its selected enemy. Adult and baby headcrabs ignore each other. The check samples overlap each simulation tick. Simultaneous overlaps favour the player, then actor order.

Flyers and swimmers move as CFlyingMonster does, with
one mover: the controller's three-axis flight state, node choice and floor
exemption. The ichthyosaur swims to its prey's depth and refuses a step that
would take its body out of the water; it no longer walks the pool floor. It
does not use water nodes (the cook keeps land and air nodes only), so a pool it
cannot cross in a straight line holds it back.

## Combat contacts

[Spit](game/src/proj_logic.rs) traces the segment travelled each tick. The first obstruction wins. Player stance changes the hit volume and NPCs use their collision boxes. A [bullsquid strike](game/src/species.rs) adds bite or tail momentum to surviving walking prey. The headcrab and spit collision tests exercise hulls. A full comparison against animated studio hitboxes remains open.

The [zombie claw](game/src/sched.rs) applies the same swing direction to Gordon and living, mobile NPCs. A right claw pushes left, a left claw pushes right and a two-arm swing pulls toward the zombie. In the c1a1 upper hall, the first hit took Barney from 35 to 15 health. He moved four units on the next tick. That confirms the impulse on a PS1 emulator. The final displacement against the original engine still needs a matched comparison.

Marines check their kick at the strike frame. A sidestep can evade it and an intervening body can take the hit. Marine aim follows the player's view height, with a cylinder for the standing or crouched player. No human grunt is placed on the opening 19 maps.

## Animation events

The models' studio events are cooked (`hl-content anim-events`, the think that
plays each event: the first 0.1 s monster think at or after frame / fps) and the
game keeps the clips `hl_format::anim_event::RULES` names in one table that
`anim_event` reads for every species. The zombie's two claws, the vortigaunt's
three claws and the alien grunt's five hornets land on their events; a host test
checks the cooked ticks against the ticks the reference runtime measured for
them. Other timings stay measured constants because their events do not land on
the measured tick with that rule: the houndeye's blast (event at 48, measured
+45), the Gargantua's stomp (28 against 27; its swipe agrees), the zombie's
lone heavy swing and the controller's head ball (attack2 and shoot are not
cooked) and the shared bite of headcrabs, babies, snarks and the ichthyosaur.
Converting them needs a journey per species. Footsteps still play at fixed
intervals (see Sound below).

## Turrets

**C-TUR01.** [The barrel](game/src/turret_aim.rs) tracks elevation and bearing at 10 Hz. The gun checks the old direction against a 30° cone before moving. Pitch stops at its goal. Yaw can overshoot and changes the next turn rate. Sight originates 13 units above a floor mount, 13 below a ceiling mount or 48 above a sentry. A miniturret can search for 15 seconds and close. A sentry does not close.

The [model cooker](host/hl-bsp/src/main.rs) carries each original gun’s barrel controller into its animation data. The sentry uses a local rotation after the track. The turret and miniturret rotate before the track. The renderer and studio hitbox trace use this same pose.

The [controller replay](tests/chain/parity-turret-pitch.route) opens the duct vent, drops below the ceiling gun and checks the change from level to downward aim and the loss of health. The vertical test uses the player's current hull. Aim points use a deterministic lateral and vertical sample, and the damage test still uses a nine-unit half-width. The gun fires along its previous aim from a muzzle estimated from the attachment and eye pivot. [The same trace as Barney’s pistol](game/src/main.rs) checks the world, moving brushes, the player's current stance and other actors' posed hitboxes. A nearer body or door can intercept the shot. A direct Office replay measured eleven five-point hits as the player dropped out of the duct. Check a moving crowd and a reload in the middle of a burst. Placed guns save bearing, barrel elevation and turn rate in the actor record. A matching capture across a map reload is still needed.

## Bosses and the controller

BM02..BM06 (Gonarch). She fights while she waits at a node (for its delay or for
the damage a health node asks) and hunts once her path is over; between nodes the
walker owns her. A bullet only counts on her sack (hit group 1); acid does
nothing to her, her babies or headcrabs. Her babies are the six dormant stock
copies cooked beside her plus a dead baby that has lain five seconds (the original
keeps up to twenty alive). The slash hurts what she is fighting, not the first
monster in the box.

**C-CO03.** The controller’s head ball steers toward the player once every two ticks. It caps its previous velocity at 400 units per second before adding the next steering impulse. The [projectile loop](game/src/main.rs) ends the ball on contact with a wall. GoldSrc reflects it in `BounceTouch`.

## Sound

The [Office bank](host/hl-content/src/audio/office.rs) carries the miniturret acquisition alert at 11,025 Hz after its standard directory. With no houndeye entering c1a2, the loader selects the alert in slot 37 before upload. A carried houndeye keeps its death sample and a carried bullsquid keeps its normal bank. Those arrivals can still lack the alert. On a direct Office start the SPU log showed one alert, both motor sounds and sixteen search pings. The last fifteen pings came after the final loss of contact. Room c1a0e uses all 96 sound slots. Its bank omits `headcrab/hc_idle1.wav` and `bullchicken/bc_idle1.wav`. Whether the short scripted sequence would permit either actor to idle is unverified. Check the generated voice manifest after a recook, since the older aggregate counts below can change.

The [sound contract](host/hl-content/sound-contract.txt) lists requested events. Check the cooked banks and playback separately. [Monster voices](game/src/monster_voice.rs) include vortigaunt alert and idle cues, turret alert and death, and a quieter map can fit more variations than a crowded one. [Talker decisions](game/src/sched.rs) also cover greetings, questions and replies. Many source variants remain outside an individual map's bank.

Steps still use intervals. A running scientist and Barney use seven and six ticks respectively where the faster pair is available. Otherwise their walking intervals are eight and ten ticks. G-Man and zombies use nine ticks. In Office Complex the miniturret can play its opening motor, search ping and faster closing motor. Check other map banks individually before extending this result to other turrets.

<details><summary>Earlier bank measurements retained for comparison</summary>

The following notes predate the current map banks, dialogue sharing, NPC running sounds and Office turret updates. Their counts apply only to the older cook.

The catalogue of every sound each placed monster and effect class makes against the
original (`host/hl-catalogue`, port side in `host/hl-content/sound-contract.txt`)
lists what the port plays at each point and what it cannot. Three limits come from
the sound banks and one from the speech system.

SPU RAM. A map's bank has to fit what is left of the 512 KiB after the resident core,
and the rate allocator spends every byte it has on the map's own sounds: in the maps
that hold an alien grunt, controller or turret the bank is full to the byte (0 to 8 B
left; a pain cry needs 880 to 1,232 B at its lowest rate). The cries added after the
original set therefore come in two kinds. The ones that replace a wrong sample or give
combat feedback (spark, bites, claw miss and strike, alien grunt, controller,
ichthyosaur, barnacle, leech, roach and turret death, scientist pain, Gargantua slash)
compete for rate with a ladder capped at 6,000 Hz, and never take rate from an authored
dialogue line; 351 of the 2,564 other bank entries (129 loops, 210 one-shot effects and 12
chatter lines; no dialogue) give up one or more ladder steps for them, none below the
floor the previous cooker set, and 16 gain a step where a cry was left out. Where the
cry still does not fit the runtime stays silent: it never plays another sample. Not
carried, as maps that place the class / maps carried: headcrab bite 7 / 49, zombie claw
miss 1 / 19, alien grunt pain, death and punch 4 / 14 each, controller pain and death
2 / 8, roach death 5 / 25, turret death 1 / 16, scientist pain 6 / 32.
The idle and alert cries and the npc footsteps are spare-RAM only and fit in few maps:
headcrab idle 18 and alert 17 of 49, zombie alert and idle 5 of 19, houndeye idle 1 of
11, bullsquid idle 5 of 20, alien grunt idle 2 of 14, controller idle 3 of 8,
ichthyosaur idle 1 of 5, leech alert 1 of 7, turret alert 5 of 16, footsteps 10 to 12
of 56. `hl-catalogue limits` regenerates the full per-slot table from a cook.

</details>
