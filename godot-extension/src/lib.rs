//! Main-thread-only bridge. Simulation and transport remain ordinary Rust.
mod crafting;
mod distillation;
mod equipment;
mod frontier;
mod industry;
mod inventory;
mod snapshot;
mod terrain;
mod utility;

use exa_client::{movement::Movement, session::Session};
use exa_protocol::PlayerInput;
use godot::{classes::Node, prelude::*};
use std::cell::RefCell;

struct GameExtension;
#[gdextension]
unsafe impl ExtensionLibrary for GameExtension {}

#[derive(GodotClass)]
#[class(base=Node, init)]
struct GameBridge {
    // Avoid gdext 0.5.5 generating `base: base`, flagged by Clippy 1.99 in macros.
    godot_base: Base<Node>,
    session: Session,
    frontier: frontier::Frontier,
    snapshots: RefCell<snapshot::SnapshotCache>,
    crafting: crafting::Crafting,
    utility: utility::Utility,
    near: terrain::near::Near,
    movement: Movement,
    attack: bool,
    pickup: bool,
}

#[godot_api]
impl GameBridge {
    #[func]
    fn set_identity_path(&mut self, path: GString) {
        if !self.session.connected() && !self.session.local_running() {
            self.session.identity_path = path.to_string().into();
        }
    }
    #[func]
    fn start_singleplayer(&mut self, path: GString, name: GString) {
        self.start_singleplayer_mode(path, name, false);
    }

    #[func]
    fn start_singleplayer_mode(&mut self, path: GString, name: GString, survival: bool) {
        use exa_protocol::GameMode;
        let mode = if survival {
            GameMode::Survival
        } else {
            GameMode::Sandbox
        };
        self.session.name = name.to_string();
        self.session
            .start_singleplayer_mode(path.to_string().into(), mode);
        self.reset_motion();
    }

    #[func]
    fn start_demo(&mut self) {
        self.session.load_demo();
        self.reset_motion();
    }

    #[func]
    fn connect_game(&mut self, address: GString, name: GString, certificate: GString) {
        self.session.address = address.to_string();
        self.session.name = name.to_string();
        self.session.certificate = certificate.to_string();
        self.session.connect();
        self.reset_motion();
    }

    #[func]
    fn disconnect_game(&mut self) {
        // Drop signals cancellation without joining a network worker on Godot's thread.
        self.session.disconnect();
        self.reset_motion();
    }

    #[func]
    fn clear_actions(&mut self) {
        self.attack = false;
        self.pickup = false;
    }

    #[func]
    fn new_character(&mut self) -> bool {
        self.session.new_character()
    }

    #[func]
    fn send_chat(&mut self, text: GString) {
        self.session.chat(text.to_string());
    }

    #[func]
    fn edit_block(&mut self, yaw: f32, pitch: f32, place: bool) {
        self.session.edit_block(yaw, pitch, place);
    }

    #[func]
    fn advance(&mut self, delta: f64, controls: VarDictionary) -> VarDictionary {
        let before = (self.session.generation, self.session.model.phase());
        let paused = self.seat_pending();
        self.session.tick();
        self.frontier.observe(&mut self.session);
        self.near.reset(self.session.generation);
        let after = (self.session.generation, self.session.model.phase());
        // On a new world or life, let the host adopt its camera before
        // accepting controls. Never carry an unconsumed click across the boundary.
        if before != after
            || paused
            || self.seat_pending()
            || !self.session.model.ready
            || self.session.model.dead()
        {
            self.utility = Default::default();
            self.clear_actions();
            self.movement.sync(&self.session);
            return self.snapshot();
        }
        let number = |key: &str| {
            controls
                .get(key)
                .and_then(|v| v.try_to::<f64>().ok())
                .unwrap_or(0.0) as f32
        };
        let flag = |key: &str| {
            controls
                .get(key)
                .and_then(|v| v.try_to::<bool>().ok())
                .unwrap_or(false)
        };
        let mut input = PlayerInput {
            forward: number("forward"),
            strafe: number("strafe"),
            yaw: number("yaw"),
            pitch: number("pitch"),
            jump: flag("jump"),
            descend: flag("descend"),
            sprint: flag("sprint"),
            attack: false,
            pickup: false,
        };
        if !input.valid() || !delta.is_finite() || delta < 0.0 {
            self.utility_close();
            self.session.status = "Invalid frame input".into();
            return self.snapshot();
        }
        self.attack |= flag("attack");
        self.pickup |= flag("pickup");
        let attack = &mut self.attack;
        let pickup = &mut self.pickup;
        self.movement.advance(&mut self.session, delta as f32, || {
            input.attack = std::mem::take(attack);
            input.pickup = std::mem::take(pickup);
            input
        });
        self.utility.refresh(&self.session, input.yaw, input.pitch);
        self.snapshot()
    }

    fn reset_motion(&mut self) {
        self.frontier.clear();
        self.utility = Default::default();
        self.near.reset(self.session.generation);
        *self.snapshots.get_mut() = snapshot::SnapshotCache::default();
        self.movement = Movement::default();
        self.movement.sync(&self.session);
        self.attack = false;
        self.pickup = false;
    }
}

fn vector(p: [f32; 3]) -> Vector3 {
    Vector3::new(p[0], p[1], p[2])
}
