//! Measure the four item cascades separately from the opaque item pass.
use super::*;
use crate::{
    gpu::ItemDraws,
    ground::{
        fixture::{rows, World},
        Ground,
    },
};
use exa_protocol::frontier::ground::MAX_ITEMS;

pub(super) struct Batch {
    world: World,
    ground: Ground,
    count: usize,
    cast: bool,
}

impl Batch {
    fn publish(count: usize) -> Result<Self> {
        let mut world = World::new(29, 1);
        let mut ground = Ground::default();
        let mut data = rows(count, true);
        for (i, item) in data.iter_mut().enumerate() {
            item.position = [
                scene::VISTA[0] - 12.5 + (i % 200) as f32 / 8.,
                scene::VISTA[1] - 1. + (i % 4) as f32,
                scene::VISTA[2] - 6. - (i / 200) as f32 / 16.,
            ];
        }
        world.stage(&data, &mut ground);
        world.paged(count);
        let work = ground.update(&world.frame().render());
        ensure!(work.built == count && ground.batches().count() == 4);
        Ok(Self {
            world,
            ground,
            count,
            cast: true,
        })
    }

    pub(super) fn sync(&mut self, r: &mut Renderer, cut: &Report, seconds: f64) -> Result<()> {
        ensure!(
            cut.level == Some(Coverage::Full)
                && cut.roots_covered == 81
                && cut.uploaded == cut.wanted
                && cut.outdated == 0
        );
        let work = self.ground.update(&self.world.frame().render());
        ensure!(work == Default::default());
        let stats = r.update_items(&self.ground, true, seconds)?;
        ensure!(
            stats.drops == self.count
                && stats.drop_batches == 4
                && stats.instance_bytes() == 0
                && stats.uploaded_meshes == 0
        );
        Ok(())
    }

    pub(super) fn verify(
        &self,
        items: &ItemDraws,
        layers: [usize; 4],
        complete: u64,
    ) -> Result<()> {
        ensure!(items.calls == 4 && items.drops == self.count && items.bags == 0);
        ensure!(layers == if self.cast { [4; 4] } else { [0; 4] });
        ensure!(
            complete < 500_000_000,
            "Slow item submission: {complete} ns"
        );
        Ok(())
    }
}

#[test]
fn packed_rows_require_all_item_draws_and_cascades() -> Result<()> {
    let mut batch = Batch::publish(1026)?;
    let items = ItemDraws {
        calls: 4,
        drops: 1026,
        bags: 0,
    };
    batch.verify(&items, [4; 4], 1)?;
    ensure!(batch.verify(&items, [4, 4, 3, 4], 1).is_err());
    ensure!(batch.verify(&ItemDraws::default(), [4; 4], 1).is_err());
    batch.cast = false;
    batch.verify(&items, [0; 4], 1)?;
    ensure!(batch.verify(&items, [4; 4], 1).is_err());
    Ok(())
}

#[test]
#[ignore = "Requires EXA_M11D_DIR, an isolated world and exclusive Vulkan with timestamps"]
fn packed_ground_items() -> Result<()> {
    sandbox_with("EXA_M11D_DIR", FEATURES, |t, start| {
        t.renderer.prepare_msaa()?;
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        t.teleport("guard", scene::VISTA, false)?;
        t.wait("full", 160, |_, r| {
            r.level == Some(Coverage::Full)
                && r.roots_covered == 81
                && r.uploaded == r.wanted
                && r.outdated == 0
        })?;
        let mut camera = t.game.camera().context("Missing camera")?;
        camera.view = View {
            yaw: 0.,
            pitch: -0.11,
        };
        ensure!(at(camera.eye, [64.5, 111.58, 32.5]));
        probe::settle(&mut t.renderer, camera, std::io::stderr())?;
        let mut meter = Meter::new(&t.renderer);
        meter.workload = Workload::Vista;
        meter.phase(t, start, "empty", camera, Preset::High)?;
        for count in [1026, MAX_ITEMS] {
            let batch = Batch::publish(count)?;
            let stats =
                t.renderer
                    .update_items(&batch.ground, true, t.start.elapsed().as_secs_f64())?;
            ensure!(stats.drops == count && stats.instance_bytes() == count * 20);
            eprintln!("Item publication: {stats:?}");
            meter.workload = Workload::Drops(Box::new(batch));
            let passes: &[_] = if count == MAX_ITEMS {
                &[
                    ("opaque", false),
                    ("cast", true),
                    ("repeat", true),
                    ("control", false),
                ]
            } else {
                &[("small", true)]
            };
            for &(phase, cast) in passes {
                let Workload::Drops(batch) = &mut meter.workload else {
                    unreachable!()
                };
                batch.cast = cast;
                t.renderer.omit_item_shadows = !cast;
                meter.phase(t, start, phase, camera, Preset::High)?;
            }
        }
        t.renderer.omit_item_shadows = false;
        let stats =
            t.renderer
                .update_items(&Ground::default(), true, t.start.elapsed().as_secs_f64())?;
        ensure!(stats.drops == 0 && stats.released_batches == 4);
        meter.workload = Workload::Vista;
        meter.phase(t, start, "cleared", camera, Preset::High)?;
        Ok(())
    })
}
