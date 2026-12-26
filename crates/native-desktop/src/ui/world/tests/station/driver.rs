//! Reuse window input dispatch and production layout. Check visible text from the previous frame before each action.
use super::fixture::Fixture;
use crate::{controls::Controls, keys::Keys, ui::tests::Forbidden, ui::Status};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::{Capture, Edge, Event, Key, Mode},
    settings::Startup,
    Controller, Flow,
};
use exa_native_ui::egui;
use std::time::{Duration, Instant};
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    keyboard::{Key as Logical, NamedKey},
};

pub(super) struct Run {
    pub c: Controls,
    pub start: Startup,
    keys: Keys,
    pub(super) last: Instant,
    scroll: Option<Instant>,
    pub(super) allow_death: bool,
    pub(super) mix_audio: bool,
    pub(super) life: Option<super::life::Trace>,
    pub(super) circuit: Option<super::sandbox::Monitor>,
}

#[derive(Default)]
pub(super) struct Layout(Vec<(String, egui::Rect, egui::Rect, bool)>);

// Smooth scrolling can pause on the same pixel for two layouts and move again on the next frame.
// Require consecutive identical complete hit points. Restart the count on absence, clipping or drift.
#[derive(Default)]
struct StableHit {
    point: Option<egui::Pos2>,
    frames: usize,
}

impl StableHit {
    const FRAMES: usize = 12;

    fn observe(&mut self, p: Option<egui::Pos2>) -> Option<egui::Pos2> {
        if self.point != p || p.is_none() {
            self.frames = 0;
            self.point = p;
        }
        self.frames += 1;
        p.filter(|_| self.frames >= Self::FRAMES)
    }
}

impl Layout {
    fn read(out: &egui::FullOutput) -> Self {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.));
        let mut view = Self::default();
        for item in &out.shapes {
            if let egui::Shape::Text(t) = &item.shape {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                let clip = screen.intersect(item.clip_rect);
                // galley.text() can retain text hidden by truncation or clipping.
                let complete = !t.galley.elided
                    && !t.galley.rows.is_empty()
                    && t.galley.rows.iter().all(|row| {
                        let line = row.rect().translate(t.pos.to_vec2());
                        line.is_positive()
                            && clip.contains_rect(line)
                            && !row.visuals.mesh.indices.is_empty()
                    });
                view.0
                    .push((t.galley.text().to_owned(), rect, clip, complete));
            }
        }
        view
    }

    pub(super) fn above(&self, upper: &str, lower: &str) -> bool {
        let find = |prefix: &str| {
            self.0.iter().find_map(|(s, rect, clip, ok)| {
                (*ok && s.starts_with(prefix) && clip.contains_rect(*rect)).then_some(*rect)
            })
        };
        find(upper)
            .zip(find(lower))
            .is_some_and(|(a, b)| a.bottom() <= b.top())
    }

    pub fn has(&self, text: &str) -> bool {
        self.0
            .iter()
            .any(|(s, r, clip, ok)| *ok && s.contains(text) && clip.contains_rect(*r))
    }

    pub fn hints(&self, water: Option<&str>, power: Option<&str>) -> Result<()> {
        let mut top = 0.;
        let mut rows = self.0.iter().filter(|(s, ..)| {
            s.starts_with("近区") || s.contains("相邻电缆") || s.contains("水源 (")
        });
        for expected in water.into_iter().chain(power) {
            let (s, r, clip, complete) = rows.next().context("Missing station hint")?;
            ensure!(*complete);
            ensure!(s == expected && r.is_positive() && clip.contains_rect(*r) && r.top() >= top);
            top = r.bottom();
        }
        ensure!(rows.next().is_none(), "Unexpected station hint");
        Ok(())
    }

    pub(super) fn inventory_key(&self, n: usize, bar: bool) -> Option<egui::Pos2> {
        let text = format!("{n:02}");
        let keys = self
            .0
            .iter()
            .filter(|&(s, r, clip, ok)| {
                *ok && *s == text && r.is_positive() && clip.contains_rect(*r)
            })
            .map(|(_, r, _, _)| r.center());
        // The inventory grid is above the hotbar and both number their cells from one.
        keys.min_by(|a, b| {
            if bar {
                b.y.total_cmp(&a.y)
            } else {
                a.y.total_cmp(&b.y)
            }
        })
    }

    pub(super) fn hit(&self, label: &str) -> Option<egui::Pos2> {
        self.0.iter().find_map(|(s, rect, clip, ok)| {
            (*ok && s.starts_with(label) && clip.contains_rect(*rect) && rect.is_positive())
                .then(|| rect.center())
        })
    }

    fn bounds(&self, label: &str) -> Option<(egui::Pos2, egui::Rect, egui::Rect)> {
        self.0
            .iter()
            .find(|(s, ..)| s.starts_with(label))
            .map(|(_, r, clip, _)| (r.center(), *r, *clip))
    }
}

impl Run {
    pub fn open(f: &Fixture) -> Result<Self> {
        Self::open_paths(&f.root, &f.save)
    }

    pub(super) fn open_paths(root: &std::path::Path, save: &std::path::Path) -> Result<Self> {
        Self::open_local(root, save, true)
    }

    pub(super) fn open_local(
        root: &std::path::Path,
        save: &std::path::Path,
        survival: bool,
    ) -> Result<Self> {
        let args = ["--singleplayer", "--survival"];
        let start = Startup::resolve(
            args[..if survival { 2 } else { 1 }].iter().copied(),
            root,
            Some(root),
            |key| match key {
                "EXA_SAVE_PATH" => Some(save.join("world3d.bin").into_os_string()),
                "EXA_SETTINGS_PATH" => Some(root.join("preferences.cfg").into_os_string()),
                _ => None,
            },
        )?;
        ensure!(start.paths.world(survival) == save.join("world3d.bin"));
        Self::open_with(start, save.join("1.uuid"))
    }

    pub(super) fn open_with(start: Startup, identity: std::path::PathBuf) -> Result<Self> {
        let (mut game, file) =
            Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start)?;
        ensure!(game.set_identity_path(identity));
        let mut ui = Status::new(&start, file, Mode::Virtual);
        ui.install_for_layout_test();
        let mut c = Controls::new(game, Mode::Virtual, ui);
        c.focus(true, &Forbidden);
        Ok(Self {
            c,
            start,
            keys: Keys::default(),
            last: Instant::now(),
            scroll: None,
            allow_death: false,
            mix_audio: false,
            life: None,
            circuit: None,
        })
    }

    pub fn frame(&mut self) -> Result<Layout> {
        std::thread::sleep(Duration::from_millis(10));
        let now = Instant::now();
        let delta = (now - self.last).as_secs_f32();
        self.tick_scene(now, delta)?;
        self.present()
    }

    pub(super) fn tick_scene(&mut self, now: Instant, delta: f32) -> Result<()> {
        let c = &mut self.c;
        c.tick_world(delta, &Forbidden);
        if self.mix_audio || self.life.is_some() {
            c.ui.environment(&c.game, delta, false);
        }
        if let Some(trace) = &mut self.life {
            trace.sample(c, now, delta)?;
        }
        self.last = now;
        if let Some(monitor) = &mut self.circuit {
            monitor.observe(&c.game)?;
        }
        Ok(())
    }

    // Frozen peers can dispatch a release without polling for the other player's edit.
    pub(super) fn present(&mut self) -> Result<Layout> {
        let c = &mut self.c;
        let f = c.game.frame();
        ensure!(!f.local_error && !f.demo && (self.allow_death || !f.world.dead()));
        let menu = matches!(f.flow, Flow::Home | Flow::Entering);
        let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
        out.full.textures_delta.clear();
        ensure!(out.full.pixels_per_point == 1.);
        let layout = Layout::read(&out.full);
        if let Some(trace) = &mut self.life {
            trace.inspect(&c.game, &out.full)?;
        }
        let drawn = menu && out.consumed && !out.full.shapes.is_empty();
        if let Some(request) = request {
            c.dispatch_world(request, &Forbidden);
        }
        ensure!(!c.finish_ui(out, drawn, None, &Forbidden));
        Ok(layout)
    }

    pub fn wait(&mut self, stage: &str, ready: impl Fn(&Controller) -> bool) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(45);
        while !ready(&self.c.game) {
            ensure!(Instant::now() < until, "Timeout waiting for {stage}");
            self.frame()?;
        }
        Ok(())
    }

    pub fn edge(&mut self, key: Key, edge: Edge) {
        let c = &mut self.c;
        c.sync_ui(&Forbidden);
        c.translated(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Default::default(),
            },
            c.ui.consumes(),
            false,
            &Forbidden,
        );
    }

    pub(super) fn command_key(&mut self, key: Key, text: Option<&str>) -> Result<()> {
        let logical = match key {
            Key::Enter => Logical::Named(NamedKey::Enter),
            Key::Escape => Logical::Named(NamedKey::Escape),
            Key::Other(8) => Logical::Named(NamedKey::Backspace),
            _ => Logical::Character(text.context("Missing key text")?.into()),
        };
        for edge in [Edge::Press, Edge::Release] {
            self.c.sync_ui(&Forbidden);
            let ui = &mut self.c.ui;
            if ui.consumes() {
                ui.input.key(
                    &logical,
                    text,
                    edge == Edge::Press,
                    false,
                    ui.editing(),
                    &ui.platform,
                );
            }
            self.edge(key, edge);
        }
        Ok(())
    }

    pub(super) fn close_journal(&mut self) -> Result<()> {
        self.command_key(Key::Escape, None)?;
        self.frame()?;
        ensure!(
            !self.c.ui.editing() && !self.c.ui.modal(),
            "Journal did not close"
        );
        // The layout that closes the journal consumes the rest of its input batch.
        self.frame()?;
        ensure!(!self.c.ui.consumes(), "Journal did not release world input");
        Ok(())
    }

    pub fn tap(&mut self, key: Key) -> Result<()> {
        self.edge(key, Edge::Press);
        self.edge(key, Edge::Release);
        self.frame()?;
        Ok(())
    }

    fn window(&mut self, event: WindowEvent) {
        self.c.route(&event, &mut self.keys, 1., &Forbidden);
    }

    pub(super) fn point(&mut self, p: egui::Pos2) {
        self.window(WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(p.x as f64, p.y as f64),
        });
    }

    pub(super) fn button(&mut self, button: MouseButton, state: ElementState) {
        self.window(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button,
        });
    }

    pub fn capture(&mut self) -> Result<()> {
        self.frame()?;
        self.point(egui::pos2(640., 400.));
        self.button(MouseButton::Left, ElementState::Pressed);
        self.button(MouseButton::Left, ElementState::Released);
        ensure!(self.c.game.capture() == Capture::Captured);
        Ok(())
    }

    pub fn right(&mut self) {
        self.button(MouseButton::Right, ElementState::Pressed);
        self.button(MouseButton::Right, ElementState::Released);
    }

    pub fn choose(&mut self, label: &str, pane: Option<f32>) -> Result<()> {
        self.press_stable(label, pane)?;
        self.button(MouseButton::Left, ElementState::Released);
        self.frame()?;
        Ok(())
    }

    pub(super) fn press_stable(&mut self, label: &str, pane: Option<f32>) -> Result<()> {
        for _ in 0..32 {
            if let Some(p) = self.frame()?.hit(label) {
                self.point(p);
                let mut stable = StableHit::default();
                let mut ready = false;
                let mut before = None;
                for _ in 0..StableHit::FRAMES {
                    let layout = self.frame()?;
                    let hit = layout.hit(label);
                    before = layout.bounds(label);
                    if hit != Some(p) {
                        break;
                    }
                    ready = stable.observe(hit) == Some(p);
                }
                if !ready {
                    continue;
                }
                self.button(MouseButton::Left, ElementState::Pressed);
                let after = self.frame()?;
                ensure!(
                    after.hit(label) == Some(p),
                    "Control moved after press, center, text and clip bounds before {before:?}, after {:?}, time since scroll {:?}",
                    after.bounds(label), self.scroll.map(|t| t.elapsed())
                );
                return Ok(());
            }
            let x = pane.context("Missing tab or clipped control")?;
            self.point(egui::pos2(x, 400.));
            self.scroll = Some(Instant::now());
            self.window(WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -160.)),
                phase: TouchPhase::Moved,
            });
            // Scroll a short distance at a time to avoid cumulative wheel input overshooting the target.
            for _ in 0..32 {
                self.frame()?;
            }
        }
        anyhow::bail!("Complete control not found after scrolling")
    }
}

#[test]
fn two_equal_pixels_before_drift_never_authorize_a_press() {
    let mut stable = StableHit::default();
    let p = Some(egui::pos2(300., 412.));
    let q = Some(egui::pos2(300., 411.));
    for hit in [p, p, q, q, None] {
        assert!(stable.observe(hit).is_none());
    }
    for _ in 0..11 {
        assert!(stable.observe(q).is_none());
    }
    assert_eq!(stable.observe(q), q);
    assert!(stable.observe(p).is_none());
}

#[test]
fn stale_missing_and_partially_clipped_text_fail() -> Result<()> {
    let ctx = egui::Context::default();
    let water = "近区常压罐 #1 · 水源 (26, 47, 39)";
    let power = "近区推断（范围外接线未知，以服务端为准）· 相邻电缆 1 段，同网未见发电机。";
    let mut full = ctx.run_ui(Default::default(), |ui| {
        let painter = ui.painter();
        for (text, y) in [(water, 10.), (power, 100.)] {
            let g = painter.layout(
                text.into(),
                egui::FontId::proportional(16.),
                egui::Color32::WHITE,
                150.,
            );
            painter.galley(egui::pos2(10., y), g, egui::Color32::WHITE);
        }
    });
    full.textures_delta.clear();
    let layout = Layout::read(&full);
    layout.hints(Some(water), Some(power))?;
    ensure!(layout.hints(None, Some(power)).is_err());
    ensure!(layout.hints(None, None).is_err());
    ensure!(
        layout
            .hints(Some(water), Some(&power.replace("1 段", "2 段")))
            .is_err(),
        "Accepted an incorrect cable count"
    );
    ensure!(layout.hit(power).is_some());
    let row = full.shapes.iter_mut().find(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == power && t.galley.rows.len() > 1)).context("Expected multiline text")?;
    row.clip_rect.max.y = 120.;
    let clipped = Layout::read(&full);
    ensure!(clipped.hints(Some(water), Some(power)).is_err() && clipped.hit(power).is_none());
    full.shapes.clear();
    let empty = Layout::read(&full);
    empty.hints(None, None)?;
    ensure!(empty.hints(None, Some(power)).is_err());
    Ok(())
}
