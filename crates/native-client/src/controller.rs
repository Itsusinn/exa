//! Shared window and virtual controller. Consume Effects immediately in order and tick once per frame.
use crate::{
    crafting, design, industry,
    input::{self, Capture, Context, Cursor, Event, Focus, Input, Panel, View, World},
    inspection,
    inventory::{Chest, Inventory, Shortcut},
    terrain, utility, Command, CommandError, Destination, Flow, Frame, Host, Scope,
};
use exa_client::{presentation::InteractionObstacles, session::FrontierEvents};
use exa_protocol::PlayerInput;
use std::time::Instant;

mod feedback;
pub use feedback::{ActionNotice, Contact, Feedback};
mod startup;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ui {
    pub panel: Panel,
    pub focus: Focus,
    pub item_selected: bool,
    /// Preserve legacy caller layout. Session alone determines tool state.
    pub route_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub view: View,
    pub fov_degrees: f32,
}

/// Forward to the UI or domain using the original view and scope. Never reacquire the target later.
#[derive(Clone, Debug, PartialEq)]
pub struct Intent<'a> {
    pub scope: Scope,
    pub view: View,
    pub command: input::Command<'a>,
    /// Freeze item and survival keys at sampling. Dispatch Submit once and route Inspect to the industrial panel.
    pub inventory: Option<Shortcut>,
}

#[must_use = "handle pointer changes, pipe cancellation, unhandled intents and submission results immediately"]
#[derive(Debug, Default, PartialEq)]
pub struct Effects<'a> {
    pub cursor: Option<Cursor>,
    pub cancel_route: bool,
    pub intent: Option<Intent<'a>>,
    /// Ok means the Host handled the request. Later frames show edit results, errors and chat echoes.
    pub dispatch: Option<Result<(), CommandError>>,
}

/// Visual intent only. Neither sending an action nor receiving success is implied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Mine,
    Place,
    Melee,
    Pickup,
}

pub struct Controller {
    crosshair: std::cell::OnceCell<Option<industry::Crosshair>>,
    preview_suppressed: bool,
    gesture: Option<Gesture>,
    observer: feedback::Observer,
    host: Host,
    input: Input,
    context: Context,
    menu_draws: u8,
    deferred: Option<Destination>,
    demo_yaw: f32,
    fov: f32,
}

impl Controller {
    /// Enter a destination requested by a local acceptance driver.
    ///
    /// The destination still goes through the normal stop/save transition, so the
    /// acceptance bridge cannot bypass the session lifecycle.
    pub fn enter_destination(&mut self, destination: Destination) -> Effects<'static> {
        self.deferred = None;
        self.host.enter(destination);
        self.sync()
    }

    /// Release the pointer after J opens successfully. Consume Effects in order.
    pub fn open_design(&mut self, intent: &Intent<'_>) -> Result<Effects<'static>, CommandError> {
        if !self.context.focused
            || self.context.panel != Panel::None
            || self.capture() != Capture::Captured
            || intent.command != input::Command::Open(Panel::Design)
        {
            return Err(CommandError::Unavailable);
        }
        self.host.open_design(intent.scope)?;
        Ok(self.set_ui(Ui {
            panel: Panel::Design,
            ..Ui::default()
        }))
    }

    pub fn design(&self) -> Option<design::Design<'_>> {
        self.host.design()
    }

    pub fn column_temperatures(&self) -> Option<&design::Temperatures> {
        self.host.column_temperatures()
    }

    pub fn apply_design(&mut self, action: design::Action) -> Result<(), CommandError> {
        if !self.context.focused || self.context.panel != Panel::Design {
            return Err(CommandError::Unavailable);
        }
        self.host.apply_design(self.input.view(), action)
    }

    /// Open with the original E intent and apply the returned pointer release immediately on success.
    pub fn open_inspection(
        &mut self,
        intent: &Intent<'_>,
    ) -> Result<Effects<'static>, CommandError> {
        if !self.context.focused
            || self.context.panel != Panel::None
            || self.capture() != Capture::Captured
            || intent.command != input::Command::Interact
        {
            return Err(CommandError::Unavailable);
        }
        if intent.view != self.input.view() {
            return Err(CommandError::Stale);
        }
        let shortcut = intent.inventory.as_ref().ok_or(CommandError::Unavailable)?;
        self.host
            .open_inspection(intent.scope, intent.view, shortcut)?;
        Ok(self.set_ui(Ui {
            panel: Panel::Inspection,
            ..Ui::default()
        }))
    }

    pub fn inspection_target(&self) -> Option<inspection::Target> {
        self.host.inspection_target(self.input.view())
    }

    pub fn inspection(&self) -> Option<inspection::Inspection<'_>> {
        self.host.inspection(self.input.view())
    }

    pub fn apply_inspection(&mut self, action: inspection::Action) -> Result<(), CommandError> {
        if !self.context.focused || self.context.panel != Panel::Inspection {
            return Err(CommandError::Unavailable);
        }
        self.host.apply_inspection(self.input.view(), action)
    }

    /// Borrow the utility panel briefly before inspection(). Dispatch one original button per frame.
    pub fn utility_panel(&mut self) -> Option<utility::Panel<'_>> {
        if !self.context.focused || self.context.panel != Panel::Inspection {
            return None;
        }
        self.host.utility_panel(self.input.view())
    }

    pub fn utility_preview_hints(&mut self) -> Option<&utility::UtilityHints> {
        self.host.utility_preview_hints(self.input.view())
    }

    pub fn utility_status(&self) -> &utility::UtilityStatus {
        self.host.utility_status()
    }

    pub fn apply_utility(&mut self, action: utility::Action) -> Result<(), CommandError> {
        if !self.context.focused || self.context.panel != Panel::Inspection {
            return Err(CommandError::Unavailable);
        }
        self.host.apply_utility(self.input.view(), action)
    }

    pub fn industry(&self) -> Option<industry::Build<'_>> {
        let view = self.input.view();
        match self.crosshair() {
            Some(aim) => self.host.industry_aim(view, aim),
            None => self.host.industry(view),
        }
    }

    /// Apply specifications locally. Right-click in the world to place equipment.
    pub fn apply_build(&mut self, action: industry::Action) -> Result<(), CommandError> {
        // Validate the draft revision on J and apply through apply_design.
        if !self.context.focused
            || self.context.panel != Panel::Build
            || !action.accepts(self.context.panel)
        {
            return Err(CommandError::Unavailable);
        }
        self.host.apply_build(self.input.view(), action)
    }

    pub fn craft_state(&self) -> crafting::View<'_> {
        self.host.craft_state()
    }

    pub fn craft_catalog(&self) -> Result<&[crafting::Recipe], &str> {
        self.host.craft_catalog()
    }

    pub fn inventory(&self) -> Option<Inventory<'_>> {
        self.host.inventory(self.input.view())
    }

    /// Call once after each tick. Acknowledge only resources ready for subsequent draws.
    pub fn update_terrain(
        &mut self,
        upload: impl FnMut(terrain::Ticket, &terrain::Geometry) -> bool,
    ) -> Result<terrain::Frame<'_>, &'static str> {
        self.host.update_terrain(upload)
    }

    /// Invalidate all old device resources and callbacks before requesting uploads next frame.
    pub fn terrain_device_lost(&mut self) {
        self.host.terrain_device_lost();
    }

    pub fn frame(&self) -> Frame<'_> {
        let mut frame = self.host.frame();
        if self.deferred.is_some() {
            frame.flow = Flow::Entering;
            frame.status = "正在准备进入世界…";
        } else if frame.flow == Flow::World {
            let view = self.input.view();
            frame.rotation = [view.yaw, view.pitch];
        }
        frame
    }

    pub fn camera(&self) -> Option<Camera> {
        let frame = self.frame();
        let [x, y, z] = frame.render_position;
        (frame.flow == Flow::World).then(|| Camera {
            // Match shared EYE_HEIGHT and verify in integration tests.
            eye: [x, y + 1.58, z],
            view: self.input.view(),
            fov_degrees: self.fov,
        })
    }

    /// Return the same block ray used by the next edit, from the predicted body.
    pub fn block_target(&self) -> Option<[i32; 3]> {
        let view = self.input.view();
        self.host.block_target(view.yaw, view.pitch)
    }

    pub fn block_hint(&self) -> Option<industry::BlockHint> {
        self.crosshair()?.block
    }

    pub fn crosshair(&self) -> Option<industry::Crosshair> {
        if self.capture() != Capture::Captured || self.context.panel != Panel::None {
            return None;
        }
        *self
            .crosshair
            .get_or_init(|| self.host.crosshair(self.input.view()))
    }

    pub fn capture(&self) -> Capture {
        self.input.capture()
    }

    /// Observe the same held keys as flight without consuming input edges.
    pub fn target_details_held(&self) -> bool {
        self.input.shift_held()
    }

    pub fn container_preview(&self) -> Option<crate::inventory::Preview<'_>> {
        self.host.preview(self.crosshair()?, Instant::now())
    }

    fn update_preview(&mut self, tick_frame: bool) {
        let aim = (self.input.shift_held() && !self.preview_suppressed && self.context.focused)
            .then(|| self.crosshair())
            .flatten();
        self.host.update_preview(aim, Instant::now(), tick_frame);
    }

    /// Consume at most one pose per frame. Pickup takes priority over a simultaneous attack.
    pub fn take_gesture(&mut self) -> Option<Gesture> {
        self.gesture
            .take()
            .filter(|_| self.capture() == Capture::Captured && !self.frame().demo)
    }

    /// Take only evidence observed by the most recent tick.
    pub fn take_feedback(&mut self) -> Feedback {
        std::mem::take(&mut self.observer.output)
    }

    /// Stable across repeated UI passes and independent of the renderer consuming particles.
    pub fn action_notice(&self) -> Option<(Instant, &ActionNotice)> {
        let (at, notice) = self.observer.notice.as_ref()?;
        (self.capture() == Capture::Captured && self.context.focused && !self.frame().demo)
            .then_some((*at, notice))
    }

    pub fn capture_result(&mut self, ticket: u64, success: bool) -> Effects<'static> {
        let out = self.input.capture_result(ticket, success);
        self.consume(out)
    }

    pub fn release(&mut self) -> Effects<'static> {
        let out = self.input.release();
        self.consume(out)
    }

    pub fn focus(&mut self, focused: bool) -> Effects<'static> {
        if !focused && self.context.focused {
            self.host.release_controls();
        }
        self.context.focused = focused;
        self.sync()
    }

    /// Call after confirmed panel or focus changes. Failed opens preserve input ownership.
    pub fn set_ui(&mut self, ui: Ui) -> Effects<'static> {
        if !matches!(ui.panel, Panel::RequestingChest | Panel::Chest) {
            self.host.close_container();
        }
        if (self.context.panel != ui.panel || self.context.focus != ui.focus)
            && self.capture() == Capture::Free
        {
            self.host.release_inputs();
        }
        self.context.panel = ui.panel;
        self.context.focus = ui.focus;
        self.context.item_selected = ui.item_selected;
        self.sync()
    }

    pub fn event<'a>(&mut self, event: Event<'a>, consumed: bool) -> Effects<'a> {
        let out = self.input.event(event, consumed);
        self.consume(out)
    }

    pub fn dispatch(&mut self, scope: Scope, command: Command) -> Effects<'static> {
        let result = if self.context.focused
            && (!matches!(command, Command::Craft(_)) || self.context.panel == Panel::Craft)
            && (!matches!(command, Command::EditBlock { .. } | Command::SelectSlot(_))
                || self.capture() == Capture::Captured)
        {
            self.submit(scope, command)
        } else {
            Err(CommandError::Unavailable)
        };
        Effects {
            dispatch: Some(result),
            ..self.sync()
        }
    }

    fn submit(&mut self, scope: Scope, command: Command) -> Result<(), CommandError> {
        if scope != self.host.frame().scope || self.capture() != Capture::Captured {
            return self.host.dispatch(scope, command);
        }
        let edit = match &command {
            Command::EditBlock { yaw, pitch, place } => Some((*yaw, *pitch, *place)),
            Command::Inventory(action) if action.world_request() => None,
            _ => return self.host.dispatch(scope, command),
        };
        let result = self.host.dispatch(scope, command);
        let now = Instant::now();
        let frame = self.host.frame();
        if let Err(error) = &result {
            let message = match error {
                CommandError::NotSent(e) if e.starts_with("未瞄准") => {
                    "未发送 · 靠近并瞄准方块表面"
                }
                CommandError::NotSent(e) if e.starts_with("请按 J") => {
                    "未发送 · 按 J 准备塔体设计"
                }
                CommandError::Unavailable if edit.is_some() => "未发送 · 等快捷栏同步后再试",
                CommandError::Stale => "未发送 · 目标或物品已变化，请重选",
                _ => "未发送 · 检查连接，稍后重试",
            };
            self.observer.report(ActionNotice::Problem(message), now);
        } else if let Some((yaw, pitch, place)) = edit {
            let m = frame.world;
            let equipment = place
                && m.inventory
                    .slots
                    .get(usize::from(m.inventory.selected))
                    .and_then(Option::as_ref)
                    .is_some_and(|s| exa_protocol::EquipmentKind::from_item(&s.item_id).is_some());
            if let Some(hit) = InteractionObstacles::default()
                .target_block(&m.terrain, m.body.position, yaw, pitch)
                .filter(|_| !equipment)
            {
                self.observer.observe(
                    &frame,
                    feedback::Intent::Edit {
                        target: hit.position,
                        face: hit.normal,
                        place,
                        yaw,
                    },
                    now,
                );
            } else {
                self.observer
                    .report(ActionNotice::Waiting("设备操作已提交，等待同步…"), now);
            }
        } else {
            self.observer
                .report(ActionNotice::Waiting("行动已提交，等待确认…"), now);
        }
        result
    }

    pub fn take_frontier_events(&mut self) -> FrontierEvents {
        self.host.take_frontier_events()
    }

    pub fn tick(&mut self, elapsed: f32) -> Effects<'static> {
        let scope = self.host.frame().scope;
        let controls = self.input.take_frame().map(|i| {
            if i.pickup {
                self.gesture = Some(Gesture::Pickup);
            } else if i.attack {
                self.gesture = Some(Gesture::Melee);
            }
            let input = PlayerInput {
                forward: i.forward,
                strafe: i.strafe,
                yaw: i.yaw,
                pitch: i.pitch,
                jump: i.jump,
                descend: i.descend,
                sprint: i.sprint,
                attack: i.attack,
                pickup: i.pickup,
            };
            (scope, input)
        });
        let previous = self.host.frame().world.pending.back().map(|(seq, _)| *seq);
        self.host.tick(elapsed, controls);
        if self.input.capture() == Capture::Captured {
            let frame = self.host.frame();
            let now = Instant::now();
            self.observer.advance(&frame, now);
            // An input edge can be latched for several frames or fail to enter the send queue.
            if scope == frame.scope
                && frame
                    .world
                    .pending
                    .iter()
                    .rev()
                    .take_while(|(seq, _)| Some(*seq) > previous)
                    .any(|(_, input)| input.pickup)
            {
                self.observer.observe(&frame, feedback::Intent::Pickup, now);
            }
        } else {
            self.observer = Default::default();
        }

        let mut effects = self.sync();
        if self.host.frame().scope != scope && self.input.capture() != Capture::Free {
            effects.cursor = self.release().cursor;
        }
        self.update_preview(true);
        effects
    }

    fn sync(&mut self) -> Effects<'static> {
        let f = self.frame();
        let model = f.world;
        let mut ctx = self.context;
        ctx.world = (f.flow == Flow::World).then(|| World {
            generation: f.generation,
            life_generation: model.survival.as_ref().map_or(0, |s| s.life.generation),
            dead: model.dead(),
            seat_pending: f.seat_pending,
            demo: f.demo,
            spawn: if f.demo {
                View {
                    yaw: self.demo_yaw,
                    ..View::default()
                }
            } else {
                let [yaw, pitch] = model.spawn_rotation;
                View { yaw, pitch }
            },
            selected_slot: model.inventory.selected,
        });
        let identity = |w: World| (w.generation, w.life_generation, w.dead);
        if ctx.world.map(identity) != self.context.world.map(identity) {
            ctx.panel = Panel::None;
            ctx.focus = Focus::None;
            ctx.item_selected = false;
            ctx.route_active = false;
        }
        match f.flow {
            Flow::Entering | Flow::Stopping | Flow::Exited => {
                ctx.panel = Panel::Busy;
                ctx.focus = Focus::None;
            }
            Flow::Home if matches!(ctx.panel, Panel::Busy | Panel::None) => {
                ctx.panel = Panel::Home;
            }
            _ => {}
        }
        ctx.craft_available = model.craft_view().is_some();
        ctx.body_available = model.survival.is_some();
        ctx.frontier_available =
            f.frontier_source.is_some() && model.online().and_then(|s| s.private()).is_some();
        let items = self.inventory();
        match items.as_ref().and_then(Inventory::chest) {
            Some(Chest::Waiting(_)) => ctx.panel = Panel::RequestingChest,
            Some(Chest::Open(_)) => ctx.panel = Panel::Chest,
            None if matches!(ctx.panel, Panel::RequestingChest | Panel::Chest) => {
                ctx.panel = Panel::None;
                ctx.focus = Focus::None;
            }
            _ => {}
        }
        if matches!(ctx.panel, Panel::Chest | Panel::Inventory) {
            ctx.item_selected = items.as_ref().is_some_and(|i| i.held().is_some());
            if items.as_ref().is_some_and(|i| i.cursor().is_some()) {
                ctx.focus = Focus::Slot;
            }
        }
        let lost = match ctx.panel {
            Panel::Inspection if self.inspection_target().is_none() => Some(Panel::Inspection),
            Panel::Design if self.design().is_none() => Some(Panel::Design),
            _ => None,
        };
        if lost.is_some() {
            ctx.panel = Panel::None;
            ctx.focus = Focus::None;
        }
        if ctx.panel != Panel::Design {
            self.host.close_design();
        }
        if ctx.panel != Panel::Inspection {
            self.host.close_inspection();
            self.host.close_utility();
        }
        self.context = ctx;
        let mut out = self.input.sync(ctx);
        if let Some(panel) = lost {
            out.command = Some(input::Command::Close(panel));
        }
        self.host.sync_slot(&mut self.input);
        self.consume(out)
    }

    fn consume<'a>(&mut self, out: input::Output<'a>) -> Effects<'a> {
        use input::Command as Key;
        // Every input event and sync (including each tick) ends the shared HUD/renderer query.
        self.crosshair.take();
        self.preview_suppressed = self.input.shift_held()
            && (self.preview_suppressed || out.command.is_some() || self.frame().world.flying);
        self.update_preview(false);
        if out.release_controls {
            self.gesture = None;
            self.observer = Default::default();

            self.host.release_inputs();
        } else if out.cancel_route {
            self.host.cancel_route();
        }
        if self.context.route_active {
            self.host.sync_route(&mut self.input, &mut self.context);
        }
        let mut effects = Effects {
            cursor: out.cursor,
            cancel_route: out.cancel_route,
            ..Effects::default()
        };
        if let Some(command) = out.command {
            let scope = self.host.frame().scope;
            let view = self.input.view();
            let action = match command {
                // A read-only scene cannot submit edits or change slots. Avoid retry prompts.
                Key::Mine | Key::Place | Key::SelectSlot(_) | Key::TogglePipe | Key::Rotate
                    if self.context.world.is_some_and(|world| world.demo) =>
                {
                    return effects;
                }
                Key::TogglePipe | Key::PipePoint | Key::Rotate => {
                    effects.dispatch = Some(self.host.industry_key(view, command));
                    self.host.sync_route(&mut self.input, &mut self.context);
                    return effects;
                }
                Key::Mine | Key::Place => {
                    let place = command == Key::Place;
                    self.gesture = Some(if place { Gesture::Place } else { Gesture::Mine });
                    Command::EditBlock {
                        yaw: view.yaw,
                        pitch: view.pitch,
                        place,
                    }
                }
                Key::SelectSlot(slot) => Command::SelectSlot(slot),
                _ => {
                    let inventory = self
                        .inventory()
                        .and_then(|i| i.shortcut(self.context.panel, command));
                    if inventory == Some(Shortcut::Unavailable) && self.context.panel == Panel::None
                    {
                        let reason = match command {
                            Key::Gather | Key::ClaimProvisions | Key::UseSlot(_)
                                if self.inventory().is_some_and(|v| v.provision_pending()) =>
                            {
                                return effects;
                            }
                            Key::UseSlot(i)
                                if self
                                    .inventory()
                                    .and_then(|v| v.portion(i))
                                    .is_some_and(|p| p.gain == 0) =>
                            {
                                "已经满了，无需使用。"
                            }
                            Key::Interact => "未找到目标 · 靠近并瞄准容器或设备再按 E",
                            Key::Gather => "未找到采集点 · 瞄准近处水面、草地或树叶再按 H",
                            Key::UseSlot(_) => "快捷栏为空 · 选中食物或饮用水再按 U",
                            _ => "当前无法操作，请稍后重试",
                        };
                        self.observer
                            .report(ActionNotice::Problem(reason), Instant::now());
                    }
                    effects.intent = Some(Intent {
                        scope,
                        view,
                        command,
                        inventory,
                    });
                    return effects;
                }
            };
            effects.dispatch = Some(self.submit(scope, action));
            if matches!(command, Key::SelectSlot(_)) {
                self.host.sync_slot(&mut self.input);
            }
        }
        effects
    }
}
