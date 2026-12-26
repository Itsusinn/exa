//! Two cold virtual desktop controllers, one standalone server and two same-revision contests.
pub(super) mod host;
mod state;

use super::{Flow, Run};
use anyhow::{ensure, Context, Result};
use exa_client_runtime::{utility::UtilityStatus, Controller};
use host::Round;
use state::{bag, private_receipt, revisions, Login, Stage};
use std::time::{Duration, Instant};
use winit::event::{ElementState, MouseButton};

const NAMES: [&str; 2] = ["Alice", "Bob"];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Checkpoint {
    winners: [usize; 2],
    revisions: [u64; 4],
}

impl Checkpoint {
    fn validate(self) -> Result<()> {
        ensure!(self.winners.iter().all(|&i| i < 2));
        ensure!(
            self.revisions[0] > 1
                && self.revisions[1] == 2
                && self.revisions[2] > 3
                && self.revisions[3] == 4
        );
        Ok(())
    }
}

fn winner(outcomes: [bool; 2]) -> Result<usize> {
    ensure!(
        outcomes[0] != outcomes[1],
        "Expected exactly one successful transfer"
    );
    Ok(usize::from(outcomes[1]))
}

struct Pair<'a> {
    peers: &'a mut [Run; 2],
    logins: [Login; 2],
    winners: Vec<usize>,
    reopen: bool,
}

impl Pair<'_> {
    fn snapshot(&mut self, stage: Stage) -> Result<[u64; 4]> {
        for (i, r) in self.peers.iter_mut().enumerate() {
            r.wait("Peer ledger", |g| {
                stage.matches(g) && bag(g, i, &self.winners, self.reopen)
            })?;
        }
        ensure!(Login::pair(self.peers)? == self.logins);
        let rev = revisions(&self.peers[0].c.game)?;
        ensure!(
            revisions(&self.peers[1].c.game)? == rev,
            "Different device revisions"
        );
        eprintln!("Matching device revisions {rev:?}");
        Ok(rev)
    }

    fn race(&mut self, load: bool) -> Result<()> {
        let (id, button, requests) = if load {
            (1, "装入第 1 格 × 1", [1, 1])
        } else {
            (3, "整批领取 3 份饮用水", [6, 2])
        };
        for r in &mut *self.peers {
            r.inspect_device(id)?;
            if load {
                r.click_device(1, "第 1 格 ·")?;
            } else {
                r.visible("整批领取 1 份饮用水", true)?;
                r.click_device(3, "+1")?;
                r.visible("整批领取 2 份饮用水", true)?;
                // Activate the focused increment once. Its pressed decoration moves the text center on a second mouse press.
                r.command_key(exa_client_runtime::input::Key::Enter, None)?;
                ensure!(
                    r.frame()?.has("整批领取 2 份饮用水"),
                    "Premature quantity update"
                );
                ensure!(
                    r.frame()?.has("整批领取 3 份饮用水"),
                    "Incorrect batch size"
                );
            }
            r.visible(button, true)?;
            r.press_stable(button, None)?;
        }
        let rev = self.snapshot(if load { Stage::Initial } else { Stage::Stopped })?;
        let expected = rev[id as usize - 1];
        // No polling between the two releases. Both must still reference the same device revision.
        // Vary release order between races. The server still determines each winner.
        for i in if load { [0, 1] } else { [1, 0] } {
            let r = &mut self.peers[i];
            let request_id = requests[i];
            ensure!(r
                .c
                .game
                .inspection_target()
                .is_some_and(|t| t.id == id && t.revision == expected));
            r.button(MouseButton::Left, ElementState::Released);
            r.present()?;
            ensure!(r.c.game.utility_status() == &UtilityStatus::Pending { id, request_id });
            ensure!(revisions(&r.c.game)? == rev);
            ensure!(
                r.present()?.has(&format!("本人请求 #{request_id} 已入队")),
                "Missing pending receipt"
            );
        }
        let mut outcomes = [false; 2];
        for (i, r) in self.peers.iter_mut().enumerate() {
            let n = requests[i];
            r.wait("Private receipt", |g| {
                !matches!(g.utility_status(), UtilityStatus::Pending { .. })
            })?;
            let UtilityStatus::Finished(result) = r.c.game.utility_status() else {
                anyhow::bail!("Missing owner receipt")
            };
            ensure!(result.id == id && result.request_id == n);
            private_receipt(id, n, result.success, &result.message)?;
            outcomes[i] = result.success;
            let state = if result.success {
                "已完成"
            } else {
                "已拒绝"
            };
            let line = format!("上次本人请求 #{n} {state}　{}", result.message);
            r.wait("Committed peer transfer", |g| {
                g.inspection_target()
                    .is_some_and(|t| t.id == id && t.revision > expected)
            })?;
            r.visible(&line, false)?;
            let panel = r.c.game.utility_panel().context("Missing peer controls")?;
            let controls = panel
                .controls
                .context("Controls not restored after receipt")?;
            ensure!(panel.confirmation.is_none() && panel.error.is_none());
            ensure!(if load {
                controls.load(0).is_some()
            } else {
                controls.collect(3).is_some()
            });
            ensure!(matches!(panel.status,Some(UtilityStatus::Finished(receipt))
                if receipt.id==id && receipt.request_id==n && receipt.success==outcomes[i]));
            eprintln!(
                "{} request #{n} for device #{id}, committed={}",
                NAMES[i], outcomes[i]
            );
            r.cooldown()?;
        }
        let win = winner(outcomes)?;
        self.winners.push(win);
        eprintln!(
            "Device #{id}, base revision {expected}, winner {}",
            NAMES[win]
        );
        Ok(())
    }

    fn toggle(&mut self, id: u64, on: bool, n: u64) -> Result<()> {
        let [alice, bob] = &mut *self.peers;
        alice.inspect_device(id)?;
        ensure!(alice.c.game.frame().world.terrain.equipment[&id].enabled != on);
        alice.submit(id, if on { "启动" } else { "停机" }, n)?;
        for r in [alice, &mut *bob] {
            r.wait("Public toggle", |g| {
                g.frame()
                    .world
                    .terrain
                    .equipment
                    .get(&id)
                    .is_some_and(|d| d.enabled == on)
            })?;
        }
        let UtilityStatus::Finished(receipt) = bob.c.game.utility_status() else {
            anyhow::bail!("Missing previous private receipt")
        };
        ensure!(
            receipt.id == 1 && receipt.request_id == 1 && receipt.success == (self.winners[0] == 1),
            "Foreign request crossed player boundary"
        );
        Ok(())
    }

    fn live(&mut self) -> Result<()> {
        self.snapshot(Stage::Initial)?;
        self.race(true)?;
        self.snapshot(Stage::Loaded)?;
        self.peers[1].inspect_device(3)?;
        self.toggle(3, true, 2)?;
        self.snapshot(Stage::Shortage)?;
        for r in &mut *self.peers {
            r.visible("供电不足", false)?;
        }
        self.toggle(1, true, 3)?;
        self.peers[0].inspect_device(3)?;
        // Keep both login streams draining while waiting for the last serving.
        let deadline = Instant::now() + Duration::from_secs(35);
        while !self.peers.iter().all(|r| Stage::Six.matches(&r.c.game)) {
            ensure!(Instant::now() < deadline, "Production timeout");
            for r in &mut *self.peers {
                r.frame()?;
            }
        }
        self.snapshot(Stage::Six)?;
        for r in &mut *self.peers {
            r.visible("饮用水　可取 6 份", false)?;
        }
        self.toggle(1, false, 4)?;
        self.toggle(3, false, 5)?;
        self.snapshot(Stage::Stopped)?;
        self.race(false)
    }

    fn restore(&mut self, prior: Checkpoint) -> Result<()> {
        self.winners = prior.winners.to_vec();
        self.snapshot(Stage::Final)?;
        for r in &mut *self.peers {
            for (id, stock) in [(1, "238200000 mJ"), (3, "饮用水　可取 3 份")] {
                r.inspect_device(id)?;
                r.visible(stock, false)?;
                r.visible("启动", true)?;
                ensure!(
                    r.c.game.utility_status() == &UtilityStatus::Idle
                        && r.c.game.utility_panel().is_some_and(|p| p.status.is_none())
                );
                ensure!(
                    !r.frame()?.has("本人请求"),
                    "Old receipt visible on cold login"
                );
            }
        }
        Ok(())
    }
}

fn run_pair(peers: &mut [Run; 2], prior: Option<Checkpoint>) -> Result<Checkpoint> {
    let end = Instant::now() + Duration::from_secs(60);
    let logins = loop {
        for r in &mut *peers {
            r.frame()?;
            let f = r.c.game.frame();
            ensure!(
                !matches!(f.flow, Flow::Home | Flow::Exited),
                "Remote login ended"
            );
        }
        let ready = peers.iter().all(|r| {
            let w = r.c.game.frame().world;
            w.ready
                && w.body.grounded
                && w.terrain.blocks.len() == 392
                && w.terrain.equipment.len() == 4
                && w.actors.iter().filter(|a| a.kind == 0).count() >= 2
        });
        if ready || Instant::now() >= end {
            break Login::pair(peers).context("Cold login state")?;
        }
    };
    for r in &*peers {
        ensure!(
            r.c.game.utility_status() == &UtilityStatus::Idle
                && r.c.game.inspection().is_none()
                && r.c.game.frame().world.inventory.revision == 0
        );
    }
    eprintln!("Both cold clients see each other");
    let mut pair = Pair {
        peers,
        logins,
        winners: vec![],
        reopen: prior.is_some(),
    };
    if let Some(saved) = prior {
        pair.restore(saved)?;
    } else {
        pair.live()?;
    }
    let revisions = pair.snapshot(Stage::Final)?;
    if prior.is_none() {
        for (r, n) in pair.peers.iter().zip([6, 2]) {
            ensure!(
                matches!(r.c.game.utility_status(), UtilityStatus::Finished(receipt) if receipt.id==3 && receipt.request_id==n)
            );
        }
    }
    let result = Checkpoint {
        winners: pair
            .winners
            .try_into()
            .map_err(|_| anyhow::anyhow!("Incomplete contests"))?,
        revisions,
    };
    ensure!(
        prior.is_none_or(|p| p == result),
        "Winners or revisions changed on restart"
    );
    Ok(result)
}

#[test]
#[ignore = "Requires a fresh peer fixture, exclusive IPv4 loopback and the standalone debug server"]
fn native_utility_peers() -> Result<()> {
    let round = Round::claim()?;
    let mut host = round.start()?;
    let mut peers = [round.client(&host, 0)?, round.client(&host, 1)?];
    let result = run_pair(&mut peers, round.prior);
    let shutdown = [
        peers[0].quit(),
        peers[1].quit(),
        host.stop(),
        round.stopped(),
    ];
    for (i, check) in shutdown.iter().enumerate() {
        if let Err(e) = check {
            eprintln!("Cleanup step {i} failed: {e}");
        }
    }
    let result = result?;
    for check in shutdown {
        check?;
    }
    round.finish(result)?;
    eprintln!("Both controllers exited, server stopped, identities and checkpoint verified");
    Ok(())
}

#[test]
fn contests_allow_different_winners_but_exactly_one_per_action() -> Result<()> {
    for values in [[false, false], [true, true]] {
        ensure!(winner(values).is_err());
    }
    let mut c = Checkpoint {
        winners: [winner([true, false])?, winner([false, true])?],
        revisions: [5, 2, 7, 4],
    };
    c.validate()?;
    ensure!(c.winners == [0, 1]);
    c.winners[0] = 2;
    ensure!(c.validate().is_err());
    c.winners = [0, 0];
    c.revisions[1] = 3;
    ensure!(c.validate().is_err());
    Ok(())
}
