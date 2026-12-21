//! Extend shared virtual input with Tab, C, wheel scrolling and continuous walking.
use super::{Batch, Controls, Keys, NoPointer};
use anyhow::{ensure, Context, Result};
use exa_native_client::input::{Capture, Edge, Event, Key, Mode, Panel};
use serde_json::{json, Value};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, MouseScrollDelta, TouchPhase, WindowEvent},
};

pub(super) enum Input {
    Shared(Batch),
    Tap(Key),
    Scroll(f64),
    Walk([f32; 2], Option<Edge>),
}

fn edge(c: &mut Controls, key: Key, edge: Edge) {
    c.sync_ui(&NoPointer);
    c.translated(
        Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        c.ui.consumes(),
        false,
        &NoPointer,
    );
}

impl Input {
    pub fn send(self, c: &mut Controls, keys: &mut Keys, dpi: f64) -> Result<Value> {
        ensure!(
            c.mode == Mode::Virtual && (c.focused || matches!(self, Self::Shared(Batch::Focus)))
        );
        let panel = c.ui.check_panel();
        let free = c.game.capture() == Capture::Free;
        let consumed = c.ui.consumes();
        Ok(match self {
            Self::Shared(b) => {
                ensure!(matches!(
                    b,
                    Batch::Focus
                        | Batch::Hover(..)
                        | Batch::Down(..)
                        | Batch::Up(..)
                        | Batch::Aim(_)
                        | Batch::Place
                        | Batch::Key(Key::Escape | Key::Digit(1..=9))
                ));
                b.send(c, keys, dpi)?
            }
            Self::Tap(k) => {
                ensure!(matches!(
                    (k, panel, free, consumed),
                    (Key::Tab, Panel::None, false, false)
                        | (Key::C, Panel::Inventory, true, true)
                        | (Key::Tab, Panel::Craft, true, true)
                ));
                edge(c, k, Edge::Press);
                edge(c, k, Edge::Release);
                json!({"virtual":"key","key":format!("{k:?}"),"edges":["down","up"],"ui_consumed":consumed})
            }
            Self::Scroll(x) => {
                ensure!(free && consumed && panel == Panel::Craft && (x == 300. || x == 840.));
                let device_id = DeviceId::dummy();
                c.route(
                    &WindowEvent::CursorMoved {
                        device_id,
                        position: PhysicalPosition::new(x, 400.),
                    },
                    keys,
                    dpi,
                    &NoPointer,
                );
                c.route(
                    &WindowEvent::MouseWheel {
                        device_id,
                        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -160.)),
                        phase: TouchPhase::Moved,
                    },
                    keys,
                    dpi,
                    &NoPointer,
                );
                json!({"virtual":"scroll","pixel":[x,400.],"dy":-160.})
            }
            Self::Walk(goal, e) => {
                ensure!(
                    !free
                        && !consumed
                        && panel == Panel::None
                        && c.ui.file.values.sensitivity() == 1.
                );
                let [x, _, z] = c.game.frame().world.body.position;
                let view = c.game.camera().context("missing walking camera")?.view;
                let (dx, dy) = if e == Some(Edge::Release) {
                    (0., 0.)
                } else {
                    let dx = f64::from((goal[0] - x).atan2(z - goal[1]) - view.yaw) / 0.0025;
                    let dy = f64::from(view.pitch + 0.2) / 0.0025;
                    ensure!(dx.is_finite() && dy.is_finite());
                    c.send(Event::Motion { dx, dy }, false, &NoPointer);
                    (dx, dy)
                };
                if let Some(event) = e {
                    edge(c, Key::W, event);
                }
                let name = match e {
                    Some(Edge::Press) => "down",
                    Some(Edge::Release) => "up",
                    None => "hold",
                    Some(Edge::Repeat) => anyhow::bail!("unexpected repeat input"),
                };
                json!({"virtual":"walk","goal":goal,"edge":name,"dx":dx,"dy":dy})
            }
        })
    }
}
