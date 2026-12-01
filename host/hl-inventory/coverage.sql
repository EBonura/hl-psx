-- Coverage join of the original-game inventory against the port (sqlite3).
-- Run by build-db.sh after the TSVs are imported. Every table here is derived from
-- those TSVs; the one declared input is port_tasks (research/port-tasks.tsv, a hand
-- table whose evidence identifiers port.rs checks against the ref).
-- Imported columns are text: numbers are cast where compared.

create index if not exists ent_map on entities(map, ent);
create index if not exists ek_class on entity_keys(class, key);
create index if not exists lit_idx on port_literals(ref, tree, literal);
create index if not exists id_idx on port_idents(ref, tree, ident);
create index if not exists logic_idx on port_logic(ref, map, targetname);
create index if not exists cov_idx on port_cook_entity_coverage(ref, classname, map);

create view today as select value as ref from settings where key = 'today';
create view landed as select value as ref from settings where key = 'landed';

-- ---------------------------------------------------------------- scope
-- chapter from raw/chapters (worldspawn chaptertitle, carried along the changelevel
-- walk); `uc` = the filtered chapter (settings.chapter, C1A1TITLE = Unforeseen
-- Consequences).
create table scope as
select c.map, c.chapter_key, c.chapter, (c.chapter_key = (select value from settings where key = 'chapter')) as uc,
       cast(m.list_index as int) as list_index
from chapters c join maps m on m.map = c.map;

-- ---------------------------------------------------------------- monster placements
-- A placement is a placed entity, or a monstermaker naming the class (its
-- monstercount children are not counted as placements; made_max says how many).
create table placements as
select e.map, e.ent, e.class, 'placed' as how, 1 as made_max from entities e
union all
select k.map, k.ent, lower(k.value), 'maker',
       coalesce((select cast(c.value as int) from entity_keys c where c.map = k.map and c.ent = k.ent and c.key = 'monstercount'), 1)
from entity_keys k where k.class = 'monstermaker' and k.key = 'monstertype';

-- ---------------------------------------------------------------- B1 entity classes
create table class_cov as
with pl as (
  select p.class, count(*) as placements, count(distinct p.map) as maps,
         sum(s.uc) as uc_placements, count(distinct case when s.uc then p.map end) as uc_maps
  from placements p join scope s on s.map = p.map group by p.class),
st as (
  select pl.*,
    (select status from port_contract where ref = (select ref from today) and class = pl.class and item = '@class') as contract,
    (select evidence from port_contract where ref = (select ref from today) and item = '*' and status = 'scope'
       and pl.class like replace(class, '*', '%')) as contract_scope,
    (select status from port_support where ref = (select ref from today) and class = pl.class) as support,
    (select status from port_support where ref = (select ref from landed) and class = pl.class) as support_landed,
    (select group_concat(distinct status) from port_cook_entity_coverage where ref = (select ref from today) and lower(classname) = pl.class) as cook_status,
    (select group_concat(distinct c.status) from port_cook_entity_coverage c join scope s on s.map = c.map
       where c.ref = (select ref from today) and lower(c.classname) = pl.class and s.uc) as cook_status_uc,
    (select group_concat(distinct status) from port_cook_entity_coverage where ref = (select ref from landed) and lower(classname) = pl.class) as cook_status_landed,
    (select group_concat(distinct kind_name) from port_class_kinds where ref = (select ref from today) and class = pl.class) as logic_kind,
    (select group_concat(distinct type) from port_actor_types where ref = (select ref from today) and class = pl.class) as actor_type,
    exists(select 1 from port_literals where ref = (select ref from today) and tree = 'cook' and literal = pl.class) as cook_names,
    exists(select 1 from port_literals where ref = (select ref from today) and tree = 'game' and literal = pl.class) as game_names,
    exists(select 1 from port_contract where ref = (select ref from today) and class = pl.class and tested not in ('-', '')) as tested,
    (select spawn_init from sdk_classes where classname = pl.class) as sdk_spawn
  from pl)
select st.*,
  case
    when coalesce(cook_status, support) is null and not cook_names then 'dropped at cook (not named)'
    when coalesce(cook_status, support) like '%missing_gameplay%' then 'dropped (gameplay missing, port claim)'
    when coalesce(cook_status, support) like '%missing_visual%' then 'dropped (visual only, port claim)'
    when coalesce(cook_status, support) = 'intentional' then 'not used on purpose (port claim)'
    when coalesce(cook_status, support) = 'cook_only' then 'used at cook only (no runtime object)'
    when coalesce(cook_status, support) like '%approximated%' then 'spawned, approximated (port claim)'
    when coalesce(cook_status, support) = 'runtime' and tested then 'behaves, has a test or run'
    when coalesce(cook_status, support) = 'runtime' then 'behaves (port claim)'
    when cook_names then 'named by the cook, status unknown'
    else 'unknown'
  end as state
from st;

-- ---------------------------------------------------------------- B2 keys and spawnflags
-- The keys and spawnflag bits each class's placements set, against the entity contract
-- (exact row, else the class family's `*` scope row, else a `*` shared-key row).
create table common_keys(key text);
insert into common_keys values ('classname'),('origin'),('angles'),('angle'),('model'),('targetname'),('target'),
  ('spawnflags'),('wad'),('mapversion'),('message'),('_light'),('_fade'),('_falloff'),('_cone'),('_cone2'),
  ('_diffuse_light'),('_minlight'),('_sky'),('zhlt_lightflags'),('light_origin');
create table bits(b int);
with recursive r(b) as (select 0 union all select b + 1 from r where b < 30) insert into bits select b from r;

create table item_uses as
select k.class, case when k.class = 'multi_manager' and k.key not in ('targetname','origin','angles','spawnflags','classname','wait')
                     then '<output>' else k.key end as item,
       k.map, count(*) as n
from entity_keys k where k.key not in (select key from common_keys) group by 1, 2, 3
union all
select e.class, 'flag:' || (1 << b.b), e.map, count(*)
from entities e join bits b on (cast(e.spawnflags as int) >> b.b) & 1 = 1 group by 1, 2, 3;

create table key_cov as
with u as (select i.class, i.item, sum(i.n) as uses, count(distinct i.map) as maps,
                  sum(case when s.uc then i.n else 0 end) as uc_uses
           from item_uses i join scope s on s.map = i.map group by 1, 2),
c as (select u.*,
        (select status from port_contract where ref = (select ref from today) and class = u.class and item = u.item) as exact,
        (select status from port_contract where ref = (select ref from today) and class = '*' and item = u.item) as shared,
        (select evidence from port_contract where ref = (select ref from today) and item = '*' and status = 'scope'
           and u.class like replace(class, '*', '%')) as scope_owner,
        (select status from port_contract where ref = (select ref from landed) and class = u.class and item = u.item) as exact_landed,
        case when u.item like 'flag:%' then null
             else exists(select 1 from port_literals where ref = (select ref from today) and tree = 'cook' and literal = u.item) end as cook_names_key
      from u)
select c.*, coalesce(exact, shared, case when scope_owner is not null then 'scope:' || scope_owner end, 'no contract row') as status,
  case
    when coalesce(exact, shared) in ('yes', 'partial') then 'honoured'
    when coalesce(exact, shared) = 'no' then 'gap'
    when coalesce(exact, shared) = 'cosmetic' then 'ignored, cosmetic'
    when coalesce(exact, shared) = 'na' then 'ignored by retail too'
    when coalesce(exact, shared) = 'unreviewed' then 'unreviewed'
    -- light entities are lightmap-compiler input baked into the BSP: not a runtime gap
    when scope_owner is not null and scope_owner <> 'lighting' and cook_names_key = 0 then 'gap candidate (family scoped away, cook never names the key)'
    when scope_owner is not null then 'family scoped away (' || scope_owner || ')'
    when cook_names_key = 0 then 'gap candidate (no row, cook never names the key)'
    else 'unknown (no contract row)'
  end as state
from c;

-- ---------------------------------------------------------------- B3 level graph
create table level_cov as
select l.*, s.uc as from_uc,
  exists(select 1 from port_maps where ref = (select ref from today) and map = l.to_map) as port_ships_to,
  exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = l.from_map and p.kind_name = 'TRIGGER_CHANGELEVEL'
         and lower(p.arg0_name) = l.to_map and p.arg1_name = l.landmark) as cooked_today,
  exists(select 1 from port_logic p where p.ref = (select ref from landed) and p.map = l.from_map and p.kind_name = 'TRIGGER_CHANGELEVEL'
         and lower(p.arg0_name) = l.to_map and p.arg1_name = l.landmark) as cooked_landed
from level_links l join scope s on s.map = l.from_map;

-- ---------------------------------------------------------------- B4 trigger graph
-- A fire edge is honoured at cook when the source's cooked logic record (same
-- targetname, or any record when the source has no name) targets, killtargets or
-- (multi_manager) outputs the destination name; for monster TriggerTarget, path_corner
-- message, door netname and maker target, any cooked record naming the destination. Non-fire kinds (paths, patrols,
-- script actors, beams, masters, sentence speakers) are not logic links: not checked.
create table edge_cov as
select e.*, s.uc,
  case
    when e.resolved_by like 'player%' then 'names the player (not checked)'
    when cast(e.dst_count as int) = 0 then 'dangling in the original'
    when e.kind not in ('target','killtarget','mm_output','triggertarget','maker_target','netname','path_fire','changetarget') then 'not a fire edge (not checked)'
    when exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = e.map
                  and (e.src_name = '' or p.targetname = e.src_name)
                  and (p.target = e.dst_name or p.killtarget = e.dst_name or (';' || p.outputs || ';') like ('%;' || e.dst_name || ';%')))
      then 'honoured (cooked link)'
    -- monster TriggerTarget (MONSTER_TRIGGER record), path_corner message, door
    -- netname and maker target are cooked into records not named after the source
    when e.kind in ('triggertarget', 'path_fire', 'netname', 'maker_target')
      and exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = e.map
                 and (p.target = e.dst_name or p.killtarget = e.dst_name or p.arg0_name = e.dst_name or p.arg1_name = e.dst_name))
      then 'honoured (a cooked record targets the destination)'
    -- A func_door's netname is its close-only output: the cook stores it as the door
    -- record's aux close target (hl-bsp collect_logic_entities_with_lightstyles, LOGIC_FUNC_DOOR
    -- close_target), which port_logic does not list. A cooked FUNC_DOOR of that name carries it.
    when e.kind = 'netname' and e.src_class in ('func_door', 'func_door_rotating')
      and exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = e.map
                 and p.kind_name = 'FUNC_DOOR' and p.targetname = e.src_name)
      then 'honoured (door close target, cooked as the record aux)'
    when e.src_name <> '' and not exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = e.map and p.targetname = e.src_name)
      then 'source has no cooked logic record'
    else 'link not cooked'
  end as state
from edges e join scope s on s.map = e.map;

-- ---------------------------------------------------------------- B5 models, sequences, events
create table model_use as
select distinct coalesce(nullif(lower(replace(e.model, '\', '/')), ''), lower(c.model)) as model, e.class, e.map
from entities e left join sdk_classes c on c.classname = e.class
where coalesce(nullif(lower(e.model), ''), lower(c.model)) like '%.mdl';

create table seq_cov as
select q.*, replace(replace(q.model, 'models/', ''), '.mdl', '') as base,
  (select status from port_cook_anim_parity a where a.ref = (select ref from today)
     and a.model = replace(replace(q.model, 'models/', ''), '.mdl', '') and a.source_sequence = q.seq) as cook_today,
  (select status from port_cook_anim_parity a where a.ref = (select ref from landed)
     and a.model = replace(replace(q.model, 'models/', ''), '.mdl', '') and a.source_sequence = q.seq) as cook_landed,
  exists(select 1 from model_use u where u.model = q.model) as model_placed,
  exists(select 1 from model_use u join scope s on s.map = u.map where u.model = q.model and s.uc) as model_in_uc,
  exists(select 1 from scripts x where x.actor_model = q.model and lower(x.sequence) = lower(q.label)) as named_by_script
from model_seqs q;

create table event_cov as
with ev as (select v.*, cast(v.event as int) as id from model_events v)
select ev.id as event, count(*) as uses, count(distinct ev.model) as models,
  sum(exists(select 1 from model_use u where u.model = ev.model)) as uses_placed_models,
  (select group_concat(name) from sdk_events where cast(event as int) = ev.id and ev.id >= 1000) as sdk_name,
  sum(exists(select 1 from port_cook_anim_parity a where a.ref = (select ref from today)
      and a.model = replace(replace(ev.model, 'models/', ''), '.mdl', '') and a.source_sequence = ev.seq and a.status <> 'omitted')) as uses_in_cooked_clips,
  -- ids >= 1000 are engine-wide (script, shared, client events): named anywhere in the
  -- port's game or cook source; ids below are per-class and need a kept clip
  case when ev.id >= 1000 then exists(select 1 from port_idents where ref = (select ref from today) and ident = cast(ev.id as text))
       else null end as port_names_id
from ev group by ev.id;

-- ---------------------------------------------------------------- B6 scripted sequences
create table script_cov as
select x.*, s.uc,
  (select cook_today from seq_cov q where q.model = x.actor_model and q.seq = x.seq_index) as cook_today,
  exists(select 1 from port_logic p where p.ref = (select ref from today) and p.map = x.map and p.kind_name = 'SCRIPTED' and p.targetname = x.targetname and x.targetname <> '') as record_today,
  -- the per-map clip manifest (model-clip-residency.csv): the actor type's cooked
  -- script clips on that map; types come from the roster entry of the actor's model
  exists(select 1 from port_cook_clip_residency r join port_roster ro on ro.ref = r.ref and ro.type = r.type and ro.entry = '0'
           where r.ref = (select ref from today) and r.map = x.map
             and 'models/' || ro.model || '.mdl' = x.actor_model
             and ('+' || lower(r.script_clips) || '+') like ('%+' || lower(x.sequence) || '+%')) as map_clip_today
from scripts x join scope s on s.map = x.map;

-- ---------------------------------------------------------------- B7 sounds and sentences
create table sound_need as
select r.map, r.class, r.key as via, r.value as sound from refs r where r.kind = 'sound'
union all
select p.map, p.class, 'sdk:' || c.state, c.sound from placements p join sdk_classes k on k.classname = p.class
  join sdk_class_sounds c on c.cpp_class = k.cpp_class where c.sound not like '!%';
create table sound_cov as
select n.sound, count(*) as needs, count(distinct n.map) as maps, max(s.uc) as uc,
  exists(select 1 from sound_files f where f.path = n.sound) as in_install,
  exists(select 1 from port_literals l where l.ref = (select ref from today) and l.literal in (n.sound, replace(n.sound, '.wav', ''))) as port_names
from sound_need n join scope s on s.map = n.map group by n.sound;

create table sentence_need as
select r.map, r.class, r.key as via, ltrim(upper(r.value), '!') as name from refs r where r.kind in ('sentence', 'sentence_group')
union all
select p.map, p.class, 'sdk:' || c.state, ltrim(upper(c.sound), '!') from placements p join sdk_classes k on k.classname = p.class
  join sdk_class_sounds c on c.cpp_class = k.cpp_class where c.sound like '!%';
create table sentence_cov as
select n.name, count(*) as needs, count(distinct n.map) as maps, max(s.uc) as uc,
  exists(select 1 from sentences t where upper(t.sentence) = n.name or upper(t.grp) = n.name) as in_sentences_txt,
  exists(select 1 from port_literals l where l.ref = (select ref from today) and l.literal in (lower(n.name), '!' || lower(n.name))) as port_names,
  exists(select 1 from port_sound_contract c where c.ref = (select ref from today) and upper(c.port) like '%VOICE:' || n.name || '%') as contract_voice
from sentence_need n join scope s on s.map = n.map group by n.name;

-- ---------------------------------------------------------------- C monster schedules
-- Schedule-driven classes: SDK Spawn calls MonsterInit. Tasks per class from its
-- reachable schedules; port status per task from the declared port_tasks table.
create table class_tasks as
select distinct cs.classname as class, t.task
from sdk_class_schedules cs join sdk_schedule_tasks t on t.schedule = cs.schedule;
create table monster_ai as
with pl as (select p.class, count(*) as placements, sum(s.uc) as uc_placements, count(distinct p.map) as maps
            from placements p join scope s on s.map = p.map group by p.class)
select c.classname as class, c.cpp_class, c.spawn_init, coalesce(pl.placements, 0) as placements,
  coalesce(pl.uc_placements, 0) as uc_placements, coalesce(pl.maps, 0) as maps,
  (select count(*) from sdk_class_schedules where classname = c.classname) as schedules,
  (select count(*) from class_tasks where class = c.classname) as task_types,
  (select count(*) from class_tasks ct join port_tasks p on p.task = ct.task and p.ref = (select ref from today)
     where ct.class = c.classname and p.status = 'yes') as tasks_yes,
  (select count(*) from class_tasks ct join port_tasks p on p.task = ct.task and p.ref = (select ref from today)
     where ct.class = c.classname and p.status in ('yes', 'partial')) as tasks_yes_or_partial,
  (select count(*) from sdk_class_conds_tested where classname = c.classname) as conds_tested,
  (select group_concat(distinct type) from port_actor_types where ref = (select ref from today) and class = c.classname) as port_actor_type
from sdk_classes c left join pl on pl.class = c.classname
where c.is_monster = '1' and c.classname like 'monster\_%' escape '\' and c.classname <> 'monstermaker';

-- ---------------------------------------------------------------- D ranked gaps
-- One row per gap of any kind with the placements and maps it touches, whole game and
-- filtered chapter. Kinds: class (state not "behaves" or "used at cook only"), key
-- (contract `no` or a gap candidate), task (task type not `yes` in port_tasks, weighted by
-- the placements of schedule-driven classes whose schedules use it), sequences (omitted
-- sequences of a placed model), edge (fire edge whose link is not cooked).
create table gaps as
select 'class' as kind, class as item, state as detail, placements, maps, uc_placements, uc_maps from class_cov
  where state not like 'behaves%' and state not like 'used at cook%' and state not like 'not used on purpose%'
union all
select 'key', class || '|' || item, status || ': ' || state, uses, maps, uc_uses,
  (select count(distinct i.map) from item_uses i join scope s on s.map = i.map where s.uc and i.class = k.class and i.item = k.item)
  from key_cov k where state like 'gap%'
union all
select 'task', ct.task, coalesce(p.status, 'not in table') || ' (' || group_concat(distinct ct.class) || ')',
  sum(m.placements),
  (select count(distinct p.map) from placements p join class_tasks c2 on c2.class = p.class join monster_ai m2 on m2.class = p.class
     where c2.task = ct.task and m2.spawn_init = 'MonsterInit'),
  sum(m.uc_placements),
  (select count(distinct p.map) from placements p join scope s on s.map = p.map join class_tasks c2 on c2.class = p.class
     join monster_ai m2 on m2.class = p.class where s.uc and c2.task = ct.task and m2.spawn_init = 'MonsterInit')
  from class_tasks ct join monster_ai m on m.class = ct.class
  left join port_tasks p on p.task = ct.task and p.ref = (select ref from today)
  where m.spawn_init = 'MonsterInit' and m.placements > 0 and coalesce(p.status, '') <> 'yes' group by ct.task
union all
select 'sequences', base, count(*) || ' of ' || (select count(*) from seq_cov q2 where q2.model = q.model) || ' sequences omitted',
  (select count(*) from model_use u where u.model = q.model), (select count(distinct map) from model_use u where u.model = q.model),
  (select count(*) from model_use u join scope s on s.map = u.map where s.uc and u.model = q.model),
  (select count(distinct u.map) from model_use u join scope s on s.map = u.map where s.uc and u.model = q.model)
  from seq_cov q where model_placed and cook_today = 'omitted' group by q.model
union all
select 'edge', map || ' ' || src_class || ' ' || src_name || ' -> ' || dst_name, state, 1, 1, uc, uc from edge_cov
  where state in ('link not cooked', 'source has no cooked logic record');
