//! Use virtual input and CPU layout. Hand off every valid frame without a window or graphics device.
use super::*;
use crate::keys::Keys;
use std::{
    thread,
    time::{Duration, Instant},
};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton},
};

pub(super) struct Screen {
    pub c: Controls,
    pub keys: Keys,
    pub size: [u32; 2],
}

impl Screen {
    pub fn wait(&mut self, ready: impl Fn(&Controller) -> bool) {
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            self.c.tick_world(0., &Forbidden);
            let g = &self.c.game;
            let f = g.frame();
            assert!(!f.local_error, "Session check failed: {:?}", f);
            if ready(g) {
                return;
            }
            assert!(
                Instant::now() < until && !matches!(f.flow, Flow::Home | Flow::Exited),
                "Session wait failed: {f:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn layout(&mut self) -> (Output, Option<Request>) {
        self.c.sync_ui(&Forbidden);
        let (mut out, request) = self.c.ui.layout(&mut self.c.game, self.size, 1.);
        out.full.textures_delta.clear();
        (out, request)
    }

    fn finish(&mut self, out: Output, request: Option<Request>) {
        let menu = matches!(self.c.game.frame().flow, Flow::Home | Flow::Entering)
            && out.consumed
            && !out.full.shapes.is_empty();
        if let Some(request) = request {
            self.c.dispatch_world(request, &Forbidden);
        }
        assert!(!self.c.finish_ui(out, menu, None, &Forbidden));
    }

    pub fn frame(&mut self) {
        let (out, request) = self.layout();
        self.finish(out, request);
    }

    pub fn wait_label(&mut self, name: &str) {
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            self.c.tick_world(0., &Forbidden);
            let (out, request) = self.layout();
            let visible = label(&out, name).is_some();
            self.finish(out, request);
            if visible {
                return;
            }
            let f = self.c.game.frame();
            assert!(
                f.connected && Instant::now() < until,
                "Timeout waiting for {name}"
            );
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn tap(&mut self, key: Key) {
        let logical = match key {
            Key::Digit(n) => Logical::Character(n.to_string().into()),
            Key::E => Logical::Character("e".into()),
            Key::Escape => Logical::Named(NamedKey::Escape),
            Key::PageUp => Logical::Named(NamedKey::PageUp),
            Key::PageDown => Logical::Named(NamedKey::PageDown),
            _ => unreachable!(),
        };
        for edge in [Edge::Press, Edge::Release] {
            let c = &mut self.c;
            c.sync_ui(&Forbidden);
            let ui = &mut c.ui;
            let consumed = ui.consumes();
            if consumed && ui.focused && !ui.blocked {
                ui.input.key(
                    &logical,
                    logical.to_text(),
                    edge == Edge::Press,
                    false,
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
                false,
                &Forbidden,
            );
        }
        self.frame();
    }

    fn point(&mut self, p: egui::Pos2) {
        let event = WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(p.x), f64::from(p.y)),
        };
        self.c.route(&event, &mut self.keys, 1., &Forbidden);
        self.frame();
    }

    fn button(&mut self, state: ElementState) {
        let event = WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            button: MouseButton::Left,
            state,
        };
        self.c.route(&event, &mut self.keys, 1., &Forbidden);
    }

    pub fn inspect(&mut self, id: u64) {
        if self.c.game.inspection().is_some() {
            self.tap(Key::Escape);
            self.frame();
        }
        let [w, h] = self.size;
        self.point(egui::pos2(w as f32 / 2., h as f32 / 2.));
        self.button(ElementState::Pressed);
        self.button(ElementState::Released);
        assert_eq!(self.c.game.capture(), Capture::Captured);
        let c = &mut self.c;
        let camera = c.game.camera().unwrap();
        let origin = c.game.frame().world.terrain.equipment[&id].origin;
        let offset = if id == 4 { [1., 1.5, 1.] } else { [0.5; 3] };
        let [x, y, z]: [f32; 3] =
            std::array::from_fn(|i| origin[i] as f32 + offset[i] - camera.eye[i]);
        let dx = f64::from(x.atan2(-z) - camera.view.yaw) / 0.0025;
        let dy = f64::from(camera.view.pitch - y.atan2(x.hypot(z))) / 0.0025;
        c.translated(Event::Motion { dx, dy }, c.ui.consumes(), false, &Forbidden);
        assert_eq!(c.game.industry().unwrap().target.unwrap().id, id);
        // The fixture starts with a cable. Verify construction wins, then inspect with an empty hand.
        let (out, request) = self.layout();
        assert!(label(&out, "E 查看").is_some() && label(&out, "Shift 详情").is_none());
        self.finish(out, request);
        self.tap(Key::Digit(2));
        self.wait(|g| {
            g.industry()
                .is_some_and(|b| b.slot() == 1 && b.selected.is_none())
        });
        let (out, request) = self.layout();
        let expected = match id {
            1 => "燃料余量",
            3 => "饮用水",
            4 => "液位",
            _ => unreachable!(),
        };
        let card = label(&out, expected).expect("Missing device card");
        let action = label(&out, "E 查看设备").expect("Missing inspection shortcut");
        assert!(card.y < action.y && label(&out, "Shift 详情").is_some());
        assert_eq!(
            out.full
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape,
                    egui::Shape::Text(t) if t.galley.text().contains("E 查看")
                ))
                .count(),
            1
        );
        self.finish(out, request);
        self.tap(Key::Digit(9));
        self.wait(|g| {
            g.industry()
                .is_some_and(|b| b.slot() == 8 && b.selected.is_some())
        });
        self.tap(Key::E);
        assert_eq!(self.c.game.capture(), Capture::Free);
        assert_eq!(self.c.game.inspection_target().unwrap().id, id);
        self.find("设备检查");
        eprintln!("Virtual E inspection of device #{id}, layout {w} x {h}");
    }

    // Click actual glyph centers inside the clip. Return to the top first to reach buttons above long lists.
    pub fn find(&mut self, name: &str) -> egui::Pos2 {
        for i in 0..25 {
            let (out, request) = self.layout();
            let pos = out.full.shapes.iter().find_map(|s| {
                let egui::Shape::Text(t) = &s.shape else {
                    return None;
                };
                let text = t.galley.text();
                let matches = if matches!(name, "+1" | "启动" | "停机" | "64 份" | "单份") {
                    text == name
                } else {
                    text.contains(name)
                };
                let p = t.pos + t.galley.size() * 0.5;
                (matches && s.clip_rect.contains(p)).then_some(p)
            });
            let scale = out.full.pixels_per_point;
            self.finish(out, request);
            if let Some(p) = pos {
                return (p.to_vec2() * scale).to_pos2();
            }
            self.tap(if i < 10 { Key::PageUp } else { Key::PageDown });
        }
        panic!("Inspection control unavailable after paging");
    }

    fn hover(&mut self, name: &str) {
        self.point(egui::pos2(1., 1.));
        let p = self.find(name);
        self.point(p);
    }

    fn release_frame(&mut self, name: &str) -> (Output, Option<Request>) {
        self.hover(name);
        self.button(ElementState::Pressed);
        self.frame();
        self.button(ElementState::Released);
        self.layout()
    }

    pub fn expand_details(&mut self) {
        let (out, request) = self.release_frame("展开详情");
        assert!(
            request.is_none(),
            "Expanding details changes only the local inspection page"
        );
        self.finish(out, request);
    }

    pub fn click(&mut self, name: &str) {
        let (out, request) = self.release_frame(name);
        assert!(
            request.is_some(),
            "Inspection click did not create a request"
        );
        self.finish(out, request);
    }

    pub fn drop_load(&mut self) {
        self.hover("装入第 12 格");
        self.button(ElementState::Pressed);
        drop(self.layout());
        self.button(ElementState::Released);
        self.frame();
        assert_eq!(self.c.game.utility_status(), &UtilityStatus::Idle);
    }
}
