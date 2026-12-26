use super::*;

const SEED: u64 = 12345;
const WAREHOUSE: [i32; 2] = [-16, -5];

fn exploration(world: &VoxelWorld) -> GeneratedColumn {
    let patch = world.towns.roads.patch(WAREHOUSE).unwrap();
    GeneratedColumn::paint(SEED, WAREHOUSE, &world.towns, Request::Explore(patch)).unwrap()
}

#[test]
fn only_exploration_rolls_stock_and_only_publication_pins_the_town() {
    let mut world = VoxelWorld::new(SEED).unwrap();
    let before = rmp_serde::to_vec(&world.towns.snapshot().archive(SEED)).unwrap();
    let preview = GeneratedColumn::paint(SEED, WAREHOUSE, &world.towns, Request::Preview).unwrap();
    let column = exploration(&world);
    assert!(preview.containers.is_empty());
    assert!(preview.blocks == column.blocks);
    let chest = column.containers.first().unwrap().clone();
    assert!(!world.containers.contains_key(&chest.position));
    assert!(before == rmp_serde::to_vec(&world.towns.snapshot().archive(SEED)).unwrap());
    assert!(!world.terrain.has_column(WAREHOUSE));
    world.publish_column(column).unwrap();
    assert!(world.terrain.has_column(WAREHOUSE));
    assert_eq!(world.containers[&chest.position], chest);
    let after = rmp_serde::to_vec(&world.towns.snapshot().archive(SEED)).unwrap();
    assert!(before != after);
}

#[test]
fn a_late_failure_leaves_exploration_and_inventory_unchanged() {
    let mut world = VoxelWorld::new(SEED).unwrap();
    let terrain = world.terrain.clone();
    let stock = world.containers.clone();
    let actors = world.npcs.len();
    let towns = rmp_serde::to_vec(&world.towns.snapshot().archive(SEED)).unwrap();
    let reject = |world: &mut VoxelWorld, column, reason| {
        assert_eq!(
            world.publish_column(column).unwrap_err().to_string(),
            reason
        );
        assert!(world.terrain == terrain);
        assert_eq!(world.containers, stock);
        assert_eq!(world.npcs.len(), actors);
        assert!(rmp_serde::to_vec(&world.towns.snapshot().archive(SEED)).unwrap() == towns);
    };
    let mut short = exploration(&world);
    short.blocks.pop();
    reject(&mut world, short, "incomplete column");
    let mut invalid = exploration(&world);
    *invalid.blocks.last_mut().unwrap() = 255;
    reject(&mut world, invalid, "invalid or partially explored column");
    let mut duplicate = exploration(&world);
    duplicate.containers.push(duplicate.containers[0].clone());
    reject(&mut world, duplicate, "conflicting structure container");

    let imported = exploration(&world);
    let tool = imported
        .containers
        .iter()
        .flat_map(|chest| &chest.items)
        .find(|i| i.instance.is_some())
        .unwrap();
    let uuid = tool.instance.unwrap().uuid;
    world
        .restored_instances
        .check(&tool.item_id, tool.quantity, tool.instance)
        .unwrap();
    reject(
        &mut world,
        imported,
        "structure tool already exists in archive",
    );
    assert!(world.restored_instances.contains(&uuid));
}
