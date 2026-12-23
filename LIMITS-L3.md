# World logic and movement

This inventory separates limits of the 2 MiB build from intentional choices and behaviors that still need a comparison. [The main register](LIMITS.md) links these rows to their original audit IDs.

## Capacity (RAM)

- **Delayed outputs, 64 at once** (E "Delayed-event queue capacity", `main.rs` `MAX_LOGIC_EVENTS`). The busiest map
  (c1a0e) holds 331 authored manager events in total and one manager of 32 (c3a2d has one of 33), counted from the
  retail entity lumps; managers fire at different times, so the pending set stays under 64. The New Game chain gate
  runs through c1a0e's cascade. A full queue drops the new output.
- **Global state, 32 slots keyed by a 16-bit hash** (A D8, `main.rs` `GLOBAL_HASH`). The 103 retail maps use 15 distinct
  `globalstate` names (c1a4fpower, c1a4doxy, c1a4dfuel, c2a1_train_power, c2a1a_power_master, c2a2g_trainblastdoors,
  c2a2bay1screen, c2a2bay2screen, c2a4e_alarms, stormdrain_ms, c3a2global1..4, hldemo_global_dish_ms); their hashes do
  not collide.
- **Dead `globalname` breakables, 32 remembered** (E GLOBAL_DEAD). Only breakables that broke are kept. Not yet part of a
  save (lane L1 owns the checkpoint).
- **Carried entities across a changelevel, 15** (A D7, recorded in `main.rs` at `CARRY_CAPACITY`).

## Not present in any shipped map

- **Water currents, slime and lava contents** (A B7, B8). A scan of the leaf contents of every retail BSP finds none of
  `CONTENTS_CURRENT_*`, slime or lava. Hazard pools are `trigger_hurt` volumes, which are modelled.

## Movement and event behavior

- **Ledge braking (A2)**. [The current movement code](game/src/phys.rs) checks a hull 16 units ahead and 34 down. Ground friction doubles at an open ledge. Earlier builds removed that probe after a replay missed its approach in c0a0e. The probe has since returned.
- **Ladder strafe and mount assist (A17)**. [The ladder step](game/src/phys.rs) uses the SDK’s GoldSrc side velocity. Axis-aligned ladders, a mount tolerance, a small tangent lock and vertical retry still differ from the original.
- **Door crush damage rate** (E "Door crush"): the original hurts once per server frame while a door is blocked, so the
  rate depends on the host's frame rate; the port hurts once per 20 Hz tick, the same amount per hit.
- **`env_shake` frequency** (E). Rebuilt maps carry the original unsigned 8.8 Hz value. The view samples noise
  at the current camera VBlank within each simulation tick, so fast shakes skip samples and slow shakes hold direction as amplitude decays.
  The client waveform and overlap behaviour need comparison with retail. Older maps with a zero frequency
  still use one draw per axis per presented frame.
- **Split doors** (E "Touching one half of a split door"): the SDK has no linking code, the port links touching leaves; a
  retail trace is needed to say which is right.
- **Track speed anticipation** (E `func_tracktrain`): the look-ahead is applied on the 55-node c0a0a route only; the
  other tracks interleave scripted stops and trackchange phases whose timing the compact cooker keeps node-based.
- **Train controls and track changes (E, #30)**. [The controller](game/src/main.rs) accepts forward and backward speed changes between stop and full speed. It cannot reverse. Boarding uses the player carry test. Compare the authored control area and `OnControls` transitions separately. `tram_trackchange_offset_q28` handles platform rotation during a change. Check the individual switch paths before claiming coverage.
- **One-shot pushes (E)**. `trigger_rules::push_once` gives the player one impulse and removes the volume. Compare item and debris movement in the eight script-triggered placements, including the flag-4 case in c2a5.
- **Conveyor texture scroll** (E, #30): brush texture scrolling does not exist in the renderer (lane L5).
- **Scripted actors (E)**. The game counts delayed starts and resolves a sentence speaker. Test interruption, follower-only flags and the order in which multiple actors become available against the original.
