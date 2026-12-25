//! Use production inspection scroll settings and egui with synthetic confirmation and two detail rows.
use super::super::route::{drain_facts, DetailScroll};
use super::*;
use exa_native_ui::{egui, Output};

#[test]
fn return_after_details_readback() -> Result<()> {
    for hz in [30, 60, 90, 100, 120, 144, 165, 240] {
        for wait in [false, true] {
            verify(hz, wait)?;
        }
    }
    Ok(())
}

fn verify(hz: u32, wait: bool) -> Result<()> {
    let ctx = egui::Context::default();
    exa_native_ui::theme::style(&ctx);
    let mut jump = None;
    let mut ticket = None;
    let mut top = vec![];
    let mut scroll = DetailScroll::Waiting(Default::default());
    for i in 0..270u32 {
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
        let mut velocity = 0.;
        let mut offset = 0.;
        let mut step = 0.;
        let mut full = ctx.run_ui(raw, |ui| {
            ui.label("设备检查");
            let mut scroll = egui::ScrollArea::vertical()
                .max_height(490.)
                .auto_shrink(false)
                .animated(false);
            if let Some(y) = jump.take() {
                scroll = scroll.vertical_scroll_offset(y);
            }
            let result = scroll.show(ui, |ui| {
                ui.set_min_height(700.);
                ui.add_space(330.);
                let _ = ui.add(
                    egui::Button::new("确认排空")
                        .wrap()
                        .min_size(egui::vec2(0., 36.)),
                );
                ui.add_space(180.);
                ui.label("水　13.877 mol");
                ui.label("内能　20900.000 J");
            });
            velocity = result.state.velocity().y;
            offset = result.state.clamped_offset().y;
            step = (result.inner_rect.height() - 40.).max(result.inner_rect.height() * 0.65);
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
        if i < 2 {
            continue;
        }
        if i == 2 {
            ensure!(
                !l.has("moles") && !l.has("energy") && l.has("确认排空"),
                "Expected drain confirmation before scrolling"
            );
            jump = Some(step);
            continue;
        }
        if let Some((armed, boxes)) = ticket {
            if i == armed + 1 {
                let actual = [l.bounds("moles")?, l.bounds("energy")?];
                if wait {
                    ensure!(scroll.observe(
                        u128::from(i - 3) * 1_000_000 / u128::from(hz),
                        &l,
                        true
                    )?);
                    ensure!(actual == boxes && velocity == 0.);
                }
                eprintln!(
                    "{hz}Hz wait={wait} capture scheduled at frame {} details complete, matching readback bounds={} velocity before returning to top={velocity}",
                    armed - 2,
                    actual == boxes
                );
                jump = Some((offset - step).max(0.));
            } else {
                top.push((l.pixel("确认排空")?[1], velocity));
                if top.len() == 4 {
                    break;
                }
            }
        } else {
            let boxes = [l.bounds("moles")?, l.bounds("energy")?];
            if !wait || scroll.observe(u128::from(i - 3) * 1_000_000 / u128::from(hz), &l, false)? {
                ensure!(i - 2 <= 256);
                ticket = Some((i, boxes));
            }
        }
    }
    eprintln!("Confirmation center y and velocity after returning to top: {top:?}");
    ensure!(top.len() == 4 && (top[0].0 == top[1].0) == wait);
    if wait {
        ensure!(top.iter().all(|p| *p == (top[0].0, 0.)));
    }
    Ok(())
}

fn rows(moles: Option<f32>, energy: Option<f32>) -> Layout {
    let ctx = egui::Context::default();
    exa_native_ui::theme::style(&ctx);
    let mut full = ctx.run_ui(Default::default(), |ui| {
        for (y, text) in [(moles, "水　13.877 mol"), (energy, "内能　20900.000 J")] {
            if let Some(y) = y {
                ui.painter().text(
                    egui::pos2(25., y),
                    egui::Align2::LEFT_TOP,
                    text,
                    egui::FontId::proportional(16.),
                    egui::Color32::WHITE,
                );
            }
        }
    });
    full.textures_delta.clear();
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

#[test]
fn detail_rows_settle_together_and_only_read_back_once() -> Result<()> {
    let l = rows(Some(50.), Some(100.));
    for changed in [rows(Some(52.), Some(100.)), rows(Some(50.), Some(102.))] {
        let mut s = DetailScroll::Waiting(Default::default());
        for us in [0, 500_000, 899_999] {
            ensure!(!s.observe(us, &l, false)?);
        }
        for us in [900_000, 900_001] {
            ensure!(!s.observe(us, &changed, false)?);
        }
        ensure!(s.observe(900_002, &changed, false)?);
        ensure!(s.observe(900_003, &changed, true)?);
        ensure!(s.observe(900_004, &changed, true).is_err());
        let mut t = DetailScroll::Waiting(Default::default());
        for us in [0, 500_000, 900_000] {
            t.observe(us, &l, false)?;
        }
        ensure!(t.observe(900_001, &changed, true).is_err());
    }
    Ok(())
}

#[test]
fn no_missing_row_early_or_late_readback() -> Result<()> {
    let l = rows(Some(50.), Some(100.));
    for missing in [rows(None, Some(100.)), rows(Some(50.), None)] {
        let mut s = DetailScroll::Waiting(Default::default());
        ensure!(s.observe(0, &missing, false).is_err());
    }
    for early in [true, false] {
        let mut s = DetailScroll::Waiting(Default::default());
        ensure!(!s.observe(0, &l, false)?);
        ensure!(!s.observe(500_000, &l, false)?);
        if early {
            ensure!(s.observe(900_000, &l, true).is_err());
        } else {
            ensure!(s.observe(900_000, &l, false)?);
            ensure!(s.observe(900_001, &l, false).is_err());
        }
    }
    Ok(())
}

#[test]
fn frame_257_only_for_readback() -> Result<()> {
    let l = rows(Some(50.), Some(100.));
    for eligible in [false, true] {
        let mut s = DetailScroll::Waiting(Default::default());
        for i in 0..255 {
            ensure!(!s.observe(i, &l, false)?);
        }
        if eligible {
            ensure!(s.observe(900_000, &l, false)?);
            ensure!(s.observe(900_001, &l, true)?);
        } else {
            ensure!(s.observe(899_999, &l, false).is_err());
            ensure!(s.observe(900_000, &l, false).is_err());
        }
    }
    Ok(())
}

#[test]
fn details_keep_original_ticket_device_and_water() -> Result<()> {
    let mut a = Sample {
        target: Some(4),
        inspection: Some(4),
        status: Status {
            n: 7,
            pending: false,
        },
        ledger: Ledger {
            coal: 1,
            water: 3,
            reserve: 3,
            moles: 0.25 / 0.01801528,
            energy: 20900.,
            ..Default::default()
        },
        ..Default::default()
    };
    drain_facts(&a, Some(11), Some(11))?;
    ensure!(drain_facts(&a, Some(11), Some(12)).is_err());
    ensure!(drain_facts(&a, None::<u8>, None).is_err());
    for case in 0..5 {
        let old = a.clone();
        match case {
            0 => a.target = Some(3),
            1 => a.inspection = None,
            2 => a.status.pending = true,
            3 => a.ledger.moles = 0.,
            _ => a.ledger.energy = 0.,
        }
        ensure!(drain_facts(&a, Some(11), Some(11)).is_err());
        a = old;
    }
    Ok(())
}
