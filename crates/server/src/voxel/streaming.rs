use super::*;
use selection::StreamStep;

mod selection;

impl VoxelWorld {
    /// Grid::chunk expands the resident PalettedSection in v37 cell order.
    pub(super) fn chunk_message(&self, origin: [i32; 3]) -> ServerMessage {
        ServerMessage::Chunk3d {
            origin,
            blocks: self.terrain.chunk(origin),
        }
    }

    pub(crate) fn pace_terrain(&mut self, id: u32) -> terrain_budget::TerrainBudget {
        self.players
            .get_mut(&id)
            .unwrap()
            .connection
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
            p.view.near_waiting = false;
            let column = match selection::select(
                p.character.body.position,
                &p.view.sent_columns,
                p.connection.near_budget(),
            ) {
                StreamStep::Idle => continue,
                StreamStep::Unload(columns) => {
                    for column in columns {
                        if !delivery::try_stream(
                            &p.connection.tx,
                            ServerMessage::UnloadColumn { column },
                        ) {
                            break;
                        }
                        p.view.sent_columns.remove(&column);
                    }
                    continue;
                }
                StreamStep::Load(column) => column,
            };
            if p.connection
                .terrain_budget
                .as_ref()
                .is_some_and(|b| b.available() < terrain_budget::COLUMN)
            {
                p.view.near_waiting = true;
                continue;
            }
            // Reserve the entire batch before generating a column or committing
            // its subscription. There is no partial-column send on saturation.
            let tx = p.connection.tx.clone();
            let Ok(batch) = delivery::Batch::reserve(&tx, SECTIONS_PER_COLUMN) else {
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
            let chunks = (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize).map(|y| {
                let origin = [column[0] * CHUNK_EDGE, y, column[1] * CHUNK_EDGE];
                self.chunk_message(origin)
            });
            if batch.send(chunks).is_err() {
                continue;
            }
            let p = self.players.get_mut(&id).unwrap();
            if let Some(budget) = &p.connection.terrain_budget {
                budget.spend(terrain_budget::COLUMN);
            }
            p.view.sent_columns.insert(column);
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
                    assert!(cache.apply_owned_chunk(origin, blocks));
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
        assert!(cache.nearby_known(w.players[&1].character.body.position));
        w.stream_chunks();
        assert_eq!(drain(&mut rx, &mut cache), 0);
        let edited = [28, 6, 32];
        w.terrain.set(edited, PLANK);
        let original = w.players[&1].character.body;
        w.warm_region([-9, 13]);
        w.warm_region([-9, 10]);
        w.players.get_mut(&1).unwrap().character.body.position = [-128.5, 10.0, 160.5];
        for _ in 0..57 {
            w.stream_chunks();
            assert!(drain(&mut rx, &mut cache) <= 8);
        }
        assert_eq!(cache.columns().len(), 49);
        assert!(cache.nearby_known(w.players[&1].character.body.position));
        assert_eq!(cache.get(edited), 255);
        assert_eq!(w.terrain.get(edited), PLANK);
        w.players.get_mut(&1).unwrap().character.body = original;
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
        w.players.get_mut(&1).unwrap().character.body.position = [-100.5, 10.0, -100.5];
        let before = w.terrain.blocks.len();
        w.stream_chunks();
        assert!(w.players[&1].view.sent_columns.is_empty());
        assert_eq!(w.terrain.blocks.len(), before);
        rx.try_recv().unwrap();
        w.warm_region([-7, -7]);
        w.stream_chunks();
        assert_eq!(w.players[&1].view.sent_columns.len(), 1);
        assert_eq!(w.terrain.blocks.len(), before + SECTIONS_PER_COLUMN);
    }

    #[test]
    fn teleport_during_partial_unload_replans_from_the_actual_queue() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, mut rx) = mpsc::channel(SECTIONS_PER_COLUMN + 2);
        w.register_player(1, tx.clone()).unwrap();
        w.players.get_mut(&1).unwrap().character.body.position = [16., 7., 16.];
        let mut cache = Grid::unknown();
        for _ in 0..4 {
            w.stream_chunks();
            assert_eq!(drain(&mut rx, &mut cache), SECTIONS_PER_COLUMN);
        }
        let credit = w.pace_terrain(1);
        credit.spend(terrain_budget::COLUMN);
        // Only two unloads fit, even though the destination needs all four gone.
        for _ in 0..SECTIONS_PER_COLUMN - 2 {
            tx.try_send(ServerMessage::Pong { seq: 1 }).unwrap();
        }
        w.players.get_mut(&1).unwrap().character.body.position = [-256., 7., -256.];
        w.stream_chunks();
        assert_eq!(
            w.players[&1].view.sent_columns,
            BTreeSet::from([[1, 1], [1, 2]])
        );
        assert!(!w.players[&1].view.near_waiting);
        w.players.get_mut(&1).unwrap().character.body.position = [0., 7., 16.];
        w.stream_chunks();
        assert!(!w.players[&1].view.near_waiting);
        for _ in 0..SECTIONS_PER_COLUMN - 2 {
            assert!(matches!(rx.try_recv(), Ok(ServerMessage::Pong { .. })));
        }
        assert_eq!(drain(&mut rx, &mut cache), 2);
        assert_eq!(cache.columns(), w.players[&1].view.sent_columns);

        // Queue space is now sufficient. Only payload credit can hold up the load.
        credit.grant(terrain_budget::COLUMN - 1);
        w.stream_chunks();
        assert!(w.players[&1].view.near_waiting);
        assert!(rx.is_empty());
        credit.grant(1);
        w.stream_chunks();
        assert!(!w.players[&1].view.near_waiting);
        assert_eq!(credit.available(), 0);
        assert_eq!(drain(&mut rx, &mut cache), SECTIONS_PER_COLUMN);
        assert!(cache.has_column([0, 1]));
        assert_eq!(cache.columns(), w.players[&1].view.sent_columns);

        rx.close();
        w.players.get_mut(&1).unwrap().character.body.position = [256., 7., 256.];
        w.stream_chunks();
        assert_eq!(cache.columns(), w.players[&1].view.sent_columns);
    }

    #[test]
    fn invalid_viewers_and_closed_queues_never_start_exploration() {
        let mut w = VoxelWorld::fixture(1);
        let (tx, mut rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        let credit = w.pace_terrain(1);
        let before = w.terrain.columns();
        let edge = WORLD_LIMIT as f32;
        for position in [
            [edge, 0., 0.],
            [0., 0., -edge - 1.],
            [f32::MAX, 0., 0.],
            [0., f32::NAN, 0.],
            [0., 0., f32::INFINITY],
        ] {
            w.players.get_mut(&1).unwrap().character.body.position = position;
            w.stream_chunks();
            assert!(rx.is_empty());
            assert_eq!(
                w.public_scene(1, &[]).unwrap_err().to_string(),
                "invalid scene viewer position"
            );
        }
        rx.close();
        w.warm_region([-7, -7]);
        w.players.get_mut(&1).unwrap().character.body.position = [-100.5, 10., -100.5];
        w.stream_chunks();
        assert_eq!(w.terrain.columns(), before);
        assert!(w.players[&1].view.sent_columns.is_empty());
        assert_eq!(credit.available(), terrain_budget::COLUMN);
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
        let sent = world.players[&1].view.sent_columns.len();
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
        assert_eq!(world.players[&1].view.sent_columns.len(), sent + 1);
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
            w.players.get_mut(&id).unwrap().character.body.position =
                [id as f32 * -512.0, 110.0, 512.0];
        }
        let before = w.terrain.columns().len();
        w.stream_chunks();
        assert_eq!(w.terrain.columns().len(), before + 2);
        w.tick += 1;
        w.stream_chunks();
        assert_eq!(w.terrain.columns().len(), before + 4);
        assert!(w.players.values().all(|p| !p.view.sent_columns.is_empty()));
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
