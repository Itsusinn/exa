//! Send virtual input through the desktop event path only after presentation.
use super::{Controls, Keys, NoPointer};
use anyhow::{ensure, Result};
use exa_native_client::controller::Camera;
use exa_native_client::input::{Capture, Edge, Event, Key, Mode, Panel};
use serde_json::{json, Value};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, WindowEvent},
    keyboard::{Key as Logical, NamedKey},
};

#[derive(Debug, Clone, Copy)]
pub(in crate::check) enum Batch {
    Focus,
    Hover(&'static str, [f32; 2]),
    Down(&'static str, [f32; 2]),
    Up(&'static str),
    Key(Key),
    Kit,
    Aim([f32; 3]),
    Place,
}

pub(super) fn permitted(key: Key, panel: Panel, capture: Capture) -> bool {
    match key {
        Key::Slash | Key::B | Key::E | Key::J | Key::Digit(1..=9) => {
            panel == Panel::None && capture == Capture::Captured
        }
        Key::Enter => panel == Panel::Journal && capture == Capture::Free,
        Key::Escape => matches!(
            panel,
            Panel::None
                | Panel::Journal
                | Panel::Build
                | Panel::Design
                | Panel::Inspection
                | Panel::Settings
        ),
        _ => false,
    }
}

pub(in crate::check) fn stroke(c: &mut Controls, key: Key, text: Option<&str>) -> Result<()> {
    let logical = match key {
        Key::Enter => Logical::Named(NamedKey::Enter),
        Key::PageUp => Logical::Named(NamedKey::PageUp),
        Key::PageDown => Logical::Named(NamedKey::PageDown),
        Key::Escape => Logical::Named(NamedKey::Escape),
        _ => Logical::Character(text.unwrap_or_default().into()),
    };
    for edge in [Edge::Press, Edge::Release] {
        c.sync_ui(&NoPointer);
        let consumed = c.ui.consumes();
        let editing = c.ui.editing();
        if consumed {
            c.ui.input.key(
                &logical,
                text,
                edge == Edge::Press,
                false,
                editing,
                &c.ui.platform,
            );
        }
        let handled = c.translated(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Default::default(),
            },
            consumed,
            false,
            &NoPointer,
        );
        ensure!(
            edge == Edge::Release
                || handled
                || consumed && matches!(key, Key::PageUp | Key::PageDown),
            "Key rejected: {key:?}"
        );
    }
    Ok(())
}

pub(in crate::check) fn motion(
    camera: Camera,
    point: [f32; 3],
    sensitivity: f64,
) -> Result<[f64; 2]> {
    ensure!(sensitivity == 1.);
    ensure!(camera.eye.into_iter().chain(point).all(f32::is_finite));
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| point[i] - camera.eye[i]);
    ensure!(x.hypot(z).hypot(y) > 0.);
    let dx = f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025;
    let dy = f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025;
    ensure!(dx.is_finite() && dy.is_finite());
    Ok([dx, dy])
}

pub(in crate::check) fn aimed(camera: Camera, point: [f32; 3]) -> bool {
    let [x, y, z]: [f32; 3] = std::array::from_fn(|i| point[i] - camera.eye[i]);
    let delta = camera.view.yaw - x.atan2(-z);
    let pitch = y.atan2(x.hypot(z)).clamp(-1.45, 1.45);
    delta.sin().atan2(delta.cos()).abs() < 1e-5 && (camera.view.pitch - pitch).abs() < 1e-5
}

fn utility_key(
    key: Key,
    panel: Panel,
    capture: Capture,
    focused: bool,
    consumed: bool,
    utility: bool,
) -> bool {
    utility
        && focused
        && consumed
        && panel == Panel::Inspection
        && capture == Capture::Free
        && matches!(key, Key::PageUp | Key::PageDown | Key::Enter)
}

#[test]
fn utility_keys_require_focused_free_inspection() {
    for k in [Key::PageUp, Key::PageDown, Key::Enter] {
        assert!(!permitted(k, Panel::Inspection, Capture::Free));
        assert!(utility_key(
            k,
            Panel::Inspection,
            Capture::Free,
            true,
            true,
            true
        ));
        for (p, c, f, u, d) in [
            (Panel::Inspection, Capture::Free, true, true, false),
            (Panel::Inspection, Capture::Free, false, true, true),
            (Panel::Inspection, Capture::Free, true, false, true),
            (Panel::None, Capture::Free, true, true, true),
            (Panel::Inspection, Capture::Captured, true, true, true),
        ] {
            assert!(!utility_key(k, p, c, f, u, d));
        }
    }
}

impl Batch {
    pub fn send(self, c: &mut Controls, keys: &mut Keys, dpi: f64) -> Result<Value> {
        self.send_inner(c, keys, dpi, false)
    }

    pub(in crate::check) fn send_utility_key(
        self,
        c: &mut Controls,
        keys: &mut Keys,
        dpi: f64,
    ) -> Result<Value> {
        ensure!(matches!(
            self,
            Self::Key(Key::PageUp | Key::PageDown | Key::Enter)
        ));
        self.send_inner(c, keys, dpi, true)
    }

    fn send_inner(
        self,
        c: &mut Controls,
        keys: &mut Keys,
        dpi: f64,
        utility: bool,
    ) -> Result<Value> {
        ensure!(c.mode == Mode::Virtual && (c.focused || matches!(self, Self::Focus)));
        let device_id = DeviceId::dummy();
        let mouse = |button, state| WindowEvent::MouseInput {
            device_id,
            button,
            state,
        };
        let capture = c.game.capture();
        let panel = c.ui.check_panel();
        let consumed = c.ui.consumes();
        let row = match self {
            Self::Focus => {
                c.focus(true, &NoPointer);
                json!({"virtual":"focus"})
            }
            Self::Hover(target, [x, y]) => {
                ensure!(capture == Capture::Free);
                ensure!(x > 0. && x < 1280. && y > 0. && y < 800.);
                let moved = WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(x.into(), y.into()),
                };
                c.route(&moved, keys, dpi, &NoPointer);
                json!({"virtual":"hover","target":target,"pixel":[x,y]})
            }
            Self::Down(target, pixel) => {
                let life = std::env::var_os("EXA_R10_NATIVE_LIFE").is_some();
                let view = target == if life { "view" } else { "视角" };
                let death = life
                    && c.game.frame().world.dead()
                    && consumed
                    && matches!(target, "successor" | "home");
                ensure!(capture == Capture::Free && (view || death) == (panel == Panel::None));
                ensure!(!view || !consumed);
                let press = mouse(MouseButton::Left, ElementState::Pressed);
                c.sync_ui(&NoPointer);
                let used = c.ui.event(&press, capture);
                let mut handled = None;
                keys.translate(&press, dpi, |event, skip| {
                    let result = c.translated(event, used, skip, &NoPointer);
                    handled = Some(result);
                    result
                });
                ensure!(used != view && handled == Some(used));
                ensure!((c.game.capture() == Capture::Captured) == view);
                json!({"virtual":"left-down","pixel":pixel,"target":target,
                    "ui_consumed":used,"handled":handled})
            }
            Self::Up(target) => {
                let release = mouse(MouseButton::Left, ElementState::Released);
                c.route(&release, keys, dpi, &NoPointer);
                json!({"virtual":"left-up","target":target})
            }
            Self::Key(key) => {
                ensure!(
                    !utility && permitted(key, panel, capture)
                        || utility_key(
                            key,
                            panel,
                            capture,
                            c.focused && !c.ui.editing(),
                            consumed,
                            utility
                        )
                );
                let digit;
                let text = match key {
                    Key::Slash => Some("/"),
                    Key::B => Some("b"),
                    Key::E => Some("e"),
                    Key::J => Some("j"),
                    Key::Digit(n) => {
                        digit = n.to_string();
                        Some(digit.as_str())
                    }
                    _ => None,
                };
                stroke(c, key, text)?;
                json!({"virtual":"key","key":format!("{key:?}"),"edges":["down","up"],
                    "ui_consumed":consumed})
            }
            Self::Kit => {
                ensure!(panel == Panel::Journal && c.ui.editing() && consumed);
                stroke(c, Key::Other(0), Some("industry kit"))?;
                json!({"virtual":"text","text":"industry kit","edges":["down","up"]})
            }
            Self::Aim(point) => {
                ensure!(capture == Capture::Captured && panel == Panel::None && !consumed);
                let camera = c
                    .game
                    .camera()
                    .ok_or_else(|| anyhow::anyhow!("Missing camera"))?;
                let [dx, dy] = motion(camera, point, c.ui.file.values.sensitivity())?;
                let event = json!({"virtual":"motion","dx":dx,"dy":dy,"point":point,
                    "eye":camera.eye,"yaw":camera.view.yaw,"pitch":camera.view.pitch});
                c.send(Event::Motion { dx, dy }, false, &NoPointer);
                ensure!(c.game.camera().is_some_and(|after| aimed(after, point)));
                event
            }
            Self::Place => {
                ensure!(capture == Capture::Captured && panel == Panel::None && !consumed);
                for state in [ElementState::Pressed, ElementState::Released] {
                    c.route(&mouse(MouseButton::Right, state), keys, dpi, &NoPointer);
                }
                json!({"virtual":"right","edges":["down","up"]})
            }
        };
        Ok(row)
    }
}
