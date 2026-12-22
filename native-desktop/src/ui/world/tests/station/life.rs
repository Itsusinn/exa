//! Observe live publications between the final injury and recovery of the first tool.
use super::{Instant, Result, Run};
use crate::{controls::Controls, ground::GroundScene, sound::tests::peak};
use anyhow::ensure;
use exa_native_client::{input::Capture, Controller, Flow};
use exa_native_renderer::miniatures::Key;
use exa_native_ui::egui;

pub(super) struct Trace {
    scene: GroundScene,
    hp: i32,
    hit: bool,
    just_hit: bool,
    quiet: bool,
    border: bool,
    deaths: Vec<u64>,
    marker: Option<[f32; 3]>,
    reached: bool,
    successor: bool,
}

impl Run {
    pub(super) fn track_life(&mut self) -> Result<()> {
        // Isolate the UI channel without changing any device or saved preference.
        let options = &mut self.c.ui.file.values;
        ensure!(options.motion && options.ui_sound && self.start.features.v6);
        options.world_muted = true;
        self.life = Some(Trace {
            scene: GroundScene::new(&self.start, Instant::now()),
            hp: self.c.game.frame().world.hp,
            hit: false,
            just_hit: false,
            quiet: false,
            border: false,
            deaths: Vec::new(),
            marker: None,
            reached: false,
            successor: false,
        });
        Ok(())
    }
}

impl Trace {
    pub(super) fn sample(&mut self, c: &mut Controls, now: Instant, delta: f32) -> Result<()> {
        self.scene.sample(&mut c.game, now, delta);
        let f = c.game.frame();
        let w = f.world;
        let ground = self.scene.projection();
        let actors = &self.scene.actors;
        if f.flow != Flow::World || !w.ready {
            ensure!(!actors.published() && !ground.published() && ground.remains().is_empty());
            return Ok(());
        }
        let Some(s) = &w.survival else { return Ok(()) };
        ensure!(actors.published() && ground.published());
        ensure!(
            ground.remains() == s.remains,
            "Stale public bag publication"
        );
        let prior = std::mem::replace(&mut self.hp, w.hp);
        if w.dead() || c.game.capture() != Capture::Captured {
            ensure!(!actors.hand_visible() && actors.held_item().is_none());
            ensure!(actors.particle_count() == 0 && actors.gesture().is_none());
        }
        if w.dead() && self.deaths.last() != f.frontier_source.as_ref() {
            ensure!(s.life.generation == 1 && c.game.capture() == Capture::Free);
            ensure!(peak(&c.ui.sound) == 0., "Audible UI on first dead frame");
            self.deaths.push(f.frontier_source.unwrap());
            let [bag] = s.remains.as_slice() else {
                anyhow::bail!("Missing public bag")
            };
            ensure!(*self.marker.get_or_insert(bag.position) == bag.position);
            eprintln!(
                "Death publication {}: silent UI, no hand, gesture or particles",
                self.deaths.len()
            );
        }
        if s.life.generation == 2 && !self.successor {
            ensure!(self.deaths.len() == 2 && !w.dead());
            ensure!(
                peak(&c.ui.sound) == 0.,
                "Old UI cue on first successor frame"
            );
            ensure!(c.game.capture() == Capture::Free && w.hp == 100);
            self.successor = true;
        }
        if s.life.generation == 2 {
            if let Some(b) = s.remains.first() {
                ensure!(Some(b.position) == self.marker && b.id == 1 && b.stacks == 5);
                self.reached |= b.reachable;
            }
        }
        self.just_hit =
            s.life.generation == 1 && !w.dead() && w.hp < prior && actors.hand_visible();
        if self.just_hit {
            let gain = peak(&c.ui.sound);
            ensure!(
                self.quiet && actors.particle_count() == 5 && gain > 0.,
                "Missing contact feedback"
            );
            eprintln!(
                "Captured injury {prior} -> {}, particles {}, UI peak {gain}",
                w.hp,
                actors.particle_count()
            );
            self.hit = true;
        } else if !self.hit && actors.hand_visible() {
            self.quiet = peak(&c.ui.sound) == 0.;
        }
        Ok(())
    }

    pub(super) fn inspect(&mut self, game: &Controller, out: &egui::FullOutput) -> Result<()> {
        let f = game.frame();
        let Some(s) = &f.world.survival else {
            return Ok(());
        };
        let mut edges = [0; 2];
        for item in &out.shapes {
            let egui::Shape::Rect(r) = &item.shape else {
                continue;
            };
            if r.rect.size() == egui::vec2(6., 800.)
                && r.rect.top() == 0.
                && r.fill.r() > r.fill.g()
                && r.fill.a() >= 48
                && item.clip_rect.contains_rect(r.rect)
            {
                for (i, x) in [0., 1274.].into_iter().enumerate() {
                    edges[i] += usize::from(r.rect.left() == x);
                }
            }
        }
        if f.world.dead() || (s.life.generation == 2 && f.world.hp == 100) {
            ensure!(edges == [0, 0], "Injury overlay crossed life boundary");
        } else if self.just_hit {
            ensure!(edges == [1, 1], "Missing injury edges at contact");
            self.border = true;
        }
        Ok(())
    }

    pub(super) fn check_successor(&self) -> Result<()> {
        ensure!(self.hit && self.border && self.successor && self.deaths.len() == 2);
        let a = &self.scene.actors;
        ensure!(a.hand_visible() && a.held_item() == Some(Key::Item("exa:crowbar")));
        ensure!(a.particle_count() == 0 && a.gesture().is_none());
        eprintln!("Injury borders cleared, successor recaptured a fresh crowbar");
        Ok(())
    }

    pub(super) fn check_pickup(&self) -> Result<()> {
        ensure!(
            self.reached
                && self.scene.projection().published()
                && self.scene.projection().remains().is_empty()
        );
        Ok(())
    }
}
