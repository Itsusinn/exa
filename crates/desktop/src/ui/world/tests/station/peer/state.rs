//! Cross-check private inventory, login ownership and public process state.
use super::*;
use exa_client_runtime::utility::UtilityInventory;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Login {
    generation: u64,
    source: u64,
    player: u32,
    other: u32,
}

impl Login {
    pub fn read(g: &Controller, i: usize) -> Result<Self> {
        let f = g.frame();
        let w = f.world;
        ensure!(
            f.flow == Flow::World
                && f.connected
                && !f.local_running
                && !f.shutdown_pending
                && !f.demo
        );
        ensure!(
            w.ready
                && w.body.grounded
                && !w.dead()
                && w.terrain.blocks.len() == 392
                && w.terrain.equipment.len() == 4
        );
        let online = w.online().context("Missing remote state")?;
        let life = w.survival.as_ref().context("Not in survival")?.life;
        let private = online.private().context("Missing private state")?;
        let source = online.source();
        ensure!(
            source.player_id == w.player_id
                && w.player_id != 0
                && source.player_id == private.player_id
        );
        ensure!(
            online.allows_input()
                && online.tick().is_some()
                && f.frontier_source == Some(source.connection)
        );
        ensure!(
            life.generation == 1 && life.died_at.is_none() && private.generation == life.generation
        );
        // Raw snapshots contain the local player as well as the remote player.
        let players = w.actors.iter().filter(|actor| actor.kind == 0);
        ensure!(players.clone().count() == 2, "Expected both player records");
        let local = players
            .clone()
            .find(|actor| actor.id == w.player_id)
            .context("Missing local player")?;
        let peer = players
            .clone()
            .find(|actor| actor.id != w.player_id)
            .context("Missing other player")?;
        ensure!(peer.id > 0 && local.hp == w.hp);
        for ([x, y, z], expected) in [
            (w.authoritative_body().position, i),
            (w.body.position, i),
            (local.position, i),
            (peer.position, 1 - i),
        ] {
            ensure!(
                x == [31.5, 29.5][expected] && z == 33.5 && (y - 110.).abs() < 0.01,
                "Unexpected player position"
            );
        }
        Ok(Self {
            generation: f.generation,
            source: source.connection,
            player: w.player_id,
            other: peer.id,
        })
    }

    pub fn pair(peers: &[Run; 2]) -> Result<[Self; 2]> {
        let a = Self::read(&peers[0].c.game, 0)?;
        let b = Self::read(&peers[1].c.game, 1)?;
        ensure!(a.player == b.other && b.player == a.other);
        Ok([a, b])
    }
}

pub(super) fn bag(g: &Controller, i: usize, winners: &[usize], reopen: bool) -> bool {
    let v = &g.frame().world.inventory;
    let loaded = winners.first() == Some(&i);
    let claimed = winners.get(1) == Some(&i);
    let revision = if reopen {
        0
    } else {
        u64::from(loaded) + u64::from(claimed)
    };
    v.revision == revision
        && v.slots.len() == 36
        && v.slots.iter().enumerate().all(|(slot, stack)| {
            let expected = match slot {
                0 => ("exa:wood", [2, 3][i] - u32::from(loaded)),
                1 if claimed => ("exa:drinking_water", 3),
                11 => ("exa:coal_ore", 2),
                _ => return stack.is_none(),
            };
            stack.as_ref().is_some_and(|s| {
                s.instance.is_none() && (s.item_id.as_str(), s.quantity) == expected
            })
        })
}

pub(super) fn revisions(g: &Controller) -> Result<[u64; 4]> {
    let f = g.frame();
    let map = &f.world.terrain.equipment;
    ensure!(map.len() == 4);
    let mut revisions = [0; 4];
    for (i, kind) in [
        "exa:utility/generator",
        "exa:utility/cable",
        "exa:utility/purifier",
        "exa:tank",
    ]
    .into_iter()
    .enumerate()
    {
        let id = i as u64 + 1;
        let d = map.get(&id).context("Missing peer device")?;
        ensure!(
            d.valid()
                && d.id == id
                && d.kind.item_id() == kind
                && d.origin == [29 + i as i32, 110, 30]
        );
        ensure!(d.axis == 0 && !d.unit_enabled && !d.pump_reversed && d.opening == 1.);
        ensure!(id == 4 || (d.contents.is_empty() && d.internal_energy_j == 0.));
        ensure!(matches!(id, 1 | 3) || (!d.enabled && d.utility.is_none()));
        revisions[i] = d.revision;
    }
    Ok(revisions)
}

#[derive(Clone, Copy)]
pub(super) enum Stage {
    Initial,
    Loaded,
    Shortage,
    Six,
    Stopped,
    Final,
}

impl Stage {
    pub fn matches(self, g: &Controller) -> bool {
        let m = &g.frame().world.terrain.equipment;
        let (Some(a), Some(b), Some(tank)) = (m.get(&1), m.get(&3), m.get(&4)) else {
            return false;
        };
        let (fuel, stock, liters, generator, purifier) = match self {
            Self::Initial => (0, 0, 3.25, false, false),
            Self::Loaded => (240000000, 0, 3.25, false, false),
            Self::Shortage => (240000000, 0, 3.25, false, true),
            Self::Six => (238200000, 6, 0.25, true, true),
            Self::Stopped => (238200000, 6, 0.25, false, false),
            Self::Final => (238200000, 3, 0.25, false, false),
        };
        let [water] = tank.contents.as_slice() else {
            return false;
        };
        a.enabled == generator
            && b.enabled == purifier
            && a.utility == Some(UtilityInventory::Fuel(fuel))
            && b.utility == Some(UtilityInventory::DrinkingWater(stock))
            && water.material == "icheme:water"
            && (water.moles * 0.01801528 - liters).abs() < 1e-8
            && (tank.internal_energy_j - liters * 83600.).abs() < 0.0001
            && match self {
                Self::Shortage => b
                    .reading
                    .as_ref()
                    .is_some_and(|r| r.status.contains("供电不足")),
                Self::Six => b
                    .reading
                    .as_ref()
                    .is_some_and(|r| r.status.contains("原水不足")),
                _ => true,
            }
    }
}

pub(super) fn private_receipt(device: u64, n: u64, success: bool, message: &str) -> Result<()> {
    ensure!(matches!((device, n), (1, 1) | (3, 2 | 6)));
    let expected = match (device, success) {
        (1, true) => "已装入一件燃料。",
        (3, true) => "已领取 3 份饮用水。",
        _ => "设备已变化，请重试。",
    };
    ensure!(
        message == expected,
        "Unexpected result for device #{device}, request #{n}"
    );
    Ok(())
}

#[test]
fn private_receipts_are_specific_to_each_contest() -> Result<()> {
    for (id, n, receipt) in [
        (1, 1, "已装入一件燃料。"),
        (3, 2, "已领取 3 份饮用水。"),
        (3, 6, "已领取 3 份饮用水。"),
    ] {
        private_receipt(id, n, true, receipt)?;
        private_receipt(id, n, false, "设备已变化，请重试。")?;
        ensure!(private_receipt(id, n, false, receipt).is_err());
        ensure!(
            private_receipt(id, n, true, "设备已变化，请重试。").is_err(),
            "Stale revision passed as success"
        );
        ensure!(private_receipt(id, n + 1, true, receipt).is_err());
        ensure!(private_receipt(4 - id, n, true, receipt).is_err());
    }
    Ok(())
}
