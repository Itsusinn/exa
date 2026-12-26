mod connection;
mod containers;
mod crafting;
#[cfg(test)]
mod fixture;
mod online;
mod requests;
mod utility;
pub use crafting::{CraftContext, CraftFailure, CraftPlan};
pub use online::{FrontierEvents, Interaction, PageTurn, SubmitError, VehicleClick, VehicleEffect};
pub use utility::{UtilityHints, UtilityIntent, UtilityPlan, UtilityStatus, UtilityTarget};

use crate::local_server::{Launcher, LocalEvent, LocalServer};
use crate::network_client::{NetworkEvent, QuicSession, Transport};
use connection::Connection;
use exa_client_core::voxel::Client3d;
use exa_protocol::*;
use exa_simulation::{equipment, grid::Grid, step_in_grid};
use requests::{Assembly, Design, Route};

pub type Model = Client3d;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PipePlanKey {
    start: PipeAnchor,
    end: PipeAnchor,
    terrain: u64,
    geometry: u64,
}

pub struct Session {
    pub model: Client3d,
    connection: Connection,
    containers: containers::Containers,
    launcher: Option<Launcher>,
    pub address: String,
    pub name: String,
    pub identity_path: std::path::PathBuf,
    pub certificate: String,
    pub status: String,
    pub generation: u64,
    pub(crate) motion_revision: u64,
    frontier_events: FrontierEvents,
    pub distant_mesher: crate::distant::Mesher,
    pub equipment_axis: u8,
    pub tank_size: TankSize,
    pub column_design: Option<ColumnDesign>,
    assembly: Assembly,
    provision_request: Option<(u32, u64)>,
    craft: crafting::Requests,
    utility_status: UtilityStatus,
    utility_login: std::sync::Arc<()>,
    design: Design,
    pub distillation_message: String,
    // A full send queue can delay cancellation beyond closing the panel.
    distillation_cancel_pending: Option<u64>,
    route: Route,
    pub pipe_target: Option<PipeAnchor>,
    pub pipe_status: String,
    pub pipe_plan: Vec<([i32; 3], [u8; 2])>,
    pub pipe_plan_revision: u64,
    pipe_plan_key: Option<PipePlanKey>,
    pub local_error: bool,
    retired_transports: Vec<Box<dyn Transport>>,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            model: Client3d::default(),
            connection: Connection::Offline,
            containers: Default::default(),
            launcher: None,
            address: "127.0.0.1:9876".into(),
            name: "Explorer".into(),
            identity_path: crate::identity::default_path(),
            certificate: "save/server.cert.der".into(),
            status: "Connect to explore the 3D world.".into(),
            generation: 0,
            motion_revision: 0,
            frontier_events: FrontierEvents::default(),
            distant_mesher: crate::distant::Mesher::default(),
            equipment_axis: 0,
            tank_size: TankSize::default(),
            column_design: None,
            assembly: Assembly::Idle,
            provision_request: None,
            craft: Default::default(),
            utility_status: UtilityStatus::Idle,
            utility_login: Default::default(),
            design: Design::Closed,
            distillation_message: String::new(),
            distillation_cancel_pending: None,
            route: Route::Off,
            pipe_target: None,
            pipe_status: String::new(),
            pipe_plan: vec![],
            pipe_plan_revision: 0,
            pipe_plan_key: None,
            local_error: false,
            retired_transports: Vec::new(),
        }
    }
}
impl Session {
    #[cfg(test)]
    pub(crate) fn attach_test_transport(&mut self, t: impl Transport + 'static) {
        self.connection = Connection::remote(t);
    }

    pub fn with_launcher(launcher: Launcher) -> Self {
        Self {
            launcher: Some(launcher),
            ..Self::default()
        }
    }

    pub fn start_singleplayer(&mut self, path: std::path::PathBuf) {
        self.start_singleplayer_mode(path, GameMode::Sandbox);
    }

    pub fn start_singleplayer_mode(&mut self, path: std::path::PathBuf, mode: GameMode) {
        self.disconnect();
        if self.local_running() {
            return;
        }
        self.local_error = false;
        let Some(launch) = self.launcher else {
            self.local_error = true;
            self.status = "当前客户端未配置单人服务。".into();
            return;
        };
        match launch(path, mode) {
            Ok(server) => {
                self.connection = Connection::Starting(server);
                self.status = "正在启动单人世界…".into();
            }
            Err(e) => {
                self.local_error = true;
                self.status = format!("单人游戏启动失败：{e:#}");
            }
        }
    }

    pub fn connect(&mut self) {
        self.disconnect();
        if self.local_running() {
            return;
        }
        self.local_error = false;
        let result = (|| -> anyhow::Result<QuicSession> {
            QuicSession::connect_file_identity(
                self.address.parse()?,
                self.name.clone(),
                self.certificate.clone(),
                self.identity_path.clone(),
            )
        })();
        match result {
            Ok(t) => {
                self.connection = Connection::remote(t);
                self.status = "Connecting...".into();
            }
            Err(e) => self.status = format!("Connection failed: {e:#}"),
        }
    }
    pub fn disconnect(&mut self) {
        self.stop_connection();
        self.model = Client3d::default();
        self.reset_world();
        self.containers = Default::default();
        self.status = if self.local_running() {
            "正在保存并关闭单人世界…"
        } else {
            "Disconnected"
        }
        .into();
    }

    // Also used when a new Welcome arrives on the same transport. Keep request
    // counters monotone until that transport is retired.
    fn reset_world(&mut self) {
        self.reset_containers();
        self.frontier_events = FrontierEvents::default();
        self.provision_request = None;
        self.craft = Default::default();
        self.utility_login = Default::default();
        self.utility_status = UtilityStatus::Idle;
        self.generation += 1;
        self.distant_mesher.reset();
        self.equipment_axis = 0;
        self.tank_size = TankSize::default();
        self.column_design = None;
        self.clear_assembly();
        self.clear_distillation();
        self.distillation_cancel_pending = None;
        self.clear_pipe_route();
    }

    pub fn tick(&mut self) {
        self.retired_transports
            .retain(|transport| !transport.finished());
        self.poll_local();
        for _ in 0..256 {
            let Some(event) = self.connection.poll() else {
                break;
            };
            if let Err(reason) =
                event.and_then(|(source, message)| self.receive_message(source, message))
            {
                self.local_error |= self.local_running();
                self.disconnect();
                self.status = reason;
                break;
            }
            // Drain before another message can overwrite a terminal reply.
            self.apply_replies();
            if self.model.ready {
                self.status = "Connected / 3D world".into();
            }
        }
        let _ = self.flush_container_close();
        self.flush_container_marker();
        self.flush_distillation_cancel();
        self.distant_mesher.pump(&mut self.model, self.generation);
    }

    fn apply_replies(&mut self) {
        if let Some(reply) = self.model.pipe_reply.take() {
            self.accept_pipe_reply(reply);
        }
        if let Some(reply) = self.model.assembly_reply.take() {
            self.accept_assembly_reply(reply);
        }
        if let Some(reply) = self.model.distillation_reply.take() {
            self.accept_distillation_reply(reply);
        }
    }
    pub fn open_distillation(&mut self) -> bool {
        if !self.model.ready || self.demo() || self.model.hp <= 0 {
            return false;
        }
        if !self.distillation_open() {
            self.design = Design::Idle { last: None };
        }
        true
    }
    fn clear_distillation(&mut self) {
        self.design = Design::Closed;
        self.distillation_message.clear();
        self.model.distillation_reply = None;
    }
    pub fn close_distillation(&mut self) {
        self.cancel_distillation();
        self.clear_distillation();
    }
    fn flush_distillation_cancel(&mut self) {
        if let (Some(request_id), Some(transport)) = (
            self.distillation_cancel_pending,
            self.connection.transport(),
        ) {
            if transport
                .send(ClientMessage::Distillation(DistillationCommand::Cancel {
                    request_id,
                }))
                .is_ok()
            {
                self.distillation_cancel_pending = None;
            }
        }
    }
    pub fn cancel_distillation(&mut self) {
        if let Some(id) = self.design.active() {
            self.distillation_cancel_pending = Some(id);
        }
        if self.distillation_open() {
            self.design = Design::Idle {
                last: self.distillation_spec().cloned(),
            };
        }
        self.distillation_message = "已取消请求。".into();
        self.flush_distillation_cancel();
    }
    pub fn calculate_distillation(&mut self, spec: DistillationSpec) -> bool {
        if !self.distillation_open() || !self.model.ready || self.demo() || self.model.hp <= 0 {
            return false;
        }
        self.flush_distillation_cancel();
        if self.distillation_cancel_pending.is_some() {
            self.distillation_message = "等待取消请求进入发送队列，请稍后重试。".into();
            return false;
        }
        if !spec.valid() {
            self.distillation_message = "参数超出计算器支持范围，请检查输入。".into();
            return false;
        }
        if self.distillation_pending() {
            self.distillation_message = "请等待当前计算，或先取消。".into();
            return false;
        }
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.distillation.prepare(wire) else {
            self.distillation_message = "计算请求编号已用尽，请重连。".into();
            return false;
        };
        let request_id = request.id();
        match request.send(ClientMessage::Distillation(
            DistillationCommand::Calculate {
                request_id,
                spec: spec.clone(),
            },
        )) {
            Ok(request_id) => {
                self.design = Design::Computing {
                    id: request_id,
                    spec,
                    progress: None,
                };
                self.distillation_message.clear();
                true
            }
            Err(error) => {
                self.distillation_message = error;
                false
            }
        }
    }
    fn accept_distillation_reply(&mut self, reply: DistillationReply) {
        if self.design.receive(reply) {
            self.distillation_message.clear();
        }
    }
    pub fn clear_assembly(&mut self) {
        self.assembly = Assembly::Idle;
        self.model.assembly_reply = None;
    }

    fn accept_assembly_reply(&mut self, reply: AssemblyReport) {
        if self.assembly.matches(&reply) && reply.valid() {
            // A reported assembly can still be invalidated by the authority.
            self.assembly = Assembly::Report(reply);
        }
    }

    pub fn check_assembly(&mut self, id: u64, revision: u64, yaw: f32, pitch: f32) {
        if !self.model.ready || self.demo() {
            return;
        }
        let generation = self.life_generation();
        let Some((wire, ids)) = self.connection.request_sender() else {
            return;
        };
        let Some(request) = ids.assembly.prepare(wire) else {
            self.model.container_error = "结构检查请求编号已用尽，请重连。".into();
            return;
        };
        let request_id = request.id();
        match request.send(ClientMessage::Equipment(
            generation,
            EquipmentCommand::CheckAssembly {
                request_id,
                id,
                revision,
                yaw,
                pitch,
            },
        )) {
            Ok(request_id) => {
                self.assembly = Assembly::Checking {
                    master: id,
                    request_id,
                };
            }
            Err(error) => self.model.container_error = error,
        }
    }
    fn clear_pipe_route(&mut self) {
        self.route = Route::Off;
        self.pipe_target = None;
        self.pipe_plan.clear();
        self.pipe_plan_key = None;
        self.pipe_status.clear();
        self.pipe_plan_revision = self.pipe_plan_revision.wrapping_add(1);
    }

    fn send_pipe(&mut self, make: impl FnOnce(u64) -> EquipmentCommand) -> bool {
        let generation = self.life_generation();
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.pipe.prepare(wire) else {
            self.pipe_status = "铺管请求编号已用尽，请重连。".into();
            return false;
        };
        let id = request.id();
        let command = make(id);
        let next = match &command {
            EquipmentCommand::BeginPipe { .. } => Route::Starting(id),
            EquipmentCommand::LayPipe { start, .. } => Route::Laying { id, start: *start },
            EquipmentCommand::CancelPipe { .. } => Route::Cancelling(id),
            _ => return false,
        };
        match request.send(ClientMessage::Equipment(generation, command)) {
            Ok(_) => {
                self.route = next;
                true
            }
            Err(error) => {
                self.pipe_status = error;
                false
            }
        }
    }

    pub fn toggle_pipe_mode(&mut self) {
        if self.pipe_mode() {
            self.cancel_pipe_route();
            return;
        }
        if !self.model.ready
            || self.demo()
            || self.selected_equipment() != Some(EquipmentKind::Pipe)
        {
            self.pipe_status = "请先选择快捷栏中的管道。".into();
            return;
        }
        self.clear_pipe_route();
        self.route = Route::Selecting;
        self.pipe_status = "铺管：右键选择空闲接口；Esc / P 取消。".into();
    }

    pub fn cancel_pipe_route(&mut self) {
        if matches!(self.route, Route::Cancelling(_)) {
            return;
        }
        let active = self.pipe_mode();
        self.clear_pipe_route();
        if active && self.model.ready {
            // A newer cancellation supersedes a queued begin/lay response. Never
            // retry a timed-out lay automatically: the authority may have committed it.
            self.send_pipe(|request_id| EquipmentCommand::CancelPipe { request_id });
        }
    }

    fn accept_pipe_reply(&mut self, reply: PipeRouteReply) {
        let Some(next) = self.route.receive(&reply) else {
            return;
        };
        if reply.stage != PipeRouteStage::Started {
            self.clear_pipe_route();
        }
        self.route = next;
        self.pipe_plan_key = None;
        self.pipe_status = reply.message;
    }

    pub fn update_pipe_route(&mut self, yaw: f32, pitch: f32) {
        if !self.pipe_mode() {
            return;
        }
        if !self.model.ready
            || self.model.hp <= 0
            || self.selected_equipment() != Some(EquipmentKind::Pipe)
        {
            self.cancel_pipe_route();
            return;
        }
        if let Some(start) = self.pipe_start() {
            let too_far = self
                .model
                .terrain
                .equipment
                .get(&start.id)
                .is_none_or(|device| {
                    equipment::ports(device)
                        .get(usize::from(start.port))
                        .is_none_or(|port| {
                            exa_simulation::distance(port.position, self.model.body.position)
                                > PIPE_START_RANGE
                        })
                });
            if too_far {
                self.cancel_pipe_route();
                return;
            }
        }
        if self.pipe_pending().is_some() {
            return;
        }
        let target = exa_simulation::pipe_route::resolve_anchor(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        );
        self.pipe_target = target.as_ref().ok().copied();
        let Some(start) = self.pipe_start() else {
            return;
        };
        let end = match target {
            Ok(anchor) => anchor,
            Err(error) => {
                if !self.pipe_plan.is_empty() {
                    self.pipe_plan_revision = self.pipe_plan_revision.wrapping_add(1);
                }
                self.pipe_plan.clear();
                self.pipe_plan_key = None;
                self.pipe_status = error;
                return;
            }
        };
        let key = PipePlanKey {
            start,
            end,
            terrain: self.model.revision,
            geometry: self.model.equipment_geometry_revision,
        };
        if self.pipe_plan_key.as_ref() == Some(&key) {
            return;
        }
        self.pipe_plan_key = Some(key);
        self.pipe_plan_revision = self.pipe_plan_revision.wrapping_add(1);
        self.pipe_plan.clear();
        match exa_simulation::pipe_route::plan(&self.model.terrain, start, end).and_then(|cells| {
            let ends =
                exa_simulation::pipe_route::validate(&self.model.terrain, start, end, &cells)?;
            Ok(cells.into_iter().zip(ends).collect::<Vec<_>>())
        }) {
            Ok(plan) => {
                self.pipe_status = if plan.is_empty() {
                    "两个接口已相接，无需新管段。".into()
                } else {
                    format!("铺管：{} 段，右键提交；Esc / P 取消。", plan.len())
                };
                self.pipe_plan = plan;
            }
            Err(error) => self.pipe_status = error,
        }
    }

    pub fn click_pipe_route(&mut self, yaw: f32, pitch: f32) {
        self.update_pipe_route(yaw, pitch);
        // Revalidation may itself cancel the tool. Never send Begin after Cancel.
        match self.route {
            Route::Routing { start, .. } => {
                let Some(end) = self.pipe_target else {
                    return;
                };
                if self.pipe_plan.is_empty() {
                    return;
                }
                let cells = self.pipe_plan.iter().map(|(cell, _)| *cell).collect();
                let inventory_revision = self.model.inventory.revision;
                if self.send_pipe(|request_id| EquipmentCommand::LayPipe {
                    request_id,
                    start,
                    end,
                    cells,
                    yaw,
                    pitch,
                    inventory_revision,
                }) {
                    self.pipe_status = "等待服务端确认整条管路… Esc / P 取消草稿。".into();
                }
            }
            Route::Selecting => {
                let sent = self.send_pipe(|request_id| EquipmentCommand::BeginPipe {
                    request_id,
                    yaw,
                    pitch,
                });
                if sent {
                    self.pipe_status = "等待服务端确认起点… Esc / P 取消。".into();
                }
            }
            _ => {}
        }
    }

    pub fn input(&mut self, input: PlayerInput) {
        if self.input_paused() {
            return;
        }
        if self.demo() {
            let obstacles: Vec<_> = self
                .model
                .actors
                .iter()
                .filter(|a| a.id != self.model.player_id)
                .map(|a| a.position)
                .collect();
            step_in_grid(&mut self.model.body, input, &self.model.terrain, &obstacles);
        } else if let Some(t) = self.connection.transport() {
            if let Err(e) = self.model.input(input, |m| t.send(m)) {
                self.status = e;
            }
        }
    }
    fn life_generation(&self) -> u32 {
        self.model
            .survival
            .as_ref()
            .map_or(0, |s| s.life.generation)
    }

    /// Only a matching life and a published owner receipt can settle a supply request.
    /// A later rest or bandage response can supersede it in the same snapshot.
    pub fn provision_pending(&self) -> bool {
        self.provision_request.is_some_and(|(life, id)| {
            self.model
                .survival
                .as_ref()
                .is_some_and(|s| s.life.generation == life && s.needs.request_id < id)
        })
    }

    pub fn needs(&mut self, action: NeedsAction) -> bool {
        let generation = self.life_generation();
        let provision = matches!(
            action,
            NeedsAction::Claim | NeedsAction::Use { .. } | NeedsAction::Gather { .. }
        );
        if !self.model.ready
            || self.model.dead()
            || generation == 0
            || provision && self.provision_pending()
        {
            return false;
        }
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.needs.prepare(wire) else {
            return false;
        };
        let message = ClientMessage::Needs(NeedsRequest {
            player_id: self.model.player_id,
            generation,
            request_id: request.id(),
            revision: self.model.inventory.revision,
            action,
        });
        match request.send(message) {
            Ok(request_id) => {
                if provision {
                    self.provision_request = Some((generation, request_id));
                }
                true
            }
            Err(e) => {
                self.model.container_error = e;
                false
            }
        }
    }

    pub fn gather_target(&self, yaw: f32, pitch: f32) -> Option<NeedsAction> {
        let (target, expected) =
            equipment::gather_target(&self.model.terrain, self.model.body.position, yaw, pitch)?;
        Some(NeedsAction::Gather {
            target,
            expected,
            yaw,
            pitch,
        })
    }

    pub fn new_character(&mut self) -> bool {
        let Some(view) = &self.model.survival else {
            return false;
        };
        self.model.ready
            && view.life.died_at.is_some()
            && self.connection.transport().is_some_and(|t| {
                t.send(ClientMessage::NewCharacter {
                    generation: view.life.generation,
                })
                .is_ok()
            })
    }
    pub fn chat(&mut self, text: String) {
        if let Some(t) = self.connection.transport() {
            if let Err(e) = t.send(ClientMessage::Chat3d { text }) {
                self.status = e;
            }
        }
    }
    pub fn inventory(&mut self, command: InventoryCommand) {
        self.try_inventory(command);
    }

    /// This confirms enqueueing on the current connection only. Snapshots update authoritative inventory.
    pub fn try_inventory(&mut self, command: InventoryCommand) -> bool {
        let Some(t) = self.connection.transport() else {
            return false;
        };
        if let Err(e) = t.send(ClientMessage::Inventory(self.life_generation(), command)) {
            self.model.container_error = e;
            return false;
        }
        true
    }
    pub fn container_target(&self, yaw: f32, pitch: f32) -> Option<[i32; 3]> {
        exa_simulation::targeted_container(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        )
    }
    pub fn block_target(&self, yaw: f32, pitch: f32) -> Option<[i32; 3]> {
        exa_simulation::targeting::target_block(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        )
        .map(|hit| hit.position)
    }
    pub fn edit_block(&mut self, yaw: f32, pitch: f32, place: bool) {
        if place
            && self
                .selected_equipment()
                .is_some_and(EquipmentKind::is_column)
            && self.column_design.is_none()
        {
            self.model.container_error = "请按 J 准备塔体设计并用于建造。".into();
            return;
        }
        if !self.model.ready || self.demo() {
            return;
        }
        if let Some(hit) =
            equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch)
        {
            let command = if place {
                self.selected_equipment()
                    .map(|kind| EquipmentCommand::Place {
                        column_design: kind
                            .is_column()
                            .then(|| self.column_design.clone())
                            .flatten(),
                        target: hit.position,
                        yaw,
                        pitch,
                        kind,
                        tank_size: matches!(kind, EquipmentKind::Tank | EquipmentKind::Vessel)
                            .then_some(self.tank_size),
                        axis: if kind == EquipmentKind::PipeRack {
                            if self.equipment_axis == 2 {
                                2
                            } else {
                                0
                            }
                        } else if kind.axis_count() > 1 {
                            self.equipment_axis % kind.axis_count()
                        } else {
                            0
                        },
                        inventory_revision: self.model.inventory.revision,
                        slot: self.model.inventory.selected,
                    })
            } else {
                hit.equipment
                    .and_then(|id| self.model.terrain.equipment.get(&id))
                    .map(|device| EquipmentCommand::Remove {
                        id: device.id,
                        revision: device.revision,
                        yaw,
                        pitch,
                        inventory_revision: self.model.inventory.revision,
                    })
            };
            if let Some(command) = command {
                if let Some(t) = self.connection.transport() {
                    if let Err(e) =
                        t.send(ClientMessage::Equipment(self.life_generation(), command))
                    {
                        self.model.container_error = e;
                    }
                }
                return;
            }
        }
        let Some(hit) = exa_simulation::targeting::target_block(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        ) else {
            // No edit packet will reach the server for an empty ray.
            if let Some(rest) = self.model.survival.as_ref().and_then(|s| s.needs.rest) {
                self.needs(NeedsAction::CancelRest {
                    action_id: rest.action_id,
                });
            }
            if let Some(d) = self.model.survival.as_ref().and_then(|s| s.needs.dressing) {
                self.needs(NeedsAction::CancelBandage {
                    action_id: d.action_id,
                });
            }
            self.model.container_error = match self.interrupt_craft_for_edit() {
                Ok(()) => "未瞄准可操作的方块。".into(),
                Err(error) => error.to_string(),
            };
            return;
        };
        let command = BlockEdit {
            target: hit.position,
            expected: self.model.terrain.get(hit.position),
            yaw,
            pitch,
            place,
            slot: self.model.inventory.selected,
            inventory_revision: self.model.inventory.revision,
        };
        if let Some(t) = self.connection.transport() {
            if let Err(e) = t.send(ClientMessage::EditBlock(self.life_generation(), command)) {
                self.model.container_error = e;
            }
        }
    }
    pub fn selected_equipment(&self) -> Option<EquipmentKind> {
        self.model
            .inventory
            .slots
            .get(self.model.inventory.selected as usize)
            .and_then(Option::as_ref)
            .and_then(|item| EquipmentKind::from_item(&item.item_id))
    }

    pub fn configure_equipment(&mut self, command: EquipmentCommand) -> bool {
        if !self.model.ready || self.demo() || matches!(command, EquipmentCommand::Utility(_)) {
            return false;
        }
        let Some(transport) = self.connection.transport() else {
            return false;
        };
        match transport.send(ClientMessage::Equipment(self.life_generation(), command)) {
            Ok(()) => true,
            Err(error) => {
                self.model.container_error = error;
                false
            }
        }
    }

    pub fn set_unit_enabled(
        &mut self,
        id: u64,
        revision: u64,
        enabled: bool,
        yaw: f32,
        pitch: f32,
    ) -> bool {
        if !self.model.ready || self.demo() {
            return false;
        }
        let generation = self.life_generation();
        let Some((wire, ids)) = self.connection.request_sender() else {
            return false;
        };
        let Some(request) = ids.unit.prepare(wire) else {
            self.model.container_error = "单元控制请求编号已用尽，请重连。".into();
            return false;
        };
        let request_id = request.id();
        match request.send(ClientMessage::Equipment(
            generation,
            EquipmentCommand::SetUnitEnabled {
                request_id,
                id,
                revision,
                yaw,
                pitch,
                enabled,
            },
        )) {
            Ok(_) => true,
            Err(error) => {
                self.model.container_error = error;
                false
            }
        }
    }

    pub fn equipment_target(&self, yaw: f32, pitch: f32) -> Option<&Equipment> {
        if !self.model.ready || self.demo() {
            return None;
        }
        let hit = equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch)?;
        self.model.terrain.equipment.get(&hit.equipment?)
    }

    /// Local feedback only: the server repeats all reach, occupancy and inventory checks.
    pub fn equipment_preview(&self, yaw: f32, pitch: f32) -> Option<(Equipment, &'static str)> {
        let hit = equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch)?;
        self.equipment_preview_at(hit)
    }

    /// Reuse a current-frame static hit without changing placement or authorizing an edit.
    pub fn equipment_preview_at(
        &self,
        hit: equipment::WorldHit,
    ) -> Option<(Equipment, &'static str)> {
        if !self.model.ready || self.demo() {
            return None;
        }
        let kind = self.selected_equipment()?;
        if kind.is_column() && self.column_design.is_none() {
            return None;
        }
        let device = Equipment {
            id: 1,
            revision: 0,
            kind,
            tank_size: matches!(kind, EquipmentKind::Tank | EquipmentKind::Vessel)
                .then_some(self.tank_size),
            column_design: kind
                .is_column()
                .then(|| self.column_design.clone())
                .flatten(),
            origin: equipment::placement_origin_configured(
                hit,
                kind,
                Some(self.tank_size),
                self.column_design.as_ref(),
            ),
            axis: if kind == EquipmentKind::PipeRack {
                if self.equipment_axis == 2 {
                    2
                } else {
                    0
                }
            } else if kind.axis_count() > 1 {
                self.equipment_axis % kind.axis_count()
            } else {
                0
            },
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            utility: kind.initial_utility(),
            opening: 1.0,
            pump_reversed: false,
            thermal: matches!(
                kind,
                EquipmentKind::HeatExchanger | EquipmentKind::Condenser | EquipmentKind::Reboiler
            )
            .then(ThermalSettings::default),
            pipe_ends: None,
            reading: None,
        };
        let cells = equipment::occupied_cells(&device);
        let mut reason = "";
        if !device.valid() {
            reason = "超出世界边界";
        } else if cells.iter().any(|p| self.model.terrain.get(*p) != AIR) {
            reason = "位置被占用或尚未加载";
        } else if self.model.terrain.equipment.conflicts(&device) {
            reason = "位置已有设备";
        } else {
            let boxes = equipment::collision_boxes(&device);
            let overlaps = |p: [f32; 3]| {
                boxes.iter().any(|b| {
                    p[0] + exa_simulation::RADIUS > b.min[0]
                        && p[0] - exa_simulation::RADIUS < b.max[0]
                        && p[1] + exa_simulation::HEIGHT > b.min[1]
                        && p[1] < b.max[1]
                        && p[2] + exa_simulation::RADIUS > b.min[2]
                        && p[2] - exa_simulation::RADIUS < b.max[2]
                })
            };
            if overlaps(self.model.body.position)
                || self
                    .model
                    .actors
                    .iter()
                    .any(|a| a.id != self.model.player_id && overlaps(a.position))
            {
                reason = "位置与角色重叠";
            } else if self
                .model
                .ground_items()
                .iter()
                .any(|item| cells.contains(&item.position.map(|p| p.floor() as i32)))
            {
                reason = "请先拾取地面物品";
            }
        }
        Some((device, reason))
    }
    pub fn load_demo(&mut self) {
        self.disconnect();
        if self.local_running() {
            return;
        }
        self.local_error = false;
        self.connection = Connection::Demo;
        self.status = "Offline 3D walkthrough / connect for combat and multiplayer".into();
        let mut grid = Grid::empty();
        for z in 0..64 {
            for x in 0..64 {
                for y in 0..=6 {
                    grid.set([x, y, z], if y == 6 { GRASS } else { DIRT });
                }
            }
        }
        for z in 18..=26 {
            for x in 23..=34 {
                grid.set([x, 6, z], PLANK);
                if x == 23 || x == 34 || z == 18 {
                    for y in 7..11 {
                        grid.set([x, y, z], STONE);
                    }
                }
                if z < 21 {
                    grid.set([x, 11, z], PLANK);
                }
            }
        }
        for i in 0..4 {
            for y in 7..=7 + i {
                grid.set([36, y, 27 - i], STONE);
            }
        }
        for (x, z) in [(20, 30), (40, 20), (42, 35), (20, 17), (15, 26), (37, 14)] {
            for y in 7..12 {
                grid.set([x, y, z], WOOD);
            }
            for y in 10..14 {
                for dx in -2..=2 {
                    for dz in -2..=2 {
                        grid.set([x + dx, y, z + dz], LEAVES);
                    }
                }
            }
        }
        self.model.apply(ServerMessage::Welcome3d {
            player_id: 1,
            seed: 0,
            rotation: [0.0, -0.1],
        });
        for origin in Grid::origins() {
            self.model.apply(ServerMessage::Chunk3d {
                origin,
                blocks: grid.chunk(origin),
            });
        }
        if let Ok(items) = exa_catalog::registry() {
            // Offline demo has no network login or clock and never receives recipes.
            self.model.item_registry = Some(items.clone());
        }
        self.model.apply_legacy_snapshot(Snapshot3d {
            survival: None,
            flying: false,
            seq: 0,
            body: Body {
                position: [28.5, 7.0, 32.5],
                grounded: true,
                ..Default::default()
            },
            actors: vec![Actor3d {
                id: 2,
                kind: 1,
                position: [31.5, 7.0, 25.5],
                yaw: 0.0,
                hp: 30,
                max_hp: 30,
            }],
            items: vec![GroundItem3d {
                instance: None,
                id: 1,
                position: [27.0, 7.0, 29.0],
                item_id: "exa:supplies".into(),
            }],
            hp: 100,
            inventory: PlayerInventory::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distillation_send_cancel_retry_and_late_results_obey_session_lifetime() {
        let mut session = Session::default();
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        assert!(session.needs(NeedsAction::Claim));
        assert!(session.open_distillation());
        assert!(!session.calculate_distillation(DistillationSpec::default()));
        assert!(!session.distillation_pending());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Needs(_))
        ));
        assert!(session.calculate_distillation(DistillationSpec::default()));
        assert_eq!(session.design.active(), Some(1));
        session.close_distillation();
        assert!(!session.distillation_open() && !session.distillation_pending());
        assert_eq!(session.distillation_cancel_pending, Some(1));
        assert!(session.open_distillation());
        assert!(!session.calculate_distillation(DistillationSpec::default()));
        assert!(session.design.active().is_none());
        session.close_distillation();
        session.accept_distillation_reply(DistillationReply {
            request_id: 1,
            status: DistillationStatus::Failed,
            message: "late".into(),
            result: None,
        });
        assert!(session.distillation_reply().is_none());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Distillation(
                DistillationCommand::Calculate { request_id: 1, .. }
            ))
        ));
        session.tick();
        assert!(session.distillation_cancel_pending.is_none());
        assert_eq!(
            peer.outgoing.try_recv().unwrap(),
            ClientMessage::Distillation(DistillationCommand::Cancel { request_id: 1 })
        );
        assert!(session.open_distillation());
        assert!(session.calculate_distillation(DistillationSpec::default()));
        assert_eq!(session.design.active(), Some(2));
        session.accept_distillation_reply(DistillationReply {
            request_id: 1,
            status: DistillationStatus::Failed,
            message: "older request".into(),
            result: None,
        });
        assert!(session.distillation_pending() && session.distillation_reply().is_none());
        session.accept_distillation_reply(DistillationReply {
            request_id: 2,
            status: DistillationStatus::Failed,
            message: "current failure".into(),
            result: None,
        });
        assert!(!session.distillation_pending());
        session.accept_distillation_reply(DistillationReply {
            request_id: 2,
            status: DistillationStatus::Running,
            message: "late running".into(),
            result: None,
        });
        assert_eq!(
            session.distillation_reply().unwrap().status,
            DistillationStatus::Failed
        );
        session.disconnect();
        assert!(!session.distillation_open() && session.distillation_reply().is_none());
        assert!(
            session.distillation_spec().is_none() && session.distillation_cancel_pending.is_none()
        );
        assert!(session.connection.request_ids().is_none());
    }

    #[test]
    fn distillation_invalid_input_and_demo_do_not_create_jobs() {
        let mut session = Session {
            connection: Connection::remote(Queue { fail: false }),
            ..Default::default()
        };
        assert!(!session.open_distillation());
        session.model.ready = true;
        session.connection = Connection::Demo;
        assert!(!session.open_distillation());
        session.connection = Connection::remote(Queue { fail: false });
        assert!(session.open_distillation());
        let spec = DistillationSpec {
            feed_tray: 0,
            ..Default::default()
        };
        assert!(!session.calculate_distillation(spec));
        assert!(!session.distillation_pending());
        assert_eq!(
            session
                .connection
                .request_ids()
                .unwrap()
                .distillation
                .last(),
            0
        );
        session.model.hp = 0;
        assert!(!session.calculate_distillation(DistillationSpec::default()));
    }

    #[test]
    fn assembly_replies_ignore_closed_panels_old_requests_and_other_masters() {
        let report = |request_id, master_id, status| AssemblyReport {
            master_kind: EquipmentKind::HeatExchanger,
            request_id,
            master_id,
            status,
            lines: vec![],
            message: "check".into(),
        };
        let mut session = Session {
            assembly: Assembly::Checking {
                master: 3,
                request_id: 4,
            },
            ..Default::default()
        };
        session.accept_assembly_reply(report(3, 3, AssemblyStatus::Rejected));
        session.accept_assembly_reply(report(4, 2, AssemblyStatus::Rejected));
        assert!(session.assembly_report().is_none() && session.assembly_pending());
        session.accept_assembly_reply(report(4, 3, AssemblyStatus::Rejected));
        assert!(!session.assembly_pending());
        session.accept_assembly_reply(report(4, 3, AssemblyStatus::Stale));
        assert_eq!(
            session.assembly_report().unwrap().status,
            AssemblyStatus::Stale
        );
        session.clear_assembly();
        session.accept_assembly_reply(report(4, 3, AssemblyStatus::Stale));
        assert!(session.assembly_report().is_none());
        session.tank_size = TankSize {
            diameter: 6,
            height: 12,
        };
        session.disconnect();
        assert_eq!(session.tank_size, TankSize::default());
        assert!(session.connection.request_ids().is_none());
    }
    struct Incoming(std::collections::VecDeque<ServerMessage>);
    impl Transport for Incoming {
        fn send(&self, _: ClientMessage) -> Result<(), String> {
            Ok(())
        }
        fn poll(&mut self) -> Option<NetworkEvent> {
            self.0.pop_front().map(NetworkEvent::Message)
        }
    }

    #[test]
    fn terminal_result_survives_late_progress_in_the_same_frame() {
        let reply = |status| {
            ServerMessage::Distillation(DistillationReply {
                request_id: 1,
                status,
                message: "test".into(),
                result: None,
            })
        };
        let mut session = Session::default();
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        peer.push(reply(DistillationStatus::Failed));
        peer.push(reply(DistillationStatus::Running));
        assert!(session.open_distillation());
        assert!(session.calculate_distillation(DistillationSpec::default()));
        session.tick();
        assert!(!session.distillation_pending());
        assert_eq!(
            session.distillation_reply().unwrap().status,
            DistillationStatus::Failed
        );
    }

    #[test]
    fn welcome_invalidates_requests_without_reusing_ids_on_the_same_transport() {
        let mut session = Session::default();
        session.attach_test_transport(Incoming(
            [ServerMessage::Welcome3d {
                player_id: 9,
                seed: 1,
                rotation: [0.0; 2],
            }]
            .into(),
        ));
        session.model.ready = true;
        assert!(session.send_pipe(|request_id| EquipmentCommand::BeginPipe {
            request_id,
            yaw: 0.,
            pitch: 0.,
        }));
        session.check_assembly(2, 0, 0.0, 0.0);
        assert!(session.open_distillation());
        assert!(session.calculate_distillation(DistillationSpec::default()));
        session.tick();
        assert!(
            !session.pipe_mode() && !session.assembly_pending() && !session.distillation_open()
        );
        let ids = session.connection.request_ids().unwrap();
        assert_eq!(
            (
                ids.pipe.last(),
                ids.assembly.last(),
                ids.distillation.last()
            ),
            (1, 1, 1)
        );
        assert!(session.connected() && !session.model.ready);
    }

    #[test]
    fn final_assembly_id_survives_queue_rejection_and_exhaustion_is_stream_local() {
        let mut session = Session::default();
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        let max = i64::MAX as u64;
        let (_, ids) = session.connection.request_sender().unwrap();
        ids.assembly.observe(max - 1);
        assert!(session.needs(NeedsAction::Claim));
        session.check_assembly(3, 0, 0., 0.);
        assert!(!session.assembly_pending());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Needs(NeedsRequest { request_id: 1, .. }))
        ));
        session.check_assembly(3, 0, 0., 0.);
        assert!(session.assembly_pending());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Equipment(
                1,
                EquipmentCommand::CheckAssembly { request_id, .. }
            )) if request_id == max
        ));
        session.check_assembly(4, 0, 0., 0.);
        assert_eq!(
            session.model.container_error,
            "结构检查请求编号已用尽，请重连。"
        );
        assert!(peer.outgoing.try_recv().is_err());
        assert!(session.needs(NeedsAction::StartRest));
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Needs(NeedsRequest { request_id: 2, .. }))
        ));

        peer.login(&mut session);
        session.check_assembly(3, 0, 0., 0.);
        assert!(!session.assembly_pending() && peer.outgoing.try_recv().is_err());
        session.disconnect();
        let fresh = fixture::Peer::attach(&mut session);
        fresh.login(&mut session);
        session.check_assembly(3, 0, 0., 0.);
        assert!(matches!(
            fresh.outgoing.try_recv(),
            Ok(ClientMessage::Equipment(
                1,
                EquipmentCommand::CheckAssembly { request_id: 1, .. }
            ))
        ));
    }

    #[test]
    fn invalidated_click_only_cancels_and_never_restarts_the_route() {
        let mut session = Session::default();
        session.attach_test_transport(Queue { fail: false });
        session.model.ready = true;
        session.route = Route::Selecting;
        // The selected pipe has disappeared just before the click.
        session.click_pipe_route(0.0, 0.0);
        assert_eq!(session.route, Route::Cancelling(1));
        session.cancel_pipe_route();
        assert_eq!(session.connection.request_ids().unwrap().pipe.last(), 1);
    }

    struct Queue {
        fail: bool,
    }
    impl Transport for Queue {
        fn send(&self, _: ClientMessage) -> Result<(), String> {
            if self.fail {
                Err("queue full".into())
            } else {
                Ok(())
            }
        }
        fn poll(&mut self) -> Option<NetworkEvent> {
            None
        }
    }
    #[test]
    fn inventory_reports_queue_rejection_and_allows_explicit_retry() {
        let mut session = Session::default();
        let select = |slot| InventoryCommand::Select { slot };
        assert!(!session.try_inventory(select(2)));
        assert!(session.model.container_error.is_empty());
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        assert!(session.try_inventory(select(2)));
        assert!(!session.try_inventory(select(5)));
        let error = std::mem::take(&mut session.model.container_error);
        assert!(!error.is_empty());
        session.inventory(select(7));
        assert_eq!(session.model.container_error, error);
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Inventory(
                1,
                InventoryCommand::Select { slot: 2 }
            ))
        ));
        // Older errors remain visible and do not establish failure of this enqueue attempt.
        assert!(session.try_inventory(select(5)));
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Inventory(
                1,
                InventoryCommand::Select { slot: 5 }
            ))
        ));
        assert!(peer.outgoing.try_recv().is_err());
        assert_eq!(session.model.inventory.selected, 0);
    }

    #[test]
    fn need_requests_wait_for_send_and_are_never_replayed() {
        let mut session = Session {
            connection: Connection::remote(Queue { fail: true }),
            ..Default::default()
        };
        session.model.ready = true;
        assert!(!session.needs(NeedsAction::Claim));
        session.model.survival = Some(Box::new(SurvivalSnapshot {
            utility: None,
            craft: None,
            death_cause: None,
            life: CharacterLife::default(),
            needs: NeedsView::default(),
            remains: vec![],
        }));
        assert!(!session.needs(NeedsAction::Claim));
        assert_eq!(session.connection.request_ids().unwrap().needs.last(), 0);
        session.connection = Connection::remote(Queue { fail: false });
        session.tick();
        assert_eq!(session.connection.request_ids().unwrap().needs.last(), 0);
        assert!(session.needs(NeedsAction::Claim));
        assert_eq!(session.connection.request_ids().unwrap().needs.last(), 1);
        assert!(session.provision_pending());
        assert!(!session.needs(NeedsAction::Claim));
        session.model.survival.as_mut().unwrap().life.generation += 1;
        assert!(!session.provision_pending());
        session.model.survival.as_mut().unwrap().life.generation -= 1;
        assert!(session.needs(NeedsAction::StartRest));
        session.model.survival.as_mut().unwrap().needs.rest = Some(RestView {
            action_id: 2,
            remaining_seconds: 180,
            healing_blocked: false,
            heal_in: 5,
        });
        session.edit_block(0., 1.4, false);
        assert_eq!(session.connection.request_ids().unwrap().needs.last(), 3);
        assert!(session.provision_pending());
        session.model.survival.as_mut().unwrap().needs.request_id = 2;
        assert!(!session.provision_pending());
        assert_eq!(
            session
                .model
                .survival
                .as_ref()
                .unwrap()
                .needs
                .rest
                .unwrap()
                .action_id,
            2,
            "a cancellation waits for the authoritative snapshot"
        );
        session.disconnect();
        assert!(session.connection.request_ids().is_none());
        assert!(!session.needs(NeedsAction::Claim));
    }
    #[test]
    fn unit_control_waits_for_send_and_resets_its_request_sequence_on_disconnect() {
        let mut session = Session {
            connection: Connection::remote(Queue { fail: false }),
            ..Default::default()
        };
        assert!(!session.set_unit_enabled(5, 2, true, 0.0, 0.0));
        assert_eq!(session.connection.request_ids().unwrap().unit.last(), 0);
        session.model.ready = true;
        session.connection = Connection::remote(Queue { fail: true });
        assert!(!session.set_unit_enabled(5, 2, true, 0.0, 0.0));
        assert_eq!(session.connection.request_ids().unwrap().unit.last(), 0);
        assert_eq!(session.model.container_error, "queue full");
        session.connection = Connection::remote(Queue { fail: false });
        assert!(session.set_unit_enabled(5, 2, true, 0.0, 0.0));
        assert_eq!(session.connection.request_ids().unwrap().unit.last(), 1);
        assert!(session.set_unit_enabled(5, 3, false, 0.0, 0.0));
        assert_eq!(session.connection.request_ids().unwrap().unit.last(), 2);
        let (_, ids) = session.connection.request_sender().unwrap();
        ids.unit.observe(i64::MAX as u64);
        assert!(!session.set_unit_enabled(5, 4, true, 0.0, 0.0));
        session.disconnect();
        assert!(session.connection.request_ids().is_none());
    }
    fn anchor() -> PipeAnchor {
        PipeAnchor {
            id: 1,
            revision: 0,
            port: 0,
        }
    }
    #[test]
    fn fresh_authority_cancel_clears_an_accepted_start_but_old_cancel_is_ignored() {
        let mut session = Session {
            route: Route::Routing {
                id: 2,
                start: anchor(),
            },
            ..Default::default()
        };
        session.pipe_plan.push(([0, 1, 0], [0, 1]));
        session.accept_pipe_reply(PipeRouteReply {
            request_id: 2,
            stage: PipeRouteStage::Cancelled,
            anchor: None,
            message: "expired".into(),
        });
        assert!(
            !session.pipe_mode() && session.pipe_start().is_none() && session.pipe_plan.is_empty()
        );
        assert_eq!(session.pipe_status, "expired");
        session.route = Route::Laying {
            id: 4,
            start: anchor(),
        };
        session.accept_pipe_reply(PipeRouteReply {
            request_id: 2,
            stage: PipeRouteStage::Cancelled,
            anchor: None,
            message: "old".into(),
        });
        assert_eq!(session.pipe_pending(), Some(4));
        assert_eq!(session.pipe_start(), Some(anchor()));
        assert!(session.pipe_mode());
    }
    #[test]
    fn rejected_missing_anchor_and_disconnect_clear_route_state() {
        let mut session = Session {
            connection: Connection::remote(Queue { fail: false }),
            route: Route::Laying {
                id: 2,
                start: anchor(),
            },
            ..Default::default()
        };
        session.pipe_plan.push(([0, 1, 0], [0, 1]));
        session.accept_pipe_reply(PipeRouteReply {
            request_id: 2,
            stage: PipeRouteStage::Rejected,
            anchor: None,
            message: "changed".into(),
        });
        assert!(
            session.pipe_start().is_none()
                && session.pipe_plan.is_empty()
                && session.pipe_pending().is_none()
        );
        session.route = Route::Routing {
            id: 2,
            start: anchor(),
        };
        session.disconnect();
        assert!(
            !session.pipe_mode()
                && session.pipe_start().is_none()
                && session.pipe_pending().is_none()
        );
        assert!(session.connection.request_ids().is_none());
    }
    #[test]
    fn failed_send_does_not_enter_pending_and_requests_never_wrap() {
        let mut session = Session::default();
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        assert!(session.set_unit_enabled(5, 2, true, 0., 0.));
        assert!(
            !session.send_pipe(|request_id| EquipmentCommand::BeginPipe {
                request_id,
                yaw: 0.0,
                pitch: 0.0
            })
        );
        assert!(session.pipe_pending().is_none());
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Equipment(
                1,
                EquipmentCommand::SetUnitEnabled { request_id: 1, .. }
            ))
        ));
        assert!(
            !session.send_pipe(|request_id| EquipmentCommand::CheckAssembly {
                request_id,
                id: 5,
                revision: 2,
                yaw: 0.,
                pitch: 0.,
            })
        );
        assert!(peer.outgoing.try_recv().is_err());
        assert!(session.send_pipe(|request_id| EquipmentCommand::BeginPipe {
            request_id,
            yaw: 0.0,
            pitch: 0.0
        }));
        assert_eq!(session.pipe_pending(), Some(1));
        assert!(matches!(
            peer.outgoing.try_recv(),
            Ok(ClientMessage::Equipment(
                1,
                EquipmentCommand::BeginPipe { request_id: 1, .. }
            ))
        ));
        session.route = Route::Selecting;
        let (_, ids) = session.connection.request_sender().unwrap();
        ids.pipe.observe(i64::MAX as u64);
        assert!(!session.send_pipe(|request_id| EquipmentCommand::CancelPipe { request_id }));
        assert!(session.pipe_pending().is_none());
    }
    #[test]
    fn delayed_cancel_ack_cannot_exit_a_reopened_tool_before_its_next_begin() {
        let mut session = Session {
            connection: Connection::remote(Queue { fail: false }),
            route: Route::Selecting,
            ..Default::default()
        };
        session.model.ready = true;
        session.model.inventory.slots[0] = Some(InventoryEntry {
            instance: None,
            item_id: PIPE_ITEM.into(),
            quantity: 4,
        });
        session.cancel_pipe_route();
        let cancelled = session.connection.request_ids().unwrap().pipe.last();
        assert_eq!(session.pipe_pending(), Some(cancelled));
        session.toggle_pipe_mode();
        assert!(
            session.pipe_mode()
                && session.pipe_start().is_none()
                && session.pipe_pending().is_none()
        );
        session.accept_pipe_reply(PipeRouteReply {
            request_id: cancelled,
            stage: PipeRouteStage::Cancelled,
            anchor: None,
            message: "old cancel".into(),
        });
        assert!(
            session.pipe_mode()
                && session.pipe_start().is_none()
                && session.pipe_pending().is_none()
        );
        assert!(session.send_pipe(|request_id| EquipmentCommand::BeginPipe {
            request_id,
            yaw: 0.0,
            pitch: 0.0
        }));
        assert_eq!(session.pipe_pending(), Some(cancelled + 1));
    }
}
