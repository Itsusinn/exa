use super::*;
use exa_native_client::input::Key;
use exa_native_ui::{egui, Output};

// Preserve actual glyphs and clip the lower half of the final row.
fn layout(clipped: bool, amount: u32) -> Layout {
    labels(clipped, amount, false)
}

fn labels(clipped: bool, amount: u32, rejected: bool) -> Layout {
    draw(clipped, Some(amount), rejected, 0.)
}

fn draw(clipped: bool, amount: Option<u32>, rejected: bool, shift: f32) -> Layout {
    render(clipped, amount, rejected, shift, false)
}

pub(super) fn render(
    clipped: bool,
    amount: Option<u32>,
    rejected: bool,
    shift: f32,
    produced: bool,
) -> Layout {
    let ctx = egui::Context::default();
    exa_native_ui::theme::style(&ctx);
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1024., 640.),
        )),
        ..Default::default()
    };
    raw.viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .native_pixels_per_point = Some(1.25);
    let mut full = ctx.run_ui(raw, |ui| {
        for s in [
            "设备检查",
            if produced {
                ""
            } else {
                "上次本人请求 #2 已完成"
            },
            if produced { "" } else { "供电不足" },
            if rejected { "饮用水不足" } else { "" },
            if produced {
                "饮用水　可取 6 份"
            } else {
                "饮用水　可取 0 份"
            },
            &amount
                .map(|n| format!("整批领取 {n} 份饮用水"))
                .unwrap_or_default(),
            "+1",
            "64 份",
        ] {
            if s == "64 份" {
                ui.add_space(shift);
            }
            ui.label(s);
        }
    });
    full.textures_delta.clear();
    assert_eq!(full.pixels_per_point, 1.25);
    if clipped {
        for shape in &mut full.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                if t.galley.text() == "64 份" {
                    shape.clip_rect.max.y = t.pos.y + t.galley.rect.height() / 2.;
                }
            }
        }
    }
    Layout::inspect(
        &Output {
            full,
            action: None,
            cue: None,
            consumed: true,
            ui: None,
        },
        Panel::Inspection,
        false,
        true,
    )
}

pub(super) fn sample() -> Sample {
    Sample {
        target: Some(3),
        inspection: Some(3),
        shortage: true,
        status: Status {
            n: 2,
            pending: false,
        },
        ledger: Ledger {
            coal: 1,
            fuel: 960_000_000,
            purifier: true,
            moles: 3.25 / 0.01801528,
            energy: 3.25 * 83600.,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub(super) fn step(r: &mut Route, l: &Layout, a: Sample) -> Result<Option<Batch>> {
    timed(r, l, a, 0)
}

fn timed(r: &mut Route, l: &Layout, a: Sample, us: u128) -> Result<Option<Batch>> {
    r.advance(Page {
        us,
        frame: &Presented {
            size: [1280, 800],
            flow: Flow::World,
            saved: r.shot.is_some(),
            solid: 1,
            scene: Scene {
                columns: 49,
                current: 392,
                pending: 0,
            },
            landscape_seconds: None,
            rgba_sha256: None,
        },
        layout: l,
        drawing: &Drawing {
            devices: 4,
            ..Default::default()
        },
        surface_ready: true,
        after: Panel::Inspection,
        after_consumes: true,
        capture: Capture::Free,
        after_status: a.status,
        sample: Some(a),
        ticket: None,
    })
}

#[test]
fn clipped_max_needs_page_down_after_readback() -> Result<()> {
    let l = layout(true, 1);
    ensure!(
        l.has("+1") && !l.has("64 份"),
        "Maximum control should be clipped at the top"
    );
    let mut r = Route::before_shortage(sample());
    ensure!(step(&mut r, &l, sample())?.is_none());
    ensure!(r.shot == Some("shortage.png"));
    ensure!(matches!(
        step(&mut r, &l, sample())?,
        Some(Batch::Key(Key::PageDown))
    ));
    Ok(())
}

#[test]
fn only_the_clipped_route_returns_to_the_top() -> Result<()> {
    let visible = layout(false, 1);
    let selected = layout(false, 64);
    for clipped in [false, true] {
        let top = layout(clipped, 1);
        let mut r = Route::before_shortage(sample());
        ensure!(step(&mut r, &top, sample())?.is_none());
        let mut next = step(&mut r, &top, sample())?;
        if clipped {
            ensure!(matches!(next, Some(Batch::Key(Key::PageDown))) && r.stage == Stage::MaxPage);
            ensure!(step(&mut r, &visible, sample())?.is_none());
            ensure!(timed(&mut r, &visible, sample(), 899_999)?.is_none());
            next = timed(&mut r, &visible, sample(), 900_000)?;
        }
        ensure!(
            matches!(next, Some(Batch::Hover("64 份", _))),
            "Expected maximum control hover"
        );
        ensure!(
            matches!(
                step(&mut r, &visible, sample())?,
                Some(Batch::Down("64 份", _))
            ),
            "Expected maximum control press"
        );
        ensure!(
            matches!(step(&mut r, &visible, sample())?, Some(Batch::Up("64 份"))),
            "Expected maximum control release"
        );
        ensure!(step(&mut r, &visible, sample())?.is_none());
        if clipped {
            ensure!(
                matches!(
                    step(&mut r, &selected, sample())?,
                    Some(Batch::Key(Key::PageUp))
                ) && r.stage == Stage::MaxTop
            );
        }
        ensure!(
            matches!(
                step(&mut r, &selected, sample())?,
                Some(Batch::Hover("整批领取 64 份饮用水", _))
            ),
            "Full batch claim hover missing"
        );
        ensure!(r.saved == 4 && r.shot.is_none() && r.book.requests == 2 && r.book.receipts == 2);
        ensure!(
            matches!(
                step(&mut r, &selected, sample())?,
                Some(Batch::Down("整批领取 64 份饮用水", _))
            ),
            "Full batch claim press missing"
        );
        ensure!(
            matches!(
                step(&mut r, &selected, sample())?,
                Some(Batch::Up("整批领取 64 份饮用水"))
            ),
            "Full batch claim release missing"
        );
        ensure!(step(&mut r, &selected, sample())?.is_none());
        let rejected = labels(true, 64, true);
        ensure!(step(&mut r, &rejected, sample())?.is_none());
        ensure!(r.shot == Some("rejected.png"));
        ensure!(matches!(
            step(&mut r, &rejected, sample())?,
            Some(Batch::Key(Key::Escape))
        ));
        ensure!(r.saved == 5 && r.shot.is_none() && r.book.requests == 2);
    }
    Ok(())
}

#[test]
fn scrolling_never_retries_or_accepts_stale_state() -> Result<()> {
    let clipped = layout(true, 1);
    let visible = layout(false, 1);
    for case in 0..8 {
        let mut r = Route::before_shortage(sample());
        step(&mut r, &clipped, sample())?;
        step(&mut r, &clipped, sample())?;
        let mut a = sample();
        match case {
            0 => a.inspection = Some(1),
            1 => a.target = Some(1),
            2 => a.shortage = false,
            3 => a.ledger.reserve = 1,
            4 => a.status.n = 1,
            5 => r.stage = Stage::MaxTop,
            6 => r.shot = Some("shortage.png"),
            _ => {}
        }
        ensure!(step(&mut r, if case == 7 { &clipped } else { &visible }, a).is_err());
    }
    Ok(())
}

#[test]
fn rejected_readback_requires_its_own_shot_and_reason() -> Result<()> {
    for case in 0..4 {
        let mut r = Route::before_shortage(sample());
        r.stage = Stage::Rejected;
        r.saved = 4;
        r.shot = Some(SHOTS[4]);
        match case {
            0 => r.shot = Some(SHOTS[3]),
            1 => r.saved = 5,
            2 => r.click = Some(Click::Up("整批领取 64 份饮用水")),
            _ => {}
        }
        ensure!(step(&mut r, &labels(true, 64, case != 3), sample()).is_err());
    }
    Ok(())
}

fn scrolled() -> Result<Route> {
    let mut r = Route::before_shortage(sample());
    let top = layout(true, 1);
    step(&mut r, &top, sample())?;
    ensure!(matches!(
        step(&mut r, &top, sample())?,
        Some(Batch::Key(Key::PageDown))
    ));
    Ok(r)
}

#[test]
fn max_page_repositions_before_hover_only() -> Result<()> {
    let mut r = scrolled()?;
    let first = draw(false, None, false, 0.);
    let second = draw(false, None, false, 3.2);
    ensure!(
        first.pixel("64 份")? != second.pixel("64 份")?,
        "Fixture must move the maximum control"
    );
    ensure!(step(&mut r, &first, sample())?.is_none());
    ensure!(r.stage == Stage::MaxPage && r.click.is_none() && r.shot.is_none());
    ensure!(timed(&mut r, &first, sample(), 900_000)?.is_none());
    for us in [900_001, 900_002] {
        ensure!(timed(&mut r, &second, sample(), us)?.is_none());
    }
    let point = second.pixel("64 份")?;
    ensure!(
        matches!(timed(&mut r,&second,sample(),900_003)?,Some(Batch::Hover("64 份",p)) if p==point),
        "Hover failed to follow the stabilized position"
    );
    ensure!(r.stage == Stage::Max);
    ensure!(step(&mut r, &first, sample()).is_err());
    Ok(())
}

#[test]
fn every_max_page_frame_needs_one_portion_and_no_click() -> Result<()> {
    let good = layout(false, 1);
    for second in [false, true] {
        for case in 0..5 {
            let mut r = scrolled()?;
            if second {
                ensure!(step(&mut r, &good, sample())?.is_none());
            }
            let mut l = layout(case == 0, if case == 1 { 2 } else { 1 });
            match case {
                2 => r.click = Some(Click::Hover("64 份", good.pixel("64 份")?)),
                3 => l.consumes = false,
                4 => r.shot = Some(SHOTS[4]),
                _ => {}
            }
            ensure!(step(&mut r, &l, sample()).is_err());
        }
    }
    Ok(())
}

// Match the E page's nonanimated ScrollArea, viewport minus 40 points per page and top clamp.
#[test]
fn real_scroll_rebound() -> Result<()> {
    for hz in [30, 60, 90, 100, 120, 144, 165, 240] {
        let ctx = egui::Context::default();
        exa_native_ui::theme::style(&ctx);
        let mut route = scrolled()?;
        let mut hover = None;
        let mut offsets = vec![];
        let mut jump = None;
        for i in 0..=265 {
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024., 640.),
                )),
                time: Some(f64::from(i) / f64::from(hz)),
                predicted_dt: 1. / hz as f32,
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.25);
            let mut full = ctx.run_ui(raw, |ui| {
                ui.label("设备检查");
                let mut scroll = egui::ScrollArea::vertical()
                    .max_height(490.)
                    .auto_shrink(false)
                    .animated(false);
                if let Some(y) = jump {
                    scroll = scroll.vertical_scroll_offset(y);
                }
                let result = scroll.show(ui, |ui| {
                    ui.set_min_height(700.);
                    ui.add_space(550.);
                    ui.label("64 份");
                });
                offsets.push(result.state.overscroll().y);
                let step =
                    (result.inner_rect.height() - 40.).max(result.inner_rect.height() * 0.65);
                jump = match i {
                    2 => Some(step),
                    262 => Some((result.state.clamped_offset().y - step).max(0.)),
                    _ => None,
                };
            });
            full.textures_delta.clear();
            let l = Layout::inspect(
                &Output {
                    full,
                    action: None,
                    cue: None,
                    consumed: true,
                    ui: None,
                },
                Panel::Inspection,
                false,
                true,
            );
            if (3..=262).contains(&i) {
                let us = (i - 3) as u128 * 1_000_000 / hz as u128;
                let bounds = l.bounds("64 份")?;
                if let Some(prev) = hover {
                    ensure!(bounds == prev);
                } else if let Some(batch) = timed(&mut route, &l, sample(), us)? {
                    ensure!(
                        matches!(batch, Batch::Hover("64 份", _))
                            && us >= 900_000
                            && us < 900_000 + 1_000_000 / hz as u128
                            && offsets.last() == Some(&0.),
                        "Maximum control hover missed the first stable frame at {hz} Hz"
                    );
                    hover = Some(bounds);
                    eprintln!(
                        "{hz} Hz hover on frame {} at {us} us with zero overscroll",
                        i - 2
                    );
                }
            }
        }
        ensure!(hover.is_some());
        ensure!(offsets[3] > 0. && offsets[263..].iter().all(|v| *v == 0.));
    }
    Ok(())
}

#[test]
fn elapsed_uses_first_present_and_rejects_regression() -> Result<()> {
    let l = layout(false, 1);
    for end in [1_899_998, 1_900_000] {
        let mut r = scrolled()?;
        for us in [1_000_000, 1_200_000, 1_899_999] {
            ensure!(timed(&mut r, &l, sample(), us)?.is_none());
        }
        let batch = timed(&mut r, &l, sample(), end);
        if end == 1_900_000 {
            ensure!(
                matches!(batch?, Some(Batch::Hover("64 份", _))),
                "Expected maximum control hover at the frame limit"
            );
        } else {
            ensure!(batch.is_err());
        }
    }
    Ok(())
}

#[test]
fn moving_boxes_never_reset_the_total_budget() -> Result<()> {
    let a = layout(false, 1);
    let b = draw(false, Some(1), false, 3.);
    for success in [false, true] {
        let mut r = scrolled()?;
        for i in 1..=255 {
            let l = if i % 2 == 1 && i < 254 { &a } else { &b };
            ensure!(timed(&mut r, l, sample(), i * 10_000)?.is_none());
        }
        let next = timed(&mut r, if success { &b } else { &a }, sample(), 2_560_000);
        if success {
            ensure!(
                matches!(next?, Some(Batch::Hover("64 份", _))),
                "Visible maximum control should be targeted immediately"
            );
        } else {
            ensure!(next.is_err());
            ensure!(timed(&mut r, &b, sample(), 2_570_000).is_err());
        }
    }
    Ok(())
}
