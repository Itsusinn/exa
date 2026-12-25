//! Shared window and virtual controller. Consume Effects immediately in order and tick once per frame.
use crate::{
    crafting, design, industry,
    input::{self, Capture, Context, Cursor, Event, Focus, Input, Panel, View, World},
    inspection,
    inventory::{Chest, Inventory, Shortcut},
    terrain, utility, Command, CommandError, Destination, Flow, Frame, Host, Scope,
};
use exa_client::session::FrontierEvents;
use exa_protocol::PlayerInput;

mod feedback;
pub use feedback::{Contact, Feedback};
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
    gesture: Option<Gesture>,
    observer: Option<feedback::Observer>,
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
        self.host.industry(self.input.view())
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

    pub fn capture(&self) -> Capture {
        self.input.capture()
    }

    /// Consume at most one pose per frame. Pickup takes priority over a simultaneous attack.
    pub fn take_gesture(&mut self) -> Option<Gesture> {
        self.gesture
            .take()
            .filter(|_| self.capture() == Capture::Captured && !self.frame().demo)
    }

    /// Take only evidence observed by the most recent tick.
    pub fn take_feedback(&mut self) -> Feedback {
        self.observer
            .as_mut()
            .map(|o| std::mem::take(&mut o.output))
            .unwrap_or_default()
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
            self.host.dispatch(scope, command)
        } else {
            Err(CommandError::Unavailable)
        };
        Effects {
            dispatch: Some(result),
            ..self.sync()
        }
    }

    pub fn take_frontier_events(&mut self) -> FrontierEvents {
        self.host.take_frontier_events()
    }

    pub fn tick(&mut self, elapsed: f32) -> Effects<'static> {
        let scope = self.host.frame().scope;
        let controls = self.input.take_frame().map(|i| {
            if i.pickup {
                self.gesture = Some(Gesture::Pickup);
                if let Some(o) = &mut self.observer {
                    o.observe(
                        &self.host.frame(),
                        feedback::Intent::Pickup,
                        std::time::Instant::now(),
                    );
                }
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
        self.host.tick(elapsed, controls);
        if let Some(o) = &mut self.observer {
            if self.input.capture() == Capture::Captured {
                o.advance(&self.host.frame(), std::time::Instant::now());
            } else {
                *o = Default::default();
            }
        }
        let mut effects = self.sync();
        if self.host.frame().scope != scope && self.input.capture() != Capture::Free {
            effects.cursor = self.release().cursor;
        }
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
        if out.release_controls {
            self.gesture = None;
            if let Some(o) = &mut self.observer {
                *o = Default::default();
            }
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
                Key::TogglePipe | Key::PipePoint | Key::Rotate => {
                    effects.dispatch = Some(self.host.industry_key(view, command));
                    self.host.sync_route(&mut self.input, &mut self.context);
                    return effects;
                }
                Key::Mine | Key::Place => {
                    let place = command == Key::Place;
                    self.gesture = Some(if place { Gesture::Place } else { Gesture::Mine });
                    if let Some(o) = &mut self.observer {
                        let target = self.host.block_target(view.yaw, view.pitch);
                        o.observe(
                            &self.host.frame(),
                            feedback::Intent::Edit { target, place },
                            std::time::Instant::now(),
                        );
                    }
                    Command::EditBlock {
                        yaw: view.yaw,
                        pitch: view.pitch,
                        place,
                    }
                }
                Key::SelectSlot(slot) => Command::SelectSlot(slot),
                _ => {
                    effects.intent = Some(Intent {
                        scope,
                        view,
                        command,
                        inventory: self
                            .inventory()
                            .and_then(|i| i.shortcut(self.context.panel, command)),
                    });
                    return effects;
                }
            };
            let result = self.host.dispatch(scope, action);
            if result.is_err() && matches!(command, Key::Mine | Key::Place) {
                if let Some(o) = &mut self.observer {
                    *o = Default::default();
                }
            }
            effects.dispatch = Some(result);
            if matches!(command, Key::SelectSlot(_)) {
                self.host.sync_slot(&mut self.input);
            }
        }
        effects
    }
}
