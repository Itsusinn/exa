//! Match the panel to the production scale calculation and reserve space for the HUD.
use super::*;
use exa_client_runtime::settings::UiScale;

impl Layout {
    fn view_section(&mut self, section: Section, r: &Report<'_>) {
        self.page.controls.jump(section);
        let mut stable = 0;
        for _ in 0..96 {
            let old = self.page.controls.hits.clone();
            assert!(self.draw(vec![], r).is_none());
            if old == self.page.controls.hits {
                stable += 1;
                if stable == 12 {
                    return;
                }
            } else {
                stable = 0;
            }
        }
        panic!("Section did not settle");
    }

    fn text_visible(&self, prefix: &str) -> bool {
        self.shapes.iter().any(|s| {
            let egui::Shape::Text(t) = &s.shape else {
                return false;
            };
            let bounds = t.galley.rect.translate(t.pos.to_vec2());
            t.galley.text().starts_with(prefix)
                && !t.galley.elided
                && bounds.is_positive()
                && s.clip_rect.contains_rect(bounds)
        })
    }

    fn shown(&self, button: Button) -> bool {
        self.page
            .controls
            .hits
            .iter()
            .any(|(b, rect)| *b == button && rect.width() > 10. && rect.height() >= 18.)
    }
}

#[test]
fn report_pages() {
    use UiScale::*;
    let mut failures = vec![];
    let mut d = Layout::new();
    if let Err(e) = theme::fonts::install_windows(&d.ctx) {
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        eprintln!("Chinese font unavailable for design layout verification");
        return;
    }
    let mut data = sample(6);
    data.spec = ColumnDesign::default().spec;
    let mut r = report(Phase::Completed, Some(&data));
    r.message = "";
    for pixels in [[800, 500], [1280, 720], [1280, 800], [2560, 1600]] {
        for scale in [Auto, Percent100, Percent110, Percent125] {
            d.ratio = theme::pixels_per_point(scale, pixels, 1.);
            d.screen.set_width(pixels[0] as f32 / d.ratio);
            d.screen.set_height(pixels[1] as f32 / d.ratio);
            let mut missing = vec![];
            d.view_section(Section::Inputs, &r);
            if !(0..9).all(|i| {
                let line = hit(&d.page, Button::Field(i));
                d.shown(Button::Field(i))
                    && d.page
                        .controls
                        .hits
                        .iter()
                        .filter(|(b, _)| matches!(b, Button::Step(n, _) if *n == i))
                        .all(|(_, r)| {
                            r.is_positive() && (r.center().y - line.center().y).abs() < 1.
                        })
            }) {
                missing.push("fields");
            }
            if ![
                Button::Save,
                Button::Import,
                Button::Apply,
                Button::Calculate,
                Button::Jump(Section::Profile),
                Button::Jump(Section::Table),
            ]
            .into_iter()
            .all(|b| d.shown(b))
            {
                missing.push("actions");
            }
            if !d.shown(Button::Leave(Panel::None)) || !d.text_visible("返回游戏") {
                missing.push("close");
            }
            d.view_section(Section::Profile, &r);
            if !(0..7).all(|i| d.shown(Button::Stage(i, Section::Profile))) {
                missing.push("plot");
            }
            if !d.text_visible("第 1 板 · ") {
                missing.push("reading");
            }
            if !d.text_visible("全凝器 308.00 K")
                || !d.text_visible("馏出液　")
                || !d.text_visible("塔底液　")
            {
                missing.push("duties");
            }
            if !d.text_visible("结果匹配当前参数") {
                missing.push("status");
            }
            d.view_section(Section::Table, &r);
            if !(0..7).all(|i| d.shown(Button::Stage(i, Section::Table))) {
                missing.push("table");
            }
            if !d.text_visible("组分 1.0000e-12") {
                missing.push("audit");
            }
            if !missing.is_empty() {
                failures.push(format!("{pixels:?} {scale:?}: {missing:?}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Incomplete design sections: {failures:#?}"
    );
    eprintln!("Checked 16 design sizes and scale combinations");
}
