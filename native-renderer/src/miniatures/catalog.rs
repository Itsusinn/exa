//! Register modelled IDs only. Cache at most one CPU mesh per slot and never allocate for unknown strings.
use super::{
    devices, goods, scenery, tools, vehicle, Key, Material, Mesh, Model, Pose, MATTE, METAL,
};
use std::sync::OnceLock;

struct Design {
    id: &'static str,
    draw: fn(&mut Mesh),
    material: Material,
    pose: Pose,
    cached: OnceLock<Model>,
}

const fn design(id: &'static str, draw: fn(&mut Mesh), material: Material, pose: Pose) -> Design {
    Design {
        id,
        draw,
        material,
        pose,
        cached: OnceLock::new(),
    }
}

const fn device(id: &'static str, draw: fn(&mut Mesh)) -> Design {
    design(id, draw, METAL, Pose::Support)
}

const fn plain(id: &'static str, draw: fn(&mut Mesh)) -> Design {
    design(id, draw, MATTE, Pose::Support)
}

const fn tile(id: &'static str, draw: fn(&mut Mesh)) -> Design {
    design(id, draw, MATTE, Pose::Block)
}

use scenery::{block, Pattern::*};
use Pose::*;

static CATALOG: [Design; 63] = [
    tile("exa:grass", |m| block(m, 0x996e4b, Grass)),
    tile("exa:dirt", |m| block(m, 0x996e4b, Plain)),
    tile("exa:stone", |m| block(m, 0x93999d, Plain)),
    tile("exa:moss_stone", |m| block(m, 0x858b83, Moss)),
    tile("exa:wood", |m| block(m, 0x936338, Wood)),
    tile("exa:pine_wood", |m| block(m, 0x674532, Wood)),
    tile("exa:birch_wood", |m| block(m, 0xe0dac4, Birch)),
    tile("exa:leaves", |m| block(m, 0x629259, Coarse)),
    tile("exa:pine_leaves", |m| block(m, 0x387560, Coarse)),
    tile("exa:birch_leaves", |m| block(m, 0x9bad52, Coarse)),
    tile("exa:plank", |m| block(m, 0xc49058, Strata)),
    tile("exa:chest", |m| block(m, 0xbe7a38, Chest)),
    tile("exa:sand", |m| block(m, 0xe3c58c, Plain)),
    tile("exa:sandstone", |m| block(m, 0xce965b, Strata)),
    tile("exa:gravel", |m| block(m, 0x928b83, Coarse)),
    tile("exa:clay", |m| block(m, 0xbc7861, Strata)),
    tile("exa:snow", |m| block(m, 0xe2eff6, Plain)),
    tile("exa:ice", |m| block(m, 0x84c8e2, Ice)),
    tile("exa:basalt", |m| block(m, 0x515763, Plain)),
    tile("exa:coal_ore", |m| block(m, 0x92989d, Ore(0x262830))),
    tile("exa:iron_ore", |m| block(m, 0x858c91, Ore(0xf3ae75))),
    tile("exa:copper_ore", |m| block(m, 0x798488, Ore(0x58ebbc))),
    plain("exa:road/step", |m| scenery::road(m, 0.5)),
    plain("exa:road/landing", |m| scenery::road(m, 1.)),
    plain("exa:furniture/bed", |m| scenery::furniture(m, scenery::BED)),
    plain("exa:furniture/table", |m| {
        scenery::furniture(m, scenery::TABLE)
    }),
    plain("exa:furniture/chair", |m| {
        scenery::furniture(m, scenery::CHAIR)
    }),
    plain("exa:furniture/cabinet", |m| {
        scenery::furniture(m, scenery::CABINET)
    }),
    plain("exa:furniture/shelf", |m| {
        scenery::furniture(m, scenery::SHELF)
    }),
    plain("exa:furniture/medical_cabinet", |m| {
        scenery::furniture(m, scenery::MEDICAL)
    }),
    plain("exa:furniture/toolbox", |m| {
        scenery::furniture(m, scenery::TOOLBOX)
    }),
    plain("exa:bandage", goods::bandage),
    design("exa:berries", goods::berries, MATTE, Supply),
    design("exa:drinking_water", goods::water, MATTE, Supply),
    design("exa:ration", goods::ration, MATTE, Supply),
    design("exa:supplies", |m| goods::pack(m, false), MATTE, Supply),
    design(
        "exa:field_supplies",
        |m| goods::pack(m, true),
        MATTE,
        Supply,
    ),
    design("exa:crowbar", tools::crowbar, METAL, Crowbar),
    design("exa:craft/stone_hammer", tools::hammer, MATTE, Hammer),
    design("exa:craft/stone_knife", tools::knife, MATTE, Knife),
    plain("exa:craft/cloth", goods::cloth),
    design("exa:craft/scrap", goods::scrap, METAL, Support),
    plain("exa:vehicle/frame", vehicle::frame),
    plain("exa:vehicle/seat", vehicle::seat),
    plain("exa:vehicle/cargo_box", vehicle::cargo_box),
    design("exa:vehicle/axle", vehicle::axle, METAL, Support),
    design("exa:vehicle/engine", vehicle::engine, METAL, Support),
    device("exa:column", |m| devices::column(m, false)),
    device("exa:reflux_column", |m| devices::column(m, true)),
    device("exa:tank", devices::tank),
    device("exa:vessel", devices::vessel),
    device("exa:heat_exchanger", devices::exchanger),
    device("exa:condenser", |m| devices::shell(m, false)),
    device("exa:reboiler", |m| devices::shell(m, true)),
    device("exa:pipe", devices::pipe),
    device("exa:tee", devices::tee),
    device("exa:pump", devices::pump),
    device("exa:valve", devices::valve),
    device("exa:pipe_rack", devices::rack),
    device("exa:utility/generator", devices::generator),
    device("exa:utility/cable", devices::cable),
    device("exa:utility/intake", devices::intake),
    device("exa:utility/purifier", devices::purifier),
];

pub(super) fn find(id: &str) -> Option<&'static Model> {
    let d = CATALOG.iter().find(|d| d.id == id)?;
    Some(d.cached.get_or_init(|| {
        let mut m = Mesh::default();
        (d.draw)(&mut m);
        Model::build(Key::Item(d.id), m, d.material, d.pose)
    }))
}
