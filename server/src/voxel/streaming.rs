use super::*;

// Recompute from the latest position and actual enqueues every tick. A
// second teleport must not continue a previous destination's load plan.
enum StreamStep {
    Current,
    Backpressured,
    Unload(Vec<[i32; 2]>),
    Load([i32; 2]),
}

impl Player {
    fn stream_step(&self, wanted: &[[i32; 2]]) -> StreamStep {
        // Keep half the production queue for live updates during a short
        // reader stall. Small channels still fit one column and two live frames.
        let capacity = self.tx.max_capacity();
        let reserve = (capacity / 2)
            .min(capacity.saturating_sub(SECTIONS_PER_COLUMN))
            .max(2);
        let budget = self
            .tx
            .capacity()
            .saturating_sub(reserve)
            .min(SECTIONS_PER_COLUMN);
        if budget == 0 {
            return StreamStep::Backpressured;
        }
        let obsolete: Vec<_> = self
            .sent_columns
            .iter()
            .copied()
            .filter(|c| !wanted.contains(c))
            .take(budget)
            .collect();
        if !obsolete.is_empty() {
            return StreamStep::Unload(obsolete);
        }
        match wanted.iter().find(|c| !self.sent_columns.contains(*c)) {
            None => StreamStep::Current,
            Some(_) if budget < SECTIONS_PER_COLUMN => StreamStep::Backpressured,
            Some(&column) => StreamStep::Load(column),
        }
    }
}

impl VoxelWorld {
    pub(crate) fn pace_terrain(&mut self, id: u32) -> terrain_budget::TerrainBudget {
        self.players
            .get_mut(&id)
            .unwrap()
            .terrain_budget
            .get_or_insert_default()
            .clone()
    }
    /// Data only, on the authority thread. Never generate a column twice.
    pub(super) fn stream_chunks(&mut self) {
        self.cool_saved_sections();
        let mut generation_budget = 2;
        // Rotate priority so sustained exploration by early IDs cannot starve others.
        let mut players: Vec<_> = self.players.keys().copied().collect();
        if !players.is_empty() {
            let start = (self.tick % players.len() as u64) as usize;
            players.rotate_left(start);
        }
        for id in players {
            let p = self.players.get_mut(&id).unwrap();
            let center = column_at(p.body.position);
            p.near_waiting = false;
            let mut wanted = Vec::new();
            for z in -VIEW_RADIUS..=VIEW_RADIUS {
                for x in -VIEW_RADIUS..=VIEW_RADIUS {
                    let c = [center[0] + x, center[1] + z];
                    if valid_column(c) {
                        wanted.push(c);
                    }
                }
            }
            wanted.sort_by_key(|c| {
                let x = c[0] - center[0];
                let z = c[1] - center[1];
                (x.abs().max(z.abs()), x * x + z * z, *c)
            });
            let column = match p.stream_step(&wanted) {
                StreamStep::Current | StreamStep::Backpressured => continue,
                StreamStep::Unload(columns) => {
                    for column in columns {
                        if p.tx
                            .try_send(ServerMessage::UnloadColumn { column })
                            .is_err()
                        {
                            break;
                        }
                        p.sent_columns.remove(&column);
                    }
                    continue;
                }
                StreamStep::Load(column) => column,
            };
            if p.terrain_budget
                .as_ref()
                .is_some_and(|b| b.available() < terrain_budget::COLUMN)
            {
                p.near_waiting = true;
                continue;
            }
            // Reserve the entire batch before generating a column or committing
            // its subscription. There is no partial-column send on saturation.
            let tx = p.tx.clone();
            let Ok(permits) = tx.try_reserve_many(SECTIONS_PER_COLUMN) else {
                continue;
            };
            if !self.terrain.has_column(column) {
                if generation_budget == 0 {
                    continue;
                }
                match self.try_column(column) {
                    Ok(true) => {}
                    Ok(false) => continue,
                    Err(error) => {
                        tracing::error!(%error,"structure generation failed");
                        continue;
                    }
                }
                generation_budget -= 1;
            }
            if let Some(budget) = &self.players[&id].terrain_budget {
                budget.spend(terrain_budget::COLUMN);
            }
            for (permit, y) in permits.zip((0..WORLD_HEIGHT).step_by(16)) {
                let origin = [column[0] * 16, y, column[1] * 16];
                permit.send(ServerMessage::Chunk3d {
                    origin,
                    blocks: self.terrain.chunk(origin),
                });
            }
            self.players
                .get_mut(&id)
                .unwrap()
                .sent_columns
                .insert(column);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn drain(rx: &mut mpsc::Receiver<ServerMessage>, cache: &mut Grid) -> usize {
        let mut count = 0;
        while let Ok(m) = rx.try_recv() {
            count += 1;
            match m {
                ServerMessage::Chunk3d { origin, blocks } => {
                    assert!(cache.apply_chunk(origin, &blocks));
                }
                ServerMessage::UnloadColumn { column } => cache.unload_column(column),
                _ => panic!("unexpected stream message"),
            }
            assert!(cache.columns().len() <= 49);
        }
        count
    }
    #[test]
    fn bounded_stream_unloads_revisits_and_never_overwrites_edits() {
        let mut w = VoxelWorld::fixture(12345);
        let (tx, mut rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        assert!(
            rx.try_recv().is_err(),
            "login does not queue the entire map"
        );
        let mut cache = Grid::unknown();
        for x in [-2, 4] {
            for z in [-1, 5] {
                w.warm_region([x, z]);
            }
        }
        for _ in 0..49 {
            w.stream_chunks();
            assert!(drain(&mut rx, &mut cache) <= 8);
        }
        assert_eq!(cache.columns().len(), 49);
        assert!(cache.nearby_known(w.players[&1].body.position));
        w.stream_chunks();
        assert_eq!(drain(&mut rx, &mut cache), 0);
        let edited = [28, 6, 32];
        w.terrain.set(edited, PLANK);
        let original = w.players[&1].body;
        w.warm_region([-9, 13]);
        w.warm_region([-9, 10]);
        w.players.get_mut(&1).unwrap().body.position = [-128.5, 10.0, 160.5];
        for _ in 0..57 {
            w.stream_chunks();
            assert!(drain(&mut rx, &mut cache) <= 8);
        }
        assert_eq!(cache.columns().len(), 49);
        assert!(cache.nearby_known(w.players[&1].body.position));
        assert_eq!(cache.get(edited), 255);
        assert_eq!(w.terrain.get(edited), PLANK);
        w.players.get_mut(&1).unwrap().body = original;
        for _ in 0..57 {
            w.stream_chunks();
            drain(&mut rx, &mut cache);
        }
        assert_eq!(cache.get(edited), PLANK);
        assert!(cache
            .columns()
            .iter()
            .all(|c| (c[0] - 1).abs() <= 3 && (c[1] - 2).abs() <= 3));
    }
    #[test]
    fn full_queue_does_not_mark_unsent_chunks_or_generate_them() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, mut rx) = mpsc::channel(SECTIONS_PER_COLUMN + 2);
        tx.try_send(ServerMessage::Pong { seq: 1 }).unwrap();
        w.register_player(1, tx).unwrap();
        w.players.get_mut(&1).unwrap().body.position = [-100.5, 10.0, -100.5];
        let before = w.terrain.blocks.len();
        w.stream_chunks();
        assert!(w.players[&1].sent_columns.is_empty());
        assert_eq!(w.terrain.blocks.len(), before);
        rx.try_recv().unwrap();
        w.warm_region([-7, -7]);
        w.stream_chunks();
        assert_eq!(w.players[&1].sent_columns.len(), 1);
        assert_eq!(w.terrain.blocks.len(), before + SECTIONS_PER_COLUMN);
    }
    #[test]
    fn temporary_backpressure_pauses_bulk_streaming_but_keeps_live_snapshots() {
        let mut world = VoxelWorld::fixture(17);
        let (tx, mut rx) = mpsc::channel(64);
        world.register_player(1, tx).unwrap();
        // A short stalled reader during login or a teleport must be able to
        // resume. The live channel remains bounded and never drops a snapshot.
        for x in [-2, 4] {
            for z in [-1, 5] {
                world.warm_region([x, z]);
            }
        }
        for _ in 0..18 {
            world.tick();
        }
        assert_eq!(world.player_count(), 1);
        let sent = world.players[&1].sent_columns.len();
        assert!(sent > 0 && sent < 18);
        let mut snapshots = 0;
        let mut chunks = 0;
        while let Ok(message) = rx.try_recv() {
            match message {
                ServerMessage::World3d(_) => snapshots += 1,
                ServerMessage::Chunk3d { .. } => chunks += 1,
                _ => {}
            }
        }
        assert_eq!(snapshots, 18);
        assert_eq!(chunks, sent * SECTIONS_PER_COLUMN);
        world.tick();
        assert_eq!(world.players[&1].sent_columns.len(), sent + 1);
    }

    #[test]
    fn generation_budget_rotates_between_explorers() {
        let mut w = VoxelWorld::fixture(17);
        let mut receivers = Vec::new();
        for id in 1..=3 {
            let (tx, rx) = mpsc::channel(64);
            receivers.push(rx);
            w.register_player(id, tx).unwrap();
            w.warm_region([id as i32 * -32, 32]);
            w.players.get_mut(&id).unwrap().body.position = [id as f32 * -512.0, 110.0, 512.0];
        }
        let before = w.terrain.columns().len();
        w.stream_chunks();
        assert_eq!(w.terrain.columns().len(), before + 2);
        w.tick += 1;
        w.stream_chunks();
        assert_eq!(w.terrain.columns().len(), before + 4);
        assert!(w.players.values().all(|p| !p.sent_columns.is_empty()));
    }
    #[test]
    fn deterministic_generation_crosses_negative_seams_and_respects_limit() {
        let mut a = Grid::unknown();
        let mut b = Grid::unknown();
        let columns = [[-2, -1], [-1, -1], [-1, 0], [4, 0]];
        for c in columns {
            terrain::ensure_column(&mut a, 314, c).unwrap();
        }
        for c in columns.into_iter().rev() {
            terrain::ensure_column(&mut b, 314, c).unwrap();
        }
        assert_eq!(a, b);
        assert_ne!(a.get([-1, 0, -1]), 255);
        assert_ne!(a.get([-16, 0, -1]), 255);
        let before = a.clone();
        terrain::ensure_column(&mut a, 9, [WORLD_LIMIT / 16, 0]).unwrap();
        assert_eq!(a, before);
    }
}
