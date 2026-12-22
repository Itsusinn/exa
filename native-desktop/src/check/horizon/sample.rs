//! Record the ownership and the cut used to draw this presentation, including empty meshes.
use anyhow::{ensure, Result};
use exa_native_client::terrain::{Coverage, Frame, Network, Report, Ticket, Work};
use exa_native_renderer::gpu::Draws;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Sample {
    network: Option<Network>,
    report: Option<Report>,
    work: Work,
    distant: usize,
    foliage_ready: bool,
    lighting_ready: bool,
    event: Value,
}

impl Sample {
    pub(crate) fn read(frame: &Frame<'_>, draws: &Draws, elapsed: Duration) -> Result<Self> {
        let w = frame.work;
        let installs = frame
            .changes
            .installed
            .iter()
            .filter(|t| matches!(t, Ticket::Far { .. }))
            .count();
        ensure!(frame.attempts <= 2 && installs <= 1 && w.ready <= 3 && w.in_flight <= 3);
        let mut event = json!({"update_us":elapsed.as_micros(),"attempts":frame.attempts,"installs":installs,
            "pending":w.far_pending,"in_flight":w.in_flight,"ready":w.ready,"draws":draws.distant,
            "photo":draws.photo,"water":draws.water,"culled":draws.culled});
        ensure!(draws.distant <= draws.solid);
        let g = draws.vegetation;
        ensure!(g.uploads <= 6 && g.pending <= 512 && g.batches <= 512 && g.instances <= 16384);
        ensure!(g.calls <= g.batches && g.submitted <= g.instances && g.submitted >= g.calls);
        event["vegetation"] = json!({"pending":g.pending,"uploads":g.uploads,"batches":g.batches,
            "instances":g.instances,"calls":g.calls,"submitted":g.submitted,"capped":g.capped});
        let s = &draws.shadows;
        let gi = draws.indirect;
        let destination = frame.destination_ready();
        ensure!(gi.active == (gi.frame > 0) && gi.uploads <= 392 && (!destination || gi.active));
        event["lighting"] = json!({"frame":gi.frame,"uploads":gi.uploads,"blend":gi.blend,
            "destination":destination,"samples":draws.samples,"layers":s.layers,
            "contacts":draws.screen_contacts,"reflections":draws.screen_reflections,
            "resolution":s.resolution,"terrain":s.terrain,"foliage":s.foliage});
        let report = frame.coverage();
        if let Some(r) = &report {
            ensure!(
                r.nodes <= 1536
                    && r.vertices <= 1536 * 24576
                    && r.fallback_sections <= 96
                    && r.fallback_vertices <= 300000
            );
            event["coverage"] = json!({"level":r.level.map(|v|format!("{v:?}")),
                "guard":r.guard_current,"roots":r.roots_covered,"columns":r.covered_columns,
                "wanted":r.wanted,"received":r.received,"uploaded":r.uploaded,"outdated":r.outdated,
                "fallback":r.fallback_sections,"staged":r.staged,"nodes":r.nodes,"vertices":r.vertices,
                "expired":r.expired});
        }
        Ok(Self {
            network: frame.network,
            report,
            work: w,
            distant: draws.distant,
            lighting_ready: destination && gi.blend == 1. && gi.uploads == 0,
            foliage_ready: g.pending == 0 && g.uploads == 0 && g.calls > 0,
            event,
        })
    }

    pub(super) fn record(&self, session: u64, epoch: u64) -> Result<&Value> {
        if let Some(network) = self.network {
            ensure!(
                network == Network { session, epoch },
                "Stale terrain session or epoch"
            );
        }
        Ok(&self.event)
    }

    pub(super) fn empty(&self) -> bool {
        self.network.is_none() && self.report.is_none() && self.distant == 0
    }

    pub(super) fn foliage_ready(&self) -> bool {
        self.foliage_ready
    }

    pub(super) fn ready(&self, full: bool) -> bool {
        let Some(r) = &self.report else { return false };
        self.lighting_ready
            && self.distant > 0
            && r.guard_current == 81
            && r.fallback_sections == 0
            && matches!(r.level, Some(Coverage::Full | Coverage::Guard))
            && (!full
                || r.level == Some(Coverage::Full)
                    && self.work == Work::default()
                    && r.roots_covered == 81
                    && r.covered_columns == 82944
                    && r.wanted == 581
                    && r.received == r.wanted
                    && r.uploaded == r.wanted
                    && r.outdated == 0
                    && r.staged == 0)
    }
}
