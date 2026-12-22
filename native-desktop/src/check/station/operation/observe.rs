use super::*;
use exa_native_client::utility::UtilityInventory;

pub(super) fn target(g: &Controller) -> Option<u64> {
    g.industry()?.target.map(|d| d.id)
}
pub(super) fn drink_target(g: &Controller) -> bool {
    g.inventory().and_then(|v| v.gather_hint()) == Some(Gather::Drink)
        && g.frame()
            .world
            .survival
            .as_ref()
            .is_some_and(|s| s.needs.water < 9995)
}

// Ignore derived instrument updates while testing balances during outages.
pub(super) fn facts(g: &Controller) -> Value {
    let w = g.frame().world;
    let mut values = json!({});
    for d in w.terrain.equipment.values() {
        values[d.id.to_string()] = json!([
            d.kind.item_id(),
            d.revision,
            d.origin,
            d.axis,
            d.pipe_ends,
            d.tank_size,
            d.column_design,
            d.contents,
            d.internal_energy_j,
            d.enabled,
            d.unit_enabled,
            d.opening,
            d.pump_reversed,
            d.thermal,
            match d.utility {
                Some(UtilityInventory::Fuel(m)) => json!({"fuel_mj":m}),
                Some(UtilityInventory::DrinkingWater(n)) => json!({"drinking_water":n}),
                None => Value::Null,
            }
        ]);
    }
    values
}

fn status(g: &Controller, id: u64, text: &str) -> bool {
    g.frame()
        .world
        .terrain
        .equipment
        .get(&id)
        .and_then(|d| d.reading.as_ref())
        .is_some_and(|r| r.status.contains(text))
}

pub(super) fn stopped(g: &Controller) -> bool {
    [2, 6, 8].into_iter().all(|id| {
        status(g, id, "供电不足")
            || id == 8
                && status(g, 8, "库存已满")
                && Balance::read(g).is_ok_and(|b| b.stock == 64)
                && !g.frame().world.terrain.equipment[&15].enabled
    })
}

pub(super) fn pumping(g: &Controller) -> bool {
    status(g, 6, "取水中")
        && status(g, 8, "净水中")
        && g.frame().world.terrain.equipment[&2]
            .reading
            .as_ref()
            .is_some_and(|r| r.flow_m3_s > 0.)
        && Balance::read(g).is_ok_and(|b| b.right > 1. && b.stock >= 4)
}

pub(super) fn preview(g: &Controller, l: &Layout) -> Result<()> {
    let b = g.industry().context("Missing wiring state")?;
    ensure!(b.slot() == 6 && b.target.is_none() && b.quantity == 18 && b.inventory_revision() == 3);
    let placement = b.preview.context("Missing cable preview")?;
    ensure!(
        placement.blocked.is_none()
            && placement.device.origin == [30, 48, 38]
            && placement.device.kind.item_id() == super::super::plan::CABLE
            && placement.wire_faces == 19
    );
    ensure!(l.upload.ghost == Some(([30, 48, 38], 19, true)));
    ensure!(
        l.has("相邻电缆 2 段，同网可见 1 台发电机，开启且有燃料 1 台"),
        "Missing cable preview hint"
    );
    Ok(())
}

fn collection(before: &Value, after: &Value) -> Result<()> {
    // Only the purifier's inventory and authoritative revision may change.
    let mut expected = before.clone();
    let previous = before["8"][1]
        .as_u64()
        .context("Missing purifier revision")?;
    let revision = after["8"][1]
        .as_u64()
        .context("Missing collection revision")?;
    let remaining = before["8"][14]["drinking_water"]
        .as_u64()
        .and_then(|n| n.checked_sub(11))
        .context("Insufficient drinking water")?;
    ensure!(revision > previous);
    expected["8"][1] = json!(revision);
    expected["8"][14]["drinking_water"] = json!(remaining);
    ensure!(
        after == &expected,
        "Unexpected device change after collection"
    );
    Ok(())
}

#[test]
fn collection_changes_only_stock_and_revision() {
    let mut before = json!({"8":vec![Value::Null; 15],"15":0});
    before["8"][1] = json!(29);
    before["8"][14] = json!({"drinking_water":38});
    let mut after = before.clone();
    after["8"][1] = json!(428);
    after["8"][14]["drinking_water"] = json!(27);
    assert!(collection(&before, &after).is_ok());
    for (device, field, bad) in [
        ("8", 1, json!(29)),
        ("8", 14, json!({"drinking_water":26})),
        ("8", 2, json!(5)),
    ] {
        let mut invalid = after.clone();
        invalid[device][field] = bad;
        assert!(collection(&before, &invalid).is_err());
    }
    after["15"] = json!(1);
    assert!(collection(&before, &after).is_err());
}

impl Route {
    fn stable(&mut self, g: &Controller) -> Result<bool> {
        let now = seconds(g)?;
        let until = *self.until.get_or_insert(now + 2);
        let next = facts(g);
        ensure!(
            *self.frozen.get_or_insert_with(|| next.clone()) == next,
            "Device facts changed during stable interval"
        );
        Ok(now >= until)
    }

    pub(super) fn observe(&mut self, g: &Controller, label: &str) -> Result<bool> {
        let w = g.frame().world;
        let map = &w.terrain.equipment;
        let b = Balance::read(g)?;
        let [x, y, z] = w.authoritative_body().position;
        match label {
            "initial" => {
                ensure!((x - 30.5).hypot(z - 34.5) < 0.1 && (y - 48.).abs() < 0.01);
                ensure!(map.len() == 15 && map.values().all(|d| d.is_empty() && !d.enabled));
            }
            "no-load" | "unpowered" | "generator-off" => {
                ensure!(map[&15].enabled == (label == "no-load"));
                if label == "generator-off" && !stopped(g) {
                    return Ok(false);
                }
                if !self.stable(g)? {
                    return Ok(false);
                }
                self.frozen = None;
            }
            "without-power-6" => ensure!(status(g, 6, "供电不足"), "Missing intake outage status"),
            "without-power-8" => {
                ensure!(status(g, 8, "原水不足"), "Missing purifier shortage status")
            }
            "powered" => return Ok(map[&15].enabled && status(g, 6, "取水中") && b.left > 0.),
            "control-3-false" => ensure!(map[&3].opening == 0.),
            "control-2-true" => {
                ensure!(map[&2].enabled && !map[&2].pump_reversed);
                self.start = Some(b);
            }
            "closed-valve" => {
                ensure!(map[&3].opening == 0. && b.right == 0. && b.stock == 0);
                return Ok(b.left >= 1350.
                    && b.left + 1e-8 >= self.start.context("No initial pump balance")?.left + 50.
                    && status(g, 6, "取水中"));
            }
            "control-3-true" => ensure!(map[&3].opening == 1.),
            "pumping" => return Ok(pumping(g)),
            "wire-cut" => {
                ensure!(stopped(g) && b.stock < 64 && b.right > 0.5);
                self.start = Some(b);
                self.frozen = Some(facts(g));
            }
            "outage" => {
                ensure!(stopped(g) && self.start == Some(b));
                return self.stable(g);
            }
            "restored" => {
                let lost = self.start.context("No outage balance")?;
                ensure!(map[&16].kind.item_id() == super::super::plan::CABLE);
                if !pumping(g)
                    || b.stock < lost.stock + 2
                    || b.left + b.right <= lost.left + lost.right
                    || b.fuel >= lost.fuel
                {
                    return Ok(false);
                }
                self.frozen = None;
            }
            "collected" => {
                let next = facts(g);
                collection(
                    self.frozen
                        .as_ref()
                        .context("Missing protected device snapshot")?,
                    &next,
                )?;
                self.frozen = Some(next);
            }
            "U" | "pond" | "H" | "K" => ensure!(self.frozen.as_ref() == Some(&facts(g))),
            "before-restart" => {
                ensure!(self.frozen.as_ref() == Some(&facts(g)));
                self.before = Some(facts(g));
                self.position = [x, y, z];
            }
            "reopened" | "final" => {
                if !stopped(g) {
                    return Ok(false);
                }
                ensure!(self.before.as_ref() == Some(&facts(g)));
                ensure!([x, y, z]
                    .into_iter()
                    .zip(self.position)
                    .all(|(a, b)| (a - b).abs() < 0.01));
                if label == "reopened" {
                    return self.stable(g);
                }
            }
            _ => {}
        }
        Ok(true)
    }

    pub(super) fn check_view(&self, p: &Page<'_>, i: usize) -> Result<()> {
        let g = &p.c.game;
        let l = p.layout;
        let expected = match i {
            0 | 3 | 11 | 19 => Some(15),
            1 => Some(6),
            2 | 13 | 14 => Some(8),
            4 => Some(3),
            5 | 8 => Some(2),
            _ => None,
        };
        ensure!(g.inspection_target().map(|t| t.id) == expected);
        ensure!(
            if expected.is_some() {
                l.panel == Panel::Inspection && l.has("设备检查")
            } else {
                l.panel == Panel::None && g.capture() == Cursor::Captured
            },
            "Inspection title or capture state mismatch"
        );
        let w = g.frame().world;
        let faces = &l.upload.faces;
        ensure!(faces.len() == w.terrain.equipment.len());
        match i {
            0 => {
                ensure!(w.terrain.equipment[&15].enabled && Balance::read(g)?.fuel == 1_200_000_000)
            }
            1 | 8 => ensure!(l.has("供电不足"), "Missing power warning"),
            2 => ensure!(l.has("原水不足"), "Missing water warning"),
            3 => ensure!(status(g, 6, "取水中"), "Intake inactive"),
            4 => ensure!(w.terrain.equipment[&3].opening == 0. && Balance::read(g)?.right == 0.),
            5 => ensure!(pumping(g)),
            6 => ensure!(pumping(g) && target(g) == Some(12) && faces.get(&12) == Some(&18)),
            7 => ensure!(stopped(g) && !faces.contains_key(&12) && faces.len() == 14),
            9 => {
                preview(g, l)?;
                ensure!(self.frozen.as_ref() == Some(&facts(g)));
            }
            10 => ensure!(pumping(g) && target(g) == Some(16) && faces.get(&16) == Some(&18)),
            11 | 19 => ensure!(stopped(g) && !w.terrain.equipment[&15].enabled),
            12 => ensure!(
                w.container_error.contains("仍有物料，不能拆除")
                    && self.frozen.as_ref() == Some(&facts(g)),
                "Missing protection warning or changed inventory"
            ),
            13 => {
                ensure!(self.frozen.as_ref() == Some(&facts(g)));
                ensure!(l.has("整批领取 11 份"), "Missing batch claim button");
            }
            14 => ensure!(
                l.has("上次本人请求 #9 已完成"),
                "Missing collection receipt"
            ),
            15 | 17 | 18 => ensure!(w.survival.as_ref().is_some_and(|s| s
                .needs
                .feedback
                .starts_with(
                    NEEDS[match i {
                        15 => 0,
                        17 => 1,
                        _ => 2,
                    }]
                ))),
            16 => ensure!(drink_target(g)),
            _ => anyhow::bail!("Invalid screenshot index"),
        }
        Ok(())
    }
}
