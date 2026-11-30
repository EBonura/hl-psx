-- Headline numbers (sqlite3 inventory.db < summary.sql). Each row: query id, label,
-- whole game, filtered chapter (settings.chapter), covered in that chapter by the
-- "today" ref, how "covered" is defined. The query text of each id is its SELECT.
.mode tabs
.headers off
select 'query', 'label', 'whole_game', 'chapter', 'chapter_covered', 'covered_means';
select 'Q1', 'maps', count(*), sum(uc), sum(uc and exists(select 1 from port_maps p where p.ref = (select ref from today) and p.map = scope.map)), 'in the port map list' from scope;
select 'Q2', 'level links (trigger_changelevel)', count(*), sum(from_uc), sum(from_uc and cooked_today), 'cooked changelevel record, same destination and landmark' from level_cov;
select 'Q3', 'level links with the landmark at both ends', sum(landmark_in_from and landmark_in_to), sum(from_uc and landmark_in_from and landmark_in_to), '', '' from level_cov;
select 'Q4', 'entities', count(*), sum(s.uc), sum(s.uc and c.state not like 'dropped%'), 'class not dropped (port cook claim)'
  from entities e join scope s on s.map = e.map join class_cov c on c.class = e.class;
select 'Q5', 'entity classes', count(*), sum(uc_placements > 0), sum(uc_placements > 0 and state not like 'dropped%'), 'class not dropped' from class_cov
  where class in (select class from entities);
select 'Q6', 'class+key and class+spawnflag pairs set by maps', count(*), sum(uc_uses > 0), sum(uc_uses > 0 and state = 'honoured'), 'contract yes or partial' from key_cov;
select 'Q7', 'class+key/flag pairs that are gaps or gap candidates', sum(state like 'gap%'), sum(uc_uses > 0 and state like 'gap%'), '', '' from key_cov;
select 'Q8', 'trigger-graph edges (all kinds)', count(*), sum(uc), '', '' from edge_cov;
select 'Q9', 'fire edges with a destination', sum(state not in ('dangling in the original', 'not a fire edge (not checked)')),
  sum(uc and state not in ('dangling in the original', 'not a fire edge (not checked)')),
  sum(uc and state like 'honoured%'), 'cooked logic record carries the link' from edge_cov;
select 'Q10', 'edges whose destination name matches nothing in the map', sum(state = 'dangling in the original'), sum(uc and state = 'dangling in the original'), '', '' from edge_cov;
select 'Q11', 'studio models placed (entity model key or class default model)', count(distinct model), count(distinct case when s.uc then model end),
  count(distinct case when s.uc and exists(select 1 from seq_cov q where q.model = u.model and q.cook_today = 'exact') then model end),
  'at least one sequence cooked' from model_use u join scope s on s.map = u.map;
select 'Q12', 'sequences of placed models', sum(model_placed), sum(model_in_uc), sum(model_in_uc and cook_today = 'exact'), 'cooked into the shared roster (animation-parity exact)' from seq_cov;
select 'Q13', 'scripted_sequence + aiscripted_sequence entities', count(*), sum(s.uc),
  sum(s.uc and exists(select 1 from script_cov x where x.map = e.map and x.ent = e.ent and x.field = 'play' and x.map_clip_today)), 'play clip in the map clip manifest'
  from entities e join scope s on s.map = e.map where e.class in ('scripted_sequence', 'aiscripted_sequence');
select 'Q14', 'studio event ids used by placed models', count(*) filter (where uses_placed_models > 0), '', count(*) filter (where uses_placed_models > 0 and (port_names_id = 1 or uses_in_cooked_clips > 0)),
  'id >= 1000 named in port source, or kept in a cooked clip (whole game)' from event_cov;
select 'Q15', 'sound files needed (map keys + SDK class sounds of placed classes)', count(*), sum(uc), sum(uc and port_names), 'path named in port source (others unknown)' from sound_cov;
select 'Q16', 'sound files needed that the install lacks', sum(not in_install), sum(uc and not in_install), '', '' from sound_cov;
select 'Q17', 'sentences and sentence groups needed', count(*), sum(uc), sum(uc and (port_names or contract_voice)), 'named in port source or sound contract (others unknown)' from sentence_cov;
select 'Q18', 'textures on map faces (distinct names)', count(distinct texture), count(distinct case when s.uc then texture end), 'unknown', '' from map_textures t join scope s on s.map = t.map;
select 'Q19', 'light styles on faces (map, style pairs)', count(*), sum(s.uc), 'unknown', '' from map_styles t join scope s on s.map = t.map;
select 'Q20', 'SDK schedules', (select count(*) from sdk_schedules), '', '', '';
select 'Q21', 'SDK task types (all; used by a schedule)', (select count(*) from sdk_tasks), (select count(distinct task) from sdk_schedule_tasks), '', '';
select 'Q22', 'schedule-driven monster classes placed (Spawn calls MonsterInit)', count(*) filter (where placements > 0), count(*) filter (where uc_placements > 0),
  count(*) filter (where uc_placements > 0 and tasks_yes = task_types), 'every task type of its schedules implemented' from monster_ai where spawn_init = 'MonsterInit';
select 'Q23', 'placements of schedule-driven classes', sum(placements), sum(uc_placements), sum(case when tasks_yes = task_types then uc_placements else 0 end), 'as Q22' from monster_ai where spawn_init = 'MonsterInit';
select 'Q24', 'schedules reachable by placed schedule-driven classes', count(distinct cs.schedule),
  count(distinct case when m.uc_placements > 0 then cs.schedule end), '', '' from sdk_class_schedules cs join monster_ai m on m.class = cs.classname
  where m.spawn_init = 'MonsterInit' and m.placements > 0;
select 'Q25', 'task types those schedules use', count(distinct ct.task), count(distinct case when m.uc_placements > 0 then ct.task end),
  count(distinct case when m.uc_placements > 0 and p.status = 'yes' then ct.task end) || ' yes, ' ||
  count(distinct case when m.uc_placements > 0 and p.status = 'partial' then ct.task end) || ' partial', 'declared port_tasks table'
  from class_tasks ct join monster_ai m on m.class = ct.class left join port_tasks p on p.task = ct.task and p.ref = (select ref from today)
  where m.spawn_init = 'MonsterInit' and m.placements > 0;
select 'Q26', 'condition bits in those schedules'' interrupt masks', count(distinct sc.cond),
  count(distinct case when m.uc_placements > 0 then sc.cond end), '', '' from sdk_schedule_conds sc join sdk_class_schedules cs on cs.schedule = sc.schedule
  join monster_ai m on m.class = cs.classname where m.spawn_init = 'MonsterInit' and m.placements > 0;
select 'Q27', 'monster placements whose class runs its own think (special-case code, no schedules)', sum(placements), sum(uc_placements), '', ''
  from monster_ai where spawn_init = 'other' and placements > 0;
