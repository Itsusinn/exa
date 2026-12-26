use super::*;
use crate::settings::Startup;
use exa_protocol::{
    DistillationReply, DistillationResult, DistillationStage, DistillationStatus as Status,
};
use std::{fs, path::PathBuf};

mod online;

pub(super) fn directory() -> PathBuf {
    crate::host_dir::create("design", false)
}

// Godot JSON.stringify sorts keys by default. Pressure in Pa and temperature in K.
const GODOT: &str = r#"{"design":{"diameter":3,"spec":{"butane_fraction":0.5,"distillate_fraction":0.5,"feed_mol_s":1.0,"feed_temperature_k":330.0,"feed_tray":3,"pressure_pa":400000.0,"reflux_ratio":2.0,"trays":6},"thermo_revision":"butane-pentane-pr78-cp298-r1"},"schema":1}"#;

fn paths() -> Paths {
    let dir = directory();
    Startup::resolve(["--singleplayer"], &dir, Some(&dir), |k| {
        (k == "EXA_COLUMN_DESIGN_PATH").then(|| dir.join("隔离设计.json").into_os_string())
    })
    .unwrap()
    .paths
}

#[test]
fn godot_schema_one_floats_exact_limit_and_replacement() {
    let paths = paths();
    let path = &paths.column_design;
    let expected = ColumnDesign {
        diameter: 3,
        ..Default::default()
    };
    fs::write(path, GODOT).unwrap();
    assert_eq!(read(&paths).unwrap(), expected);
    let raw = GODOT
        .replace("diameter\":3", "diameter\":3.0")
        .replace("trays\":6", "trays\":60e-1")
        .replace("feed_tray\":3", "feed_tray\":0.3e1")
        .replace("schema\":1", "schema\":1.0");
    let mut full = raw;
    full.push_str(&" ".repeat(65_536 - full.len()));
    assert_eq!(full.len(), 65_536);
    fs::write(path, &full).unwrap();
    assert_eq!(read(&paths).unwrap(), expected);
    fs::write(path, format!("{full} ")).unwrap();
    assert!(read(&paths).is_err());
    assert_eq!(fs::metadata(path).unwrap().len(), 65_537);

    fs::write(path, GODOT).unwrap();
    let wrong = ColumnDesign {
        diameter: 7,
        ..Default::default()
    };
    assert!(file::save(path, &wrong).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), GODOT);
    let next = ColumnDesign::default();
    file::save(path, &next).unwrap();
    assert_eq!(read(&paths).unwrap(), next);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({"schema": 1, "design": next}));
    let mut precise = next;
    precise.spec.feed_mol_s = 1.0000000000000002;
    precise.spec.feed_temperature_k = 293.15;
    precise.spec.reflux_ratio = 2.0000000000000004;
    file::save(path, &precise).unwrap();
    assert_eq!(read(&paths).unwrap(), precise);
}

#[test]
fn invalid_import_keeps_whole_draft_and_original() {
    let paths = paths();
    let mut session = Session::default();
    session.model.ready = true;
    assert!(session.open_distillation());
    let state = State::default();
    let page = state.view(Scope::default(), &session).unwrap();
    assert!(page.file(&paths).import().is_err());
    for bad in [
        "{".into(),
        GODOT.replace("schema\":1", "schema\":2"),
        GODOT.replace("schema\":1", "schema\":true"),
        GODOT.replace("schema\":1", "schema\":1,\"schema\":1"),
        GODOT.replace("schema\":1", "schema\":1,\"result\":{}"),
        GODOT.replace("diameter\":3", "diameter\":3.0000000000000001"),
        GODOT.replace("diameter\":3", "diameter\":3,\"result\":0"),
        GODOT.replace("trays\":6", "trays\":6.5"),
        GODOT.replace("trays\":6", "trays\":6,\"extra\":0"),
        GODOT.replace("trays\":6", "trays\":6e9999999999"),
        GODOT.replace("feed_tray\":3", "feed_tray\":7"),
        GODOT.replace("feed_tray\":3", "feed_tray\":\"3\""),
        GODOT.replace("400000.0", "9e9"),
        GODOT.replace("400000.0", "null"),
        GODOT.replace("400000.0", "NaN"),
        GODOT.replace("\"pressure_pa\":400000.0,", ""),
        GODOT.replace("cp298-r1", "cp298-r2"),
        GODOT.replace("330.0", "\"330\""),
        r#"[1,[3,"butane-pentane-pr78-cp298-r1",[6,3,1,0.5,330,400000,2,0.5]]]"#.into(),
    ] {
        fs::write(&paths.column_design, &bad).unwrap();
        assert!(page.file(&paths).import().is_err(), "{bad}");
        assert_eq!(page.draft(), &ColumnDesign::default());
        assert_eq!(fs::read_to_string(&paths.column_design).unwrap(), bad);
    }
}

#[test]
fn reverting_draft_in_same_scope_cannot_revive_old_operations() {
    let mut host = Host::default();
    host.session.model.ready = true;
    assert!(host.session.open_distillation());
    let scope = host.scope;
    let page = |h: &Host| h.design.view(h.scope, &h.session).unwrap().revision();
    let initial = host.design.view(scope, &host.session).unwrap();
    let original = initial.draft().clone();
    let mut paths = paths();
    let first_path = paths.column_design.clone();
    let save = initial.file(&paths);
    let import = initial.file(&paths);
    paths.column_design = first_path.with_file_name("另一份设计.json");
    let revision = initial.revision();
    let calculate = initial.calculate().unwrap();
    let edit = initial
        .edit(ColumnDesign {
            diameter: 4,
            ..original.clone()
        })
        .unwrap();
    let view = input::View::default();
    host.apply_open_design(view, edit.clone()).unwrap();
    save.save().unwrap();
    assert!(!paths.column_design.exists());
    assert_eq!(file::read(&first_path).unwrap(), original);
    fs::write(&first_path, GODOT).unwrap();
    let changed = page(&host);
    assert_ne!(changed, revision);
    let restore = host
        .design
        .view(scope, &host.session)
        .unwrap()
        .edit(original.clone())
        .unwrap();
    host.apply_open_design(view, restore).unwrap();
    let restored = page(&host);
    assert_eq!(host.scope, scope);
    assert_eq!(host.design.draft, original);
    assert_ne!(restored, changed);
    assert_ne!(restored, revision);
    for old in [edit, calculate, import.import().unwrap()] {
        assert_eq!(host.apply_open_design(view, old), Err(CommandError::Stale));
        assert_eq!(page(&host), restored);
        assert_eq!(host.design.draft, original);
    }
}

#[test]
fn page_close_expires_buttons_but_login_change_also_forgets_draft() {
    let mut session = Session::default();
    session.model.ready = true;
    assert!(session.open_distillation());
    let mut state = State::default();
    state.draft.diameter = 6;
    let scope = Scope::default();
    let current = state.view(scope, &session).unwrap();
    let revision = current.revision();
    let action = current.calculate().unwrap();
    assert!(current.cancel().is_none());
    assert_ne!(
        state.view(Scope::default(), &session).unwrap().stamp,
        action.stamp
    );
    state.close(&mut session);
    assert!(state.view(scope, &session).is_none());
    assert!(session.open_distillation());
    let reopened = state.view(scope, &session).unwrap();
    assert_ne!(reopened.revision(), revision);
    let reopened_revision = reopened.revision();
    assert_ne!(reopened.stamp, action.stamp);
    assert_eq!(reopened.draft().diameter, 6);
    assert_eq!(reopened.report.phase, Phase::Ready);
    session.disconnect();
    state.close(&mut session);
    assert_ne!(state.revision, reopened_revision);
    assert_eq!(state.draft, ColumnDesign::default());
    assert!(state.view(scope, &session).is_none());
}

fn completed() -> DistillationReply {
    let spec = DistillationSpec::default();
    let stages = (1..=spec.trays + 1)
        .map(|number| DistillationStage {
            number,
            temperature_k: 330.,
            liquid_butane_fraction: 0.4,
            vapor_butane_fraction: 0.6,
            liquid_mol_s: 2.,
            vapor_mol_s: 1.,
        })
        .collect();
    DistillationReply {
        request_id: 7,
        status: Status::Completed,
        message: "计算完成".into(),
        result: Some(DistillationResult {
            spec,
            stages,
            distillate_mol_s: 0.5,
            bottoms_mol_s: 0.5,
            distillate_butane_fraction: 0.9,
            bottoms_butane_fraction: 0.1,
            condenser_temperature_k: 320.,
            condenser_duty_w: 15.,
            reboiler_duty_w: 30.,
            max_component_residual_mol_s: 1e-11,
            max_energy_residual_w: 1e-8,
            max_equilibrium_residual: 1e-10,
            iterations: 4,
        }),
    }
}

#[test]
fn summary_requires_a_verified_report_and_the_full_design() {
    let mut reply = completed();
    let design = ColumnDesign::default();
    let spec = &design.spec;
    let observe = |reply: &DistillationReply| {
        let report = Report::observe(spec, Some(spec), false, false, Some(reply), "");
        Temperatures::from_report(&design, &report)
    };
    for s in &mut reply.result.as_mut().unwrap().stages {
        s.temperature_k = 330. + f64::from(s.number);
    }
    let t = observe(&reply).unwrap();
    assert_eq!(
        [t.top_tray_k, t.bottom_tray_k, t.reboiler_k],
        [331., 336., 337.]
    );
    assert!(t.matches(&design));
    let mut other = design.clone();
    other.diameter += 1;
    assert!(!t.matches(&other));
    other = design.clone();
    other.spec.reflux_ratio += 0.000001;
    assert!(!t.matches(&other));
    other = design.clone();
    other.thermo_revision.push_str("-old");
    assert!(!t.matches(&other));
    reply.result.as_mut().unwrap().stages[1].number = 1;
    assert!(observe(&reply).is_none());
    let mut host = Host::default();
    host.session.model.hp = 100;
    host.design.summary = Summary::Completed(t);
    host.release_controls();
    assert!(matches!(host.design.summary, Summary::Completed(_)));
    host.session.model.hp = 0;
    host.close_design();
    assert!(matches!(host.design.summary, Summary::Empty));
    host.session.model.hp = 100;
    host.design.summary = Summary::Completed(observe(&completed()).unwrap());
    host.reset_world();
    assert!(matches!(host.design.summary, Summary::Empty));
}

#[test]
fn chart_tracks_submitted_spec_and_rejects_mismatched_or_broken_reports() {
    let spec = DistillationSpec::default();
    let mut draft = spec.clone();
    draft.feed_mol_s += 0.001;
    let mut reply = completed();
    let observe = |submitted| Report::observe(&draft, submitted, false, false, Some(&reply), "");
    let old = observe(Some(&spec));
    assert!(old.outdated);
    assert!(Temperatures::from_report(&ColumnDesign::default(), &old).is_none());
    assert_eq!(old.result, reply.result.as_ref());
    assert_eq!(old.request_id, Some(7));
    for submitted in [None, Some(&draft)] {
        let invalid = observe(submitted);
        assert_eq!(invalid.phase, Phase::Failed);
        assert!(invalid.result.is_none());
    }
    reply.result.as_mut().unwrap().stages.pop();
    assert!(
        Report::observe(&spec, Some(&spec), false, false, Some(&reply), "")
            .result
            .is_none()
    );
}

#[test]
fn queue_progress_cancellation_and_failure_have_no_chart() {
    let spec = DistillationSpec::default();
    let submitted = Some(&spec);
    let queued = Report::observe(&spec, submitted, true, false, None, "");
    assert_eq!(queued.phase, Phase::Queued);
    assert!(queued.pending() && queued.result.is_none());
    let cancelled = Report::observe(&spec, submitted, false, false, None, "已取消请求。");
    assert_eq!(cancelled.phase, Phase::Cancelled);
    for (status, phase) in [
        (Status::Running, Phase::Running),
        (Status::Failed, Phase::Failed),
        (Status::Rejected, Phase::Rejected),
        (Status::Cancelled, Phase::Cancelled),
    ] {
        let reply = DistillationReply {
            request_id: 8,
            status,
            message: "temperature".into(),
            result: None,
        };
        let pending = status == Status::Running;
        let report = Report::observe(&spec, submitted, pending, false, Some(&reply), "");
        assert_eq!(report.phase, phase);
        assert_eq!(report.pending(), pending);
        assert_eq!(report.message, "temperature");
        assert!(report.result.is_none());
        if phase == Phase::Failed {
            assert!(
                report.explanation().unwrap().contains("气液平衡"),
                "Missing phase equilibrium explanation"
            );
        }
    }
}

#[test]
fn cancellation_queue_is_independent_of_lingering_session_message() {
    let state = State::default();
    let mut session = Session::default();
    session.model.ready = true;
    assert!(session.open_distillation());
    let scope = Scope::default();
    let spec = &state.draft.spec;
    let mut page = state.view(scope, &session).unwrap();
    page.report = Report::observe(spec, Some(spec), false, true, None, "已取消请求。");
    assert_eq!(page.report.phase, Phase::WaitingForCancel);
    assert!(page.calculate().is_none() && page.cancel().is_none());
    session.distillation_message = "等待取消请求进入发送队列，请稍后重试。".into();
    assert!(!session.distillation_cancel_pending());
    let page = state.view(scope, &session).unwrap();
    assert_eq!(page.report.phase, Phase::Ready);
    assert!(page.report.local.is_empty() && page.calculate().is_some());
    let sent = Report::observe(
        spec,
        Some(spec),
        false,
        false,
        None,
        &session.distillation_message,
    );
    assert_eq!(sent.phase, Phase::Cancelled);
}
