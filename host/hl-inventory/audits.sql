-- Counts the hand audits of the Unforeseen Consequences lane quoted, recomputed from the
-- tables (sqlite3 inventory.db < audits.sql). Each row: id, what, value. Only facts about
-- the original data or the port's tables; runtime behaviour is not derivable here.
.mode tabs
.headers off
select 'A1', 'env_explosion per filtered-chapter map', group_concat(map || ' ' || n, ', ')
  from (select e.map, count(*) n from entities e join scope s using (map) where s.uc and class = 'env_explosion' group by e.map);
select 'A2', 'env_sprite + env_glow per filtered-chapter map', group_concat(map || ' ' || n, ', ')
  from (select e.map, count(*) n from entities e join scope s using (map) where s.uc and class in ('env_sprite', 'env_glow') group by e.map);
select 'A3', 'health and HEV chargers per filtered-chapter map', group_concat(map || ' ' || n, ', ')
  from (select e.map, count(*) n from entities e join scope s using (map) where s.uc and class in ('func_healthcharger', 'func_recharge') group by e.map);
select 'A4', 'func_breakable in the chapter / with explosion 1', count(*) || ' / ' ||
  sum(exists(select 1 from entity_keys k where k.map = e.map and k.ent = e.ent and k.key = 'explosion' and k.value = '1'))
  from entities e join scope s using (map) where s.uc and class = 'func_breakable';
select 'A5', 'scripted_sentence in the chapter / with a listener', count(*) || ' / ' ||
  sum(exists(select 1 from entity_keys k where k.map = e.map and k.ent = e.ent and k.key = 'listener' and k.value <> ''))
  from entities e join scope s using (map) where s.uc and class = 'scripted_sentence';
select 'A6', 'monster_scientist_dead / monster_barney_dead in the chapter', sum(class = 'monster_scientist_dead') || ' / ' || sum(class = 'monster_barney_dead')
  from entities e join scope s using (map) where s.uc;
select 'A7', 'live monsters with spawnflag 1 (WAIT_TILL_SEEN) in the chapter', count(*) || ': ' || group_concat(map || ' ' || class, ', ')
  from entities e join scope s using (map) where s.uc and class like 'monster\_%' escape '\' and class not like '%\_dead' escape '\' and (cast(spawnflags as int) & 1);
select 'A8', 'scripted/aiscripted sequences in the chapter without flag 64', count(*)
  from entities e join scope s using (map) where s.uc and class in ('scripted_sequence', 'aiscripted_sequence') and not (cast(spawnflags as int) & 64);
select 'A9', 'monster_headcrab with spawnflag 16 (prisoner): whole game / chapter', count(*) || ' / ' || sum(s.uc)
  from entities e join scope s using (map) where class = 'monster_headcrab' and (cast(spawnflags as int) & 16);
select 'A10', 'ambient_generic with pitch other than 100 in the chapter', count(*)
  from entity_keys k join scope s using (map) where s.uc and k.class = 'ambient_generic' and k.key = 'pitch' and k.value not in ('100', '0', '');
select 'A11', 'scripted_sequence + aiscripted_sequence, whole game', count(*) from entities where class in ('scripted_sequence', 'aiscripted_sequence');
select 'A12', 'script entities whose actor is absent from the map (no-op in retail too)', count(distinct map || ':' || ent) from scripts where actor_count = '0';
select 'A13', 'play clips carrying event 1000 (dead) / 1001 (no interrupt) / 1004 or 1008 (sound): whole game',
  sum(events like '%1000@%') || ' / ' || sum(events like '%1001@%') || ' / ' || sum(events like '%1004@%' or events like '%1008@%') from scripts where field = 'play';
select 'A14', 'the same, filtered chapter',
  sum(events like '%1000@%') || ' / ' || sum(events like '%1001@%') || ' / ' || sum(events like '%1004@%' or events like '%1008@%')
  from scripts x join scope s using (map) where s.uc and field = 'play';
select 'A15', 'play clip names the actor model lacks (retail)', group_concat(map || ' ' || targetname || ' ' || sequence, ', ') from scripts where seq_index = 'missing';
select 'A16', 'placed monsters and makers per type (whole game, top 12)', group_concat(class || ' ' || n, ', ')
  from (select class, count(*) n from placements where class like 'monster\_%' escape '\' group by class order by n desc limit 12);
select 'A17', 'changelevels whose landmark is missing at the destination (retail)', group_concat(from_map || '>' || to_map || ' ' || landmark, ', ')
  from level_cov where not landmark_in_to;
