use super::*;
use exa_native_client::input::Panel;
use exa_native_ui::egui;

#[test]
fn byte_limits_include_newline() -> Result<()> {
    let max = 128 * 1024 * 1024;
    ensure!(budget(max - 32768, 32767)? == max);
    ensure!(budget(max - 32767, 32767).is_err());
    ensure!(budget(0, 32768).is_err() && budget(usize::MAX, 1).is_err());
    Ok(())
}

#[test]
fn images_are_bound_and_ordered() -> Result<()> {
    let mut row = json!({});
    let digest = "a".repeat(64);
    bind_pixels(&mut row, true, Some(&digest))?;
    ensure!(row["rgba_sha256"] == digest);
    ensure!(bind_pixels(&mut row, false, Some(&digest)).is_err());
    ensure!(bind_pixels(&mut row, true, None).is_err());
    ensure!(bind_pixels(&mut row, true, Some(&"A".repeat(64))).is_err());
    ensure!(SHOTS[4..7] == ["preview-02.png", "tank-line.png", "preview-06.png"]);
    ensure!(
        SHOTS
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            == 15
    );
    Ok(())
}

#[test]
fn station_spares_and_tool() -> Result<()> {
    use plan::*;
    let (stock, wear) = authority::expected(30)?;
    ensure!(
        wear == 13 && stock == [(COAL, 1), (WOOD, 1), (HAMMER, 1), (CABLE, 17), (PIPE, 7)].into()
    );
    ensure!(authority::expected(31).is_err());
    ensure!(!authority::expected(3)?.0.contains_key(HAMMER));
    ensure!(authority::expected(4)?.0[HAMMER] == 1);
    ensure!(
        authority::hash([0; 16])
            == "374708fff7719dd5979ec875d56cd2286f6d3cf7ec317a3b25632aab28ec37bb"
    );
    Ok(())
}

#[test]
fn clipped_second_line_cannot_authorize_a_click() -> Result<()> {
    let ctx = egui::Context::default();
    let label = "近区推断（范围外接线未知，以服务端为准）· 相邻电缆 1 段，同网未见发电机。";
    let mut full = ctx.run_ui(Default::default(), |ui| {
        let painter = ui.painter();
        let g = painter.layout(
            label.into(),
            egui::FontId::proportional(16.),
            egui::Color32::WHITE,
            120.,
        );
        painter.galley(egui::pos2(10., 10.), g, egui::Color32::WHITE);
    });
    full.textures_delta.clear();
    full.pixels_per_point = 1.25;
    let l = Layout::read(&full, Panel::None, false);
    l.hints(None, Some(label))?;
    ensure!(l.find(label).is_some() && l.hints(None, None).is_err());
    let s = full
        .shapes
        .iter_mut()
        .find(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.rows.len()>1))
        .context("missing wrapped text")?;
    s.clip_rect.max.y = 31.;
    let l = Layout::read(&full, Panel::None, false);
    ensure!(l.find(label).is_none() && l.hints(None, Some(label)).is_err());
    Ok(())
}

#[test]
fn actual_menu_clicks_stop_before_launch() -> Result<()> {
    use crate::{check::menu, ui::Status};
    use exa_native_client::Controller;
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("m8j3a-menu-{}-{stamp}", std::process::id()));
    std::fs::create_dir(&root)?;
    let startup = menu::startup(&root)?;
    let (mut game, file) = Controller::open(&startup, Mode::Virtual)?;
    ensure!(game.set_identity_path(root.join("client.uuid")));
    let mut ui = Status::new(&startup, file, Mode::Virtual);
    ui.install_for_layout_test();
    let mut c = Controls::new(game, Mode::Virtual, ui);
    let mut keys = Keys::default();
    let mut route = Route::default();
    let frame = Presented {
        size: [1280, 800],
        flow: Flow::Home,
        saved: false,
        solid: 0,
        scene: Default::default(),
        landscape_seconds: None,
        rgba_sha256: None,
    };
    for us in 0..30 {
        let panel = c.ui.check_panel();
        let mut out = c.ui.run(&c.game.frame(), frame.size, 1.25);
        out.full.textures_delta.clear();
        let l = Layout::inspect(&out, panel, true);
        let up = route.up.take();
        if let Some(action) = out.action.as_ref() {
            let Action::Start(actual) = action else {
                anyhow::bail!("unexpected menu action")
            };
            ensure!(
                route.stage == Stage::Enter && up == Some("生存世界"),
                "Survival entry was not released"
            );
            ensure!(actual.launch.mode == exa_native_client::settings::Mode::Survival);
            ensure!(!c.game.frame().local_running && !c.game.frame().connected);
            ensure!(std::fs::read_dir(&root)?.count() == 0);
            std::fs::remove_dir(&root)?;
            return Ok(());
        }
        ensure!(!c.finish_ui(out, true, None, &NoPointer));
        if up.is_some() {
            ensure!(
                up == Some("单人游戏"),
                "Single player entry was not released"
            );
            continue;
        }
        let hit = layout::label(route.stage, 0, &c.game)?.and_then(|s| l.find(&s));
        if let Some(batch) = route.advance(Page {
            us,
            c: &c,
            f: &frame,
            l: &l,
            d: &Drawing::default(),
            hit,
            surface: false,
            sample: &Value::Null,
        })? {
            batch.send(&mut c, &mut keys, 1.25)?;
        }
    }
    anyhow::bail!("survival launch not reached")
}
