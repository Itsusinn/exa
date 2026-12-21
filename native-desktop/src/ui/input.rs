//! 收集一次重绘前的输入。绝对坐标和像素滚动量留到布局时统一换算。
use super::platform::Platform;
use crate::keys::Composition;
use exa_native_ui::egui::{
    self, pos2, vec2, Event, ImeEvent, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2,
    RawInput, Rect,
};
use winit::{
    event::{MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{Key as Logical, ModifiersState, NamedKey},
};

#[derive(Default)]
pub(crate) struct Input {
    events: Vec<Event>,
    cursor: Option<Pos2>,
    scale: f32,
    modifiers: Modifiers,
    meta: bool,
    copy_requested: bool,
    pub composition: Composition,
}

impl Input {
    /// 布局已经取走上一批事件。其后新收到的输入必须先交给下一次布局。
    pub(super) fn has_pending(&self) -> bool {
        !self.events.is_empty()
    }

    /// 输入法可能先提交候选，再在同一批送来确认键。
    pub(super) fn composing(&self) -> bool {
        self.composition.active
            || self
                .events
                .iter()
                .any(|event| matches!(event, Event::Ime(_)))
    }

    /// 与上一次布局使用同一倍率，物理坐标保留到取事件时才换算。
    pub(super) fn pointer(&self) -> Option<Pos2> {
        self.cursor
            .filter(|_| self.scale > 0.)
            .map(|p| (p.to_vec2() / self.scale).to_pos2())
    }

    pub fn take_copy(&mut self) -> bool {
        std::mem::take(&mut self.copy_requested)
    }

    pub fn reset(&mut self, ctx: &egui::Context) {
        self.events.clear();
        self.composition = Composition::default();
        self.copy_requested = false;
        self.scale = 0.;
        // 失焦时菜单会丢弃整批输入，不能靠伪造释放事件清理旧拖动。
        ctx.stop_dragging();
        ctx.input_mut(|i| {
            i.keys_down.clear();
            i.modifiers = Modifiers::NONE;
            i.pointer = Default::default();
        });
    }

    pub fn window(&mut self, event: &WindowEvent, editing: bool, platform: &Platform) {
        match event {
            WindowEvent::ModifiersChanged(m) => self.modifiers(m.state()),
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic: false,
                ..
            } => self.key(
                &key.logical_key,
                key.text.as_deref(),
                key.state.is_pressed(),
                key.repeat,
                editing,
                platform,
            ),
            WindowEvent::Ime(ime) if editing => {
                if let Some(event) = self.composition.ime(ime) {
                    self.events.push(Event::Ime(event));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let pos = pos2(position.x as f32, position.y as f32);
                self.cursor = Some(pos);
                if let Some(Event::PointerMoved(last)) = self.events.last_mut() {
                    *last = pos;
                } else {
                    self.events.push(Event::PointerMoved(pos));
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.events.push(Event::PointerGone);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return,
                };
                if self.cursor.is_some() || !state.is_pressed() {
                    let pos = self.cursor.unwrap_or(pos2(-1., -1.));
                    self.events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed: state.is_pressed(),
                        modifiers: self.modifiers,
                    });
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (delta, unit) = match *delta {
                    MouseScrollDelta::LineDelta(x, y) => (vec2(x, y), MouseWheelUnit::Line),
                    MouseScrollDelta::PixelDelta(p) => {
                        (vec2(p.x as f32, p.y as f32), MouseWheelUnit::Point)
                    }
                };
                self.events.push(Event::MouseWheel {
                    unit,
                    delta,
                    phase: match phase {
                        TouchPhase::Started => egui::TouchPhase::Start,
                        TouchPhase::Moved => egui::TouchPhase::Move,
                        TouchPhase::Ended => egui::TouchPhase::End,
                        TouchPhase::Cancelled => egui::TouchPhase::Cancel,
                    },
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: self.modifiers,
                });
            }
            _ => {}
        }
    }

    pub fn modifiers(&mut self, state: ModifiersState) {
        self.meta = state.super_key();
        self.modifiers = Modifiers {
            ctrl: state.control_key(),
            command: state.control_key(),
            shift: state.shift_key(),
            alt: state.alt_key(),
            mac_cmd: false,
        };
        self.events.push(Event::ModifiersChanged(self.modifiers));
    }

    pub fn key(
        &mut self,
        logical: &Logical,
        text: Option<&str>,
        pressed: bool,
        repeat: bool,
        editing: bool,
        platform: &Platform,
    ) {
        if self.composition.active && pressed {
            return;
        }
        let m = self.modifiers;
        let key = match logical {
            Logical::Character(name) => Key::from_name(name.as_str()),
            Logical::Named(name) => named(*name),
            _ => None,
        };
        if let Some(key) = key {
            if editing && pressed && !m.alt && !self.meta {
                if m.ctrl && matches!(key, Key::C | Key::Insert) {
                    self.copy_requested = true;
                    self.events.push(Event::Copy);
                    return;
                }
                if m.ctrl && key == Key::X || m.shift && key == Key::Delete {
                    self.copy_requested = true;
                    self.events.push(Event::Cut);
                    return;
                }
                if m.ctrl && key == Key::V || m.shift && key == Key::Insert {
                    if let Some(text) = platform.paste() {
                        self.events.push(Event::Paste(text.replace("\r\n", "\n")));
                    }
                    return;
                }
            }
            self.events.push(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat,
                modifiers: m,
            });
        }
        if let Some(text) = text.filter(|_| editing && pressed && !self.meta && m.ctrl == m.alt) {
            if self.composition.key_text(text) {
                self.events.push(Event::Text(text.into()));
            }
        }
    }

    pub fn cancel_preedit(&mut self) {
        self.events.push(Event::Ime(ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        }));
    }

    pub fn take(&mut self, [w, h]: [u32; 2], scale: f32, focused: bool, time: f64) -> RawInput {
        // 一帧前可经历多次 winit 等待。到真正取走输入时才结束提交回显去重。
        self.composition.end_batch();
        let mut events = std::mem::take(&mut self.events);
        if self.scale != scale {
            self.scale = scale;
            if let Some(pos) = self.cursor {
                events.push(Event::PointerMoved(pos));
            }
        }
        for event in &mut events {
            match event {
                Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => {
                    *pos = (pos.to_vec2() / scale).to_pos2();
                }
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    ..
                } => *delta /= scale,
                _ => {}
            }
        }
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(w as f32, h as f32) / scale,
            )),
            events,
            focused,
            time: Some(time),
            ..Default::default()
        };
        let viewport = raw.viewports.get_mut(&raw.viewport_id).unwrap();
        viewport.native_pixels_per_point = Some(scale);
        viewport.focused = Some(focused);
        raw
    }
}

fn named(key: NamedKey) -> Option<Key> {
    Some(match key {
        NamedKey::Enter => Key::Enter,
        NamedKey::Space => Key::Space,
        NamedKey::Escape => Key::Escape,
        NamedKey::Tab => Key::Tab,
        NamedKey::Backspace => Key::Backspace,
        NamedKey::Delete => Key::Delete,
        NamedKey::Insert => Key::Insert,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        NamedKey::ArrowUp => Key::ArrowUp,
        NamedKey::ArrowDown => Key::ArrowDown,
        NamedKey::ArrowLeft => Key::ArrowLeft,
        NamedKey::ArrowRight => Key::ArrowRight,
        NamedKey::F6 => Key::F6,
        _ => return None,
    })
}
