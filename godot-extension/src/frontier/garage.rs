//! Read-only garage choices. Each transfer retains both displayed revisions.
//! Local navigation never submits a request.
use super::{Command, Session, VehicleAction};
use exa_protocol::vehicle::{
    fuel_millijoules, VehicleCargo, VehicleOperation as Op, VehicleSlot, VehicleSnapshot,
    FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY,
};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    Home,
    Service,
    Cargo,
    Slot(u8),
    Confirm(VehicleAction),
}

impl Tab {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Service => "service",
            Self::Cargo => "cargo",
            Self::Slot(_) => "slot",
            Self::Confirm(_) => "confirm",
        }
    }
}

pub(super) fn panel(
    session: &Session,
    row: &VehicleSnapshot,
    cargo: &VehicleCargo,
    tab: &mut Tab,
    vehicle: impl Fn(VehicleAction) -> Command,
    buttons: &mut Vec<(String, Command)>,
) -> String {
    let target = cargo.target;
    let model = &session.model;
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
            buttons.push(("取消".into(), Command::Open(Tab::Service)));
            buttons.push(("确认丢弃".into(), vehicle(original)));
            return text;
        }
        text += "\n车辆或背包已更新，已取消丢弃。";
        buttons.push(("返回维护".into(), Command::Open(Tab::Service)));
        return text;
    }
    if let Some(slots) = &cargo.slots {
        if let Tab::Slot(cargo_slot) = *tab {
            text += &transfer(
                session,
                cargo_slot,
                slots[usize::from(cargo_slot)].as_ref(),
                send,
                buttons,
            );
            return text;
        }
        if *tab == Tab::Cargo {
            text += "\n选择货箱格，存入或取出物品";
            buttons.push(("返回车辆".into(), Command::Open(Tab::Home)));
            for (i, item) in slots.iter().enumerate() {
                let label = item.as_ref().map_or_else(
                    || "空".to_string(),
                    |e| format!("{} × {}", model.item_label(&e.item_id), e.quantity),
                );
                buttons.push((
                    format!("货箱 {} · {label}", i + 1),
                    Command::Open(Tab::Slot(i as u8)),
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
        buttons.push(("装配与维护".into(), Command::Open(Tab::Service)));
        if let Some(slots) = &cargo.slots {
            buttons.push((
                format!("货箱 {}/{}", slots.iter().flatten().count(), slots.len()),
                Command::Open(Tab::Cargo),
            ));
        }
        buttons.push((
            "检查车辆".into(),
            vehicle(VehicleAction::Inspect { id: target.id }),
        ));
        buttons.push(("结束检查".into(), vehicle(VehicleAction::Close)));
        return text;
    }
    buttons.push(("返回车辆".into(), Command::Open(Tab::Home)));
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
        for (source, e) in bag(session).filter(|(_, e)| e.item_id == id) {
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
                    model.item_label(&e.item_id)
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
            .map(|id| model.item_label(id))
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
        for (source, e) in bag(session).filter(|(_, e)| fuel_millijoules(&e.item_id).is_some()) {
            buttons.push((
                format!(
                    "加燃料 · 背包 {} {}",
                    source + 1,
                    model.item_label(&e.item_id)
                ),
                send(Op::LoadFuel { source }),
            ));
        }
    }
    if fuel > 0 {
        buttons.push(("丢弃燃料…".into(), Command::Open(Tab::Confirm(discard))));
    }
    text
}

fn bag(session: &Session) -> impl Iterator<Item = (u8, &exa_protocol::InventoryEntry)> {
    session
        .model
        .inventory
        .slots
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((i as u8, e.as_ref()?)))
}

fn transfer(
    session: &Session,
    cargo_slot: u8,
    current: Option<&exa_protocol::InventoryEntry>,
    send: impl Fn(Op) -> Command,
    buttons: &mut Vec<(String, Command)>,
) -> String {
    let model = &session.model;
    let mut text = String::new();
    text += &format!("\n货箱 {}  ·  ", cargo_slot + 1);
    buttons.push(("返回货箱".into(), Command::Open(Tab::Cargo)));
    if let Some(entry) = current {
        text += &format!("{} × {}", model.item_label(&entry.item_id), entry.quantity);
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
    for (from, e) in bag(session) {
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
                    model.item_label(&e.item_id)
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

#[cfg(test)]
mod tests {
    use super::*;
    use exa_client::session::VehicleClick;
    use exa_protocol::{vehicle::VehicleTarget, InventoryEntry};

    fn car() -> VehicleSnapshot {
        VehicleSnapshot {
            target: VehicleTarget {
                id: 10,
                revision: 20,
            },
            anchor: [0., 7., 0.],
            yaw: 0.,
            speed_mm_s: 0,
            durability: [Some(100); 5],
            fuel_millijoules: 87,
            driver: None,
        }
    }

    fn choices(session: &Session, row: &VehicleSnapshot, mut tab: Tab) -> Vec<Command> {
        let mut buttons = Vec::new();
        let cargo = VehicleCargo {
            target: row.target,
            slots: Some(std::array::from_fn(|_| None)),
        };
        panel(
            session,
            row,
            &cargo,
            &mut tab,
            |action| {
                Command::Vehicle(VehicleClick {
                    player_id: 1,
                    generation: 1,
                    rotation: [0., -0.4],
                    action,
                })
            },
            &mut buttons,
        );
        buttons.into_iter().map(|(_, c)| c).collect()
    }

    #[test]
    fn discard_requires_confirmation_of_exact_target_balance_and_bag() {
        let mut s = Session::default();
        let car = car();
        let is_discard = |c: &Command| {
            matches!(
                c,
                Command::Vehicle(VehicleClick {
                    action: VehicleAction::Operate {
                        operation: Op::DiscardFuel { .. },
                        ..
                    },
                    ..
                })
            )
        };
        let menu = choices(&s, &car, Tab::Service);
        assert!(!menu.iter().any(is_discard));
        let confirm = menu
            .into_iter()
            .find_map(|c| match c {
                Command::Open(t @ Tab::Confirm(_)) => Some(t),
                _ => None,
            })
            .unwrap();
        assert!(choices(&s, &car, confirm).iter().any(is_discard));
        for changed in [
            VehicleSnapshot {
                fuel_millijoules: 88,
                ..car
            },
            VehicleSnapshot {
                target: VehicleTarget {
                    id: 11,
                    ..car.target
                },
                ..car
            },
            VehicleSnapshot {
                target: VehicleTarget {
                    revision: 21,
                    ..car.target
                },
                ..car
            },
        ] {
            assert!(!choices(&s, &changed, confirm).iter().any(is_discard));
        }
        s.model.inventory.revision += 1;
        assert!(!choices(&s, &car, confirm).iter().any(is_discard));
    }

    #[test]
    fn deposits_preserve_holes_and_distinguish_equal_stacks() {
        let mut s = Session::default();
        s.model.inventory.revision = 42;
        for slot in [0, 15] {
            s.model.inventory.slots[slot] = Some(InventoryEntry {
                item_id: "exa:plank".into(),
                quantity: 3,
                instance: None,
            });
        }
        let car = car();
        let amounts: Vec<_> = choices(&s, &car, Tab::Slot(8))
            .into_iter()
            .filter_map(|c| {
                let Command::Vehicle(VehicleClick {
                    action:
                        VehicleAction::Operate {
                            target,
                            inventory_revision: 42,
                            operation:
                                Op::Deposit {
                                    cargo_slot: 8,
                                    from,
                                    quantity,
                                },
                        },
                    ..
                }) = c
                else {
                    return None;
                };
                assert_eq!(target, car.target);
                Some((from, quantity))
            })
            .collect();
        assert_eq!(amounts, [(0, 1), (0, 3), (15, 1), (15, 3)]);
    }
}
