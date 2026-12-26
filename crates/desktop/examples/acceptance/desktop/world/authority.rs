//! Reconcile authoritative snapshots within a connection. Revisions and ACK may restart on reopen.
use super::*;
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    generation: u64,
    source: u64,
    player: u32,
    life: u32,
    tick: u64,
    ack: u32,
    slot: u8,
    inventory_revision: u64,
    terrain_revision: u64,
    position: [f64; 3],
    predicted: [f64; 3],
    echo_turn: Option<u64>,
    echo_count: u8,
}

#[derive(Default)]
pub(super) struct Ledger {
    last: Option<Sample>,
    origin: Option<[f64; 3]>,
    since: u64,
    sent: Option<u64>,
    pub echo: Option<u64>,
}

impl Ledger {
    /// Check every snapshot while waiting and report when the stage may advance.
    pub fn observe(&mut self, f: &Value, stage: &str, round: u64) -> Result<bool> {
        let a = &f["authority"];
        let s: Sample = serde_json::from_value(a.clone())?;
        ensure!(f["source"] == s.source && f["generation"] == s.generation);
        ensure!(s.source == round && s.generation == 3 * round - 1);
        ensure!(s.player > 0 && s.life == 1 && s.slot < 9);
        ensure!(a.get("echo_turn").is_some() && s.echo_count == u8::from(s.echo_turn.is_some()));
        let visible = number(&f["layout"], "visible_echoes")?;
        if let Some(last) = self.last {
            ensure!(s.tick >= last.tick, "authoritative time regressed");
            if last.source == s.source {
                ensure!(last.player == s.player && s.ack >= last.ack);
                ensure!(last.slot == s.slot || stage == "Slot" && s.slot == 8);
                if stage != "Entering" || f["readback"] == true {
                    ensure!(last.inventory_revision == s.inventory_revision);
                    ensure!(last.terrain_revision == s.terrain_revision);
                }
            } else {
                ensure!(round == 2 && stage == "Entering" && last.slot == 8);
                ensure!(last.echo_turn.is_some() && last.echo_turn == self.echo);
                self.origin = None;
            }
        }
        if round == 2 {
            ensure!(
                s.slot == 8 && s.echo_turn.is_none(),
                "slot not restored or stale chat on reopen"
            );
        } else if let Some(turn) = s.echo_turn {
            let sent = self.sent.context("echo before send")?;
            ensure!((sent..=s.tick).contains(&turn));
            ensure!(self.echo.is_some() || stage == "Echo");
            ensure!(*self.echo.get_or_insert(turn) == turn, "echo changed");
        } else {
            ensure!(self.echo.is_none(), "echo disappeared");
        }
        ensure!(visible <= 1 && (visible == 0 || s.echo_turn.is_some()));
        if !matches!(stage, "Echo" | "Closing") {
            ensure!(visible == 0);
        }
        if round == 1 && stage == "Entering" {
            ensure!(s.slot != 8);
        }
        if let Some([x, _, z]) = self.origin {
            for [u, _, v] in [s.position, s.predicted] {
                ensure!(
                    (x - u).hypot(z - v) < 1e-5,
                    "horizontal movement during panel interaction"
                );
            }
        }
        self.last = Some(s);
        Ok(match stage {
            "Entering" => {
                s.ack > 0
                    && f["near"] == 392
                    && f["columns"] == 49
                    && f["pending"] == 0
                    && number(f, "solid")? > 0
            }
            "Released(View)" | "Committed" => {
                self.since = s.tick;
                true
            }
            "Slot" if s.slot == 8 && s.tick > self.since => {
                self.origin = Some(s.position);
                true
            }
            "Slot" => false,
            "Holding" => s.tick > self.since,
            "Sending" => {
                ensure!(self.sent.replace(s.tick).is_none());
                true
            }
            "Echo" => visible == 1 && s.echo_turn.is_some_and(|turn| turn < s.tick),
            _ => true,
        })
    }
}
