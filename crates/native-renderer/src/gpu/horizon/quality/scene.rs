//! Static equipment and moving actor fixtures never enter the live session.
use super::*;
use crate::{
    components::Library,
    facility::Facility,
    gpu::{equipment::gallery, Draws, EquipmentDraws},
    ground::fixture::World,
};
use exa_protocol::Actor3d;

pub(super) const VISTA: [f32; 3] = [64.5, 110., 32.5];

pub(super) enum Workload {
    Forest,
    Vista,
    Industry,
    Drops(Box<drops::Batch>),
    Characters(Box<World>, Instant),
}

impl Workload {
    pub(super) fn site(&self) -> [f32; 3] {
        match self {
            Self::Forest => diffuse::SITE,
            _ => VISTA,
        }
    }

    pub(super) fn machines(&self) -> bool {
        matches!(self, Self::Industry)
    }

    fn crowd() -> Self {
        let mut world = Box::new(World::new(28, 1));
        world.inline(&[]);
        // The stress gallery has sixteen visible players in addition to the
        // viewer, beyond the network cap. Only mutate this private render model.
        for i in 0..32 {
            let row = (i / 8) as f32;
            world.model.actors.push(Actor3d {
                id: 100 + i + ((i % 2) << 31),
                kind: (i % 2) as u8,
                position: [0., VISTA[1] + row * 0.75, VISTA[2] - 6. - 2. * row],
                yaw: std::f32::consts::PI,
                hp: 10,
                max_hp: if i % 2 == 0 { 100 } else { 30 },
            });
        }
        world.model.actors.sort_unstable_by_key(|a| a.id);
        Self::Characters(world, Instant::now())
    }

    pub(super) fn animate(&mut self, actors: &mut Actors, eye: [f32; 3], now: Instant, delta: f32) {
        if let Self::Characters(world, begin) = self {
            let shift = 0.35 * (now.duration_since(*begin).as_secs_f32() / 0.35).sin();
            for a in &mut world.model.actors[1..] {
                let column = (a.id - 100) % 8;
                a.position[0] = VISTA[0] + column as f32 * 1.45 - 5.075 + shift;
            }
            actors.update(&world.frame().render(), eye, delta);
        }
    }

    pub(super) fn verify(&self, draw: &Draws, equipment: &EquipmentDraws) -> Result<()> {
        let v = draw.vegetation;
        ensure!(v.pending == 0 && v.uploads == 0 && !v.capped);
        if matches!(self, Self::Forest) {
            ensure!(v.instances == 6786 && v.calls > 0);
        }
        let s = &draw.shadows;
        let figures = matches!(self, Self::Characters(..));
        let n = if figures { 16 } else { 0 };
        ensure!(draw.actors.players == n && draw.actors.zombies == n && draw.actors.residents == 0);
        ensure!((draw.actor_calls > 0) == figures && s.figures.iter().any(|&v| v > 0) == figures);
        ensure!(equipment.preview_calls == 0 && equipment.preview_parts == 0);
        ensure!((equipment.solid_calls > 0) == self.machines());
        ensure!(s.machines.iter().any(|&v| v > 0) == self.machines());
        if self.machines() {
            ensure!(equipment.solid_parts >= 24);
        } else {
            ensure!(equipment.solid_parts == 0);
        }
        Ok(())
    }
}

#[test]
fn independent_visual_fixtures() -> Result<()> {
    let shop = gallery()?;
    ensure!(shop.devices().len() == 24);
    let mut scene = Workload::crowd();
    let mut actors = Actors::new(true, true);
    let now = Instant::now();
    scene.animate(&mut actors, VISTA, now, 0.);
    let Workload::Characters(world, _) = &scene else {
        unreachable!()
    };
    let x = world.model.actors[1].position[0];
    scene.animate(&mut actors, VISTA, now + Duration::from_millis(350), 0.016);
    let Workload::Characters(world, _) = &scene else {
        unreachable!()
    };
    ensure!(world.model.actors[1].position[0] - x > 0.29);
    ensure!(actors.counts().players == 16 && actors.counts().zombies == 16);
    Ok(())
}

#[test]
#[ignore = "Requires EXA_M11C_DIR, a fresh isolated world and exclusive Vulkan with timestamps"]
fn scene_performance() -> Result<()> {
    sandbox_with("EXA_M11C_DIR", FEATURES, |t, start| {
        t.renderer.prepare_msaa()?;
        t.renderer
            .install_equipment(std::sync::Arc::new(Library::load()?))?;
        t.login()?;
        t.command("/fly on")?;
        t.wait("flight", 10, |g, _| g.frame().world.flying)?;
        t.teleport("guard", VISTA, false)?;
        let mut camera = t.game.camera().context("Missing vista camera")?;
        camera.view = View {
            yaw: 0.,
            pitch: -0.2,
        };
        ensure!(at(camera.eye, [64.5, 111.58, 32.5]));
        probe::settle(&mut t.renderer, camera, std::io::stderr())?;
        let mut meter = Meter::new(&t.renderer);
        meter.workload = Workload::Vista;
        meter.phase(t, start, "vista", camera, Preset::High)?;

        camera.view.pitch = -0.04;
        let shop = gallery()?;
        let upload = t.renderer.update_equipment(&shop, true)?;
        ensure!(upload.devices == 24 && upload.models_built == 6 && upload.devices_changed == 24);
        eprintln!("Gallery upload: {upload:?}");
        meter.workload = Workload::Industry;
        meter.phase(t, start, "industry", camera, Preset::High)?;
        let clear = t.renderer.update_equipment(&Facility::default(), true)?;
        ensure!(clear.devices == 0);

        meter.workload = Workload::crowd();
        meter.phase(t, start, "characters", camera, Preset::High)?;
        meter.actors.clear();
        meter.workload = Workload::Forest;
        t.teleport("forest_guard", diffuse::SITE, false)?;
        let mut camera = t.game.camera().context("Missing forest camera")?;
        camera.view = View {
            yaw: 0.,
            pitch: -0.24,
        };
        ensure!(at(camera.eye, [-191.5, 38.58, 11.5]));
        probe::settle(&mut t.renderer, camera, std::io::stderr())?;
        meter.phase(t, start, "forest", camera, Preset::High)?;
        Ok(())
    })
}
