use super::*;

#[test]
fn medium_requires_fresh_probes_and_two_samples() -> Result<()> {
    let row = json!({"step":87,"page":"Settings","focus":"Preset","apply":false,"input":null,"png":null,"rgba_sha256":null,
        "preset":"Medium","aa":"Msaa2","shadow":"Medium","particles":"Medium","gi":true,
        "pipeline":{"layers":2,"resolution":1024,"casters":[7,8,0,0],"history":false,"samples":2,"contacts":true,
        "reflections":true,"fxaa":false,"taa":false,"active":true,"blend":0,"frame":1,"uploads":128}});
    frame(&row, 87)?;
    for (path, v) in [
        ("/pipeline/samples", json!(4)),
        ("/pipeline/frame", json!(65)),
        ("/pipeline/blend", json!(1)),
        ("/pipeline/uploads", json!(0)),
        ("/pipeline/fxaa", json!(true)),
        ("/pipeline/history", json!(true)),
        ("/focus", json!("AA")),
        ("/apply", json!(true)),
    ] {
        let mut bad = row.clone();
        *bad.pointer_mut(path).unwrap() = v;
        ensure!(frame(&bad, 87).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "requires an isolated native-quality run"]
fn review_captured_quality() -> Result<()> {
    use super::super::{path, tag, Mode};
    let id = std::env::var("EXA_R10_QUALITY_ID")?;
    tag(Mode::Quality, std::slice::from_ref(&id))?;
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let dir = repo.join("target").join(format!("r10-native-{id}"));
    for p in dir.ancestors() {
        super::super::local(p)?;
    }
    let load = |p: &Path| records::parse(std::str::from_utf8(&read(p, 1 << 20)?)?);
    let mut report = load(&dir.join("native-quality.json"))?;
    let build = load(&dir.with_extension("build.json"))?;
    let exe = repo.join("target").join("debug").join("exa.exe");
    ensure!(report["passed"] == true && report["run"] == path(&dir)? && report["build"] == build);
    ensure!(
        report["command"] == json!([path(&exe)?]) && build["artifact"]["executable"] == path(&exe)?
    );
    let original = report.clone();
    verify(&dir, &mut report)?;
    ensure!(report == original);
    let out = dir.join("out");
    let result = load(&out.join("result.json"))?;
    let bytes = read(&out.join("events.jsonl"), 8 << 20)?;
    let mut rows = std::str::from_utf8(&bytes)?
        .lines()
        .map(records::parse)
        .collect::<Result<Vec<_>>>()?;
    let mut rejected = 0;
    for (step, field, bad) in [
        (2, "/input", json!("Tab")),
        (44, "/focus", json!("None")),
        (45, "/apply", json!(false)),
        (46, "/pipeline/fxaa", json!(false)),
        (87, "/pipeline/samples", json!(1)),
        (128, "/pipeline/frame", json!(1)),
        (169, "/pipeline/resolution", json!(1536)),
        (210, "/pipeline/history", json!(true)),
        (249, "/gi", json!(true)),
        (254, "/pipeline/uploads", json!(0)),
        (293, "/pipeline/blend", json!(0)),
        (296, "/pipeline/taa", json!(true)),
        (337, "/pipeline/history", json!(true)),
        (376, "/pipeline/history", json!(false)),
        (419, "/page", json!("Pause")),
    ] {
        let index = rows
            .iter()
            .position(|r| r["data"]["step"] == step)
            .context("Missing step")?;
        let old = rows[index].clone();
        *rows[index]["data"]
            .pointer_mut(field)
            .context("Missing field")? = bad;
        ensure!(
            timeline(&rows, &result, &report).is_err(),
            "Accepted mutation at step {step}"
        );
        rows[index] = old;
        rejected += 1;
    }
    println!(
        "Reviewed {} screenshots and rejected {rejected} timeline changes",
        SHOTS.len()
    );
    Ok(())
}
