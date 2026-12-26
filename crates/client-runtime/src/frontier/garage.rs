//! Build vehicle choices from same-frame public state, private cargo and inventory. Add one to slots only for display.
use super::{Action, Choices, Tab};
use exa_client_session::session::Model;
use exa_protocol::vehicle::{
    fuel_millijoules, VehicleAction, VehicleCargo, VehicleOperation as Op, VehicleSlot,
    VehicleSnapshot, FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY,
};

pub(super) fn panel(
    model: &Model,
    row: &VehicleSnapshot,
    cargo: &VehicleCargo,
    tab: &mut Tab,
    buttons: &mut Choices<'_>,
) {
    let vehicle = Action::Vehicle;
    let target = cargo.target;
    let inventory_revision = model.inventory.revision;
    let operate = |operation| VehicleAction::Operate {
        target,
        inventory_revision,
        operation,
    };
    let send = |op| vehicle(operate(op));
    let fuel = row.fuel_millijoules;
    let discard = operate(Op::DiscardFuel {
        expected_millijoules: fuel,
    });
    buttons.describe(|| {
        format!(
            "车辆 #{} v{}  ·  背包 v{}",
            target.id, target.revision, inventory_revision
        )
    });
    if let Tab::Confirm(original) = *tab {
        if original == discard && fuel > 0 {
            buttons.describe(|| format!("\n将永久丢弃全部 {fuel} mJ 燃料。"));
            buttons.push(Action::Open(Tab::Service), || "取消".into());
            buttons.push(vehicle(original), || "确认丢弃".into());
            return;
        }
        *tab = Tab::Service;
        buttons.describe(|| "\n车辆或背包已更新，已取消丢弃。".into());
        buttons.push(Action::Open(Tab::Service), || "返回维护".into());
        return;
    }
    if let Some(slots) = &cargo.slots {
        if let Tab::Slot(cargo_slot) = *tab {
            transfer(
                model,
                cargo_slot,
                slots[usize::from(cargo_slot)].as_ref(),
                send,
                buttons,
            );
            return;
        }
        if *tab == Tab::Cargo {
            buttons.describe(|| "\n选择货箱格，存入或取出物品".into());
            buttons.push(Action::Open(Tab::Home), || "返回车辆".into());
            for (i, item) in slots.iter().enumerate() {
                buttons.push(Action::Open(Tab::Slot(i as u8)), || {
                    let label = item.as_ref().map_or_else(
                        || "空".to_string(),
                        |e| format!("{} × {}", crate::item_name(model, &e.item_id), e.quantity),
                    );
                    format!("货箱 {} · {label}", i + 1)
                });
            }
            return;
        }
    }
    let mounts = VehicleSlot::ALL
        .into_iter()
        .zip(["前轴", "后轴", "车座", "动力机", "货箱"])
        .zip(row.durability);
    buttons.describe(|| {
        let status = mounts
            .clone()
            .map(|((slot, name), hp)| {
                let space = if slot == VehicleSlot::Engine {
                    "\n"
                } else {
                    ""
                };
                match hp {
                    None => format!("{space}{name} —"),
                    Some(hp) => format!("{space}{name} {hp}"),
                }
            })
            .collect::<Vec<_>>()
            .join("  ");
        format!("\n{status}\n燃料 {fuel} / {FUEL_CAPACITY_MILLIJOULES} mJ")
    });
    if *tab != Tab::Service {
        *tab = Tab::Home;
        buttons.push(vehicle(VehicleAction::Board { target }), || "上车".into());
        buttons.push(Action::Open(Tab::Service), || "装配与维护".into());
        if let Some(slots) = &cargo.slots {
            buttons.push(Action::Open(Tab::Cargo), || {
                format!("货箱 {}/{}", slots.iter().flatten().count(), slots.len())
            });
        }
        buttons.push(vehicle(VehicleAction::Inspect { id: target.id }), || {
            "检查车辆".into()
        });
        buttons.push(vehicle(VehicleAction::Close), || "结束检查".into());
        return;
    }
    buttons.push(Action::Open(Tab::Home), || "返回车辆".into());
    let mut missing = Vec::new();
    for ((mount, name), hp) in mounts {
        if hp == Some(MAX_DURABILITY) {
            buttons.push(send(Op::Remove { mount }), || format!("拆除{name}"));
            continue;
        }
        let (verb, id) = if hp.is_none() {
            ("安装", mount.part().item_id())
        } else {
            ("维修", mount.repair_item())
        };
        let mut found = false;
        for (source, e) in bag(model).filter(|(_, e)| e.item_id == id) {
            found = true;
            let op = if hp.is_none() {
                Op::Install { mount, source }
            } else {
                Op::Repair { mount, source }
            };
            buttons.push(send(op), || {
                format!(
                    "{verb}{name} · 背包 {} {}",
                    source + 1,
                    crate::item_name(model, &e.item_id)
                )
            });
        }
        if buttons.drawing() && !found && hp.is_some() && !missing.contains(&id) {
            missing.push(id);
        }
    }
    if !missing.is_empty() {
        buttons.describe(|| {
            String::from("\n维修缺少 ")
                + &missing
                    .into_iter()
                    .map(|id| crate::item_name(model, id))
                    .collect::<Vec<_>>()
                    .join("、")
        });
    }
    if row.durability.iter().all(Option::is_none) {
        buttons.push(send(Op::RecoverFrame), || "收回车架".into());
    }
    if row
        .validated_assembly()
        .is_some_and(|a| a.durability(VehicleSlot::Engine).is_some())
    {
        for (source, e) in bag(model).filter(|(_, e)| fuel_millijoules(&e.item_id).is_some()) {
            buttons.push(send(Op::LoadFuel { source }), || {
                format!(
                    "加燃料 · 背包 {} {}",
                    source + 1,
                    crate::item_name(model, &e.item_id)
                )
            });
        }
    }
    if fuel > 0 {
        buttons.push(Action::Open(Tab::Confirm(discard)), || "丢弃燃料…".into());
    }
}

fn bag(model: &Model) -> impl Iterator<Item = (u8, &exa_protocol::InventoryEntry)> {
    model
        .inventory
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((i as u8, e.as_ref()?)))
}

fn transfer(
    model: &Model,
    cargo_slot: u8,
    current: Option<&exa_protocol::InventoryEntry>,
    send: impl Fn(Op) -> Action,
    buttons: &mut Choices<'_>,
) {
    buttons.describe(|| format!("\n货箱 {}  ·  ", cargo_slot + 1));
    buttons.push(Action::Open(Tab::Cargo), || "返回货箱".into());
    if let Some(entry) = current {
        buttons.describe(|| {
            format!(
                "{} × {}",
                crate::item_name(model, &entry.item_id),
                entry.quantity
            )
        });
        for quantity in amounts(entry.quantity) {
            buttons.push(
                send(Op::Withdraw {
                    cargo_slot,
                    target: None,
                    quantity,
                }),
                || format!("取出 × {quantity}"),
            );
        }
    } else {
        buttons.describe(|| "空".into());
    }
    for (from, e) in bag(model) {
        if current
            .is_some_and(|c| c.item_id != e.item_id || c.instance.is_some() || e.instance.is_some())
        {
            continue;
        }
        for quantity in amounts(e.quantity) {
            buttons.push(
                send(Op::Deposit {
                    cargo_slot,
                    from,
                    quantity,
                }),
                || {
                    format!(
                        "存入 · 背包 {} {} × {quantity}",
                        from + 1,
                        crate::item_name(model, &e.item_id)
                    )
                },
            );
        }
    }
}

fn amounts(count: u32) -> impl Iterator<Item = u32> {
    std::iter::once(1).chain((count > 1).then_some(count))
}
