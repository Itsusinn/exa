//! Feed only this window's production event conversion without system input, clipboard or IME backends.
use super::offline;
use crate::{controls::Controls, keys::Keys};
use anyhow::{ensure, Result};
use exa_desktop::Pointer;
use serde_json::{json, Value};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
    keyboard::{Key, ModifiersState, NamedKey},
};

pub(super) const PREEDIT: &str = "林";
pub(super) const NAME: &str = "林川";

pub(in crate::check) struct NoPointer;

impl Pointer for NoPointer {
    fn grab(&self) -> Result<(), String> {
        unreachable!("Virtual input must never capture the system cursor")
    }

    fn restore(&self) -> Result<(), String> {
        unreachable!("Virtual input must never release the system cursor")
    }
}

#[derive(Clone, Copy)]
pub(super) enum Input {
    Focus,
    Key(NamedKey),
    Press([f32; 2]),
    Release,
    SelectAll,
    Preedit,
    Commit,
    Resize,
}

impl Input {
    pub fn send(
        self,
        c: &mut Controls,
        keys: &mut Keys,
        dpi: f64,
        resize: impl FnOnce(),
    ) -> Result<Value> {
        offline(c)?;
        ensure!(c.focused || matches!(self, Self::Focus));
        let device_id = DeviceId::dummy();
        let mouse = |state| WindowEvent::MouseInput {
            device_id,
            state,
            button: MouseButton::Left,
        };
        let event = match self {
            Self::Focus => {
                c.focus(true, &NoPointer);
                json!({"virtual":"focus"})
            }
            Self::Key(key) => {
                stroke(c, Key::Named(key), None, ModifiersState::empty());
                json!({"virtual":format!("{key:?}")})
            }
            Self::Press([x, y]) => {
                let moved = WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(x.into(), y.into()),
                };
                c.route(&moved, keys, dpi, &NoPointer);
                c.route(&mouse(ElementState::Pressed), keys, dpi, &NoPointer);
                json!({"virtual":"left-down","pixel":[x,y]})
            }
            Self::Release => {
                c.route(&mouse(ElementState::Released), keys, dpi, &NoPointer);
                json!({"virtual":"left-up"})
            }
            Self::SelectAll => {
                ensure!(c.ui.editing());
                stroke(c, Key::Character("a".into()), None, ModifiersState::CONTROL);
                json!({"virtual":"select-all"})
            }
            Self::Preedit => {
                ensure!(c.ui.editing());
                let ime = Ime::Preedit(PREEDIT.into(), Some((0, PREEDIT.len())));
                c.route(&WindowEvent::Ime(ime), keys, dpi, &NoPointer);
                ensure!(c.ui.input.composition.active);
                json!({"virtual":"ime-preedit"})
            }
            Self::Commit => {
                ensure!(c.ui.editing() && c.ui.input.composition.active);
                let ime = Ime::Commit(NAME.into());
                c.route(&WindowEvent::Ime(ime), keys, dpi, &NoPointer);
                // Simulate a duplicate character accompanying commit in the same batch. Show one copy next frame.
                stroke(
                    c,
                    Key::Character(NAME.into()),
                    Some(NAME),
                    ModifiersState::empty(),
                );
                ensure!(!c.ui.input.composition.active);
                json!({"virtual":"ime-commit-echo"})
            }
            Self::Resize => {
                resize();
                json!({"virtual":"resize","request_size":super::RESIZED})
            }
        };
        offline(c)?;
        Ok(event)
    }
}

// Reuse WindowEvent::KeyboardInput conversion because winit KeyEvent has private platform fields.
pub(in crate::check) fn stroke(
    c: &mut Controls,
    key: Key,
    text: Option<&str>,
    modifiers: ModifiersState,
) {
    let ui = &mut c.ui;
    let editing = ui.editing();
    ui.input.modifiers(modifiers);
    for pressed in [true, false] {
        ui.input
            .key(&key, text, pressed, false, editing, &ui.platform);
    }
    ui.input.modifiers(ModifiersState::empty());
}
