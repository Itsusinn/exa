//! Compare final egui chart markers and readings with a real solver response.
use super::*;

impl Driver {
    fn complete(&self, text: &str) -> bool {
        self.shapes.iter().any(|s| {
            let egui::Shape::Text(t) = &s.shape else {
                return false;
            };
            let r = t.galley.rect.translate(t.pos.to_vec2());
            t.galley.text() == text
                && !t.galley.elided
                && r.is_positive()
                && s.clip_rect.contains_rect(r)
        })
    }

    #[track_caller]
    fn choose(&mut self, pos: Pos2) {
        let locate = |page: &Designer| {
            page.controls
                .hits
                .iter()
                .filter(|(_, r)| r.contains(pos))
                .copied()
                .collect::<Vec<_>>()
        };
        let target = locate(&self.page);
        let _ = self.draw(vec![Event::PointerMoved(pos)]);
        assert_eq!(locate(&self.page), target, "Pointer hover moved");
        let out = self.draw(vec![pointer(pos, true)]);
        assert_eq!(locate(&self.page), target, "Pointer press moved");

        assert!(out.cue.is_none() && out.request.is_none());
        let out = self.draw(vec![pointer(pos, false)]);
        assert!(out.request.is_none() && out.ui.is_none());
        assert_eq!(locate(&self.page), target, "Pointer release moved");
        assert_eq!(
            out.cue,
            Some(Cue::Click),
            "Hit {target:?}, focus {:?}",
            self.page.controls.focus
        );
        self.idle();
    }

    fn settle_scroll(&mut self) {
        let mut stable = 0;
        for _ in 0..96 {
            let previous = self.page.controls.hits.clone();
            self.idle();
            if self.page.controls.hits == previous {
                stable += 1;
                if stable == 12 {
                    return;
                }
            } else {
                stable = 0;
            }
        }
        panic!("Report scroll did not settle");
    }

    fn jump(&mut self, section: Section) {
        self.choose(hit(&self.page, Button::Jump(section)).center());
        self.settle_scroll();
    }

    fn replace_number(&mut self, i: usize, text: &str) {
        let pos = self.press(Button::Field(i));
        let out = self.draw(vec![pointer(pos, false)]);
        assert!(out.request.is_none() && out.ui.is_none());
        let req = self.draw(replace(text)).request.unwrap();
        assert_eq!(req.operation(), Operation::Edit);
        assert!(req
            .dispatch(&mut self.page, &mut self.game, &self.paths)
            .unwrap()
            .is_none());
        self.idle();
    }

    fn marker(&self, r: &DistillationResult, index: usize, series: usize) -> Pos2 {
        let row = hit(&self.page, Button::Stage(index, Section::Profile));
        let t = &r.stages[index];
        let min = r
            .stages
            .iter()
            .map(|v| v.temperature_k)
            .reduce(f64::min)
            .unwrap();
        let max = r
            .stages
            .iter()
            .map(|v| v.temperature_k)
            .reduce(f64::max)
            .unwrap();
        let unit = [
            (t.temperature_k - min) / (max - min),
            t.liquid_butane_fraction,
            t.vapor_butane_fraction,
        ][series];
        let width = (row.width() - 88.) / 2.;
        let x = if series == 0 {
            row.left() + 72.
        } else {
            row.right() - 4. - width
        };
        let expected = egui::pos2(x + unit as f32 * width, row.center().y);
        let color = [theme::PAPER, theme::GOOD, theme::ACCENT][series];
        let mut markers = self.shapes.iter().filter_map(|s| {
            let egui::Shape::Circle(c) = &s.shape else {
                return None;
            };
            (c.fill == color
                && row.contains(c.center)
                && s.clip_rect.contains_rect(c.visual_bounding_rect()))
            .then_some(c)
        });
        let circle = markers.next().expect("Missing visible stage marker");
        assert!(markers.next().is_none());
        assert!(
            circle.center.distance(expected) < 0.01,
            "Stage {index} series {series} is off the returned curve"
        );
        assert_eq!(
            circle.radius,
            if index == self.page.selected { 4. } else { 2.5 }
        );
        circle.center
    }

    fn reading(&self, r: &DistillationResult, index: usize) {
        assert_eq!(self.page.selected, index);
        let t = &r.stages[index];
        let label = format!(
            "{} · {:.2} K　液相 x {:.6}　气相 y {:.6}\n液流 {:.6} mol/s　汽流 {:.6} mol/s",
            profile::stage_name(&r.spec, t.number),
            t.temperature_k,
            t.liquid_butane_fraction,
            t.vapor_butane_fraction,
            t.liquid_mol_s,
            t.vapor_mol_s
        );
        assert!(
            self.complete(&label),
            "Missing full reading for stage {index}"
        );
    }

    fn review(&mut self, r: &DistillationResult) {
        self.jump(Section::Profile);
        assert!(self.complete("参数已修改 · 图表与复核仍显示上次结果"));
        for i in 0..r.stages.len() {
            for series in 0..3 {
                self.marker(r, i, series);
            }
        }
        for (series, i) in [1, 3, 6].into_iter().enumerate() {
            self.choose(self.marker(r, i, series));
            self.reading(r, i);
        }
        assert!(self
            .page
            .intent(&tap(&mut self.game, Physical::Arrow(input::Direction::Up))));
        let _ = self.draw(vec![key(Key::ArrowUp, egui::Modifiers::default())]);
        self.idle();
        self.reading(r, 5);
        assert!(self.page.intent(&tap(&mut self.game, Physical::PageDown)));
        self.settle_scroll();
        let audit = format!(
            "组分 {:.4e} mol/s　能量 {:.4e} W　相平衡 {:.4e}",
            r.max_component_residual_mol_s, r.max_energy_residual_w, r.max_equilibrium_residual
        );
        assert!(self.complete(&audit), "Missing full residual audit");
        assert!(r.max_component_residual_mol_s > 0. && r.max_energy_residual_w > 0.);
        let kettle = hit(&self.page, Button::Stage(6, Section::Table));
        self.choose(kettle.center());
        assert_eq!(self.page.selected, 6);
        self.jump(Section::Inputs);
        self.jump(Section::Profile);
        self.reading(r, 6);
        eprintln!(
            "Checked 21 solver markers, three pointer selections, keyboard, kettle and audit"
        );
    }

    fn no_result(&self) {
        assert!(self.game.design().unwrap().report.result.is_none());
        assert!(!self
            .page
            .controls
            .hits
            .iter()
            .any(|(button, _)| matches!(button, Button::Stage(..))));
        assert!(!self.complete("产品 · 摩尔分率"));
    }

    fn exercise(&mut self) {
        theme::fonts::install_for_test(&self.ctx).unwrap();
        self.open();
        let bag = self.game.frame().world.inventory.slots.clone();
        let equipment = self.game.frame().world.equipment_revision;
        self.run(Button::Calculate, Operation::Calculate);
        assert!(self.game.design().unwrap().report.pending());
        self.replace_number(6, "3");
        wait(&mut self.game, |g| !g.design().unwrap().report.pending());
        let v = self.game.design().unwrap();
        assert_eq!(v.report.phase, Phase::Completed);
        assert!(v.report.outdated);
        assert_eq!(v.draft().spec.reflux_ratio, 3.);
        let result = profile::published(&v.report).unwrap().clone();
        assert_eq!(result.spec.reflux_ratio, 2.);
        assert_eq!(result.stages.len(), 7);
        self.idle();
        self.review(&result);
        assert!(self.page.intent(&tap(&mut self.game, Physical::PageUp)));
        self.settle_scroll();
        self.replace_number(2, "100");
        self.replace_number(4, "0.99");
        self.run(Button::Calculate, Operation::Calculate);
        self.no_result();
        wait(&mut self.game, |g| !g.design().unwrap().report.pending());
        self.idle();
        let v = self.game.design().unwrap();
        assert_eq!(v.report.phase, Phase::Failed);
        let explanation = v.report.explanation().unwrap();
        assert!(explanation.contains("气液平衡") && self.complete(explanation));
        assert!(
            !v.report.message.is_empty() && self.complete(&format!("诊断：{}", v.report.message))
        );
        self.no_result();
        eprintln!("Rejected 100 kPa, 99 percent butane with visible phase equilibrium diagnostic");
        self.replace_number(2, "400");
        self.replace_number(4, "0.5");
        self.run(Button::Calculate, Operation::Calculate);
        assert!(self.game.design().unwrap().report.pending());
        let _ = self.game.focus(false);
        self.page.reset();
        assert!(self.game.design().is_none());
        let _ = self.game.focus(true);
        let until = self.game.frame().world.online().unwrap().tick().unwrap() + 30;
        wait(&mut self.game, |g| {
            g.frame().world.online().unwrap().tick().unwrap() >= until
        });
        self.open();
        self.no_result();
        assert_eq!(self.game.frame().world.inventory.slots, bag);
        assert_eq!(self.game.frame().world.equipment_revision, equipment);
    }
}

#[test]
#[ignore = "Requires exclusive sandbox loopback, Chinese fonts and a fresh EXA_HOST_TEST_DIR"]
fn live_stages_and_failure() {
    let mut d = Driver::start();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.exercise()));
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    assert!(!d.game.frame().local_error);
    let root = d.paths.world(false).parent().unwrap();
    let _locks = ["world.bin.lock", "id.uuid.lock"].map(|name| {
        let file = fs::File::open(root.join(name)).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        file.try_lock().unwrap();
        file
    });
    if let Err(error) = outcome {
        std::panic::resume_unwind(error);
    }
}
