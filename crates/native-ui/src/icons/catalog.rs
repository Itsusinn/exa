use super::{art::Art, equipment, goods, scenery, vehicle};
use egui::Mesh;
use scenery::{block, Pattern::*};
use std::sync::OnceLock;

struct Design {
    id: &'static str,
    draw: fn(&mut Art),
    mesh: OnceLock<Mesh>,
}

const fn icon(id: &'static str, draw: fn(&mut Art)) -> Design {
    Design {
        id,
        draw,
        mesh: OnceLock::new(),
    }
}

static ITEMS: [Design; 63] = [
    icon("exa:grass", |a| block(a, 0x996e4b, Turf(0x8ab95a))),
    icon("exa:dirt", |a| block(a, 0x996e4b, Plain)),
    icon("exa:stone", |a| block(a, 0x93999d, Plain)),
    icon("exa:moss_stone", |a| block(a, 0x858b83, Turf(0x809555))),
    icon("exa:wood", |a| block(a, 0x936338, Wood)),
    icon("exa:pine_wood", |a| block(a, 0x674532, Wood)),
    icon("exa:birch_wood", |a| block(a, 0xe0dac4, Birch)),
    icon("exa:leaves", |a| block(a, 0x629259, Leaf)),
    icon("exa:pine_leaves", |a| block(a, 0x387560, Needle)),
    icon("exa:birch_leaves", |a| block(a, 0x9bad52, Leaf)),
    icon("exa:plank", |a| block(a, 0xc49058, Plank)),
    icon("exa:chest", |a| block(a, 0xbe7a38, Chest)),
    icon("exa:sand", |a| block(a, 0xe3c58c, Plain)),
    icon("exa:sandstone", |a| block(a, 0xce965b, Brick)),
    icon("exa:gravel", |a| block(a, 0x928b83, Gravel)),
    icon("exa:clay", |a| block(a, 0xbc7861, Strata)),
    icon("exa:snow", |a| block(a, 0xe2eff6, Plain)),
    icon("exa:ice", |a| block(a, 0x84c8e2, Ice)),
    icon("exa:basalt", |a| block(a, 0x515763, Plain)),
    icon("exa:coal_ore", |a| block(a, 0x92989d, Ore(0x262830))),
    icon("exa:iron_ore", |a| block(a, 0x858c91, Ore(0xf3ae75))),
    icon("exa:copper_ore", |a| block(a, 0x798488, Ore(0x58ebbc))),
    icon("exa:road/step", |a| scenery::road(a, 4)),
    icon("exa:road/landing", |a| scenery::road(a, 8)),
    icon("exa:furniture/bed", scenery::bed),
    icon("exa:furniture/table", scenery::table),
    icon("exa:furniture/chair", scenery::chair),
    icon("exa:furniture/cabinet", scenery::cabinet),
    icon("exa:furniture/shelf", scenery::shelf),
    icon("exa:furniture/medical_cabinet", scenery::medical),
    icon("exa:furniture/toolbox", scenery::toolbox),
    icon("exa:bandage", goods::bandage),
    icon("exa:berries", goods::berries),
    icon("exa:drinking_water", goods::water),
    icon("exa:ration", goods::ration),
    icon("exa:supplies", |a| goods::pack(a, false)),
    icon("exa:field_supplies", |a| goods::pack(a, true)),
    icon("exa:crowbar", goods::crowbar),
    icon("exa:craft/stone_hammer", goods::hammer),
    icon("exa:craft/stone_knife", goods::knife),
    icon("exa:craft/cloth", goods::cloth),
    icon("exa:craft/scrap", goods::scrap),
    icon("exa:vehicle/frame", vehicle::frame),
    icon("exa:vehicle/seat", vehicle::seat),
    icon("exa:vehicle/cargo_box", vehicle::cargo_box),
    icon("exa:vehicle/axle", vehicle::axle),
    icon("exa:vehicle/engine", vehicle::engine),
    icon("exa:column", |a| equipment::column(a, false)),
    icon("exa:reflux_column", |a| equipment::column(a, true)),
    icon("exa:tank", equipment::tank),
    icon("exa:vessel", equipment::vessel),
    icon("exa:heat_exchanger", equipment::exchanger),
    icon("exa:condenser", |a| equipment::shell(a, false)),
    icon("exa:reboiler", |a| equipment::shell(a, true)),
    icon("exa:pipe", |a| equipment::pipe(a, 0, 5, 0x51666b)),
    icon("exa:tee", equipment::tee),
    icon("exa:pump", equipment::pump),
    icon("exa:valve", equipment::valve),
    icon("exa:pipe_rack", equipment::rack),
    icon("exa:utility/generator", equipment::generator),
    icon("exa:utility/cable", equipment::cable),
    icon("exa:utility/intake", equipment::intake),
    icon("exa:utility/purifier", equipment::purifier),
];

static UNKNOWN: Design = icon("", goods::unknown);

pub(super) fn mesh(id: &str) -> &'static Mesh {
    let design = ITEMS.iter().find(|d| d.id == id).unwrap_or(&UNKNOWN);
    design.mesh.get_or_init(|| {
        let mut art = Art::default();
        (design.draw)(&mut art);
        art.0
    })
}
