//! Replay the survival workshop through production UI dispatch against an independent server.
mod bench;
mod contest;
mod court;
mod drops;
mod pair;
mod relief;
mod rescue;
mod salvage;
mod service;
mod trader;
mod warehouse;

use super::{
    archive::{lock, pin, plain, read, uuid},
    fixture::number,
    peer::host::Host,
    Run,
};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{
    frontier::Status,
    input::{Key, Panel},
    Flow,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug)]
enum Channel {
    Vehicle,
    Resident,
    Page,
}

impl Run {
    fn receipt(&self, channel: Channel) -> &Status {
        let f = self.c.ui.world.frontier.ui.feedback();
        match channel {
            Channel::Vehicle => &f.vehicle,
            Channel::Resident => &f.resident,
            Channel::Page => &f.page,
        }
    }

    fn click_request(
        &mut self,
        channel: Channel,
        n: u64,
        label: &str,
        success: bool,
    ) -> Result<()> {
        self.cooldown()?;
        self.choose(label, Some(1020.))
            .with_context(|| format!("Missing {channel:?} button #{n}"))?;
        ensure!(
            self.receipt(channel) == &Status::Waiting(n),
            "No pending state for {channel:?} #{n}"
        );
        let limit = Instant::now() + Duration::from_secs(3);
        loop {
            self.frame()?;
            match self.receipt(channel) {
                Status::Waiting(id) if *id == n && Instant::now() < limit => continue,
                Status::Completed(id, _) if *id == n && success => return Ok(()),
                Status::Rejected(id, _) if *id == n && !success => return Ok(()),
                _ => anyhow::bail!("Unexpected outcome for {channel:?} #{n}"),
            }
        }
    }

    fn open_at(&mut self, yaw: f32, pitch: f32) -> Result<()> {
        self.capture()?;
        self.look(yaw, pitch)?;
        self.cooldown()?;
        self.tap(Key::V)?;
        ensure!(self.c.ui.world.ui.panel == Panel::Frontier);
        Ok(())
    }
}

fn ready_pair(trader: &mut Run, builder: &mut Run) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(50);
    loop {
        let mut ready = true;
        for r in [&mut *trader, &mut *builder] {
            r.frame()?;
            let f = r.c.game.frame();
            ensure!(!matches!(f.flow, Flow::Home | Flow::Exited) && !f.local_running);
            ready &= f.world.ready
                && f.world.body.grounded
                && f.world.terrain.blocks.len() == 392
                && f.world.actors.iter().filter(|a| a.kind == 0).count() >= 2
                && f.world
                    .online()
                    .is_some_and(|s| s.private().is_some() && s.allows_input());
        }
        if ready {
            break;
        }
        ensure!(Instant::now() < limit, "Workshop login timed out");
    }
    ensure!(trader.c.game.frame().world.player_id != builder.c.game.frame().world.player_id);
    Ok(())
}

fn workshop(trader: &mut Run, builder: &mut Run) -> Result<()> {
    ready_pair(trader, builder)?;
    for (r, x) in [(&mut *trader, 8.5), (&mut *builder, 16.5)] {
        let w = r.c.game.frame().world;
        ensure!(w.body.position[0] == x && w.inventory.revision == 0);
        eprintln!("Player {} at {:?}", w.player_id, w.body.position);
    }
    trader.open_at(0., 0.)?;
    builder.open_at(0., -0.5)?;
    trader.trade_and_page()?;
    builder.frame()?;
    builder.verify_privacy()?;
    builder.service(trader)?;
    builder.verify_privacy()?;
    trader.verify_trade()?;
    Ok(())
}

#[test]
#[ignore = "Requires a freshly prepared EXA_WORKSHOP_RUN and standalone debug server"]
fn native_workshop() -> Result<()> {
    run_world("m9f-world", "EXA_WORKSHOP_RUN", workshop)
}

fn run_world(
    prefix: &str,
    key: &str,
    scenario: fn(&mut Run, &mut Run) -> Result<()>,
) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    let _target = pin(&root)?;
    let _debug = pin(&root.join("debug"))?;
    let server = root
        .join("debug")
        .join(format!("exa-server{}", std::env::consts::EXE_SUFFIX));
    let _binary = plain(&server, false)?;
    let dir = root.join(format!("{prefix}-{}", number(key)?));
    let _dir = pin(&dir)?;
    let ids = [dir.join("trader.uuid"), dir.join("builder.uuid")];
    let before = [read(&ids[0], 36)?, read(&ids[1], 36)?];
    ensure!(before.iter().all(|s| uuid(s)) && before[0] != before[1]);
    let live = dir.join("live");
    fs::create_dir(&live)?;
    let _live = pin(&live)?;
    let mut host = Host::start(&server, &live, &dir.join("world.bin"))?;
    let mut clients = Vec::new();
    let result = (|| -> Result<()> {
        for (name, id) in ["Trader", "Builder"].into_iter().zip(&ids) {
            let user = live.join(name);
            fs::create_dir(&user)?;
            clients.push(host.connect(&user, name, id.clone())?);
        }
        let [a, b] = clients.as_mut_slice() else {
            anyhow::bail!("Two clients required")
        };
        scenario(a, b)
    })();
    let mut first = result.err();
    for check in clients
        .iter_mut()
        .map(Run::quit)
        .chain(std::iter::once_with(|| host.stop()))
    {
        if let Err(e) = check {
            eprintln!("Workshop shutdown failed");
            first.get_or_insert(e);
        }
    }
    let _save = lock(&dir.join("world.bin.lock"))?;
    let _a = lock(&dir.join("trader.uuid.lock"))?;
    let _b = lock(&dir.join("builder.uuid.lock"))?;
    for (path, id) in ids.iter().zip(before) {
        ensure!(read(path, 36)? == id);
    }
    eprintln!("Workshop stopped, both identities unchanged, three locks released");
    if let Some(e) = first {
        return Err(e);
    }
    Ok(())
}
