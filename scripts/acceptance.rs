#!/usr/bin/env -S cargo +nightly -Zscript
---cargo
[package]
edition = "2024"
[dependencies]
clap = { version = "4.6", features = ["derive"] }
anyhow = "1"
png = "0.18"
serde_json = "1"
---
//! Run against prebuilt desktop and server binaries on an isolated Linux Xvfb.
#[path = "support/acceptance/mod.rs"]
mod acceptance;
mod support;

use clap::Parser;

use acceptance::{Environment, Process};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{env, fs, io::BufReader, path::Path};

#[derive(Parser)]
#[command(name = "acceptance.rs")]
struct Args {
    #[arg(default_value = "smoke", value_parser = ["smoke", "multi"])]
    mode: String,
}

fn main() -> support::Result {
    let mode = Args::parse().mode;
    let repo = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?;
    env::set_current_dir(&repo)?;
    let root = support::unique_directory(&repo.join("target"), &format!("mcp-{mode}"))?;
    println!("Acceptance output: {}", root.display());
    let binaries = support::target_directory(&repo)?.join("debug");
    let mut env = Environment::start(&root, binaries)?;
    if mode == "multi" {
        multi(&root, &mut env)?;
    } else {
        smoke(&root, &mut env)?;
    }
    println!("MCP {mode} passed");
    Ok(())
}

fn click(client: &mut Process, label: &str) -> Result<()> {
    let page = client.call("exa_ui", json!({"action":"inspect"}))?;
    let target = page["targets"]
        .as_array()
        .and_then(|targets| targets.iter().find(|t| t["text"] == label))
        .with_context(|| format!("Missing UI target {label} in {page}"))?;
    client.call(
        "exa_ui",
        json!({"action":"click","x":target["x"],"y":target["y"]}),
    )?;
    client.call("exa_wait", json!({"frames":2}))?;
    Ok(())
}

fn capture(client: &mut Process) -> Result<()> {
    let state = client.call("exa_state", json!({}))?;
    ensure!(state["capture"] == "Free", "Unexpected initial capture");
    let input = client.call(
        "exa_input",
        json!({"events":[
            {"type":"button","button":"left","edge":"press"},
            {"type":"button","button":"left","edge":"release"}
        ]}),
    )?;
    ensure!(
        input["state"]["capture"] == "Captured",
        "Virtual capture failed"
    );
    Ok(())
}

fn screenshot(client: &mut Process, root: &Path) -> Result<()> {
    let stats = client.call("exa_render_stats", json!({}))?;
    println!("Demo terrain: {stats}");
    ensure!(
        stats["destination_ready"] == true
            && stats["solid"].as_u64().is_some_and(|n| n > 0)
            && stats["width"] == 960
            && stats["height"] == 600
            && stats["columns"] == 16
            && stats["current"] == 128
            && stats["pending"] == 0,
        "Incomplete demo terrain"
    );
    let path = "demo.png";
    client.call("exa_screenshot", json!({"path":path,"wait":true}))?;
    let mut reader =
        png::Decoder::new(BufReader::new(fs::File::open(root.join(path))?)).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size().context("PNG too large")?];
    let frame = reader.next_frame(&mut pixels)?;
    reader.finish()?;
    ensure!(
        stats["width"] == frame.width
            && stats["height"] == frame.height
            && frame.color_type == png::ColorType::Rgba
            && frame.bit_depth == png::BitDepth::Eight,
        "Unexpected screenshot dimensions or format"
    );
    ensure!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != pixels[..3]),
        "Solid-color screenshot"
    );
    Ok(())
}

fn smoke(root: &Path, env: &mut Environment) -> Result<()> {
    let mut client = env.client(root)?;
    client.call("exa_wait", json!({"flow":"Home","frames":2}))?;
    click(&mut client, "单人游戏")?;
    click(&mut client, "返回")?;
    client.call(
        "exa_window",
        json!({"action":"resize","width":960,"height":600}),
    )?;
    client.call("exa_world", json!({"action":"open","mode":"demo"}))?;
    let demo = client.call(
        "exa_wait",
        json!({"flow":"World","ready":true,"destination_ready":true,"timeout_ms":120000}),
    )?;
    ensure!(demo["demo"] == true && demo["connected"] == false);
    capture(&mut client)?;
    client.call(
        "exa_input",
        json!({"events":[{"type":"motion","dx":40,"dy":4}]}),
    )?;
    let moved = client.call("exa_wait", json!({"frames":1}))?;
    ensure!(
        moved["rotation"] != demo["rotation"],
        "Virtual look did not change rotation"
    );
    client.call("exa_window", json!({"action":"focus","focused":false}))?;
    ensure!(client.call("exa_state", json!({}))?["capture"] == "Free");
    client.call("exa_window", json!({"action":"focus","focused":true}))?;
    screenshot(&mut client, root)?;
    client.close_world()?;

    // Reuse the survival route's ninth-slot marker to distinguish a reload from a fresh spawn.
    let open = json!({"action":"open","mode":"survival","save":"survival.bin"});
    client.call("exa_world", open.clone())?;
    let first = client.online()?;
    ensure!(
        first["local_running"] == true
            && first["life_generation"] == 1
            && first["selected_slot"] != 8
    );
    let identity = fs::read(root.join("client.uuid"))?;
    capture(&mut client)?;
    client.call(
        "exa_input",
        json!({"events":[
            {"type":"key","key":"9","edge":"press"},{"type":"key","key":"9","edge":"release"}
        ]}),
    )?;
    client.until("slot selection", |s| s["selected_slot"] == 8)?;
    client.close_world()?;
    ensure!(
        fs::metadata(root.join("survival.bin"))?.len() > 0,
        "Missing survival save"
    );
    client.call("exa_world", open)?;
    let reopened = client.online()?;
    ensure!(
        reopened["local_running"] == true
            && reopened["life_generation"] == 1
            && reopened["selected_slot"] == 8
            && fs::read(root.join("client.uuid"))? == identity,
        "Survival identity or selected slot changed after reload"
    );
    client.close_world()?;
    client.exit()
}

fn multi(root: &Path, env: &mut Environment) -> Result<()> {
    let (mut server, address) = env.server(root)?;
    let mut connect = |name: &str| -> Result<_> {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        fs::copy(root.join("server.der"), dir.join("server.der"))?;
        let mut client = env.client(&dir)?;
        client.call(
            "exa_connect",
            json!({"address":address,"name":name,"certificate":"server.der"}),
        )?;
        let state = client.online()?;
        ensure!(state["local_running"] == false && state["demo"] == false);
        let id = state["player_id"]
            .as_u64()
            .context("Missing local player ID")?;
        Ok((client, id))
    };
    let (mut alice, a) = connect("Alice")?;
    let (mut bob, b) = connect("Bob")?;
    ensure!(
        a != b
            && fs::read(root.join("Alice/client.uuid"))? != fs::read(root.join("Bob/client.uuid"))?,
        "Clients shared an identity"
    );
    let both = |s: &Value| {
        s["player_ids"]
            .as_array()
            .is_some_and(|ids| ids.len() == 2 && ids.contains(&json!(a)) && ids.contains(&json!(b)))
    };
    alice.until("Bob visible to Alice", both)?;
    bob.until("Alice visible to Bob", both)?;
    println!("Both clients see players {a} and {b} on {address}");
    bob.exit()?;
    alice.until("Bob disconnected", |s| s["player_ids"] == json!([a]))?;
    alice.exit()?;
    server.stop()?;
    ensure!(
        fs::metadata(root.join("world3d.bin"))?.len() > 0,
        "Missing server save"
    );
    Ok(())
}

#[test]
fn acceptance_modes() {
    assert_eq!(Args::try_parse_from(["acceptance"]).unwrap().mode, "smoke");
    assert_eq!(
        Args::try_parse_from(["acceptance", "multi"]).unwrap().mode,
        "multi"
    );
    assert!(Args::try_parse_from(["acceptance", "all"]).is_err());
    assert!(Args::try_parse_from(["acceptance", "smoke", "multi"]).is_err());
}
