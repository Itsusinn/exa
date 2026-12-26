use super::{Ground, Instance, View};
use glam::Vec3;

pub const MAX_CANDIDATES: usize = 16;

/// Pickup feedback still needs the original item key and display name even for a fallback appearance.
#[derive(Debug)]
pub struct Candidate {
    epoch: u64,
    pub instance: Instance,
    pub item_id: String,
    pub label: String,
}

impl Ground {
    /// Begin tracking only at pickup. Stop feedback at item 17 without blocking command submission.
    pub fn candidates(&self, frame: &View<'_>) -> Option<Vec<Candidate>> {
        let ground = frame.ground.as_ref()?;
        if self.source != Some(ground.source) || ground.changed != self.changed {
            return None;
        }
        let body = Vec3::from(ground.pickup_origin?);
        let mut found = Vec::new();
        for row in ground.items {
            if body.distance(Vec3::from(row.position)) < 2.0 {
                if found.len() == MAX_CANDIDATES {
                    return None;
                }
                found.push(Candidate {
                    epoch: self.epoch,
                    instance: row.into(),
                    item_id: row.item_id.clone(),
                    label: ground.label(&row.item_id).to_owned(),
                });
            }
        }
        Some(found)
    }

    /// None means tracking expired. Disappearance also requires checking the local log, inventory revision and quantity.
    pub fn disappeared(&self, candidate: &Candidate) -> Option<bool> {
        (candidate.epoch == self.epoch).then(|| self.get(candidate.instance.id).is_none())
    }
}
