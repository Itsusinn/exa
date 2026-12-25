//! Validate all inventory slots without writing account or tool identifiers.
use super::*;
use exa_native_client::Frame;

#[derive(Default)]
pub(super) struct Ledger {
    initial: Option<[u8; 16]>,
    successor: Option<[u8; 16]>,
    connection: Option<(u64, u64)>,
    death: Option<Value>,
}

fn stack(owner: bool, recovered: bool, slot: usize) -> Option<(&'static str, u32)> {
    match slot {
        0 => Some(("exa:crowbar", 1)),
        1 => Some((
            "exa:ration",
            if owner { 2 } else { 63 } + u32::from(recovered),
        )),
        2 => Some((
            "exa:drinking_water",
            if owner {
                if recovered {
                    4
                } else {
                    2
                }
            } else {
                64
            },
        )),
        8 => Some((
            "exa:bandage",
            if owner {
                if recovered {
                    4
                } else {
                    2
                }
            } else {
                64
            },
        )),
        3 if owner && recovered => Some(("exa:crowbar", 1)),
        _ if !owner => Some(("exa:ration", 64)),
        _ => None,
    }
}

impl Ledger {
    pub fn observe(
        &mut self,
        f: &Frame<'_>,
        owner: bool,
        step: Step,
        bags: usize,
        hand: usize,
    ) -> Result<Value> {
        if f.flow != Flow::World {
            return Ok(Value::Null);
        }
        let w = f.world;
        let online = w.online().context("No authoritative state")?;
        let source = f.frontier_source.context("No world source")?;
        let s = w.survival.as_ref().context("Missing survival data")?;
        ensure!(
            f.connected
                && w.ready
                && !w.flying
                && source == online.source().connection
                && w.player_id == online.source().player_id
        );
        let current = (f.generation, source);
        let previous = self.connection.get_or_insert(current);
        if *previous != current {
            ensure!(
                owner
                    && step == Step::Rejoin
                    && previous.0 < current.0
                    && previous.1 != current.1
                    && w.dead()
            );
            *previous = current;
        }
        ensure!(s.remains.len() == bags && bags <= 1);
        let bag = if let Some(b) = s.remains.first() {
            ensure!(b.id == 1 && b.stacks == 4 && (w.dead() || b.reachable));
            Some(json!([b.id, b.position, b.stacks, b.reachable]))
        } else {
            None
        };
        let inv = &w.inventory;
        let generation = s.life.generation;
        let mut slots = Vec::new();
        if w.dead() {
            ensure!(
                owner && generation == 1 && w.hp == 0 && inv.is_empty() && hand == 0 && bags == 1
            );
            let cause = format!("{:?}", s.death_cause.context("No death cause")?);
            ensure!(cause == "Hypothermia");
            let details = json!([
                cause,
                s.life.died_at.context("Missing date")?.calendar(),
                bag
            ]);
            ensure!(self.death.get_or_insert_with(|| details.clone()) == &details);
        } else {
            ensure!(
                s.life.died_at.is_none()
                    && s.death_cause.is_none()
                    && inv.slots.len() == 36
                    && inv.revision <= 1
            );
            let recovered = inv.revision == 1;
            match (owner, generation) {
                (true, 1) => ensure!(
                    w.hp > 0 && w.hp <= 4 && !recovered && bags == 0 && self.death.is_none()
                ),
                (true, 2) => {
                    ensure!(w.hp == 100 && self.death.is_some() && recovered == bag.is_none())
                }
                (false, 1) => ensure!(w.hp == 100),
                _ => anyhow::bail!("Unexpected survivor generation"),
            }
            for (i, slot) in inv.slots.iter().enumerate() {
                let actual = slot.as_ref().map(|v| (v.item_id.as_str(), v.quantity));
                ensure!(
                    actual == stack(owner, recovered, i),
                    "Unexpected contents at slot {i}"
                );
                if let Some(v) = slot {
                    let tool = if let Some(t) = v.instance {
                        ensure!(
                            v.item_id == "exa:crowbar" && t.uuid != [0; 16] && t.durability == 60
                        );
                        let known = if generation == 2 && i == 0 {
                            &mut self.successor
                        } else {
                            &mut self.initial
                        };
                        ensure!(*known.get_or_insert(t.uuid) == t.uuid);
                        Some(crate::readback::sha256(&t.uuid))
                    } else {
                        ensure!(v.item_id != "exa:crowbar");
                        None
                    };
                    slots.push(json!([i, v.item_id, v.quantity, tool]));
                }
            }
            ensure!(self.initial.is_none() || self.initial != self.successor);
        }
        Ok(
            json!({"player":w.player_id,"life":generation,"hp":w.hp,"tick":online.tick(),"ack":w.last_ack(),
          "position":w.authoritative_body().position,"revision":inv.revision,"slots":slots,
          "death":if w.dead(){self.death.as_ref()}else{None},"bag":bag,"full":w.container_error.contains("背包已满")}),
        )
    }
}

#[test]
fn partial_pickup_moves_only_one_ration_and_preserves_the_other_tool() {
    let changes = |owner| {
        (0..36)
            .filter(|i| stack(owner, false, *i) != stack(owner, true, *i))
            .collect::<Vec<_>>()
    };
    assert_eq!(changes(false), [1]);
    assert_eq!(changes(true), [1, 2, 3, 8]);
    assert_eq!(stack(false, true, 1), Some(("exa:ration", 64)));
    assert_eq!(stack(true, true, 3), stack(true, false, 0));
}
