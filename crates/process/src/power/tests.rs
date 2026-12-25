use super::*;
use exa_model::{WORLD_HEIGHT, WORLD_LIMIT};

fn cable(id: u64, position: [i32; 3]) -> PowerNode {
    PowerNode {
        id,
        position,
        role: PowerRole::Cable,
    }
}

fn generator(id: u64, position: [i32; 3], available_mj: u64) -> PowerNode {
    PowerNode {
        id,
        position,
        role: PowerRole::Generator { available_mj },
    }
}

fn load(id: u64, position: [i32; 3]) -> PowerNode {
    PowerNode {
        id,
        position,
        role: PowerRole::Load,
    }
}

fn demand(load_id: u64, energy_mj: u64) -> Demand {
    Demand { load_id, energy_mj }
}

fn debit(grid_id: u64, generator_id: u64, energy_mj: u64) -> Debit {
    Debit {
        grid_id,
        generator_id,
        energy_mj,
    }
}

fn connected(grid_id: u64) -> Option<Connection> {
    Some(Connection::Connected { grid_id })
}

fn spend(budget: &mut PowerBudget, demands: &[Demand], expected: &[Debit]) {
    let plan = budget.plan(demands).unwrap();
    assert_eq!(plan.debits(), expected);
    plan.commit();
}

#[test]
fn ring_vertical_bend_and_branch_count_each_endpoint_once() {
    let nodes = [
        cable(12, [-3, 4, -3]),
        cable(13, [-2, 4, -3]),
        cable(14, [-1, 4, -3]),
        cable(15, [-3, 4, -2]),
        generator(1, [-2, 4, -2], 17),
        cable(16, [-1, 4, -2]),
        cable(17, [-3, 4, -1]),
        cable(18, [-2, 4, -1]),
        cable(19, [-1, 4, -1]),
        cable(20, [-2, 5, -3]),
        cable(11, [-2, 6, -3]),
        cable(21, [-2, 6, -2]),
        load(2, [-2, 5, -2]),
        load(3, [-4, 4, -2]),
    ];
    let mut budget = PowerBudget::new(&nodes).unwrap();
    for node in nodes {
        assert_eq!(budget.connection(node.id), connected(11));
    }
    assert_eq!(
        budget.plan(&[demand(2, 9), demand(3, 9)]).unwrap_err(),
        PowerError::InsufficientPower {
            grid_id: 11,
            required_mj: 18,
            available_mj: 17
        }
    );
    spend(
        &mut budget,
        &[demand(2, 8), demand(3, 9)],
        &[debit(11, 1, 17)],
    );
}

#[test]
fn direct_machine_contact_diagonals_and_gaps_do_not_conduct() {
    let mut budget = PowerBudget::new(&[
        cable(1, [0, 0, 0]),
        generator(2, [1, 0, 0], 100),
        load(3, [2, 0, 0]),
        load(4, [1, 1, 0]),
        load(5, [1, 1, 1]),
        cable(6, [0, 1, 1]),
        load(7, [0, 2, 1]),
        generator(8, [0, 3, 1], 100),
    ])
    .unwrap();
    assert_eq!(budget.connection(2), connected(1));
    for id in [3, 4, 8] {
        assert_eq!(budget.connection(id), Some(Connection::Disconnected));
    }
    assert_eq!(budget.connection(5), connected(6));
    assert_eq!(budget.connection(7), connected(6));
    assert_eq!(
        budget.plan(&[demand(3, 1)]).unwrap_err(),
        PowerError::Disconnected(3)
    );
    assert!(matches!(
        budget.plan(&[demand(7, 1)]),
        Err(PowerError::InsufficientPower {
            available_mj: 0,
            ..
        })
    ));
}

#[test]
fn rebuilding_after_cut_splits_network_and_removes_stale_supply() {
    let mut nodes = vec![
        generator(1, [0, 0, 0], 9),
        cable(4, [1, 0, 0]),
        cable(5, [3, 0, 0]),
        load(6, [4, 0, 0]),
        cable(2, [2, 0, 0]),
    ];
    let mut joined = PowerBudget::new(&nodes).unwrap();
    spend(&mut joined, &[demand(6, 9)], &[debit(2, 1, 9)]);
    nodes.pop();
    let mut split = PowerBudget::new(&nodes).unwrap();
    assert_eq!(split.connection(2), None);
    assert_eq!(split.connection(1), connected(4));
    assert_eq!(split.connection(6), connected(5));
    assert!(matches!(
        split.plan(&[demand(6, 1)]),
        Err(PowerError::InsufficientPower {
            grid_id: 5,
            available_mj: 0,
            ..
        })
    ));
}

#[test]
fn ambiguous_generator_and_load_neither_bridge_nor_disable_other_users() {
    let mut budget = PowerBudget::new(&[
        cable(10, [-1, 0, 0]),
        cable(11, [-1, 1, 0]),
        cable(20, [1, 0, 0]),
        cable(21, [1, 1, 0]),
        generator(1, [0, 0, 0], u64::MAX),
        load(2, [0, 1, 0]),
        generator(3, [-2, 0, 0], 10),
        load(4, [-2, 1, 0]),
        generator(5, [2, 0, 0], 1),
        load(6, [2, 1, 0]),
    ])
    .unwrap();
    for id in [1, 2] {
        assert_eq!(budget.connection(id), Some(Connection::Ambiguous));
    }
    assert_eq!(
        budget.plan(&[demand(4, 1), demand(2, 1)]).unwrap_err(),
        PowerError::Ambiguous(2)
    );
    assert!(matches!(
        budget.plan(&[demand(6, 2)]),
        Err(PowerError::InsufficientPower {
            grid_id: 20,
            available_mj: 1,
            ..
        })
    ));
    spend(
        &mut budget,
        &[demand(6, 1), demand(4, 10)],
        &[debit(10, 3, 10), debit(20, 5, 1)],
    );
}

#[test]
fn order_independent_multi_load_draws_continue_from_partial_generator() {
    let mut nodes = [
        generator(8, [1, 0, 0], 7),
        load(2, [-1, 0, 0]),
        cable(9, [0, 0, 0]),
        generator(3, [0, 1, 0], 4),
        generator(1, [0, 0, -1], 0),
        load(6, [0, 0, 1]),
    ];
    let mut demands = [demand(6, 2), demand(2, 5)];
    for _ in 0..nodes.len() {
        let mut budget = PowerBudget::new(&nodes).unwrap();
        spend(&mut budget, &demands, &[debit(9, 3, 4), debit(9, 8, 3)]);
        spend(&mut budget, &[demand(6, 4)], &[debit(9, 8, 4)]);
        assert!(matches!(
            budget.plan(&[demand(2, 1)]),
            Err(PowerError::InsufficientPower {
                available_mj: 0,
                ..
            })
        ));
        nodes.rotate_left(1);
        demands.reverse();
    }
}

fn two_grids(first: u64, second: u64) -> PowerBudget {
    PowerBudget::new(&[
        generator(9, [0, 1, 0], first),
        cable(1, [0, 1, 1]),
        load(2, [0, 1, 2]),
        generator(3, [0, 4, 0], second),
        cable(4, [0, 4, 1]),
        load(5, [0, 4, 2]),
    ])
    .unwrap()
}

#[test]
fn later_grid_shortfall_and_discard_leave_all_balances_intact() {
    let mut budget = two_grids(30, 9);
    assert_eq!(
        budget.plan(&[demand(2, 10), demand(5, 10)]).unwrap_err(),
        PowerError::InsufficientPower {
            grid_id: 4,
            required_mj: 10,
            available_mj: 9
        }
    );
    let all = [demand(2, 30), demand(5, 9)];
    let expected = [debit(4, 3, 9), debit(1, 9, 30)];
    let candidate = budget.plan(&all).unwrap();
    assert_eq!(candidate.debits(), expected);
    drop(candidate);
    spend(&mut budget, &all, &expected);
    for id in [2, 5] {
        assert!(matches!(
            budget.plan(&[demand(id, 1)]),
            Err(PowerError::InsufficientPower {
                available_mj: 0,
                ..
            })
        ));
    }
}

#[test]
fn no_idle_draw_exact_maximum_and_checked_totals() {
    let mut budget = two_grids(u64::MAX, 1);
    spend(&mut budget, &[demand(2, 0), demand(5, 0)], &[]);
    assert_eq!(
        budget
            .plan(&[demand(2, u64::MAX), demand(5, 1)])
            .unwrap_err(),
        PowerError::EnergyOverflow
    );
    spend(
        &mut budget,
        &[demand(2, u64::MAX)],
        &[debit(1, 9, u64::MAX)],
    );
    spend(&mut budget, &[demand(5, 1)], &[debit(4, 3, 1)]);

    let mut nodes = [
        cable(1, [0, 0, 0]),
        generator(2, [1, 0, 0], u64::MAX),
        load(3, [-1, 0, 0]),
        load(4, [0, 1, 0]),
    ];
    let mut budget = PowerBudget::new(&nodes).unwrap();
    assert_eq!(
        budget
            .plan(&[demand(3, u64::MAX), demand(4, 1)])
            .unwrap_err(),
        PowerError::EnergyOverflow
    );
    spend(
        &mut budget,
        &[demand(3, u64::MAX)],
        &[debit(1, 2, u64::MAX)],
    );
    nodes[3] = generator(4, [0, 1, 0], 1);
    assert_eq!(
        PowerBudget::new(&nodes).unwrap_err(),
        PowerError::EnergyOverflow
    );
}

#[test]
fn malformed_demands_cannot_consume_power() {
    let mut budget = two_grids(4, 0);
    assert_eq!(budget.plan(&[]).unwrap_err(), PowerError::EmptyRequest);
    assert_eq!(
        budget
            .plan(&vec![demand(2, 1); MAX_EQUIPMENT + 1])
            .unwrap_err(),
        PowerError::TooManyDemands
    );
    for (id, error) in [
        (0, PowerError::InvalidId(0)),
        (u64::MAX, PowerError::InvalidId(u64::MAX)),
        (2, PowerError::DuplicateId(2)),
        (1, PowerError::NotLoad(1)),
        (9, PowerError::NotLoad(9)),
        (7, PowerError::UnknownId(7)),
    ] {
        assert_eq!(
            budget.plan(&[demand(2, 4), demand(id, 0)]).unwrap_err(),
            error
        );
    }
    spend(&mut budget, &[demand(2, 4)], &[debit(1, 9, 4)]);
}

#[test]
fn reject_invalid_facts_before_neighbor_arithmetic() {
    assert!(PowerBudget::new(&[]).is_ok());
    let origin = [0; 3];
    for id in [0, i64::MAX as u64 + 1, u64::MAX] {
        assert_eq!(
            PowerBudget::new(&[load(id, origin)]).unwrap_err(),
            PowerError::InvalidId(id)
        );
    }
    assert_eq!(
        PowerBudget::new(&[cable(1, origin), load(1, [1, 0, 0])]).unwrap_err(),
        PowerError::DuplicateId(1)
    );
    assert_eq!(
        PowerBudget::new(&[generator(1, origin, 0), load(2, origin)]).unwrap_err(),
        PowerError::DuplicatePosition(origin)
    );
    for p in [
        [i32::MIN, 0, 0],
        [WORLD_LIMIT, 0, 0],
        [0, -1, 0],
        [0, WORLD_HEIGHT, 0],
        [0, 0, -WORLD_LIMIT - 1],
        [0, 0, i32::MAX],
    ] {
        assert_eq!(
            PowerBudget::new(&[cable(1, p)]).unwrap_err(),
            PowerError::InvalidPosition(p)
        );
    }
    PowerBudget::new(&[
        cable(i64::MAX as u64, [-WORLD_LIMIT, 0, -WORLD_LIMIT]),
        load(1, [WORLD_LIMIT - 1, WORLD_HEIGHT - 1, WORLD_LIMIT - 1]),
    ])
    .unwrap();
}

#[test]
fn maximum_chain_and_one_over_limit() {
    let mut nodes: Vec<_> = (0..MAX_EQUIPMENT)
        .map(|i| cable(i as u64 + 1, [i as i32, 0, 0]))
        .collect();
    nodes[0].role = PowerRole::Generator { available_mj: 44 };
    nodes[MAX_EQUIPMENT - 1].role = PowerRole::Load;
    nodes.reverse();
    let mut budget = PowerBudget::new(&nodes).unwrap();
    spend(
        &mut budget,
        &[demand(MAX_EQUIPMENT as u64, 44)],
        &[debit(2, 1, 44)],
    );
    nodes.push(cable(MAX_EQUIPMENT as u64 + 1, [-1, 0, 0]));
    assert_eq!(
        PowerBudget::new(&nodes).unwrap_err(),
        PowerError::TooManyNodes
    );
}
