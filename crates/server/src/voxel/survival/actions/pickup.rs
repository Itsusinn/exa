use super::*;

const PICKUP_REACH: u16 = 2;
const MARKER_LIMIT: usize = 32;

impl ActionView<'_> {
    fn can_pick_up(self, target: Point) -> bool {
        let [x, y, z] = self.position;
        let from = [x, y + 0.5, z];
        let to = [target[0], target[1] + 0.2, target[2]];
        distance(self.position, target) < f32::from(PICKUP_REACH) && self.visible(from, to)
    }
}

impl VoxelWorld {
    fn first_remains(&self, view: ActionView<'_>) -> Option<Pickup> {
        if self.mode != GameMode::Survival {
            return None;
        }
        self.survival
            .nearby(view.position)
            .find(|b| view.can_pick_up(b.position))
            .map(|b| Pickup::Remains(column_at(b.position), b.id))
    }

    pub(super) fn pickup_target(&self, view: ActionView<'_>) -> Option<Pickup> {
        self.first_remains(view).or_else(|| {
            self.ground
                .first_near(view.position, PICKUP_REACH, |target| {
                    view.can_pick_up(target)
                })
                .map(Pickup::Ground)
        })
    }

    pub(in crate::voxel::survival) fn remains_view(&self, id: u32, p: &Player) -> Vec<RemainsView> {
        let mut nearby = self.survival.nearby(p.character.body.position).peekable();
        if nearby.peek().is_none() {
            return Vec::new();
        }
        let mut scan = |view: Option<ActionView<'_>>| {
            let mut markers = nearby.by_ref().map(|bag| RemainsView {
                id: bag.id,
                position: bag.position,
                stacks: bag.stacks.len() as u8,
                reachable: view.is_some_and(|v| v.can_pick_up(bag.position)),
            });
            let mut shown: Vec<_> = markers.by_ref().take(MARKER_LIMIT).collect();
            // Keep the first reachable bag visible even when it is beyond the limit.
            if view.is_some() && shown.len() == MARKER_LIMIT && !shown.iter().any(|m| m.reachable) {
                if let Some(first) = markers.find(|m| m.reachable) {
                    shown[MARKER_LIMIT - 1] = first;
                }
            }
            shown
        };
        // An unavailable view keeps the public markers, all unreachable.
        self.with_action_view(id, p, |view| scan(Some(view)))
            .unwrap_or_else(|| scan(None))
    }

    #[cfg(test)]
    pub(in crate::voxel) fn collect_remains(&mut self, id: u32) -> bool {
        let Some(p) = self.players.get(&id) else {
            return false;
        };
        let Some(Some(Pickup::Remains(column, bag_id))) =
            self.with_action_view(id, p, |view| self.first_remains(view))
        else {
            return false;
        };
        self.transfer_remains(id, column, bag_id)
    }
}
