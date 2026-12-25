use super::*;
use exa_client::{distant::Mesher, presentation};
use std::{collections::BTreeMap, path::Path};

pub fn verify(dir: &Path) -> Result<()> {
    let start = Instant::now();
    let dataset = Dataset::load(dir)?;
    println!(
        "id={} load_ms={}",
        dataset.replay().recording().snapshot.id,
        start.elapsed().as_millis()
    );
    let mut scene = dataset.cursor();
    let mut mesher = Mesher::default();
    let mut built = BTreeMap::new();
    let mut session = 0;
    for s in &dataset.index().samples {
        let start = Instant::now();
        scene.advance(s.key.tick)?;
        let decode = start.elapsed();
        if session != s.state.session {
            mesher.reset();
            built.clear();
            session = s.state.session;
        }
        if s.require.is_none() {
            continue;
        }
        let m = scene.model();
        let [x, y, z] = s.state.feet.map(|f| f.floor() as i32);
        let roof = (y..128).find(|&yy| m.terrain.solid([x, yy, z]));
        let ground = (0..y).rev().find(|&yy| m.terrain.solid([x, yy, z]));
        let mut blocks = [0usize; 256];
        for b in m.terrain.blocks.values().flat_map(|section| section.iter()) {
            blocks[*b as usize] += 1;
        }
        match s.name.as_str() {
            "forest" => ensure!(blocks[LEAVES as usize] > 0),
            "mountain" => ensure!(blocks[SNOW as usize] > 0 && ground.is_some_and(|h| h >= 65)),
            "cave" => ensure!(roof.is_some_and(|h| h > y + 1) && m.terrain.get([x, y, z]) == AIR),
            "castle" => ensure!(ground == Some(33) && blocks[PLANK as usize] > 0),
            "gallery" => ensure!(roof.is_none()),
            "reconnected" => {
                ensure!([15, 16]
                    .iter()
                    .all(|&x| m.terrain.get([x, 108, 8]) == AIR
                        && m.terrain.get([x, 107, 8]) == STONE))
            }
            _ => {}
        }
        let start = Instant::now();
        let near: usize = m
            .terrain
            .blocks
            .keys()
            .map(|&o| presentation::terrain_chunk(m, o).vertices.len())
            .sum();
        let near_time = start.elapsed();
        ensure!(near > 0);
        let start = Instant::now();
        let mut lod = BTreeMap::new();
        let mut vertices = 0;
        while !scene.model().distant.dirty.is_empty() || mesher.in_flight() || mesher.ready() {
            if let Some(result) = scene.take_distant(&mut mesher) {
                built.insert(
                    result.key.tile,
                    (result.key.revision, result.key.mesh_revision),
                );
                *lod.entry((result.key.tile.stride, result.effective_stride))
                    .or_insert(0usize) += 1;
                vertices += result.mesh.vertex_count();
            } else {
                ensure!(start.elapsed() < Duration::from_secs(120), "mesh timeout");
                if let Some(error) = mesher.error() {
                    anyhow::bail!("{error}");
                }
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        let d = &scene.model().distant;
        for k in &d.desired {
            if let Some(tile) = d.tiles.get(k) {
                ensure!(
                    built.get(k) == Some(&(tile.revision, tile.mesh_revision)),
                    "missing CPU mesh at {k:?}"
                );
            }
        }
        if let Some(Change::Edit { voxel, .. }) = s.edit {
            let key = DistantTileKey {
                origin: [voxel[0].div_euclid(16) * 16, voxel[2].div_euclid(16) * 16],
                stride: 1,
            };
            println!(
                "edit={:?} tile={key:?} revisions={:?}",
                s.edit,
                built.get(&key)
            );
        }
        println!(
            concat!(
                "tick={} {} elapsed={}ms authority={} {:?} ground={:?} roof={:?} ",
                "snow={} leaves={} plank={} decode={:?} near_vertices={} near_time={:?} ",
                "new_far_vertices={} far_time={:?} new_lods={:?}"
            ),
            s.key.tick,
            s.name,
            s.elapsed_ms,
            s.authority_tick,
            s.state,
            ground,
            roof,
            blocks[SNOW as usize],
            blocks[LEAVES as usize],
            blocks[PLANK as usize],
            decode,
            near,
            near_time,
            vertices,
            start.elapsed(),
            lod
        );
    }
    println!(
        "CPU verified {} samples, GPU untested",
        dataset.index().samples.len()
    );
    Ok(())
}
