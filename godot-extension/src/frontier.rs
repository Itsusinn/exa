//! Session owns the streams. A button retains its displayed command, including
//! the original source, quote, seat revision or page cursor, until invalidated.
use super::{vector, GameBridge};
use exa_client::{
    presentation::FrontierTarget,
    session::{Interaction, PageTurn, Session, VehicleClick},
};
use exa_protocol::{
    community::{Action, Holder, Panel, Phase, Trade},
    frontier::private::Selection,
    vehicle::{VehicleAction, VehiclePart},
};
use godot::prelude::*;
mod garage;
use garage::Tab;

#[derive(Clone, Copy, PartialEq)]
enum Command {
    Open(Tab),
    Vehicle(VehicleClick),
    Resident(Interaction),
    Page(PageTurn),
}

#[derive(Default)]
pub(super) struct Frontier {
    tab: Tab,
    selected: Option<u64>,
    owner: Option<(u64, u32, u32)>,
    messages: [String; 3],
    commands: Vec<(String, Command)>,
    version: i64,
}

impl Frontier {
    pub fn clear(&mut self) {
        self.owner = None;
        self.tab = Tab::Home;
        self.selected = None;
        self.messages = Default::default();
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.commands.clear();
        self.version = self.version.wrapping_add(1);
    }

    pub fn observe(&mut self, session: &mut Session) {
        let owner = session.frontier_source().and_then(|source| {
            let view = session.model.online()?.private()?;
            Some((source, view.player_id, view.generation))
        });
        if self.owner != owner {
            self.clear();
            self.owner = owner;
        }
        let selected = match session
            .model
            .online()
            .and_then(|s| s.private())
            .and_then(|v| v.selection.as_ref())
        {
            Some(Selection::Vehicle(c)) => Some(c.target.id),
            _ => None,
        };
        if self.selected != selected {
            self.selected = selected;
            self.tab = Tab::Home;
            self.invalidate();
        }
        let events = session.take_frontier_events();
        if let Some((_, reply, _)) = events.vehicle {
            self.messages[0] = receipt("车辆请求", reply.request_id, reply.success, &reply.message);
            if let Some(id) = reply.id {
                self.messages[0] += &format!("  车 #{id}");
                if let Some(revision) = reply.revision {
                    self.messages[0] += &format!(" v{revision}");
                }
            }
        }
        if let Some((_, reply)) = events.resident {
            self.messages[1] = receipt("居民", reply.request_id, reply.success, &reply.message);
        }
        if let Some(page) = events.page {
            self.messages[2] = format!("追踪 #{}  已更新", page.request_id);
        }
    }
}

fn receipt(label: &str, id: u64, ok: bool, message: &str) -> String {
    let result = if ok { "成功" } else { "拒绝" };
    format!("{label} #{id}  {result}  {message}")
}

fn faction(id: u8) -> &'static str {
    match id {
        1 => "河谷救援队",
        2 => "道路工程队",
        _ => "居民",
    }
}

fn offers(session: &Session, panel: &Panel, mut button: impl FnMut(String, Action)) -> String {
    let key = panel.key;
    let serial = panel.serial;
    let model = &session.model;
    let expected_inventory_revision = model.inventory.revision;
    let mut text = format!("{}  ·  委托 #{}", faction(panel.faction), serial);
    if let Ok((ledger, actor)) = panel.preview_at(panel.tick) {
        let label = |id| model.item_label(id);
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
                    Action::Trade {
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
        } => button("接受委托".into(), Action::Accept { panel: key, serial }),
        Phase::Active {
            holder: Holder::Mine { .. },
            ..
        } => button(
            "交付物资".into(),
            Action::Deliver {
                panel: key,
                serial,
                expected_inventory_revision,
            },
        ),
        Phase::Active { .. } => text += "  ·  已由他人领取",
        Phase::Waiting { .. } => text += "  ·  等待补给",
    }
    button("结束对话".into(), Action::Close { panel: key });
    text
}

impl GameBridge {
    fn frontier_target(&self, yaw: f32, pitch: f32) -> Option<FrontierTarget> {
        let model = &self.session.model;
        let state = model.online()?;
        let view = state.private()?;
        let scene = state.scene()?;
        if scene.rows().vehicles().is_empty() && scene.rows().residents().is_empty() {
            return None;
        }
        let preview = scene.preview(&model.terrain, self.movement.position(), yaw, pitch)?;
        preview.target(view.generation, state.transfer()?.next_request_id()?)
    }

    pub(super) fn seat_pending(&self) -> bool {
        self.session
            .model
            .online()
            .and_then(|s| s.transfer())
            .is_some_and(|t| !t.allows_input())
    }

    pub(super) fn frontier_scene(&self) -> VarDictionary {
        let Some(state) = self.session.model.online() else {
            return VarDictionary::new();
        };
        let Some(scene) = state.scene() else {
            return VarDictionary::new();
        };
        let local = state.prediction().map(|p| p.sample());
        let vehicles = scene
            .rows()
            .vehicles()
            .iter()
            .map(|row| {
                let id = row.target.id;
                let (anchor, yaw, hp) = if let Some(sample) = local.filter(|s| s.vehicle_id() == id)
                {
                    let pose = sample.state.pose;
                    // Keep the anchor in the same interpolated frame as the camera.
                    let offset = vector(self.movement.position()) - vector(sample.body.position);
                    (
                        vector(pose.position()) + offset,
                        pose.yaw(),
                        sample.durability(),
                    )
                } else {
                    (vector(row.anchor), row.yaw, row.durability)
                };
                let durability = PackedInt32Array::from(&hp.map(|v| v.map_or(-1, i32::from))[..]);
                let (driver, view) = row.driver.map_or((0, Vector2::ZERO), |d| {
                    (d.player_id, Vector2::new(d.yaw, d.pitch))
                });
                vdict! {
                    "id" => id as i64, "anchor" => anchor, "yaw" => yaw,
                    "driver" => i64::from(driver), "view" => view, "durability" => &durability
                }
                .into_read_only()
                .to_variant()
            })
            .collect::<VarArray>()
            .into_read_only();
        let residents =
            scene
                .rows()
                .residents()
                .iter()
                .map(|row| {
                    vdict! {
                "id" => i64::from(row.id), "position" => vector(row.position), "yaw" => row.yaw,
                "greeting" => row.greeting, "faction" => i32::from(row.faction)
            }.into_read_only().to_variant()
                })
                .collect::<VarArray>()
                .into_read_only();
        vdict! {
            "vehicles" => &vehicles, "residents" => &residents, "driving" => local.is_some(),
            "seat_pending" => self.seat_pending(), "available" => state.private().is_some(),
            "tick" => state.tick().unwrap_or_default() as i64, "ack" => i64::from(self.session.model.last_ack())
        }.into_read_only()
    }
}

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn frontier_hint(&self, yaw: f32, pitch: f32) -> GString {
        match self.frontier_target(yaw, pitch) {
            Some(FrontierTarget::Vehicle(_)) => "车辆",
            Some(FrontierTarget::Resident(_)) => "居民",
            None => "",
        }
        .into()
    }

    #[func]
    fn frontier_close(&mut self) {
        self.frontier.tab = Tab::Home;
        self.frontier.invalidate();
    }

    #[func]
    fn frontier_press(&mut self, version: i64, index: i64) -> bool {
        let Some((source, _, _)) = self.frontier.owner else {
            return false;
        };
        let Some((_, cmd)) = self.frontier.commands.get(index as usize) else {
            return false;
        };
        if version != self.frontier.version {
            return false;
        }
        let result = match *cmd {
            Command::Open(tab) => {
                self.frontier.tab = tab;
                Ok(())
            }
            Command::Vehicle(c) => self.session.request_vehicle(source, c).map(|_| ()),
            Command::Resident(c) => self.session.request_resident(source, c).map(|_| ()),
            Command::Page(c) => self.session.request_page(source, c).map(|_| ()),
        };
        if result.is_err() && matches!(cmd, Command::Vehicle(_)) {
            self.frontier.messages[0].clear();
        }
        if matches!(cmd, Command::Vehicle(_)) && matches!(self.frontier.tab, Tab::Confirm(_)) {
            self.frontier.tab = Tab::Service;
        }
        self.frontier.invalidate();
        if self.seat_pending() {
            self.clear_actions();
        }
        result.is_ok()
    }

    #[func]
    fn frontier_panel(&mut self, yaw: f32, pitch: f32) -> VarDictionary {
        let Some((_, player_id, generation)) = self.frontier.owner else {
            return VarDictionary::new();
        };
        let model = &self.session.model;
        let Some(state) = model.online() else {
            return VarDictionary::new();
        };
        let (Some(view), Some(scene), Some(seat), Some(dialogue)) = (
            state.private(),
            state.scene(),
            state.transfer(),
            state.dialogue(),
        ) else {
            return VarDictionary::new();
        };
        let mut commands = Vec::new();
        let vehicle = |action| {
            Command::Vehicle(VehicleClick {
                player_id,
                generation,
                action,
                rotation: [yaw, pitch],
            })
        };
        let resident = |action| {
            Command::Resident(Interaction {
                player_id,
                generation,
                action,
                yaw,
                pitch,
            })
        };
        let mut description = "靠近并瞄准车辆或居民，按 V 查看。".to_owned();
        if let Some(driver) = seat.driving() {
            description = format!(
                "驾驶中  ·  车辆 #{} v{}\nW / S 前进与倒车    A / D 转向    停稳后下车",
                driver.id, driver.revision
            );
            commands.push((
                "下车".into(),
                vehicle(VehicleAction::Leave { id: driver.id }),
            ));
        } else if let Some(Selection::Vehicle(cargo)) = &view.selection {
            if let Some((row, _)) = scene.vehicle(cargo.target.id) {
                description = garage::panel(
                    &self.session,
                    row,
                    cargo,
                    &mut self.frontier.tab,
                    vehicle,
                    &mut commands,
                );
            }
        } else if let Some(Selection::Resident(panel)) = &view.selection {
            description = offers(&self.session, panel, |label, action| {
                if dialogue.pending_resident().is_none() {
                    commands.push((label, resident(action)))
                }
            });
        } else if let Some(target) = self.frontier_target(yaw, pitch) {
            match target {
                FrontierTarget::Vehicle(target) => {
                    description = format!("车辆 #{} v{}", target.id, target.revision);
                    commands.push((
                        "检查车辆".into(),
                        vehicle(VehicleAction::Inspect { id: target.id }),
                    ));
                }
                FrontierTarget::Resident(id) => {
                    if let Some(row) = scene.rows().resident(id) {
                        description = faction(row.faction).to_owned()
                    }
                    if dialogue.pending_resident().is_none() {
                        commands.push(("与居民交谈".into(), resident(Action::View { id })))
                    }
                }
            }
        } else if model
            .inventory
            .slots
            .iter()
            .flatten()
            .any(|e| e.item_id == VehiclePart::Frame.item_id())
        {
            description = "放置车架需要瞄准附近有足够空间的平地。".into();
            if let Some(site) = scene
                .preview(&model.terrain, self.movement.position(), yaw, pitch)
                .and_then(|p| p.frame_placement())
            {
                let ground = site.ground;
                let inventory_revision = model.inventory.revision;
                description = format!("放置点 {ground:?}  ·  背包 v{inventory_revision}");
                for (slot, item) in model.inventory.slots.iter().enumerate() {
                    if item
                        .as_ref()
                        .is_some_and(|e| e.item_id == VehiclePart::Frame.item_id())
                    {
                        commands.push((
                            format!("放置车架 · 背包 {}", slot + 1),
                            vehicle(VehicleAction::PlaceFrame {
                                ground,
                                source: slot as u8,
                                inventory_revision,
                            }),
                        ));
                    }
                }
            }
        }
        if seat.pending().is_some() {
            commands.retain(|(_, c)| !matches!(c, Command::Vehicle(_) | Command::Open(_)));
        }
        let action_count = commands.len() as i64;
        let mut messages = self.frontier.messages.clone();
        if seat.pending().is_some() {
            messages[0] = "等待车辆回执…".into()
        }
        if dialogue.pending_resident().is_some() {
            messages[1] = "等待居民回执…".into()
        }
        if dialogue.pending_page().is_none() {
            commands.push(("刷新首页".into(), Command::Page(dialogue.first_page())));
            if let Some(next) = dialogue.next_page() {
                commands.push(("下一页".into(), Command::Page(next)))
            }
        } else {
            messages[2] = "等待追踪回执…".into()
        }
        if self.frontier.commands != commands {
            self.frontier.invalidate();
            self.frontier.commands = commands;
        }
        let buttons = self
            .frontier
            .commands
            .iter()
            .map(|(text, _)| text.as_str().to_variant())
            .collect::<VarArray>();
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
        let feedback = messages
            .iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        vdict! {
            "version" => self.frontier.version, "buttons" => &buttons, "action_count" => action_count,
            "tab" => self.frontier.tab.name(), "page" => view.tracking.request_id as i64,
            "tracking_rows" => view.tracking.rows.len() as i64,
            "description" => description.as_str(), "tracking" => tracking.as_str(), "feedback" => feedback.as_str()
        }
    }
}
