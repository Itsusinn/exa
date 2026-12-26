use crate::voxel::*;

pub(in crate::voxel) fn solo_survivor(
    capacity: usize,
) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
    let mut w = VoxelWorld::fixture(1);
    w.mode = GameMode::Survival;
    w.npcs.clear();
    let rx = connect_first_profile(&mut w, 1, "Alice", capacity);
    (w, rx)
}

pub(in crate::voxel) fn connect_first_profile(
    w: &mut VoxelWorld,
    id: u32,
    name: &str,
    capacity: usize,
) -> mpsc::Receiver<ServerMessage> {
    let (tx, rx) = mpsc::channel(capacity);
    w.register_profile(id, [1; 16], name.into(), tx).unwrap();
    rx
}

pub(in crate::voxel) fn spawn_enemy(w: &mut VoxelWorld) {
    w.npcs
        .spawn((Npc::zombie(1 << 31, [4; 16], [28.5, 7., 31.2]),));
}

pub(in crate::voxel) fn advance(w: &mut VoxelWorld, ticks: u16) {
    for _ in 0..ticks {
        w.tick();
    }
}

pub(in crate::voxel) fn request(
    request_id: u64,
    revision: u64,
    action: NeedsAction,
) -> NeedsRequest {
    NeedsRequest {
        player_id: 1,
        generation: 1,
        request_id,
        revision,
        action,
    }
}

pub(in crate::voxel) fn gather_at(target: [i32; 3], expected: u8, yaw: f32) -> NeedsAction {
    NeedsAction::Gather {
        target,
        expected,
        yaw,
        pitch: 0.,
    }
}

#[track_caller]
pub(in crate::voxel) fn assert_rejected_save(path: &Path, original: &[u8], save: &Save) {
    let mut broken = original[..8].to_vec();
    broken.extend(rmp_serde::to_vec(save).unwrap());
    std::fs::write(path, &broken).unwrap();
    assert!(VoxelWorld::open_or_create(path, GameMode::Sandbox).is_err());
    assert_eq!(std::fs::read(path).unwrap(), broken);
}
