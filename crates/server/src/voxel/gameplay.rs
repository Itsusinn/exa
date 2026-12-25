//! Embedded, validated rules for existing survival and sandbox supplies.
use super::*;
use exa_model::item::ItemKind;
use exa_model::item::ItemRegistry;
use serde::Deserialize;
use std::sync::{Arc, OnceLock};

const SOURCE: &str = include_str!("../../assets/gameplay.toml");
const SOURCE_NAME: &str = "crates/server/assets/gameplay.toml";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRules {
    birth: Birth,
    survival: Survival,
    industry_kit: Vec<Stack>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Birth {
    ground_item: String,
    claim_radius: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Survival {
    initial: Vec<SlotStack>,
    successor: Vec<SlotStack>,
    claim: SupplyAction,
    forage: Forage,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SupplyAction {
    cooldown_seconds: u64,
    supplies: Vec<Stack>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Forage {
    player_cooldown_seconds: u64,
    region_cooldown_seconds: u64,
    item: String,
    quantity: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stack {
    pub(super) item: String,
    pub(super) quantity: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SlotStack {
    pub(super) slot: usize,
    pub(super) item: String,
    pub(super) quantity: u32,
}

#[derive(Debug)]
pub(super) struct GameplayRules {
    pub(super) birth_ground_item: String,
    pub(super) claim_radius: f32,
    pub(super) initial: Vec<SlotStack>,
    pub(super) successor: Vec<SlotStack>,
    pub(super) claim: Vec<Stack>,
    pub(super) claim_ticks: u64,
    pub(super) forage_item: String,
    pub(super) forage_quantity: u32,
    pub(super) forage_player_ticks: u64,
    pub(super) forage_region_ticks: u64,
    pub(super) industry_kit: Vec<Stack>,
}

impl RawRules {
    fn validate(self, registry: &ItemRegistry) -> Result<GameplayRules> {
        anyhow::ensure!(
            self.birth.claim_radius.is_finite()
                && (0.0..=128.0).contains(&self.birth.claim_radius)
                && self.birth.claim_radius > 0.0,
            "birth.claim_radius must be finite and in (0, 128]"
        );
        item_limit(
            registry,
            &self.birth.ground_item,
            ItemClass::Supply,
            "birth.ground_item",
        )?;
        validate_slots(registry, &self.survival.initial, "survival.initial")?;
        validate_slots(registry, &self.survival.successor, "survival.successor")?;
        anyhow::ensure!(
            self.survival
                .initial
                .iter()
                .all(|s| s.item != exa_protocol::CROWBAR),
            "survival.initial cannot assign the unique starter tool"
        );
        anyhow::ensure!(
            self.survival
                .successor
                .iter()
                .all(|s| s.item != exa_protocol::CROWBAR),
            "survival.successor cannot assign the unique starter tool"
        );
        let claim_ticks = duration(
            self.survival.claim.cooldown_seconds,
            "survival.claim.cooldown_seconds",
        )?;
        for (index, stack) in self.survival.claim.supplies.iter().enumerate() {
            validate_stack(
                registry,
                &stack.item,
                ItemClass::Supply,
                stack.quantity,
                &format!("survival.claim.supplies[{index}]"),
            )?;
        }
        let mut claim_ids = std::collections::BTreeSet::new();
        for (index, stack) in self.survival.claim.supplies.iter().enumerate() {
            anyhow::ensure!(
                claim_ids.insert(&stack.item),
                "survival.claim.supplies[{index}].item is duplicated"
            );
        }
        anyhow::ensure!(
            !self.survival.claim.supplies.is_empty(),
            "survival.claim.supplies must not be empty"
        );
        let forage_player_ticks = duration(
            self.survival.forage.player_cooldown_seconds,
            "survival.forage.player_cooldown_seconds",
        )?;
        let forage_region_ticks = duration(
            self.survival.forage.region_cooldown_seconds,
            "survival.forage.region_cooldown_seconds",
        )?;
        validate_stack(
            registry,
            &self.survival.forage.item,
            ItemClass::Supply,
            self.survival.forage.quantity,
            "survival.forage",
        )?;
        anyhow::ensure!(
            forage_player_ticks > 0 && forage_region_ticks > 0 && claim_ticks > 0,
            "cooldowns must be positive"
        );
        let mut kit_ids = std::collections::BTreeSet::new();
        for (index, stack) in self.industry_kit.iter().enumerate() {
            validate_stack(
                registry,
                &stack.item,
                ItemClass::Equipment,
                stack.quantity,
                &format!("industry_kit[{index}]"),
            )?;
            anyhow::ensure!(
                kit_ids.insert(&stack.item),
                "industry_kit[{index}].item is duplicated"
            );
        }
        anyhow::ensure!(
            !self.industry_kit.is_empty(),
            "industry_kit must not be empty"
        );
        Ok(GameplayRules {
            birth_ground_item: self.birth.ground_item,
            claim_radius: self.birth.claim_radius,
            initial: self.survival.initial,
            successor: self.survival.successor,
            claim: self.survival.claim.supplies,
            claim_ticks,
            forage_item: self.survival.forage.item,
            forage_quantity: self.survival.forage.quantity,
            forage_player_ticks,
            forage_region_ticks,
            industry_kit: self.industry_kit,
        })
    }
}

#[derive(Clone, Copy)]
enum ItemClass {
    Supply,
    Equipment,
}

fn validate_stack(
    registry: &ItemRegistry,
    id: &str,
    class: ItemClass,
    quantity: u32,
    field: &str,
) -> Result<()> {
    anyhow::ensure!(quantity > 0, "{field}.quantity must be positive");
    let limit = item_limit(registry, id, class, &format!("{field}.item"))?;
    anyhow::ensure!(
        quantity <= limit,
        "{field}.quantity exceeds stack limit for {id}"
    );
    Ok(())
}

fn item_limit(registry: &ItemRegistry, id: &str, class: ItemClass, field: &str) -> Result<u32> {
    let definition = registry
        .get(id)
        .with_context(|| format!("{field} references unknown item {id}"))?;
    let kind_ok = match class {
        ItemClass::Supply => matches!(definition.kind, ItemKind::Supply),
        ItemClass::Equipment => matches!(definition.kind, ItemKind::Equipment(_)),
    };
    anyhow::ensure!(
        kind_ok,
        "{field} references item {id} with the wrong category"
    );
    Ok(definition.stack_limit)
}

fn validate_slots(registry: &ItemRegistry, entries: &[SlotStack], field: &str) -> Result<()> {
    anyhow::ensure!(!entries.is_empty(), "{field} must not be empty");
    let mut seen = std::collections::BTreeSet::new();
    let mut item_ids = std::collections::BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        anyhow::ensure!(
            entry.slot < INVENTORY_SLOTS,
            "{field}[{index}].slot is outside inventory"
        );
        anyhow::ensure!(
            entry.slot != 0,
            "{field}[{index}].slot cannot replace the unique starter tool"
        );
        anyhow::ensure!(
            seen.insert(entry.slot),
            "{field}[{index}].slot is duplicated"
        );
        anyhow::ensure!(
            item_ids.insert(&entry.item),
            "{field}[{index}].item is duplicated"
        );
        validate_stack(
            registry,
            &entry.item,
            ItemClass::Supply,
            entry.quantity,
            &format!("{field}[{index}]"),
        )?;
    }
    Ok(())
}

fn duration(seconds: u64, field: &str) -> Result<u64> {
    anyhow::ensure!(
        seconds > 0 && seconds <= u16::MAX as u64,
        "{field} must be in 1..=65535 seconds"
    );
    seconds
        .checked_mul(TICKS_PER_SECOND)
        .with_context(|| format!("{field} overflows ticks"))
}

fn parse(source: &str, registry: &ItemRegistry) -> Result<GameplayRules> {
    let raw: RawRules = toml::from_str(source).with_context(|| format!("parse {SOURCE_NAME}"))?;
    raw.validate(registry)
        .with_context(|| format!("validate {SOURCE_NAME}"))
}

pub(super) fn rules() -> Result<Arc<GameplayRules>> {
    static RULES: OnceLock<Result<Arc<GameplayRules>, String>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let registry = crate::items::registry().map_err(|error| format!("{error:#}"))?;
            parse(SOURCE, registry)
                .map(Arc::new)
                .map_err(|error| format!("{error:#}"))
        })
        .as_ref()
        .cloned()
        .map_err(|error| anyhow::anyhow!("{error}"))
}

pub(super) fn describe(stacks: &[Stack], registry: &ItemRegistry) -> String {
    stacks
        .iter()
        .map(|stack| {
            format!(
                "{} {}件",
                registry.display_name(&stack.item),
                stack.quantity
            )
        })
        .collect::<Vec<_>>()
        .join("、")
}

impl GameplayRules {
    pub(super) fn claim_message(&self, registry: &ItemRegistry) -> String {
        if self.claim.len() == 3
            && self.claim[0].item == RATION
            && self.claim[0].quantity == 1
            && self.claim[1].item == DRINK
            && self.claim[1].quantity == 1
            && self.claim[2].item == BANDAGE
            && self.claim[2].quantity == 2
        {
            return "已领取口粮和饮用水各一份、绷带两件。".into();
        }
        format!("已领取{}。", describe(&self.claim, registry))
    }

    pub(super) fn forage_action(&self, registry: &ItemRegistry) -> String {
        if self.forage_item == BERRIES {
            "采果".into()
        } else {
            format!("采集{}", registry.display_name(&self.forage_item))
        }
    }

    pub(super) fn provision(&self, inventory: &mut PlayerInventory, successor: bool) {
        let entries = if successor {
            &self.successor
        } else {
            &self.initial
        };
        for entry in entries {
            inventory.slots[entry.slot] = Some(InventoryEntry {
                item_id: entry.item.clone(),
                quantity: entry.quantity,
                instance: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_reject_unknown_fields_and_bad_slots() {
        let registry = crate::items::registry().unwrap();
        let defaults = parse(SOURCE, registry).unwrap();
        assert_eq!(defaults.claim_radius, 12.0);
        assert_eq!(defaults.claim_ticks, 1800 * TICKS_PER_SECOND);
        assert_eq!(defaults.forage_player_ticks, 300 * TICKS_PER_SECOND);
        assert_eq!(defaults.forage_region_ticks, 600 * TICKS_PER_SECOND);
        assert_eq!(defaults.initial.len(), 3);
        assert_eq!(defaults.successor.len(), 3);
        assert_eq!(defaults.industry_kit.len(), 12);
        assert_eq!(
            defaults.claim_message(registry),
            "已领取口粮和饮用水各一份、绷带两件。"
        );
        assert!(parse(&format!("{SOURCE}\nunknown = 1\n"), registry).is_err());
        let bad = SOURCE.replace("slot = 1", "slot = 36");
        assert!(format!("{:#}", parse(&bad, registry).unwrap_err()).contains("slot"));
    }

    fn custom_world(mode: GameMode) -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let source = r#"
            industry_kit = [{ item = "exa:pipe", quantity = 3 }]
            [birth]
            ground_item = "exa:field_supplies"
            claim_radius = 4.0
            [survival]
            initial = [{ slot = 5, item = "exa:ration", quantity = 4 }]
            successor = [{ slot = 7, item = "exa:berries", quantity = 2 }]
            [survival.claim]
            cooldown_seconds = 2
            supplies = [{ item = "exa:ration", quantity = 3 }]
            [survival.forage]
            player_cooldown_seconds = 1
            region_cooldown_seconds = 2
            item = "exa:ration"
            quantity = 2
        "#;
        let mut w = VoxelWorld::fixture(9);
        w.gameplay = Arc::new(parse(source, w.registry).unwrap());
        w.mode = mode;
        w.npcs.clear();
        let (tx, rx) = mpsc::channel(1024);
        w.register_profile(1, [1; 16], "Player".into(), tx).unwrap();
        (w, rx)
    }

    fn act(w: &mut VoxelWorld, request_id: u64, action: NeedsAction) -> NeedsView {
        let player = &w.players[&1];
        let request = NeedsRequest {
            player_id: 1,
            generation: player.character.life.generation,
            revision: player.character.inventory.revision,
            request_id,
            action,
        };
        w.needs_request(1, request);
        let view = w.needs_view(&w.players[&1]);
        assert_eq!(view.request_id, request_id);
        view
    }

    fn slot(w: &VoxelWorld, index: usize) -> (&str, u32) {
        let entry = w.players[&1].character.inventory.slots[index]
            .as_ref()
            .unwrap();
        (entry.item_id.as_str(), entry.quantity)
    }

    #[test]
    fn replacement_gameplay_rules_drive_claim_radius_feedback_and_deadline() {
        let (mut w, _rx) = custom_world(GameMode::Survival);
        w.player_command(1, "/help");
        let log = w.player_log(&w.players[&1]);
        let help = &log.last().unwrap().text;
        assert!(help.contains("出生区 K 领取口粮 3件，"));
        assert!(help.contains("按 H 饮水或采集口粮。"));

        let [x, y, z] = w.spawn_sites[0];
        w.players.get_mut(&1).unwrap().character.body.position = [x + 4.1, y, z];
        let outside = act(&mut w, 1, NeedsAction::Claim);
        assert!(!outside.near_spawn);
        assert_eq!(outside.feedback, "请回出生区领取（/spawn）。");
        assert_eq!(slot(&w, 5), (RATION, 4));
        w.players.get_mut(&1).unwrap().character.body.position[0] = x + 4.0;
        let claimed = act(&mut w, 2, NeedsAction::Claim);
        assert!(claimed.near_spawn);
        assert_eq!(claimed.feedback, "已领取口粮 3件。");
        assert_eq!(claimed.claim_in, 2);
        assert_eq!(slot(&w, 5), (RATION, 7));

        for _ in 1..2 * TICKS_PER_SECOND {
            w.advance_calendar().unwrap();
        }
        let before = act(&mut w, 3, NeedsAction::Claim);
        assert_eq!(before.claim_in, 1);
        assert_eq!(before.feedback, "还需 1 秒才能领取。");
        assert_eq!(slot(&w, 5), (RATION, 7));
        w.advance_calendar().unwrap();
        assert_eq!(w.needs_view(&w.players[&1]).claim_in, 0);
        assert_eq!(act(&mut w, 4, NeedsAction::Claim).claim_in, 2);
        assert_eq!(slot(&w, 5), (RATION, 10));
    }

    #[test]
    fn replacement_gameplay_rules_reopen_preserves_inventory_and_recomputes_wait() {
        let (mut w, _rx) = custom_world(GameMode::Survival);
        assert_eq!(act(&mut w, 1, NeedsAction::Claim).claim_in, 2);
        for _ in 0..TICKS_PER_SECOND {
            w.advance_calendar().unwrap();
        }
        assert_eq!(w.needs_view(&w.players[&1]).claim_in, 1);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/needs");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world.bin");
        w.save(&path).unwrap();

        let mut loaded = VoxelWorld::load(&path).unwrap();
        let (tx, _rx) = mpsc::channel(1024);
        loaded
            .register_profile(1, [1; 16], "Player".into(), tx)
            .unwrap();
        assert_eq!(slot(&loaded, 5), (RATION, 7));
        assert!(loaded.players[&1].character.inventory.slots[1].is_none());
        assert_eq!(loaded.needs_view(&loaded.players[&1]).claim_in, 1799);
    }

    #[test]
    fn replacement_gameplay_rules_drive_forage_and_patch_wait() {
        let (mut w, _rx) = custom_world(GameMode::Survival);
        let target = [28, 8, 30];
        w.terrain.set(target, LEAVES);
        w.players.get_mut(&1).unwrap().character.body.position = [28.5, 7., 32.5];
        let gather = NeedsAction::Gather {
            target,
            expected: LEAVES,
            yaw: 0.,
            pitch: 0.,
        };
        let picked = act(&mut w, 1, gather.clone());
        assert_eq!(picked.feedback, "采得2份口粮。");
        assert_eq!(picked.forage_in, 1);
        assert_eq!(slot(&w, 5), (RATION, 6));
        for _ in 1..2 * TICKS_PER_SECOND {
            w.advance_calendar().unwrap();
        }
        let waiting = act(&mut w, 2, gather.clone());
        assert_eq!(waiting.forage_in, 0);
        assert_eq!(waiting.feedback, "此处还需等待 1 秒才能采集口粮。");
        assert_eq!(slot(&w, 5), (RATION, 6));
        w.advance_calendar().unwrap();
        assert_eq!(act(&mut w, 3, gather).feedback, "采得2份口粮。");
        assert_eq!(slot(&w, 5), (RATION, 8));
    }

    #[test]
    fn replacement_gameplay_rules_distinguish_initial_and_successor_supplies() {
        let (mut w, _rx) = custom_world(GameMode::Survival);
        assert_eq!(slot(&w, 5), (RATION, 4));
        let first_tool = w.players[&1].character.inventory.slots[0].clone().unwrap();
        w.players
            .get_mut(&1)
            .unwrap()
            .hurt(injury::Damage::OutOfWorld);
        w.end_life(1);
        assert!(w.awaiting_successor(1));
        w.new_character(1, 1);
        let character = &w.players[&1].character;
        assert_eq!(character.life.generation, 2);
        assert!(character.inventory.slots[5].is_none());
        assert_eq!(slot(&w, 7), (BERRIES, 2));
        assert_eq!(slot(&w, 0), (CROWBAR, 1));
        assert_ne!(
            character.inventory.slots[0].as_ref().unwrap().instance,
            first_tool.instance
        );
    }

    #[test]
    fn replacement_gameplay_rules_drive_kit_inventory_and_private_receipt() {
        let (mut w, _rx) = custom_world(GameMode::Sandbox);
        w.player_command(1, "/industry kit");
        assert_eq!(slot(&w, 0), ("exa:pipe", 3));
        assert_eq!(
            w.players[&1]
                .character
                .inventory
                .slots
                .iter()
                .flatten()
                .count(),
            1
        );
        let log = w.player_log(&w.players[&1]);
        assert!(log
            .last()
            .unwrap()
            .text
            .starts_with("已领取工业测试补给，含管道 3件。"));
    }

    #[test]
    fn invalid_references_duplicates_stack_limits_and_zero_durations_fail() {
        let registry = crate::items::registry().unwrap();
        for invalid in [
            SOURCE.replace("exa:field_supplies", "exa:unknown"),
            SOURCE.replace("exa:field_supplies", "exa:tank"),
            SOURCE.replace("quantity = 1", "quantity = 0"),
            SOURCE.replace("quantity = 2", "quantity = 65"),
            SOURCE.replace("claim_radius = 12.0", "claim_radius = 0.0"),
            SOURCE.replace("cooldown_seconds = 1800", "cooldown_seconds = 0"),
            SOURCE.replace(
                "cooldown_seconds = 1800",
                "cooldown_seconds = 18446744073709551615",
            ),
            SOURCE.replace("slot = 1", "slot = 0"),
            SOURCE.replace("slot = 1", "slot = 2"),
            SOURCE.replace(
                "[[survival.initial]]\nslot = 2\nitem = \"exa:drinking_water\"",
                "[[survival.initial]]\nslot = 2\nitem = \"exa:ration\"",
            ),
        ] {
            assert!(parse(&invalid, registry).is_err());
        }
        let bad_item = SOURCE.replace("exa:berries", "exa:unknown");
        let error = format!("{:#}", parse(&bad_item, registry).unwrap_err());
        assert!(
            error.contains(SOURCE_NAME) && error.contains("survival.forage.item"),
            "{error}"
        );
        let bad_forage_quantity = SOURCE.replace(
            "item = \"exa:berries\"\nquantity = 1",
            "item = \"exa:berries\"\nquantity = 0",
        );
        let error = format!("{:#}", parse(&bad_forage_quantity, registry).unwrap_err());
        assert!(error.contains("survival.forage.quantity"), "{error}");
        assert!(!error.contains("survival.forage.item.quantity"), "{error}");
    }
}
