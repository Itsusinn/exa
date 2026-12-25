//! Only the initial save is edited. After startup, clients and the checkpoint
//! writer own every change, including all fuel, power and product transactions.
use super::*;
use exa_server::{
    industry_data::{self, ExchangeLedger, IndustryArchive},
    player_data::{self, PlayerData},
};
use std::{fs, path::PathBuf};
use uuid::Uuid;

pub(super) struct Fixture {
    pub root: PathBuf,
    pub bob: [u8; 16],
}

pub(super) fn stack(id: &str, quantity: u32) -> Option<InventoryEntry> {
    Some(InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    })
}

pub(super) fn bag(wood: u32) -> PlayerInventory {
    let mut bag = PlayerInventory::default();
    bag.slots[0] = stack("exa:wood", wood);
    bag.slots[11] = stack("exa:coal_ore", 2);
    bag
}

impl Fixture {
    pub fn new() -> Self {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/r6-d2-validation/quic")
            .join(Uuid::new_v4().to_string());
        fs::create_dir_all(&root).unwrap();
        let alice = Uuid::new_v4();
        let fixture = Self {
            root,
            bob: Uuid::new_v4().into_bytes(),
        };
        fs::write(fixture.root.join("alice.uuid"), alice.to_string()).unwrap();
        let path = fixture.root.join("world.bin");
        let mut world = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(64);
        world
            .register_profile(1, alice.into_bytes(), "Alice".into(), tx.clone())
            .unwrap();
        world
            .register_profile(2, fixture.bob, "Bob".into(), tx)
            .unwrap();
        // Elevated platform outside NPC reach. The two approaches see both
        // controls across the front of the row, and the tank above them.
        for x in 28..=34 {
            for z in 29..=34 {
                world.terrain.set([x, 109, z], STONE);
            }
        }
        world.save(&path).unwrap();
        let file = fixture.archive("players");
        let mut players = player_data::read(&file).unwrap();
        assert_eq!(players.players.len(), 2);
        for p in &mut players.players {
            let (x, wood) = if p.uuid == fixture.bob {
                (29.5, 3)
            } else {
                (31.5, 2)
            };
            *p = PlayerData::capture(
                p.uuid,
                p.name.clone(),
                Body {
                    position: [x, 110., 33.5],
                    grounded: true,
                    ..Default::default()
                },
                100,
                p.rotation,
                &bag(wood),
            )
            .unwrap();
        }
        let prepared = file.with_extension("fixture");
        player_data::write_new(&prepared, &players).unwrap();
        fs::rename(prepared, file).unwrap();

        let file = fixture.archive("industry");
        let base = industry_data::read(&file).unwrap();
        let mut ledger = ExchangeLedger::default();
        use EquipmentKind::{Cable, Generator, Tank, WaterPurifier};
        for (id, kind, x) in [
            (GENERATOR, Generator, 29),
            (2, Cable, 30),
            (PURIFIER, WaterPurifier, 31),
            (TANK, Tank, 32),
        ] {
            let mut d = Equipment {
                id,
                kind,
                origin: [x, 110, 30],
                revision: id,
                axis: 0,
                pipe_ends: None,
                tank_size: None,
                column_design: None,
                contents: vec![],
                internal_energy_j: 0.,
                enabled: false,
                unit_enabled: false,
                opening: 1.,
                pump_reversed: false,
                thermal: None,
                reading: None,
                utility: kind.initial_utility(),
            };
            if id == TANK {
                // Six whole servings plus a measurable remainder for exact drain.
                (ledger.injected_moles, ledger.injected_energy_j) =
                    process::fill_water(&mut d, 3.25, 293.15).unwrap();
            }
            world.terrain.equipment.insert(id, d);
        }
        let industry = IndustryArchive::capture(
            &world.terrain,
            base.seed,
            base.last_update,
            base.generation,
            4,
            5,
            ledger,
        )
        .unwrap();
        let prepared = file.with_extension("fixture");
        industry_data::write_new(&prepared, &industry).unwrap();
        fs::rename(prepared, file).unwrap();
        fixture
    }

    pub(super) fn archive(&self, name: &str) -> PathBuf {
        let mut files = fs::read_dir(self.root.join(format!("world.{name}"))).unwrap();
        let path = files.next().unwrap().unwrap().path();
        assert!(files.next().is_none());
        path
    }

    pub fn ledger(&self) -> ExchangeLedger {
        industry_data::read(&self.archive("industry"))
            .unwrap()
            .ledger
    }

    pub async fn start(&self) -> Pair {
        let p = Pair::connect(self).await;
        assert_eq!(p.bags(), [bag(2), bag(3)]);
        assert_eq!(p.device(GENERATOR).utility, Some(Fuel(0)));
        assert_eq!(p.device(PURIFIER).utility, Some(DrinkingWater(0)));
        assert_water(p.device(TANK), 3.25);
        p
    }

    pub async fn reopen(&self, pair: Pair) -> ExchangeLedger {
        let mut bags = pair.bags();
        for bag in &mut bags {
            bag.revision = 0;
        }
        // The first hydraulic dispatch may have rebuilt a reading by login.
        let facts = |p: &Pair| {
            let mut devices = (*p.alice.model.terrain.equipment).clone();
            for device in devices.values_mut() {
                device.reading = None;
            }
            devices
        };
        let devices = facts(&pair);
        pair.shutdown().await;
        let ledger = self.ledger();
        assert!(ledger.valid_for(devices.values()));
        println!("checkpoint {ledger:?}");
        let reopened = Pair::connect(self).await;
        assert_eq!(reopened.bags(), bags);
        assert_eq!(facts(&reopened), devices);
        reopened.shutdown().await;
        assert_eq!(self.ledger(), ledger);
        ledger
    }
}

impl Fixture {
    pub fn export_bridge(self) {
        // The four placed devices, stocks and identities are exactly D2's.
        // Equip a spare cable so the real placement candidate is observable.
        let path = self.archive("players");
        let mut players = player_data::read(&path).unwrap();
        let alice = players
            .players
            .iter_mut()
            .find(|p| p.uuid != self.bob)
            .unwrap();
        alice.inventory.push(player_data::ItemStack {
            slot: 8,
            id: EquipmentKind::Cable.item_id().into(),
            count: 1,
        });
        alice.selected_item_slot = 8;
        let prepared = path.with_extension("fixture");
        player_data::write_new(&prepared, &players).unwrap();
        fs::rename(prepared, path).unwrap();
        let name = self.root.file_name().unwrap().to_str().unwrap();
        fs::write(self.root.join("utility-bridge.txt"), name).unwrap();
        println!("UTILITY_FIXTURE={name}");
        println!("UTILITY_ROOT={}", self.root.display());
    }
}
