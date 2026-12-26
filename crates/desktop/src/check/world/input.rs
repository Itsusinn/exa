//! winit KeyEvent has private fields. Feed the same key pair to UI and Controller in desktop order.
//! Use WindowEvent conversion for pointer and IME while keeping system backends unavailable.
use super::{menu::input::NoPointer, Controls, Keys};
use anyhow::{ensure, Result};
use exa_client_runtime::input::{Capture, Edge, Event, Key, Mode};
use serde_json::{json, Value};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
    keyboard::{Key as Logical, NamedKey},
};

pub(super) const PREEDIT: &str = "河";
pub(super) const COMMIT: &str = "河谷";
pub(super) const MESSAGE: &str = "河谷w7";

#[derive(Clone, Copy, Debug)]
pub(super) enum Batch {
    Focus,
    Down(&'static str, [f32; 2]),
    Up(&'static str),
    Key(Key),
    Preedit,
    CommitEcho,
    HoldW,
    ReleaseAndDigit,
}

fn key(c: &mut Controls, physical: Key, edge: Edge, text: Option<&str>) -> Result<()> {
    c.sync_ui(&NoPointer);
    let logical = match physical {
        Key::Tab => Logical::Named(NamedKey::Tab),
        Key::Enter => Logical::Named(NamedKey::Enter),
        Key::Escape => Logical::Named(NamedKey::Escape),
        _ => Logical::Character(text.unwrap_or_default().into()),
    };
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
            physical,
            logical: physical,
            edge,
            modifiers: Default::default(),
        },
        consumed,
        false,
        &NoPointer,
    );
    if edge == Edge::Press {
        ensure!(handled, "Virtual key rejected: {physical:?}");
    }
    Ok(())
}

impl Batch {
    pub fn send(self, c: &mut Controls, keys: &mut Keys, dpi: f64) -> Result<Value> {
        ensure!(c.mode == Mode::Virtual && (c.focused || matches!(self, Self::Focus)));
        let device_id = DeviceId::dummy();
        let mouse = |state| WindowEvent::MouseInput {
            device_id,
            button: MouseButton::Left,
            state,
        };
        let stroke = |c: &mut Controls, k, text| -> Result<()> {
            key(c, k, Edge::Press, text)?;
            key(c, k, Edge::Release, text)
        };
        let row = match self {
            Self::Focus => {
                c.focus(true, &NoPointer);
                json!({"virtual":"focus"})
            }
            Self::Down(target, [x, y]) => {
                ensure!(c.game.capture() == Capture::Free && x.is_finite() && y.is_finite());
                let moved = WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(x.into(), y.into()),
                };
                c.route(&moved, keys, dpi, &NoPointer);
                let press = mouse(ElementState::Pressed);
                c.sync_ui(&NoPointer);
                let consumed = c.ui.event(&press, c.game.capture());
                let mut handled = None;
                keys.translate(&press, dpi, |event, skip| {
                    let result = c.translated(event, consumed, skip, &NoPointer);
                    handled = Some(result);
                    result
                });
                let capture = target == "视角";
                ensure!(consumed != capture && handled == Some(consumed));
                ensure!((c.game.capture() == Capture::Captured) == capture);
                // Use whole pixels for world centre. Preserve subpixel positions for control centres.
                let pixel = if capture {
                    ensure!(x.fract() == 0. && y.fract() == 0.);
                    json!([x as u32, y as u32])
                } else {
                    json!([x, y])
                };
                json!({"virtual":"left-down","pixel":pixel,"target":target,
                    "ui_consumed":consumed,"handled":handled})
            }
            Self::Up(target) => {
                c.route(&mouse(ElementState::Released), keys, dpi, &NoPointer);
                json!({"virtual":"left-up","target":target})
            }
            Self::Key(k) => {
                let text = match k {
                    Key::Digit(9) => Some("9"),
                    Key::Escape | Key::Enter | Key::Tab => None,
                    _ => anyhow::bail!("Key outside the check route"),
                };
                let consumed = c.ui.consumes();
                stroke(c, k, text)?;
                json!({"virtual":"key","key":format!("{k:?}"),"edges":["down","up"],"ui_consumed":consumed})
            }
            Self::Preedit => {
                ensure!(c.ui.editing());
                let ime = Ime::Preedit(PREEDIT.into(), Some((0, PREEDIT.len())));
                c.route(&WindowEvent::Ime(ime), keys, dpi, &NoPointer);
                ensure!(c.ui.input.composition.active);
                json!({"virtual":"ime-preedit","text":PREEDIT})
            }
            Self::CommitEcho => {
                ensure!(c.ui.editing() && c.ui.input.composition.active);
                c.route(
                    &WindowEvent::Ime(Ime::Commit(COMMIT.into())),
                    keys,
                    dpi,
                    &NoPointer,
                );
                stroke(c, Key::Other(0), Some(COMMIT))?;
                ensure!(!c.ui.input.composition.active);
                json!({"virtual":"ime-commit-echo","text":COMMIT,"edges":["down","up"]})
            }
            Self::HoldW => {
                ensure!(c.ui.editing() && c.ui.consumes());
                key(c, Key::W, Edge::Press, Some("w"))?;
                json!({"virtual":"w-down","ui_consumed":true})
            }
            Self::ReleaseAndDigit => {
                ensure!(c.ui.editing() && c.ui.consumes());
                key(c, Key::W, Edge::Release, Some("w"))?;
                stroke(c, Key::Digit(7), Some("7"))?;
                json!({"virtual":"w-up-7","edges":["w-up","7-down","7-up"],"ui_consumed":true})
            }
        };
        Ok(row)
    }
}
