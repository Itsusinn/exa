//! Only the last presented egui pass may accept virtual UI input.
use super::Status;
use exa_client_runtime::{input::Panel, Controller, Flow, Scope};
use exa_ui::{
    egui::{Galley, Pos2, Rect, Shape},
    theme, Output,
};
use serde_json::{json, Value};
use std::sync::Arc;
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
};

pub(crate) enum UiAction {
    Inspect,
    Move(Pos2),
    Click(Pos2),
    Scroll(Pos2, f32),
    Text(String),
}

impl UiAction {
    fn dispatch(self, mut send: impl FnMut(WindowEvent)) {
        let device_id = DeviceId::dummy();
        let move_to = |pos: Pos2| WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(pos.x.into(), pos.y.into()),
        };
        match self {
            Self::Move(pos) => send(move_to(pos)),
            Self::Click(pos) => {
                send(move_to(pos));
                for state in [ElementState::Pressed, ElementState::Released] {
                    send(WindowEvent::MouseInput {
                        device_id,
                        state,
                        button: MouseButton::Left,
                    });
                }
            }
            Self::Scroll(pos, lines) => {
                send(move_to(pos));
                send(WindowEvent::MouseWheel {
                    device_id,
                    delta: MouseScrollDelta::LineDelta(0., lines),
                    phase: TouchPhase::Moved,
                });
            }
            Self::Text(text) => send(WindowEvent::Ime(Ime::Commit(text))),
            Self::Inspect => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Screen {
    scope: Scope,
    flow: Flow,
    panel: Panel,
    size: [u32; 2],
    scale: f32,
}

impl Screen {
    fn current(ui: &Status, game: &Controller, size: [u32; 2], dpi: f64) -> Self {
        let frame = game.frame();
        Self {
            scope: frame.scope,
            flow: frame.flow,
            panel: ui.check_panel(),
            size,
            scale: theme::pixels_per_point(ui.file.values.scale, size, dpi as f32),
        }
    }
}

#[derive(Default)]
pub(super) struct Layout {
    pub(super) root: Option<std::path::PathBuf>,
    pass: Pass,
    labels: Vec<(Rect, Arc<Galley>)>,
}

#[derive(Default)]
enum Pass {
    #[default]
    Empty,
    Drawing(Screen),
    Presented(Screen),
    Queued(Screen, UiAction),
}

impl Layout {
    // The MCP directory belongs to the session, even when the window loses focus.
    pub(super) fn invalidate(&mut self) {
        self.pass = Pass::Empty;
        self.labels.clear();
    }

    pub(super) fn presented(&mut self) {
        if let Pass::Drawing(screen) = self.pass {
            self.pass = Pass::Presented(screen);
        }
    }

    pub(super) fn begin(&mut self, ui: &mut Status, game: &Controller, size: [u32; 2], dpi: f64) {
        let screen = Screen::current(ui, game, size, dpi);
        // A resize or session transition can occur between the request and redraw.
        // Send events only through the UI branch of route, never the world translator.
        if let Pass::Queued(source, action) =
            std::mem::replace(&mut self.pass, Pass::Drawing(screen))
        {
            if source == screen && ui.focused && !ui.blocked {
                action.dispatch(|event| {
                    ui.event(&event, game.capture());
                });
            }
        }
    }

    pub(super) fn record(&mut self, output: &Output) {
        let full = &output.full;
        let screen = match self.pass {
            Pass::Drawing(screen) if screen.scale == full.pixels_per_point => screen,
            _ => return self.invalidate(),
        };
        self.labels.clear();
        let viewport = Rect::from_min_size(
            Pos2::ZERO,
            screen.size.map(|v| v as f32 / screen.scale).into(),
        );
        for clipped in &full.shapes {
            if let Shape::Text(text) = &clipped.shape {
                let rect = text
                    .galley
                    .rect
                    .translate(text.pos.to_vec2())
                    .intersect(clipped.clip_rect)
                    .intersect(viewport);
                if rect.is_positive() && !text.galley.text().is_empty() {
                    self.labels.push((rect, text.galley.clone()));
                }
            }
        }
    }
}

impl Status {
    pub(crate) fn enable_automation(&mut self, root: &std::path::Path) {
        self.automation = Some(Layout {
            root: Some(root.to_owned()),
            ..Layout::default()
        });
    }

    pub(crate) fn virtual_ui(
        &mut self,
        game: &Controller,
        size: [u32; 2],
        dpi: f64,
        action: UiAction,
    ) -> Result<Value, String> {
        let screen = Screen::current(self, game, size, dpi);
        let [width, height] = size;
        let editing = self.editing();
        let modal = self.menu.visible() || self.modal();
        let layout = self.automation.as_mut().ok_or("virtual UI is disabled")?;
        if !self.focused
            || self.blocked
            || !matches!(layout.pass, Pass::Presented(source) if source == screen)
            || size.contains(&0)
        {
            return Err("UI is not ready; wait for a new presented frame".into());
        }
        match action {
            UiAction::Inspect => {
                let target = |text: &str, rect: Rect| {
                    let p = rect.center().to_vec2() * screen.scale;
                    json!({"text": text, "x": p.x, "y": p.y})
                };
                let mut targets: Vec<_> = self
                    .menu
                    .visible_controls()
                    .map(|(text, rect)| target(text, rect))
                    .collect();
                for (rect, galley) in &layout.labels {
                    if !self
                        .menu
                        .visible_controls()
                        .any(|(label, _)| label == galley.text())
                    {
                        targets.push(target(galley.text(), *rect));
                    }
                }
                return Ok(json!({"width": width, "height": height, "targets": targets,
                    "panel": format!("{:?}", screen.panel), "editing": editing}));
            }
            UiAction::Text(_) => {
                if !editing || !self.context.text_edit_focused() {
                    return Err("no focused text field".into());
                }
            }
            UiAction::Click(pos) | UiAction::Move(pos) | UiAction::Scroll(pos, _) => {
                if !(0.0..width as f32).contains(&pos.x) || !(0.0..height as f32).contains(&pos.y) {
                    return Err("position is outside the UI viewport".into());
                }
                if !modal && !matches!(action, UiAction::Move(_)) {
                    return Err("no active UI panel".into());
                }
                if matches!(action, UiAction::Click(_)) {
                    let point = (pos.to_vec2() / screen.scale).to_pos2();
                    let hit = if self.menu.visible() {
                        self.menu
                            .visible_controls()
                            .any(|(_, rect)| rect.contains(point))
                    } else {
                        self.context
                            .interactive_rects_last_pass()
                            .iter()
                            .any(|r| r.contains(point))
                    };
                    if !hit {
                        return Err("position does not hit a UI control".into());
                    }
                }
            }
        }
        layout.pass = Pass::Queued(screen, action);
        Ok(json!({"queued": true}))
    }
}
