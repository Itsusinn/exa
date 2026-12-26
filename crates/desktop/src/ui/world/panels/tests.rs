//! Use normal window dispatch, layout and commit for virtual input without creating a swapchain.
use super::super::tests::label;
use super::*;
use crate::ui::tests::{Driver, Forbidden};
use exa_client_runtime::input::{Capture, Direction, Edge, Key};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, WindowEvent},
    keyboard::{Key as Logical, NamedKey},
};

impl Driver {
    fn edge(&mut self, key: Key, edge: Edge, synthetic: bool) {
        let c = &mut self.controls;
        c.sync_ui(&Forbidden);
        let ui = &mut c.ui;
        let consumed = ui.consumes();
        if consumed && !synthetic && ui.focused && !ui.blocked {
            let named = match key {
                Key::Tab => Some(NamedKey::Tab),
                Key::Escape => Some(NamedKey::Escape),
                Key::Space => Some(NamedKey::Space),
                Key::F6 => Some(NamedKey::F6),
                Key::PageDown => Some(NamedKey::PageDown),
                Key::PageUp => Some(NamedKey::PageUp),
                Key::Arrow(Direction::Right) => Some(NamedKey::ArrowRight),
                Key::Enter => Some(NamedKey::Enter),
                _ => None,
            };
            let text = match key {
                Key::B => "b",
                Key::C => "c",
                Key::T => "t",
                Key::E => "e",
                Key::Slash => "/",
                _ => "",
            };
            let logical = named.map_or_else(|| Logical::Character(text.into()), Logical::Named);
            ui.input.key(
                &logical,
                (!text.is_empty()).then_some(text),
                edge != Edge::Release,
                edge == Edge::Repeat,
                ui.editing(),
                &ui.platform,
            );
        }
        c.translated(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Default::default(),
            },
            consumed,
            synthetic,
            &Forbidden,
        );
    }

    pub(in crate::ui::world) fn tap(&mut self, key: Key) {
        self.edge(key, Edge::Press, false);
        self.edge(key, Edge::Release, false);
        self.batch();
    }

    fn draft(&mut self) -> (Output, Option<Request>) {
        let c = &mut self.controls;
        c.sync_ui(&Forbidden);
        let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
        out.full.textures_delta.clear();
        (out, request)
    }

    fn batch(&mut self) {
        let (out, request) = self.draft();
        let c = &mut self.controls;
        let menu = matches!(c.game.frame().flow, Flow::Home | Flow::Entering)
            && out.consumed
            && !out.full.shapes.is_empty();
        if let Some(request) = request {
            c.dispatch_world(request, &Forbidden);
        }
        assert!(!c.finish_ui(out, menu, None, &Forbidden));
    }

    fn panel(&self) -> Panel {
        self.controls.ui.world.ui.panel
    }

    fn locate(&mut self, name: &str) -> egui::Pos2 {
        let out = self.layout();
        let p = label(&out, name).expect("Panel control not found");
        let scale = out.full.pixels_per_point;
        self.finish(out);
        (p.to_vec2() * scale).to_pos2()
    }

    fn point_at(&mut self, p: egui::Pos2) {
        self.window(WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(p.x), f64::from(p.y)),
        });
    }

    fn button(&mut self, state: ElementState) {
        self.window(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        });
    }

    fn press_label(&mut self, name: &str) {
        let p = self.locate(name);
        self.point_at(p);
        self.batch();
        self.button(ElementState::Pressed);
        self.batch();
    }

    pub(in crate::ui::world) fn choose(&mut self, name: &str) {
        self.press_label(name);
        self.button(ElementState::Released);
        self.batch();
    }
}

#[test]
fn tab_blocks_the_same_batch_and_only_real_edges_change_pages() {
    let mut d = Driver::new(&["--demo"]);
    d.click();
    d.edge(Key::Tab, Edge::Press, false);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    assert!(d.controls.ui.modal());
    d.batch();
    assert_eq!(d.panel(), Panel::Inventory);
    d.edge(Key::Tab, Edge::Repeat, false);
    d.edge(Key::Tab, Edge::Release, true);
    d.edge(Key::Tab, Edge::Press, true);
    d.batch();
    assert_eq!(d.panel(), Panel::Inventory);
    d.tap(Key::Tab);
    assert_eq!(d.panel(), Panel::None);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.batch();
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}

#[test]
fn tabs_switch_with_pointer_and_keyboard_without_world_input() {
    let mut d = Driver::new(&["--demo"]);
    d.click();
    d.tap(Key::Tab);
    d.choose("状态  B");
    assert_eq!(d.panel(), Panel::Body);
    d.choose("任务  T");
    assert_eq!(d.panel(), Panel::Tasks);
    let output = d.layout();
    assert!(label(&output, "离线漫游仅供探索").is_some());
    d.finish(output);
    d.tap(Key::B);
    assert_eq!(d.panel(), Panel::Body);
    d.tap(Key::T);
    assert_eq!(d.panel(), Panel::Tasks);
    d.tap(Key::T);
    assert_eq!(d.panel(), Panel::Inventory);
    d.tap(Key::T);
    d.tap(Key::Tab);
    assert_eq!(d.panel(), Panel::None);
    assert_eq!(d.controls.game.capture(), Capture::Free);
}

#[test]
fn blur_cancels_pending_open_and_pressed_button_before_release() {
    let mut d = Driver::new(&["--demo"]);
    d.edge(Key::Tab, Edge::Press, false);
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    d.batch();
    assert_eq!(d.panel(), Panel::None);
    d.tap(Key::Tab);
    d.press_label("行动记录");
    d.controls.focus(false, &Forbidden);
    d.controls.focus(true, &Forbidden);
    d.button(ElementState::Released);
    d.batch();
    assert_eq!(d.panel(), Panel::Inventory);
    let scope = d.controls.game.frame().scope;
    d.choose("行动记录");
    assert_eq!(d.panel(), Panel::Journal);
    assert_ne!(d.controls.game.frame().scope, scope);
    d.tap(Key::Tab);
    assert_eq!(d.panel(), Panel::None);
}

#[test]
fn seat_wait_and_replaced_source_cancel_queued_or_visible_bags() {
    let mut d = Driver::new(&["--demo"]);
    d.edge(Key::Tab, Edge::Press, false);
    d.edge(Key::Tab, Edge::Release, false);
    let c = &mut d.controls;
    let waiting = Frame {
        seat_pending: true,
        ..c.game.frame()
    };
    assert!(c.ui.sync_world(&waiting).is_none());
    d.batch();
    assert_eq!(d.panel(), Panel::None);
    d.tap(Key::Tab);
    d.press_label("行动记录");
    let c = &mut d.controls;
    let replaced = Frame {
        frontier_source: Some(10),
        ..c.game.frame()
    };
    let close = c.ui.sync_world(&replaced).unwrap();
    assert_eq!(close, Ui::default());
    let effects = c.game.set_ui(close);
    c.apply(effects, &Forbidden);
    d.button(ElementState::Released);
    d.batch();
    assert_eq!(d.panel(), Panel::None);
    assert_eq!(d.controls.game.capture(), Capture::Free);
}

#[test]
fn relayout_does_not_duplicate_navigation_and_disconnect_forgets_the_bag() {
    let mut d = Driver::new(&["--demo"]);
    d.controls.ui.context.on_end_pass(
        "Inventory relayout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        }),
    );
    d.tap(Key::Tab);
    let out = d.layout();
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    assert!(
        label(&out, "随身物品").is_some(),
        "Missing inventory heading"
    );
    d.finish(out);
    d.choose("行动记录");
    d.choose("返回背包");
    assert_eq!(d.panel(), Panel::Inventory);
    let effects = d.controls.game.disconnect();
    d.controls.apply(effects, &Forbidden);
    d.controls.sync_ui(&Forbidden);
    assert_eq!(d.panel(), Panel::None);
    assert_eq!(d.controls.ui.menu.panel(), Panel::Home);
}
