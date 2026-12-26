mod assembly;
mod building;
mod connection;
mod containers;
mod crafting;
mod distillation;
#[cfg(test)]
mod fixture;
mod online;
mod pipe;
mod requests;
mod utility;
pub use building::{EditFailure, SubmittedEdit};
pub use crafting::{CraftContext, CraftFailure, CraftPlan};
pub use online::{FrontierEvents, Interaction, PageTurn, SubmitError, VehicleClick, VehicleEffect};
pub use pipe::{PipeOperation, PipeRequest};
pub use utility::{UtilityHints, UtilityIntent, UtilityPlan, UtilityStatus, UtilityTarget};

use crate::local_server::Launcher;
use crate::network_client::{NetworkEvent, Transport};
use assembly::Assembly;
use connection::Connection;
use distillation::Design;
use exa_client_state::voxel::Client3d;
use exa_protocol::*;
use exa_simulation::{equipment, grid::Grid, step_in_grid};
use pipe::{PipePlanKey, Route};

/// Synchronous rejection before the authority sees an action.
#[derive(Debug, PartialEq, Eq)]
pub enum ActionFailure {
    Unavailable,
    NotSent(String),
}

pub type Model = Client3d;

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

    fn clear_world(&mut self) {
        self.model = Client3d::default();
        self.reset_world();
        self.containers = Default::default();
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
        self.reset_distillation();
        self.clear_pipe_route();
    }

    pub fn tick(&mut self) {
        self.poll_workers();
        for _ in 0..256 {
            let Some(event) = self.connection.poll() else {
                break;
            };
            if let Err(reason) =
                event.and_then(|(source, message)| self.receive_message(source, message))
            {
                self.connection_failed(reason);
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
        let result = self.send_needs(action);
        self.report_action(result)
    }

    pub fn send_needs(&mut self, action: NeedsAction) -> Result<(), ActionFailure> {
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
            return Err(ActionFailure::Unavailable);
        }
        let (wire, ids) = self
            .connection
            .request_sender()
            .ok_or(ActionFailure::Unavailable)?;
        let request = ids.needs.prepare(wire).ok_or(ActionFailure::Unavailable)?;
        let message = ClientMessage::Needs(NeedsRequest {
            player_id: self.model.player_id,
            generation,
            request_id: request.id(),
            revision: self.model.inventory.revision,
            action,
        });
        let request_id = request.send(message).map_err(ActionFailure::NotSent)?;
        if provision {
            self.provision_request = Some((generation, request_id));
        }
        Ok(())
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
        let result = self.send_inventory(command);
        self.report_action(result)
    }

    pub fn send_inventory(&self, command: InventoryCommand) -> Result<(), ActionFailure> {
        self.enqueue(ClientMessage::Inventory(self.life_generation(), command))
    }

    fn enqueue(&self, message: ClientMessage) -> Result<(), ActionFailure> {
        self.connection
            .transport()
            .ok_or(ActionFailure::Unavailable)?
            .send(message)
            .map_err(ActionFailure::NotSent)
    }

    // The original boolean and void APIs report failed sends through the model.
    fn report_action<T>(&mut self, result: Result<T, ActionFailure>) -> bool {
        match result {
            Ok(_) => true,
            Err(ActionFailure::Unavailable) => false,
            Err(ActionFailure::NotSent(error)) => {
                self.model.container_error = error;
                false
            }
        }
    }

    pub fn container_target(&self, yaw: f32, pitch: f32) -> Option<[i32; 3]> {
        exa_simulation::targeted_container(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        )
    }

    pub fn configure_equipment(&mut self, command: EquipmentCommand) -> bool {
        let result = self.send_equipment(command);
        self.report_action(result)
    }

    fn send_equipment(&self, command: EquipmentCommand) -> Result<(), ActionFailure> {
        if !self.model.ready || self.demo() || matches!(command, EquipmentCommand::Utility(_)) {
            return Err(ActionFailure::Unavailable);
        }
        self.enqueue(ClientMessage::Equipment(self.life_generation(), command))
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

    pub fn load_demo(&mut self) {
        if !self.prepare_world() {
            return;
        }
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
        if let Ok(items) = exa_item_catalog::registry() {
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
    fn interleaved_tool_replies_with_shared_ids_settle_independently_in_one_tick() {
        let mut session = Session::default();
        let peer = fixture::Peer::attach(&mut session);
        peer.login(&mut session);
        session.check_assembly(3, 0, 0., 0.);
        peer.outgoing.try_recv().unwrap();
        assert!(session.open_distillation());
        assert!(session.calculate_distillation(DistillationSpec::default()));
        peer.outgoing.try_recv().unwrap();
        assert!(session.send_pipe(|request_id| EquipmentCommand::BeginPipe {
            request_id,
            yaw: 0.,
            pitch: 0.,
        }));

        let inspection = AssemblyReport {
            request_id: 1,
            master_id: 3,
            master_kind: EquipmentKind::HeatExchanger,
            status: AssemblyStatus::Incomplete,
            lines: (0..4)
                .map(|port| AssemblyLine {
                    port,
                    tank_id: None,
                    pump_id: None,
                    valve_id: None,
                    valid: false,
                    message: "unconnected".into(),
                })
                .collect(),
            message: "check".into(),
        };
        let calculation = |status| {
            ServerMessage::Distillation(DistillationReply {
                request_id: 1,
                status,
                message: "job".into(),
                result: None,
            })
        };
        let started = ServerMessage::PipeRouteReply(PipeRouteReply {
            request_id: 1,
            stage: PipeRouteStage::Started,
            anchor: Some(anchor()),
            message: "start".into(),
        });
        peer.push(started.clone());
        peer.push(calculation(DistillationStatus::Failed));
        peer.push(ServerMessage::AssemblyReport(inspection.clone()));
        peer.push(ServerMessage::PipeRouteReply(PipeRouteReply {
            request_id: 1,
            stage: PipeRouteStage::Cancelled,
            anchor: None,
            message: "revoked".into(),
        }));
        peer.push(ServerMessage::AssemblyReport(AssemblyReport {
            status: AssemblyStatus::Stale,
            lines: vec![],
            message: "stale".into(),
            ..inspection
        }));
        peer.push(started);
        peer.push(calculation(DistillationStatus::Running));
        peer.push(ServerMessage::AssemblyReport(inspection));
        session.tick();

        assert!(!session.pipe_mode() && session.pipe_pending().is_none());
        assert_eq!(session.pipe_status, "revoked");
        assert_eq!(
            session.assembly_report().unwrap().status,
            AssemblyStatus::Stale
        );
        assert_eq!(
            session.distillation_reply().unwrap().status,
            DistillationStatus::Failed
        );
        assert!(!session.distillation_pending() && !session.assembly_pending());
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
        session.model.container_error = "previous".into();
        assert!(matches!(
            session.send_inventory(select(5)),
            Err(ActionFailure::NotSent(_))
        ));
        assert_eq!(session.model.container_error, "previous");
        assert!(!session.try_inventory(select(5)));
        let error = std::mem::take(&mut session.model.container_error);
        assert!(!error.is_empty());
        assert_ne!(error, "previous");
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
        session.model.survival = Some(Box::new(exa_snapshot_fixtures::survival(1)));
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
