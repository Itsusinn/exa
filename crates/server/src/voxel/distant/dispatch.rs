//! Only queued views and tile revisions contribute to a connection's baseline.
use super::*;

impl VoxelWorld {
    pub(crate) fn stream_distant(&mut self) {
        for player in self.players.values_mut() {
            player.view.distant.stream(
                &player.connection,
                column_at(player.character.body.position),
                player.view.near_waiting,
                &mut self.distant,
            );
        }
        self.distant.refresh_demand(&self.players);
    }
}

impl Subscription {
    fn center(&self) -> Option<[i32; 2]> {
        self.queued.as_ref().map(|view| view.center)
    }

    fn queue_view(
        &mut self,
        tx: &mpsc::Sender<ServerMessage>,
        center: [i32; 2],
    ) -> Option<&mut View> {
        if self.center() == Some(center) {
            return self.queued.as_mut();
        }
        let previous = self.queued.as_ref().map_or(0, |view| view.epoch);
        let epoch = previous.checked_add(1).expect("view epoch exhausted");
        if !delivery::try_stream(tx, ServerMessage::DistantView { epoch, center }) {
            return None;
        }
        let mut nodes = distant_plan(center).nodes;
        nodes.sort_by_key(|&key| priority(key, center));
        let mut sent = self.queued.take().map(|view| view.sent).unwrap_or_default();
        if !sent.is_empty() {
            let allowed: BTreeSet<_> = nodes.iter().copied().collect();
            sent.retain(|key, _| allowed.contains(key));
        }
        Some(self.queued.insert(View {
            center,
            epoch,
            nodes,
            sent,
        }))
    }

    fn stream(
        &mut self,
        connection: &player::Connection,
        center: [i32; 2],
        near_waiting: bool,
        state: &mut State,
    ) {
        let Some(tx) = &connection.distant_tx else {
            return;
        };
        if !connection.preview_ready() {
            return;
        }
        let Some(view) = self.queue_view(tx, center) else {
            return;
        };

        let (mut count, mut bytes) = (0, 0);
        for &key in &view.nodes {
            if count == BATCH_COLUMNS || !connection.preview_ready() {
                break;
            }
            let revision = state.tile_revision(key);
            if view.sent.get(&key) == Some(&revision) {
                continue;
            }
            let Some(tile) = state.tiles.peek(key) else {
                continue;
            };
            let Some(blocks) = tile.assembly.blocks() else {
                continue;
            };
            if tile.revision != revision || bytes + blocks.len() > SEND_BYTES {
                continue;
            }
            let size = blocks.len();
            if near_waiting
                || connection
                    .terrain_budget
                    .as_ref()
                    .is_some_and(|b| b.available() < size)
            {
                break;
            }
            if !delivery::try_stream(
                tx,
                ServerMessage::DistantTile {
                    epoch: view.epoch,
                    key,
                    revision,
                    blocks: blocks.to_vec(),
                },
            ) {
                break;
            }
            count += 1;
            if let Some(budget) = &connection.terrain_budget {
                budget.spend(size);
            }
            bytes += size;
            view.sent.insert(key, revision);
            state.tiles.touch(key);
        }
    }
}

impl State {
    fn refresh_demand(&mut self, players: &HashMap<u32, Player>) {
        // Check the last queued centers by ID, independent of hash table order.
        let centers = players
            .iter()
            .filter_map(|(&id, player)| player.view.distant.center().map(|center| (id, center)));
        if self.views.len() == centers.clone().count()
            && self.views.iter().all(|&(id, center)| {
                players
                    .get(&id)
                    .is_some_and(|p| p.view.distant.center() == Some(center))
            })
        {
            return;
        }
        self.views.clear();
        self.views.extend(centers);
        self.wanted = players
            .values()
            .filter_map(|p| p.view.distant.queued.as_ref())
            .flat_map(|view| view.nodes.iter().copied())
            .collect();
    }
}

fn priority(key: Key, center: [i32; 2]) -> (u8, i32, u8, Key) {
    let guard = key.stride == 1
        && (0..2)
            .all(|i| key.origin[i].div_euclid(16).abs_diff(center[i]) <= FAR_FINE_RADIUS as u32);
    let p = center.map(|v| v * 16 + 8);
    let distance = (0..2)
        .map(|i| {
            (key.origin[i] - p[i])
                .max(p[i] - (key.origin[i] + key.span()))
                .max(0)
        })
        .max()
        .unwrap();
    (u8::from(!guard), distance + key.span() / 2, key.stride, key)
}
