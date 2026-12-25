use super::*;
use crate::{
    actors::Actors,
    gpu::{probe, WorldView},
    ground::{
        fixture::{rows, World},
        Ground,
    },
};
use exa_native_client::{controller::Camera, input::View, weather::Sky};
use exa_protocol::{
    frontier::PublicScene,
    vehicle::{VehicleSnapshot, VehicleTarget},
    Actor3d, RemainsView,
};

const SIZE: [u32; 2] = [1024, 640];
const PLANE: usize = 1024 * 640 * 4;

fn shadow_pixels(empty: &[u8], image: &[u8]) -> usize {
    (0..PLANE)
        .step_by(4)
        .filter(|&o| {
            let z = PLANE + o;
            empty[z..z + 4] != [0; 4]
                && empty[z..z + 4] == image[z..z + 4]
                && empty[o].saturating_sub(image[o]) > 8
        })
        .count()
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10T_DIR"]
fn moving_casters() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10T_DIR", "shadows")?;
    let reader = probe::Reader::new(&r);
    let mut game = probe::roaming(&mut r, &out)?;
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.55,
        },
        fov_degrees: 72.,
    };
    probe::settle(&mut r, camera, std::io::stderr())?;
    r.set_shadows(Some(Shadow::High))?;
    r.set_sky(Sky {
        toward_light: [0.8, 0.6, 0.],
        ..Sky::default()
    });
    let mut world = World::new(1, 7);
    let mut actors = Actors::new(true, true);
    let mut ground = Ground::default();
    let mut shot = |name: &str, world: &World, expected: [usize; 5]| {
        // Freeze breathing for exact depth comparisons between frames.
        actors.update_view(
            &world.frame().render(),
            camera.eye,
            0.,
            name == "hand",
            None,
        );
        ground.update(&world.frame().render());
        r.update_items(&ground, true, 0.5)?;
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(Some(d), 0.)?;
            let (scene, items, _) = r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    size: SIZE,
                    seconds: 0.5,
                    equipment: false,
                    actors: &actors,
                },
            )?;
            let s = scene.shadows;
            eprintln!(
                "{name} {s:?} actors={} fleet={} hands={} {items:?}",
                scene.actor_calls, scene.fleet.calls, scene.hand_calls
            );
            ensure!(s.layers == 4 && s.figures == [expected[3]; 4] && s.items == [items.calls; 4]);
            ensure!(
                [
                    scene.actor_calls,
                    scene.fleet.calls,
                    scene.hand_calls,
                    items.calls
                ] == [expected[0], expected[1], expected[2], expected[4]]
            );
            Ok(())
        })
    };
    world.inline(&[]);
    let base = shot("floor", &world, [0; 5])?;
    let hand = shot("hand", &world, [0, 0, 2, 0, 0])?;
    ensure!(hand[PLANE..] != base[PLANE..] && shadow_pixels(&base, &hand) == 0);
    let check = |name: &str, image: &[u8], threshold: usize| -> Result<()> {
        let dim = shadow_pixels(&base, image);
        eprintln!("{name} darker pixels at unchanged depth: {dim}");
        ensure!(dim > threshold);
        Ok(())
    };

    world.peers.push(Actor3d {
        id: (1 << 31) + 1,
        kind: 1,
        position: [30., 7., 34.],
        yaw: 0.,
        hp: 30,
        max_hp: 30,
    });
    world.inline(&[]);
    let walker = shot("walker", &world, [10, 0, 0, 10, 0])?;
    ensure!(walker[PLANE..] != base[PLANE..]);
    check("walker", &walker, 100)?;
    // Project onto the same floor from well outside the camera frustum.
    world.peers[0].position = [46., 19., 34.];
    world.inline(&[]);
    let hidden = shot("hidden", &world, [0, 0, 0, 10, 0])?;
    ensure!(hidden[PLANE..] == base[PLANE..]);
    check("hidden", &hidden, 100)?;
    // A visible actor and its off-camera sibling share every mesh. Adding
    // shadow-only rows must not shift any visible range in the next joint.
    world.peers.push(Actor3d {
        id: (1 << 31) + 2,
        position: [31., 7., 33.],
        ..world.peers[0].clone()
    });
    world.inline(&[]);
    let both = shot("both", &world, [10, 0, 0, 10, 0])?;
    world.peers[0].position = [46., 350., 34.];
    world.inline(&[]);
    let single = shot("single", &world, [10, 0, 0, 10, 0])?;
    ensure!(single[PLANE..] == both[PLANE..] && single[PLANE..] != base[PLANE..]);
    ensure!(shadow_pixels(&single, &both) > 100);
    world.peers.pop();
    world.inline(&[]);
    ensure!(shot("outside", &world, [0; 5])? == base);

    world.peers.clear();
    world.scene = PublicScene::new(
        vec![VehicleSnapshot {
            target: VehicleTarget { id: 1, revision: 1 },
            anchor: [30., 7., 34.],
            yaw: 0.3,
            durability: [Some(100); 5],
            fuel_millijoules: 0,
            driver: None,
            speed_mm_s: 0,
        }],
        vec![],
    )
    .unwrap();
    world.inline(&[]);
    let cart = shot("cart", &world, [0, 6, 0, 6, 0])?;
    ensure!(cart[PLANE..] != base[PLANE..]);
    check("cart", &cart, 100)?;
    // Inline publications can only remove drops. Start a new source with one item.
    let mut world = World::new(2, 7);
    let mut drops = rows(1, false);
    drops[0].position = [30., 7., 34.];
    world.inline(&drops);
    check("item", &shot("item", &world, [0, 0, 0, 0, 1])?, 10)?;
    world.bags.push(RemainsView {
        id: (1 << 33) + 7,
        position: [30., 7., 34.],
        stacks: 1,
        reachable: false,
    });
    world.inline(&[]);
    check("bag", &shot("bag", &world, [0, 0, 0, 0, 1])?, 10)?;
    world.bags.clear();
    world.inline(&[]);
    ensure!(shot("retired", &world, [0; 5])? == base);
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M10U_DIR"]
fn wind_and_shade() -> Result<()> {
    let (mut r, out) = probe::open("EXA_M10U_DIR", "shadows")?;
    let reader = probe::Reader::new(&r);
    let mut game = probe::roaming(&mut r, &out)?;
    let camera = Camera {
        eye: [33., 13., 39.],
        view: View {
            yaw: -0.52,
            pitch: -0.55,
        },
        fov_degrees: 72.,
    };

    r.set_sky(Sky::default());
    r.update_items(&Ground::default(), true, 0.)?;
    let actors = Actors::new(true, true);
    let mut shot = |name: &str, v4: bool, vegetation: bool, cast: bool, seconds: f64| {
        r.set_material_options(crate::gpu::MaterialOptions {
            v4,
            vegetation,
            ..Default::default()
        });
        r.set_shadows(cast.then_some(Shadow::High))?;
        probe::settle(&mut r, camera, std::io::stderr())?;
        reader.capture(&out, name, SIZE, |enc, c, d| {
            r.set_water_surface(Some(d), 0.)?;
            let (scene, items, _) = r.encode_world(
                enc,
                c,
                d,
                WorldView {
                    camera,
                    size: SIZE,
                    seconds,
                    equipment: false,
                    actors: &actors,
                },
            )?;
            let batches = scene.shadows.foliage;
            eprintln!("{name} {:?} shadow batches={batches:?}", scene.vegetation);
            ensure!(items.calls == 0 && scene.vegetation.pending == 0);
            ensure!((scene.vegetation.calls > 0) == vegetation);
            ensure!(batches
                .into_iter()
                .all(|n| (n > 0) == (vegetation && cast) && n <= scene.vegetation.batches));
            Ok(())
        })
    };
    for (v4, mode) in [(false, "legacy"), (true, "current")] {
        let mut pair = |cast| -> Result<_> {
            let tag = if cast { "shade" } else { "sun" };
            let a = shot(&format!("{mode}-{tag}-a"), v4, true, cast, 0.)?;
            let b = shot(&format!("{mode}-{tag}-b"), v4, true, cast, 1.7)?;
            Ok((a, b))
        };
        let (a, b) = pair(false)?;
        let (c, d) = pair(true)?;
        ensure!(a[PLANE..] == c[PLANE..] && b[PLANE..] == d[PLANE..] && a[PLANE..] != b[PLANE..]);
        let bare = shot(&format!("{mode}-bare"), v4, false, true, 0.)?;
        // Exclude every pixel covered by a sprig at either instant. Also
        // exclude any color change observed without a shadow map.
        let mut moved = 0;
        for o in (0..PLANE).step_by(4) {
            let z = PLANE + o;
            if bare[z..z + 4] != [0; 4]
                && c[z..z + 4] == bare[z..z + 4]
                && d[z..z + 4] == bare[z..z + 4]
                && a[o..o + 4] == b[o..o + 4]
                && c[o].abs_diff(d[o]) > 8
            {
                moved += 1;
            }
        }
        eprintln!("{mode} moving shadows on static surfaces={moved}");
        ensure!(moved > 150);
        ensure!(shot(&format!("{mode}-restored"), v4, true, true, 0.)? == c);
    }
    let _ = game.disconnect();
    r.reset(&mut game);
    r.faults.check()
}
