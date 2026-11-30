# hl-inventory: schema

A whole-game inventory of the original Half-Life data and a coverage join against
hl-psx, so that "what is missing" is a query on generated tables. The tables derive
from the player's own install and the public SDK sources, so they are written to a
directory outside this repository and never committed; only the tool, this schema and
the SQL are tracked.

```
run.sh <out> <valve dir> <sdk dir> <repo> <today ref> <today cook tree> <landed ref> <landed cook tree> \
       [declared port-tasks.tsv] [chapter key, default C1A1TITLE]
```

It builds the tool in its own cargo workspace (no SDK hydration), then runs the steps
below. A full run takes about half a minute.

Readers are the repository's own: `hl-census` (BSP entity lump, lump directory and
texture/face readers, the 103-map list, fire-edge rules, changelevel list) and
`hl-catalogue` (studio model reader, SDK sound/model/event scan), included by path.
`src/sdkai.rs` adds a lexical scan of the SDK's schedule tables; it records names and
table shapes only and cites C++ classes, functions and tables, never files or lines.

## Steps

| Command | Reads | Writes |
| --- | --- | --- |
| `extract <valve> <sdk> <repo> <out>/raw` | maps/*.bsp, models/**/*.mdl, sound/**, sound/sentences.txt, titles.txt; SDK dlls/*.cpp,*.h | `raw/*.tsv` |
| `port <repo> <ref> <cook tree or -> <out> [declared]` | `git archive <ref> host game shared`; a cook tree's `data/.hlpsx-cook.json`, `.hlpsx/reports/*.csv`, `data/rooms/room_<2i>.psxc` | `port_*.tsv` |
| `build-db.sh <out> <today> <landed> <chapter>` | raw and every `port-*` dir | `inventory.db` with `coverage.sql` |
| `measure <db> <out> whole\|uc` | inventory.db | `strict/` and `lenient/` `greedy.tsv`, `blockers.tsv` |
| `summary.sql`, `audits.sql` | inventory.db | `summary.tsv` (Q ids), `audits.tsv` (A ids) |

## raw/ (deliverable A)

| Table | One row per | Notes |
| --- | --- | --- |
| maps | map of the map list | file size, lump entry counts, miptex (embedded), lighting/vis/entity bytes, WADs, sky, chaptertitle, light styles on faces |
| chapters | map | worldspawn `chaptertitle` (empty titles.txt text starts no chapter), else the chapter of the map that first reaches it in a breadth-first changelevel walk from the first map; a root with no title takes `<MAP>TITLE` |
| level_links | trigger_changelevel | destination, landmark, use-only flag, destination shipped, landmark present at each end, back link |
| landmarks | info_landmark | |
| entities | entity | class, targetname, target, killtarget, spawnflags, origin, model, brush flag |
| entity_keys | key of an entity | every key and value except classname |
| edges | name reference | kinds: target, killtarget, mm_output (delay), triggertarget, maker_target, netname, master, changetarget, path_next, path_fire, patrol, script_actor, sentence_speaker/listener, beam_end; destination count and classes, resolved by targetname, classname (script actors), a monstermaker's netname, or the player |
| refs | resource an entity names | model, sprite, sound, sentence, sentence_group, decal, sequence, sound_index (numeric door/button selectors) |
| scripts | play/idle clip of a scripted or aiscripted sequence | actor resolved, actor model (model key or the SDK class model), clip index or `missing`/`no model`, length, events `id@frame` |
| models, model_seqs, model_events, model_bodyparts, model_controllers, model_attachments | studio model and parts | sequence activity name from the SDK activity enum |
| sound_files, sentences, sentence_words | wav in the install; sentences.txt line; word file | |
| map_textures, map_styles | (map, texture) and (map, light style) on faces | |
| sdk_classes | entity classname of the SDK | C++ class, chain, monster flag, `spawn_init` (MonsterInit: schedule AI; MonsterInitDead: corpse; other: own think), model, overrides |
| sdk_class_sounds, sdk_ae_cases, sdk_events, sdk_activities | from hl-catalogue's scan and #defines | |
| sdk_tasks | TASK_ name | `shared` or the C++ class whose custom enum declares it |
| sdk_schedules, sdk_schedule_tasks, sdk_schedule_conds, sdk_schedule_sounds | Schedule_t element `slName#k` | task list with arguments; interrupt conditions expanded to single bits |
| sdk_conditions | bits_COND_ name | bit or member bits |
| sdk_class_schedules | (monster class, schedule) | reachable: SCHED_ types its functions ask for (virtual dispatch, explicit base calls followed), closed over GetScheduleOfType redirects and TASK_SET_SCHEDULE/SET_FAIL_SCHEDULE arguments; `slX[k]` is element k, a bare `slX` element 0; code ahead of a switch applies to every type |
| sdk_task_handlers, sdk_class_conds_tested | | the StartTask/RunTask cases a class runs; condition bits its functions test |

## port_*.tsv (the port at a ref)

port_meta (sha, cook tree, cook revision, cook-source files changed between the cook
revision and the ref, ancestry), port_contract (entity-contract.txt, one row per item),
port_support (entity-support.txt), port_roster (model-roster.txt entries), port_sound_contract,
port_maps, port_literals and port_idents (string literals; identifiers and 4-digit numbers)
of the cook (`host/hl-bsp`, `hl-build`, `hl-content`, `shared/hl-format`) and the game
(`game/src`, `game/build.rs`), port_actor_types (`"monster_x" => N` in hl-bsp),
port_class_kinds (`"class" => LOGIC_X` arms), port_event_rules (anim_event RULES),
port_tasks (the declared table with its evidence identifier checked at the ref),
port_cook_* (entity-coverage, animation-parity, model-animation-coverage, model-residency,
model-clip-residency reports) and port_logic (every cooked logic record: kind, names,
multi_manager outputs, arg0/arg1 as names).

## inventory.db (deliverable B, coverage.sql)

`scope` (chapter, `uc` for the filtered chapter), `placements` (placed entities plus
monstermaker types), `class_cov` (state per class: dropped at cook, dropped (port claim),
used at cook only, spawned approximated, behaves, behaves with a test or run, unknown),
`key_cov` (per class+key or class+spawnflag: contract status, whether the cook names the
key; gap, gap candidate, honoured, cosmetic, retail-ignored, unreviewed), `level_cov`,
`edge_cov` (fire edge honoured by a cooked record, link not cooked, source not cooked,
dangling in the original), `seq_cov`, `event_cov`, `script_cov` (clip in the per-map clip
manifest), `sound_cov`, `sentence_cov`, `monster_ai`, `class_tasks`, `gaps`.

Declared, not derived: `port_tasks` (which SDK task types the port's hand-written monster
code or the schedule prototype covers; a person's reading of the code, each row naming an
identifier the tool checks exists). Not derivable from the port's artefacts and so
reported as unknown: which map sounds and sentences are on the discs (cooked audio has no
names; only literals the source names count), texture and light style coverage, and any
runtime behaviour.

## Limits

- Schedule reachability is lexical: a conditional return counts as reachable, and a
  schedule asked for only through a variable is missed.
- Class "state" is the port's own claim (cook report, entity-support), not a check.
- An edge counts as honoured when a cooked record carries the link; whether the runtime
  acts on it is not checked.
- The cook tree for a ref may predate it: port_meta says how many cook-source files differ.
