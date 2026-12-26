use super::*;
use exa_client_session::session::Model;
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
        let stamp = self.sync(frame)?;
        let view = frame.world.online()?.private()?;
        let mut actions = Vec::new();
        let mut pages = Vec::new();
        let (subject, description) = self.project_actions(frame, stamp, Some(&mut actions))?;
        self.project_pages(frame, stamp, Some(&mut pages))?;
        Some(Panel {
            subject,
            description,
            tab: self.tab,
            actions,
            scores: view.scores,
            tracking: view.tracking.clone(),
            summary: summary(view),
            pages,
        })
    }

    pub(super) fn recheck(&mut self, frame: &Frame<'_>, stamp: Stamp) {
        // A local tab change spends the action ticket. Still cancel an invalid
        // confirmation or cargo tab before the next draw.
        let check_tab = matches!(self.tab, Tab::Confirm(_) | Tab::Slot(_) | Tab::Cargo);
        if (self.actions.active() || check_tab)
            && self.project_actions(frame, stamp, None).is_none()
        {
            self.close();
        }
        if self.pages.active() && self.project_pages(frame, stamp, None).is_none() {
            self.pages.stamp = None;
        }
    }

    fn project_pages(
        &mut self,
        frame: &Frame<'_>,
        stamp: Stamp,
        buttons: Option<&mut Vec<Button>>,
    ) -> Option<()> {
        let dialogue = frame.world.online()?.dialogue()?;
        let mut pages = self.pages.choices(buttons);
        if !frame.seat_pending && dialogue.pending_page().is_none() && self.unread.page.is_none() {
            pages.push(Action::First(dialogue.first_page()), || "刷新首页".into());
            if let Some(next) = dialogue.next_page() {
                pages.push(Action::Next(next), || "下一页".into());
            }
        }
        pages.finish(stamp);
        Some(())
    }

    fn project_actions(
        &mut self,
        frame: &Frame<'_>,
        stamp: Stamp,
        buttons: Option<&mut Vec<Button>>,
    ) -> Option<(Subject, String)> {
        let world = frame.world;
        let online = world.online()?;
        let view = online.private()?;
        let seat = online.transfer()?;
        let dialogue = online.dialogue()?;
        let scene = online.scene()?;
        let mut actions = self.actions.choices(buttons);
        actions.vehicle_ready =
            !frame.seat_pending && seat.pending().is_none() && self.unread.vehicle.is_none();
        actions.resident_ready = !frame.seat_pending
            && dialogue.pending_resident().is_none()
            && self.unread.resident.is_none();
        let subject = if let Some(driver) = seat.driving() {
            actions.push(
                Action::Vehicle(VehicleAction::Leave { id: driver.id }),
                || "下车".into(),
            );
            actions.describe(|| {
                format!(
                    "驾驶中  ·  车辆 #{} v{}\nW / S 前进与倒车    A / D 转向    停稳后下车",
                    driver.id, driver.revision
                )
            });
            Subject::Driving(driver)
        } else if let Some(Selection::Vehicle(cargo)) = &view.selection {
            let (row, _) = scene.vehicle(cargo.target.id)?;
            garage::panel(world, row, cargo, &mut self.tab, &mut actions);
            Subject::Garage(cargo.target)
        } else if let Some(Selection::Resident(quote)) = &view.selection {
            offers(world, quote, &mut actions);
            Subject::Dialogue(quote.key)
        } else if let Some(target) = hint(frame) {
            match target {
                Target::Vehicle(key) => {
                    actions.push(
                        Action::Vehicle(VehicleAction::Inspect { id: key.id }),
                        || "检查车辆".into(),
                    );
                    actions.describe(|| format!("车辆 #{} v{}", key.id, key.revision));
                }
                Target::Resident(id) => {
                    actions.push(Action::Resident(ResidentAction::View { id }), || {
                        "与居民交谈".into()
                    });
                    let row = scene.rows().resident(id)?;
                    actions.describe(|| faction(row.faction).into());
                }
            }
            Subject::Aim(target)
        } else {
            placement(frame, &mut actions)
        };
        let description = actions.finish(Stamp {
            context: Some((subject, self.tab, world.inventory.revision)),
            ..stamp
        });
        Some((subject, description))
    }
}

fn placement(frame: &Frame<'_>, actions: &mut Choices<'_>) -> Subject {
    let model = frame.world;
    let slots = model.inventory.slots.iter().enumerate().filter(|(_, e)| {
        e.as_ref()
            .is_some_and(|item| item.item_id == VehiclePart::Frame.item_id())
    });
    if slots.clone().next().is_none() {
        actions.describe(|| "靠近并瞄准车辆或居民，按 V 查看。".into());
        return Subject::Nearby;
    }
    let [yaw, pitch] = frame.rotation;
    let site = model
        .online()
        .and_then(|s| s.scene())
        .and_then(|s| s.preview(&model.terrain, frame.render_position, yaw, pitch))
        .and_then(|p| p.frame_placement());
    let Some(site) = site else {
        actions.describe(|| "放置车架需要瞄准附近有足够空间的平地。".into());
        return Subject::Nearby;
    };
    let inventory_revision = model.inventory.revision;
    let ground = site.ground;
    for (slot, _) in slots {
        actions.push(
            Action::Vehicle(VehicleAction::PlaceFrame {
                ground,
                source: slot as u8,
                inventory_revision,
            }),
            || format!("放置车架 · 背包 {}", slot + 1),
        );
    }
    actions.describe(|| format!("放置点 {ground:?}  ·  背包 v{inventory_revision}"));
    Subject::Placement(ground)
}

fn faction(id: u8) -> &'static str {
    match id {
        1 => "河谷救援队",
        2 => "道路工程队",
        _ => "居民",
    }
}

fn offers(model: &Model, panel: &Quote, choices: &mut Choices<'_>) {
    let key = panel.key;
    let serial = panel.serial;
    let expected_inventory_revision = model.inventory.revision;
    choices.describe(|| format!("{}  ·  委托 #{}", faction(panel.faction), serial));
    if let Ok((ledger, actor)) = panel.preview_at(panel.tick) {
        let label = |id| crate::item_name(model, id);
        if let Some(deal) = ledger.terms() {
            let cost = deal.player_pays;
            let reward = deal.player_receives;
            choices.describe(|| {
                format!(
                    "\n交付 {} × {}   获得 {} × {}",
                    label(cost.good.item_id()),
                    cost.quantity,
                    label(reward.good.item_id()),
                    reward.quantity
                )
            });
        }
        for offer in [Trade::Basic, Trade::Trusted] {
            if let Ok(trade) = ledger.preview_trade(panel.tick, offer.into(), actor.reputation) {
                choices.push(
                    Action::Resident(ResidentAction::Trade {
                        panel: key,
                        offer,
                        expected_inventory_revision,
                    }),
                    || {
                        let cost = trade.terms.player_pays;
                        let reward = trade.terms.player_receives;
                        format!(
                            "{} × {} 换 {} × {}",
                            label(cost.good.item_id()),
                            cost.quantity,
                            label(reward.good.item_id()),
                            reward.quantity
                        )
                    },
                );
            }
        }
    }
    match panel.phase {
        Phase::Active {
            holder: Holder::Posted,
            ..
        } => choices.push(
            Action::Resident(ResidentAction::Accept { panel: key, serial }),
            || "接受委托".into(),
        ),
        Phase::Active {
            holder: Holder::Mine { .. },
            ..
        } => choices.push(
            Action::Resident(ResidentAction::Deliver {
                panel: key,
                serial,
                expected_inventory_revision,
            }),
            || "交付物资".into(),
        ),
        Phase::Active { .. } => choices.describe(|| "  ·  已由他人领取".into()),
        Phase::Waiting { .. } => choices.describe(|| "  ·  等待补给".into()),
    }
    choices.push(
        Action::Resident(ResidentAction::Close { panel: key }),
        || "结束对话".into(),
    );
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
