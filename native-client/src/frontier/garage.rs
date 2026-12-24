//! Build vehicle choices from same-frame public state, private cargo and inventory. Add one to slots only for display.
use super::{Action, Choices, Tab};
use exa_client::session::Model;
use exa_protocol::vehicle::{
    fuel_millijoules, VehicleAction, VehicleCargo, VehicleOperation as Op, VehicleSlot,
    VehicleSnapshot, FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY,
};

pub(super) fn panel(
    model: &Model,
    row: &VehicleSnapshot,
    cargo: &VehicleCargo,
    tab: &mut Tab,
    buttons: &mut Choices,
) -> String {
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
    let mut text = format!(
        "车辆 #{} v{}  ·  背包 v{}",
        target.id, target.revision, inventory_revision
    );
    if let Tab::Confirm(original) = *tab {
        if original == discard && fuel > 0 {
            text += &format!("\n将永久丢弃全部 {fuel} mJ 燃料。");
            buttons.push(("取消".into(), Action::Open(Tab::Service)));
            buttons.push(("确认丢弃".into(), vehicle(original)));
            return text;
        }
        *tab = Tab::Service;
        text += "\n车辆或背包已更新，已取消丢弃。";
        buttons.push(("返回维护".into(), Action::Open(Tab::Service)));
        return text;
    }
    if let Some(slots) = &cargo.slots {
        if let Tab::Slot(cargo_slot) = *tab {
            text += &transfer(
                model,
                cargo_slot,
                slots[usize::from(cargo_slot)].as_ref(),
                send,
                buttons,
            );
            return text;
        }
        if *tab == Tab::Cargo {
            text += "\n选择货箱格，存入或取出物品";
            buttons.push(("返回车辆".into(), Action::Open(Tab::Home)));
            for (i, item) in slots.iter().enumerate() {
                let label = item.as_ref().map_or_else(
                    || "空".to_string(),
                    |e| format!("{} × {}", crate::item_name(model, &e.item_id), e.quantity),
                );
                buttons.push((
                    format!("货箱 {} · {label}", i + 1),
                    Action::Open(Tab::Slot(i as u8)),
                ));
            }
            return text;
        }
    }
    let mounts = VehicleSlot::ALL
        .into_iter()
        .zip(["前轴", "后轴", "车座", "动力机", "货箱"])
        .zip(row.durability);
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
    text += &format!("\n{status}\n燃料 {fuel} / {FUEL_CAPACITY_MILLIJOULES} mJ");
    if *tab != Tab::Service {
        *tab = Tab::Home;
        buttons.push(("上车".into(), vehicle(VehicleAction::Board { target })));
        buttons.push(("装配与维护".into(), Action::Open(Tab::Service)));
        if let Some(slots) = &cargo.slots {
            buttons.push((
                format!("货箱 {}/{}", slots.iter().flatten().count(), slots.len()),
                Action::Open(Tab::Cargo),
            ));
        }
        buttons.push((
            "检查车辆".into(),
            vehicle(VehicleAction::Inspect { id: target.id }),
        ));
        buttons.push(("结束检查".into(), vehicle(VehicleAction::Close)));
        return text;
    }
    buttons.push(("返回车辆".into(), Action::Open(Tab::Home)));
    let mut missing = Vec::new();
    for ((mount, name), hp) in mounts {
        if hp == Some(MAX_DURABILITY) {
            buttons.push((format!("拆除{name}"), send(Op::Remove { mount })));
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
            buttons.push((
                format!(
                    "{verb}{name} · 背包 {} {}",
                    source + 1,
                    crate::item_name(model, &e.item_id)
                ),
                send(op),
            ));
        }
        if !found && hp.is_some() && !missing.contains(&id) {
            missing.push(id);
        }
    }
    if !missing.is_empty() {
        text += "\n维修缺少 ";
        text += &missing
            .into_iter()
            .map(|id| crate::item_name(model, id))
            .collect::<Vec<_>>()
            .join("、");
    }
    if row.durability.iter().all(Option::is_none) {
        buttons.push(("收回车架".into(), send(Op::RecoverFrame)));
    }
    if row
        .validated_assembly()
        .is_some_and(|a| a.durability(VehicleSlot::Engine).is_some())
    {
        for (source, e) in bag(model).filter(|(_, e)| fuel_millijoules(&e.item_id).is_some()) {
            buttons.push((
                format!(
                    "加燃料 · 背包 {} {}",
                    source + 1,
                    crate::item_name(model, &e.item_id)
                ),
                send(Op::LoadFuel { source }),
            ));
        }
    }
    if fuel > 0 {
        buttons.push(("丢弃燃料…".into(), Action::Open(Tab::Confirm(discard))));
    }
    text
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
    buttons: &mut Choices,
) -> String {
    let mut text = String::new();
    text += &format!("\n货箱 {}  ·  ", cargo_slot + 1);
    buttons.push(("返回货箱".into(), Action::Open(Tab::Cargo)));
    if let Some(entry) = current {
        text += &format!(
            "{} × {}",
            crate::item_name(model, &entry.item_id),
            entry.quantity
        );
        for quantity in amounts(entry.quantity) {
            buttons.push((
                format!("取出 × {quantity}"),
                send(Op::Withdraw {
                    cargo_slot,
                    target: None,
                    quantity,
                }),
            ));
        }
    } else {
        text += "空";
    }
    for (from, e) in bag(model) {
        if current
            .is_some_and(|c| c.item_id != e.item_id || c.instance.is_some() || e.instance.is_some())
        {
            continue;
        }
        for quantity in amounts(e.quantity) {
            buttons.push((
                format!(
                    "存入 · 背包 {} {} × {quantity}",
                    from + 1,
                    crate::item_name(model, &e.item_id)
                ),
                send(Op::Deposit {
                    cargo_slot,
                    from,
                    quantity,
                }),
            ));
        }
    }

    text
}

fn amounts(count: u32) -> impl Iterator<Item = u32> {
    std::iter::once(1).chain((count > 1).then_some(count))
}
