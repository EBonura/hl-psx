// SPDX-License-Identifier: GPL-2.0-or-later
/// Exercise the same swim routine used on the console. Set the map's flow
/// separately so the player's input stays identical. Run alone because the
/// game globals are single-threaded.
#[test]
#[ignore = "needs the c1a1c room and --test-threads=1"]
fn swim_currents_in_the_flooded_shaft() {
    use crate::phys::{self, Player, WaterJumpState};
    let map = crate::melee_trace_tests::load_room("data/rooms/room_30.psxc").unwrap();
    let start = [-1368, -3400, 448];
    let swim = |base: [i32; 3], vel: [i32; 3]| {
        phys::set_base_velocity(base.map(|v| v * 64));
        let mut player = Player::new(start);
        player.vel = vel;
        player.update_swim(map, &[], 3, &mut WaterJumpState::new(), 0, 0, false, 0, 0);
        phys::set_base_velocity([0; 3]);
        player
    };
    let idle = swim([0; 3], [0; 3]);
    assert_eq!(idle.pos, [-1368, -3401, 448]);
    // PM_WaterMove adds the current before drag, and PM_PlayerMove
    // subtracts it after clipping. A drifting swimmer must move exactly
    // as far as a player with the same speed in still water, but must
    // carry only the relative velocity to the next tick.
    for flow in [[-1, 0, 0], [0, -2, 0], [0, 0, -3], [3, -2, -3]] {
        let drift = swim(flow, [0; 3]);
        let free = swim([0; 3], flow);
        assert_ne!(drift.pos, idle.pos);
        assert_eq!(drift.pos, free.pos);
        let (x, z) = drift.planar_velocity_q6();
        assert_eq!(
            (x + flow[0] * 64, z + flow[2] * 64),
            free.planar_velocity_q6()
        );
        assert_eq!(
            drift.vertical_velocity_q6() + flow[1] * 64,
            free.vertical_velocity_q6()
        );
        let against = swim(flow, flow.map(|v| -v));
        assert_eq!(against.pos, idle.pos);
    }
    for flow in [[-29, 0, -13], [0, -96, 0], [0, 0, 160], [32, -96, -160]] {
        let tick = |current, impulse| {
            let mut player = Player::new(start);
            player.add_actor_impulse(impulse);
            phys::set_base_velocity(current);
            player.update_swim(map, &[], 3, &mut WaterJumpState::new(), 0, 0, false, 0, 0);
            phys::set_base_velocity([0; 3]);
            player
        };
        let drift = tick(flow, [0; 3]);
        let free = tick([0; 3], flow);
        assert_eq!(drift.pos, free.pos);
        let (x, z) = drift.planar_velocity_q6();
        assert_eq!((x + flow[0], z + flow[2]), free.planar_velocity_q6());
        assert_eq!(
            drift.vertical_velocity_q6() + flow[1],
            free.vertical_velocity_q6()
        );
        let against = tick(flow, flow.map(|v| -v));
        assert_eq!(against.pos, idle.pos);
        let (x, z) = against.planar_velocity_q6();
        assert_eq!((x, z), (-flow[0], -flow[2]));
    }
    // Horizontal pushes also act while falling outside the water.
    // At 10 u/s the old rounded field added a full unit every tick.
    for sign in [-1, 1] {
        let mut p = Player::new(start);
        phys::set_base_velocity([32 * sign, 0, 0]);
        for frame in 1..=4 {
            p.update(map, &[], 0, 0, false, 0, 0, 0, 0);
            if frame % 2 == 0 {
                assert_eq!(p.pos[0] - start[0], sign * (frame / 2));
            }
            assert_eq!(p.planar_velocity_q6(), (0, 0));
        }
        phys::set_base_velocity([0; 3]);
    }
}

#[test]
#[ignore = "needs the freshly cooked c1a1c room"]
fn cooked_flooded_shaft_has_fractional_push_fields() {
    use crate::{map, melee_trace_tests::load_room};
    let rooms = std::env::var("HLPSX_ROOMS").unwrap_or_else(|_| "data/rooms".into());
    let map = load_room(&format!("{rooms}/room_30.psxc")).unwrap();
    let mut fields = Vec::new();
    for i in 0..map.n_logic {
        let trigger = map.logic(i);
        if trigger.kind == map::LOGIC_TRIGGER_PUSH {
            let a = map.logic_aux(trigger.first_aux as usize);
            let b = map.logic_aux(trigger.first_aux as usize + 1);
            let v = [a.target, a.delay_ticks, b.target];
            assert!(matches!(b.delay_ticks, 0 | 6));
            fields.push(crate::trigger_rules::push_q6(
                v.map(|word| word as i16 as i32),
                b.delay_ticks,
            ));
        }
    }
    assert!(fields.contains(&[-64, 0, 0]));
    assert_eq!(fields.len(), 10);
    assert!(fields.contains(&[0, -96, 0]));
    assert!(fields.contains(&[-29, 0, -13]));
    assert!(fields.contains(&[0, 0, 32]));
    assert!(fields.contains(&[0, -32, 0]));
    assert!(!fields.contains(&[0; 3]));
}
