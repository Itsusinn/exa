use super::*;
use exa_client::session::Model;
use exa_protocol::{
    community::{Holder, Panel as Quote, Phase, Trade},
    frontier::private::PrivateSnapshot,
    vehicle::VehiclePart,
};

/// Use shared scene rays and displayed positions for HUD and panel opening.
pub fn hint(frame: &Frame<'_>) -> Option<Target> {
    let owner = owner(frame)?;
    let online = frame.world.online()?;
    let scene = online.scene()?;
    if scene.rows().vehicles().is_empty() && scene.rows().residents().is_empty() {
        return None;
    }
    let [yaw, pitch] = frame.rotation;
    scene
        .preview(&frame.world.terrain, frame.render_position, yaw, pitch)?
        .target(owner.generation, online.transfer()?.next_request_id()?)
}

impl Frontier {
    pub fn panel(&mut self, frame: &Frame<'_>) -> Option<Panel> {
        let owner = self.sync(frame)?;
        let world = frame.world;
        let online = world.online()?;
        let view = online.private()?;
        let scene = online.scene()?;
        let seat = online.transfer()?;
        let dialogue = online.dialogue()?;
        let mut actions = Choices::new();
        let (subject, description) = if let Some(driver) = seat.driving() {
            actions.push((
                "下车".into(),
                Action::Vehicle(VehicleAction::Leave { id: driver.id }),
            ));
            (
                Subject::Driving(driver),
                format!(
                    "驾驶中  ·  车辆 #{} v{}\nW / S 前进与倒车    A / D 转向    停稳后下车",
                    driver.id, driver.revision
                ),
            )
        } else if let Some(Selection::Vehicle(cargo)) = &view.selection {
            let (row, _) = scene.vehicle(cargo.target.id)?;
            (
                Subject::Garage(cargo.target),
                garage::panel(world, row, cargo, &mut self.tab, &mut actions),
            )
        } else if let Some(Selection::Resident(quote)) = &view.selection {
            (
                Subject::Dialogue(quote.key),
                offers(world, quote, &mut actions),
            )
        } else if let Some(target) = hint(frame) {
            let text = match target {
                Target::Vehicle(key) => {
                    actions.push((
                        "检查车辆".into(),
                        Action::Vehicle(VehicleAction::Inspect { id: key.id }),
                    ));
                    format!("车辆 #{} v{}", key.id, key.revision)
                }
                Target::Resident(id) => {
                    actions.push((
                        "与居民交谈".into(),
                        Action::Resident(ResidentAction::View { id }),
                    ));
                    faction(scene.rows().resident(id)?.faction).into()
                }
            };
            (Subject::Aim(target), text)
        } else {
            placement(frame, &mut actions)
        };
        let mut pages = Choices::new();
        if frame.seat_pending {
            actions.clear();
        } else {
            actions.retain(|(_, action)| match action {
                Action::Resident(_) => {
                    dialogue.pending_resident().is_none() && self.unread.resident.is_none()
                }
                _ => seat.pending().is_none() && self.unread.vehicle.is_none(),
            });
            if dialogue.pending_page().is_none() && self.unread.page.is_none() {
                pages.push(("刷新首页".into(), Action::First(dialogue.first_page())));
                if let Some(next) = dialogue.next_page() {
                    pages.push(("下一页".into(), Action::Next(next)));
                }
            }
        }
        let stamp = Stamp {
            owner,
            scope: frame.scope,
            rotation: frame.rotation,
            context: Some((subject, self.tab, world.inventory.revision)),
        };
        Some(Panel {
            subject,
            description,
            tab: self.tab,
            actions: self.actions.bind(stamp, actions),
            scores: view.scores,
            tracking: view.tracking.clone(),
            summary: summary(view),
            pages: self.pages.bind(
                Stamp {
                    context: None,
                    ..stamp
                },
                pages,
            ),
        })
    }
}

fn placement(frame: &Frame<'_>, actions: &mut Choices) -> (Subject, String) {
    let model = frame.world;
    let slots = model.inventory.slots.iter().enumerate().filter(|(_, e)| {
        e.as_ref()
            .is_some_and(|item| item.item_id == VehiclePart::Frame.item_id())
    });
    if slots.clone().next().is_none() {
        return (Subject::Nearby, "靠近并瞄准车辆或居民，按 V 查看。".into());
    }
    let [yaw, pitch] = frame.rotation;
    let site = model
        .online()
        .and_then(|s| s.scene())
        .and_then(|s| s.preview(&model.terrain, frame.render_position, yaw, pitch))
        .and_then(|p| p.frame_placement());
    let Some(site) = site else {
        return (
            Subject::Nearby,
            "放置车架需要瞄准附近有足够空间的平地。".into(),
        );
    };
    let inventory_revision = model.inventory.revision;
    let ground = site.ground;
    for (slot, _) in slots {
        actions.push((
            format!("放置车架 · 背包 {}", slot + 1),
            Action::Vehicle(VehicleAction::PlaceFrame {
                ground,
                source: slot as u8,
                inventory_revision,
            }),
        ));
    }
    (
        Subject::Placement(ground),
        format!("放置点 {ground:?}  ·  背包 v{inventory_revision}"),
    )
}

fn faction(id: u8) -> &'static str {
    match id {
        1 => "河谷救援队",
        2 => "道路工程队",
        _ => "居民",
    }
}

fn offers(model: &Model, panel: &Quote, choices: &mut Choices) -> String {
    let mut button = |label, action| choices.push((label, Action::Resident(action)));
    let key = panel.key;
    let serial = panel.serial;
    let expected_inventory_revision = model.inventory.revision;
    let mut text = format!("{}  ·  委托 #{}", faction(panel.faction), serial);
    if let Ok((ledger, actor)) = panel.preview_at(panel.tick) {
        let label = |id| crate::item_name(model, id);
        if let Some(deal) = ledger.terms() {
            let cost = deal.player_pays;
            let reward = deal.player_receives;
            text += &format!(
                "\n交付 {} × {}   获得 {} × {}",
                label(cost.good.item_id()),
                cost.quantity,
                label(reward.good.item_id()),
                reward.quantity
            );
        }
        for offer in [Trade::Basic, Trade::Trusted] {
            if let Ok(trade) = ledger.preview_trade(panel.tick, offer.into(), actor.reputation) {
                let cost = trade.terms.player_pays;
                let reward = trade.terms.player_receives;
                button(
                    format!(
                        "{} × {} 换 {} × {}",
                        label(cost.good.item_id()),
                        cost.quantity,
                        label(reward.good.item_id()),
                        reward.quantity
                    ),
                    ResidentAction::Trade {
                        panel: key,
                        offer,
                        expected_inventory_revision,
                    },
                );
            }
        }
    }
    match panel.phase {
        Phase::Active {
            holder: Holder::Posted,
            ..
        } => button(
            "接受委托".into(),
            ResidentAction::Accept { panel: key, serial },
        ),
        Phase::Active {
            holder: Holder::Mine { .. },
            ..
        } => button(
            "交付物资".into(),
            ResidentAction::Deliver {
                panel: key,
                serial,
                expected_inventory_revision,
            },
        ),
        Phase::Active { .. } => text += "  ·  已由他人领取",
        Phase::Waiting { .. } => text += "  ·  等待补给",
    }
    button("结束对话".into(), ResidentAction::Close { panel: key });
    text
}

/// Reuse the character's published tracking page without requesting or changing pages.
pub fn tracking_summary(frame: &Frame<'_>) -> Option<String> {
    owner(frame)?;
    Some(summary(frame.world.online()?.private()?))
}

fn summary(view: &PrivateSnapshot) -> String {
    let mut tracking = format!(
        "委托追踪  ·  共 {} 项    河谷声望 {}    道路声望 {}",
        view.tracking.total, view.scores.valley_aid, view.scores.road_crew
    );
    for row in &view.tracking.rows {
        let [x, y, z] = row.position;
        let seconds = row.deadline.saturating_sub(row.tick) / exa_protocol::TICKS_PER_SECOND;
        let item = if row.faction == 1 {
            "饮用水"
        } else {
            "口粮"
        };
        tracking += &format!(
            "\n{} #{}  {} × {}  ({x:.0}, {y:.0}, {z:.0})  {seconds}秒",
            faction(row.faction),
            row.serial,
            item,
            row.quantity
        );
    }
    tracking
}
