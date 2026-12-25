use super::*;
use crate::voxel::survivors::{
    roster::{Action, External},
    FirstExploration,
};
use exa_model::{
    community::Faction,
    relief::{Character, COOLDOWN_TICKS, DELIVERY_TICKS, OFFER_TICKS, SUPPLY_TICKS},
};
use exa_protocol::{
    community::{
        NoticeState::{Claimed, Posted, Waiting},
        Panel, PanelKey,
    },
    CharacterLife, ContainerSnapshot, FurnitureFacing, FurnitureKind, GameMode, AIR, BASALT,
    CHUNK_EDGE, PLANK, WORLD_HEIGHT,
};
use exa_simulation::grid::Grid;
use std::collections::BTreeMap;

mod lifecycle;
mod rejection;
mod scene;

const SEED: u64 = 12345;
const CREATED: u64 = 37;
const A: [u8; 16] = [7; 16];
const B: [u8; 16] = [8; 16];
const FREE: External<'static> = External {
    other_entities: 0,
    taken: &|_, _| false,
    occupied: &|_| false,
};
type Lives = BTreeMap<[u8; 16], CharacterLife>;

fn clock(tick: u64) -> WorldClock {
    serde_json::from_value(tick.into()).unwrap()
}

fn lives() -> Lives {
    BTreeMap::from([A, B].map(|uuid| (uuid, CharacterLife::default())))
}

fn who(uuid: [u8; 16]) -> Character {
    Character::new(uuid, 1).unwrap()
}

// C1b rooms, created off the calendar origin so supply must use created_at.
fn setup(lives: &Lives) -> (Roster, Grid, [u32; 2]) {
    let mut r = Roster::from_current_lives(SEED, clock(CREATED), lives).unwrap();
    let mut terrain = Grid::unknown();
    let ids = [
        ([-2, -2], FurnitureKind::MedicalCabinet, Faction::ValleyAid),
        ([-1, -2], FurnitureKind::Toolbox, Faction::RoadCrew),
    ]
    .map(|(column, kind, faction)| {
        let [x, z] = column.map(|v| v * CHUNK_EDGE);
        let mut staged = Grid::unknown();
        for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
            assert!(staged.apply_chunk([x, y, z], &[AIR; 4096]));
        }
        for i in x..x + CHUNK_EDGE {
            for j in z..z + CHUNK_EDGE {
                staged.set([i, 31, j], PLANK);
                staged.set([i, 36, j], BASALT);
            }
        }
        let position = [x + 8, 32, z + 8];
        staged.set(position, kind.block(FurnitureFacing::PosZ));
        let plan = FirstExploration {
            mode: GameMode::Survival,
            seed: SEED,
            column,
            known: &terrain,
            staged: &staged,
            generated: &[ContainerSnapshot {
                position,
                revision: 0,
                items: vec![],
            }],
            spawn: Some([80., 32., 80.]),
            zombie: None,
        };
        let target = plan.candidates()[0].identity();
        assert_eq!(target.faction, faction);
        r.create(&plan, target, clock(CREATED), FREE).unwrap();
        terrain.blocks.extend(staged.blocks);
        target.network_id
    });
    (r, terrain, ids)
}

fn public(r: &Roster, id: u32, tick: u64) -> PublicResident {
    let f = r.patrol(id).unwrap().facts();
    PublicResident {
        id,
        faction: f.identity.faction as u8,
        position: f.position,
        yaw: f.yaw,
        greeting: r.greeting(id, tick),
    }
}

fn act(r: &mut Roster, id: u32, actor: Character, action: Action) {
    let time = clock(r.now);
    let panel = r.panel(time, id, actor).unwrap();
    let prepared = r.prepare(time, actor, panel, action).unwrap();
    r.commit(time, actor, prepared).unwrap();
}

// Full comparisons belong only to tests. Include all secondary indices and
// the transient fields omitted from the resident snapshot.
fn read(r: &Roster, id: u32, lives: &Lives) -> Result<Notice, Error> {
    let time = clock(r.now);
    let tick = r.now + 41;
    let row = public(r, id, tick);
    let snapshot = r.snapshot(time, lives).unwrap();
    let (ids, uuids) = (r.ids.clone(), r.uuids.clone());
    let (claims, deadlines) = (r.claims.clone(), r.deadlines.clone());
    let entry = r.read(id).unwrap();
    let result = r.notice(time, &row, tick);
    assert_eq!(r.notice(time, &row, tick), result);
    assert_eq!(r.snapshot(time, lives).unwrap(), snapshot);
    assert_eq!(r.ids, ids);
    assert_eq!(r.uuids, uuids);
    assert_eq!(r.claims, claims);
    assert_eq!(r.deadlines, deadlines);
    let after = r.read(id).unwrap();
    assert_eq!(
        (after.last_step, after.greeting),
        (entry.last_step, entry.greeting)
    );
    result
}

// Only after the pure read, exercise the normal mutable view as an oracle.
fn compare_panel(r: &mut Roster, notice: Notice, viewer: Character, mine: bool) {
    let time = clock(r.now);
    let row = public(r, notice.id, r.now + 41);
    let page = r
        .tracking_page(time, viewer.uuid(), viewer, None, None)
        .unwrap();
    let tracking = page.rows.iter().find(|t| t.id == row.id);
    assert_eq!(tracking.is_some(), mine);
    let view = r.panel(time, row.id, viewer).unwrap();
    let key = PanelKey {
        id: row.id,
        token: 7,
        revision: view.revision,
    };
    let panel = Panel::from_ledger(key, view.ledger, view.actor).unwrap();
    notice
        .validate_for(&row, r.now, Some(&panel), tracking)
        .unwrap();
    assert_eq!(r.notice(time, &row, r.now + 41), Ok(notice));
}
