use exa_native_client::input::{Button, Direction, Edge, Event, Key, Modifiers};
use exa_native_ui::egui::ImeEvent;
use winit::{
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    keyboard::{
        Key as Logical, KeyCode as Code, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey,
    },
};

pub(crate) fn physical(key: PhysicalKey) -> Key {
    use Code::*;
    match key {
        PhysicalKey::Unidentified(NativeKeyCode::Windows(scan)) => Key::Other(scan | 0x8000),
        PhysicalKey::Unidentified(_) => Key::Other(u16::MAX),
        PhysicalKey::Code(code) => match code {
            KeyI => Key::I,
            KeyL => Key::L,
            KeyM => Key::M,
            KeyN => Key::N,
            KeyO => Key::O,
            KeyQ => Key::Q,
            KeyT => Key::T,
            KeyX => Key::X,
            KeyY => Key::Y,
            KeyW => Key::W,
            KeyA => Key::A,
            KeyS => Key::S,
            KeyD => Key::D,
            KeyF => Key::F,
            KeyG => Key::G,
            KeyE => Key::E,
            KeyR => Key::R,
            KeyP => Key::P,
            KeyB => Key::B,
            KeyJ => Key::J,
            KeyU => Key::U,
            KeyH => Key::H,
            KeyK => Key::K,
            KeyZ => Key::Z,
            KeyV => Key::V,
            KeyC => Key::C,
            ArrowUp => Key::Arrow(Direction::Up),
            ArrowDown => Key::Arrow(Direction::Down),
            ArrowLeft => Key::Arrow(Direction::Left),
            ArrowRight => Key::Arrow(Direction::Right),
            Digit0 | Digit1 | Digit2 | Digit3 | Digit4 | Digit5 | Digit6 | Digit7 | Digit8
            | Digit9 => Key::Digit((code as u16 - Digit0 as u16) as u8),
            ShiftLeft => Key::ShiftLeft,
            ShiftRight => Key::ShiftRight,
            ControlLeft => Key::CtrlLeft,
            ControlRight => Key::CtrlRight,
            Space => Key::Space,
            Slash => Key::Slash,
            Escape => Key::Escape,
            Tab => Key::Tab,
            Enter => Key::Enter,
            NumpadEnter => Key::NumpadEnter,
            PageUp => Key::PageUp,
            PageDown => Key::PageDown,
            F6 => Key::F6,
            _ => Key::Other(code as u16),
        },
    }
}

fn logical(key: &Logical, position: Key) -> Key {
    use NamedKey::*;
    match key {
        Logical::Named(named) => match named {
            ArrowUp => Key::Arrow(Direction::Up),
            ArrowDown => Key::Arrow(Direction::Down),
            ArrowLeft => Key::Arrow(Direction::Left),
            ArrowRight => Key::Arrow(Direction::Right),
            Space => Key::Space,
            Escape => Key::Escape,
            Tab => Key::Tab,
            Enter if position == Key::NumpadEnter => Key::NumpadEnter,
            Enter => Key::Enter,
            PageUp => Key::PageUp,
            PageDown => Key::PageDown,
            F6 => Key::F6,
            Shift | Control => position,
            _ => Key::Other(0),
        },
        Logical::Character(ch) if ch.len() == 1 => match ch.as_bytes()[0].to_ascii_lowercase() {
            b'i' => Key::I,
            b'l' => Key::L,
            b'm' => Key::M,
            b'n' => Key::N,
            b'o' => Key::O,
            b'q' => Key::Q,
            b't' => Key::T,
            b'x' => Key::X,
            b'y' => Key::Y,
            b'w' => Key::W,
            b'a' => Key::A,
            b's' => Key::S,
            b'd' => Key::D,
            b'f' => Key::F,
            b'g' => Key::G,
            b'e' => Key::E,
            b'r' => Key::R,
            b'p' => Key::P,
            b'b' => Key::B,
            b'j' => Key::J,
            b'u' => Key::U,
            b'h' => Key::H,
            b'k' => Key::K,
            b'z' => Key::Z,
            b'v' => Key::V,
            b'c' => Key::C,
            b'/' => Key::Slash,
            b' ' => Key::Space,
            n @ b'0'..=b'9' => Key::Digit(n - b'0'),
            _ => Key::Other(0),
        },
        _ => Key::Other(0),
    }
}

fn edge(state: ElementState, repeat: bool) -> Edge {
    match state {
        ElementState::Released => Edge::Release,
        ElementState::Pressed if repeat => Edge::Repeat,
        ElementState::Pressed => Edge::Press,
    }
}

fn modifiers(m: ModifiersState) -> Modifiers {
    Modifiers {
        shift: m.shift_key(),
        ctrl: m.control_key(),
        alt: m.alt_key(),
        meta: m.super_key(),
    }
}

fn lines(delta: MouseScrollDelta, dpi: f64) -> f64 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y.into(),
        MouseScrollDelta::PixelDelta(p) => p.y / (40.0 * dpi),
    }
}

#[derive(Default)]
pub struct Keys {
    mods: Modifiers,
}

/// Send preedit and commits only to the active text control. World keys never reinterpret text.
#[derive(Default)]
pub struct Composition {
    pub active: bool,
    commit: Option<String>,
}

impl Composition {
    pub fn end_batch(&mut self) {
        self.commit = None;
    }

    pub fn key_text(&mut self, text: &str) -> bool {
        !self.active
            && !text.chars().any(char::is_control)
            && self.commit.take().as_deref() != Some(text)
    }

    pub fn ime(&mut self, ime: &Ime) -> Option<ImeEvent> {
        Some(match ime {
            Ime::Preedit(text, range) => {
                self.active = !text.is_empty();
                let active_range_chars = range.and_then(|(start, end)| {
                    let first = text.get(..start)?.chars().count();
                    Some(first..first + text.get(start..end)?.chars().count())
                });
                ImeEvent::Preedit {
                    text: text.clone(),
                    active_range_chars,
                }
            }
            Ime::Commit(text) => {
                self.active = false;
                self.commit = Some(text.clone());
                ImeEvent::Commit(text.clone())
            }
            Ime::Disabled if self.active => {
                self.active = false;
                ImeEvent::Preedit {
                    text: String::new(),
                    active_range_chars: None,
                }
            }
            _ => return None,
        })
    }
}

impl Keys {
    pub fn translate(
        &mut self,
        event: &WindowEvent,
        dpi: f64,
        mut send: impl FnMut(Event<'_>, bool) -> bool,
    ) {
        match event {
            WindowEvent::ModifiersChanged(m) => self.mods = modifiers(m.state()),
            WindowEvent::KeyboardInput {
                event: k,
                is_synthetic,
                ..
            } => {
                let edge = edge(k.state, k.repeat);
                let physical = physical(k.physical_key);
                send(
                    Event::Key {
                        physical,
                        logical: logical(&k.logical_key, physical),
                        edge,
                        modifiers: self.mods,
                    },
                    *is_synthetic,
                );
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                    _ => return,
                };
                send(Event::Button(button, edge(*state, false)), false);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                send(Event::Wheel(lines(*delta, dpi)), false);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;

    #[test]
    fn layout_edges_and_wheel() {
        let w = physical(Code::KeyW.into());
        assert_eq!(w, Key::W);
        assert_eq!(logical(&Logical::Character("Z".into()), w), Key::Z);
        assert_eq!(physical(Code::Digit9.into()), Key::Digit(9));
        assert_eq!(physical(Code::ControlRight.into()), Key::CtrlRight);
        assert_eq!(physical(Code::ShiftLeft.into()), Key::ShiftLeft);
        assert_ne!(physical(Code::ShiftRight.into()), Key::ShiftLeft);
        assert!(modifiers(ModifiersState::CONTROL | ModifiersState::SHIFT).shift);
        assert_eq!(edge(ElementState::Pressed, true), Edge::Repeat);
        assert_eq!(edge(ElementState::Released, true), Edge::Release);
        assert_eq!(
            lines(
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -40.)),
                2.
            ),
            -0.5
        );
    }

    #[test]
    fn ime_commits_once_and_keeps_intentional_repeats() {
        let mut keys = Composition::default();
        let mut text = String::new();
        for ime in [Ime::Preedit("zhong".into(), None), Ime::Commit("中".into())] {
            if let Some(ImeEvent::Commit(t)) = keys.ime(&ime) {
                text.push_str(&t);
            }
            if keys.active {
                assert!(!keys.key_text("z"));
            }
        }
        assert!(text == "中", "IME text changed");
        assert!(!keys.key_text("\r"));
        assert!(!keys.key_text("中"), "Unexpected key text");
        assert!(keys.key_text("中"), "Missing key text");
        let _ = keys.ime(&Ime::Commit("中".into()));
        keys.end_batch();
        assert!(keys.key_text("中"), "Missing key text");
    }
}
