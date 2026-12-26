use crate::{packet::Packet, Bounds, Packed};
use anyhow::{ensure, Result};
use exa_client_runtime::{
    terrain::{Changes, Frame, Geometry, Groups, Ticket},
    Controller,
};
use std::{collections::BTreeMap, ops::Range};

pub struct Surface<'a, B> {
    pub ticket: Ticket,
    pub bounds: Bounds,
    pub buffer: &'a B,
    pub solid: Range<u32>,
    pub water: Range<u32>,
}

/// One cache per controller and device. Empty results still hold tickets.
pub struct Terrain<B> {
    resident: BTreeMap<Ticket, Packet<B>>,
    visible: Vec<(Ticket, bool)>,
}

impl<B> Default for Terrain<B> {
    fn default() -> Self {
        Self {
            resident: BTreeMap::new(),
            visible: Vec::new(),
        }
    }
}

impl<B> Terrain<B> {
    pub fn residents(&self) -> usize {
        self.resident.len()
    }

    pub fn surfaces(&self) -> impl Iterator<Item = Surface<'_, B>> {
        self.visible.iter().filter_map(|&(ticket, _)| {
            let p = &self.resident[&ticket];
            Some(Surface {
                ticket,
                bounds: p.bounds,
                buffer: p.buffer.as_ref()?,
                solid: 0..p.split,
                water: p.split..p.count,
            })
        })
    }

    pub fn anchors(&self) -> impl Iterator<Item = (Ticket, &Groups)> {
        self.anchor_sources()
            .map(|(ticket, _, groups)| (ticket, groups))
    }

    pub(crate) fn anchor_sources(&self) -> impl Iterator<Item = (Ticket, u64, &Groups)> + Clone {
        self.visible
            .iter()
            .filter(|(_, show)| *show)
            .filter_map(|&(ticket, _)| {
                let p = &self.resident[&ticket];
                (!p.anchors.is_empty()).then_some((ticket, p.anchor_revision, &p.anchors))
            })
    }

    pub fn reset(&mut self, game: &mut Controller) {
        self.visible.clear();
        self.resident.clear();
        game.terrain_device_lost();
    }

    /// Call write once per complete nonempty ticket and return a buffer usable this frame.
    pub fn update<'a>(
        &mut self,
        game: &'a mut Controller,
        mut write: impl FnMut(&[Packed]) -> Result<B>,
    ) -> Result<Frame<'a>> {
        let mut pending = BTreeMap::new();
        let mut failure = None;
        let frame = game
            .update_terrain(|ticket, data| {
                if failure.is_some() {
                    return false;
                }
                match self.prepare(ticket, data, &mut pending, &mut write) {
                    Ok(()) => true,
                    Err(e) => {
                        failure = Some(e);
                        false
                    }
                }
            })
            .map_err(anyhow::Error::msg)?;
        self.publish(
            &frame.changes,
            pending,
            frame
                .visible()
                .map(|r| (r.ticket, r.vertices, frame.anchors_visible(r.ticket))),
        )?;
        if let Some(e) = failure {
            return Err(e);
        }
        if let Some(msg) = frame.near_error.or(frame.far_error) {
            anyhow::bail!("{msg}");
        }
        Ok(frame)
    }

    fn prepare(
        &mut self,
        ticket: Ticket,
        data: &Geometry,
        pending: &mut BTreeMap<Ticket, Packet<B>>,
        write: impl FnOnce(&[Packed]) -> Result<B>,
    ) -> Result<()> {
        if let Geometry::Anchors(groups) = data {
            let Some(p) = self.resident.get_mut(&ticket) else {
                anyhow::bail!("anchor resource expired");
            };
            if p.anchors != *groups {
                p.anchors.clone_from(groups);
                p.anchor_revision = p.anchor_revision.wrapping_add(1);
            }
        } else {
            pending.insert(ticket, Packet::upload(data, write)?);
        }
        Ok(())
    }

    fn publish(
        &mut self,
        changes: &Changes,
        mut pending: BTreeMap<Ticket, Packet<B>>,
        visible: impl IntoIterator<Item = (Ticket, usize, bool)>,
    ) -> Result<()> {
        // Retag and revoke only pending scheduler data. Drop uninstalled results with pending
        // and never relabel an old buffer for a new ticket.
        for &t in &changes.installed {
            let Some(packet) = pending.remove(&t) else {
                anyhow::bail!("ticket not uploaded {t:?}");
            };
            self.resident.insert(t, packet);
        }
        self.visible.clear();
        for (ticket, count, anchors) in visible {
            ensure!(
                !changes.released.contains(&ticket)
                    && self.resident.get(&ticket).map(|p| p.count as usize) == Some(count),
                "visible ticket differs from cache {ticket:?}"
            );
            self.visible.push((ticket, anchors));
        }
        // Keep visible fallback sections and hidden parents until explicit release.
        for t in &changes.released {
            self.resident.remove(t);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod coverage;
#[cfg(test)]
mod recovery;
#[cfg(test)]
pub(crate) mod sites;
#[cfg(test)]
mod tests;
