use super::*;
use crate::{ItemInstance, CROWBAR, FIELD_SUPPLIES, WORLD_HEIGHT, WORLD_LIMIT};
use rmp_serde::{from_slice, to_vec};
use serde::{Deserialize, Serialize};

mod budget;

const PLAYER: u32 = i32::MAX as u32;
const LARGE: usize = INLINE_LIMIT + 1;

// Exercise the real registry checks with a stackable supply and a 60-use
// crowbar. The remaining definitions satisfy mandatory catalog coverage.
fn catalog() -> ItemRegistry {
    use crate::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BANDAGE, BERRIES,
        BLOCK_IDS, DRINK, ITEM_STACK_LIMIT, RATION, WATER,
    };
    use exa_model::vehicle::VehiclePart;

    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut definitions = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        item(BANDAGE, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            definitions.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        definitions.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in VehiclePart::ALL {
        definitions.push(item(part.item_id(), ItemKind::Supply));
    }
    for (id, effect) in [
        (RATION, UseEffect::Food(4500)),
        (BERRIES, UseEffect::Food(1500)),
        (DRINK, UseEffect::Water(5000)),
    ] {
        definitions.push(ItemDefinition {
            effect: Some(effect),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(definitions).unwrap()
}

fn state(tick: u64, total: usize) -> GroundState {
    GroundState {
        player_id: PLAYER,
        tick,
        total,
    }
}

fn item(id: u32) -> GroundItem3d {
    GroundItem3d {
        id,
        position: [-0.25, 24., -16.5],
        item_id: FIELD_SUPPLIES.into(),
        instance: None,
    }
}

fn tool(id: u32) -> GroundItem3d {
    let mut uuid = [0xff; 16];
    uuid[..4].copy_from_slice(&id.to_be_bytes());
    GroundItem3d {
        item_id: CROWBAR.into(),
        instance: Some(ItemInstance {
            uuid,
            durability: 60,
        }),
        ..item(id)
    }
}

fn rows(count: usize) -> Vec<GroundItem3d> {
    (0..count).map(|i| item(u32::MAX - i as u32)).collect()
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct InlineRows(#[serde(with = "inline")] Vec<GroundItem3d>);

fn reject_inline(rows: Vec<GroundItem3d>, error: Error) {
    assert_eq!(check_inline(&rows, None), Err(error));
    assert!(from_slice::<InlineRows>(&to_vec(&rows).unwrap()).is_err());
    assert!(to_vec(&InlineRows(rows)).is_err());
}

fn reject_page(page: &GroundPage, error: Error) {
    let GroundState {
        player_id,
        tick,
        total,
    } = page.state;
    assert_eq!(page.check(None), Err(error));
    assert!(to_vec(page).is_err());
    let raw = to_vec(&(player_id, tick, total, page.offset, page.rows())).unwrap();
    assert!(from_slice::<GroundPage>(&raw).is_err());
}

#[test]
fn page_boundaries_and_connection_context() {
    let catalog = catalog();
    let source = rows(PAGE_SIZE + 1);
    let expected = state(LAST_TICK, source.len());
    let exact = GroundPage::from_slice(1, 1, &source[..PAGE_SIZE], 0).unwrap();
    assert_eq!(exact.rows(), &source[..PAGE_SIZE]);
    assert_eq!(
        GroundPage::from_slice(1, 1, &source[..PAGE_SIZE], PAGE_SIZE),
        Err(Error::Offset)
    );
    for offset in [0, PAGE_SIZE] {
        let page = GroundPage::from_slice(PLAYER, LAST_TICK, &source, offset).unwrap();
        page.validate_for(expected, offset, &catalog).unwrap();
        assert_eq!(
            page.rows(),
            &source[offset..(offset + PAGE_SIZE).min(source.len())]
        );
        assert_eq!(
            from_slice::<GroundPage>(&to_vec(&page).unwrap()).unwrap(),
            page
        );
        for (wrong, error) in [
            (
                GroundState {
                    player_id: 1,
                    ..expected
                },
                Error::PlayerId,
            ),
            (state(1, source.len()), Error::Tick),
            (state(LAST_TICK, MAX_ITEMS), Error::Total),
        ] {
            assert_eq!(page.validate_for(wrong, offset, &catalog), Err(error));
        }
        assert_eq!(
            page.validate_for(expected, PAGE_SIZE - offset, &catalog),
            Err(Error::Offset)
        );
    }

    let mut page = GroundPage::from_slice(1, 1, &source, PAGE_SIZE).unwrap();
    let original = page.state;
    for (bad, error) in [
        (
            GroundState {
                player_id: 0,
                ..original
            },
            Error::PlayerId,
        ),
        (
            GroundState {
                player_id: PLAYER + 1,
                ..original
            },
            Error::PlayerId,
        ),
        (state(0, source.len()), Error::Tick),
        (state(LAST_TICK + 1, source.len()), Error::Tick),
        (state(1, INLINE_LIMIT), Error::Total),
        (state(1, MAX_ITEMS + 1), Error::Total),
        (state(1, PAGE_SIZE), Error::Offset),
    ] {
        page.state = bad;
        reject_page(&page, error);
    }
    page.state = original;
    for offset in [1, PAGE_SIZE - 1, PAGE_SIZE * 2, usize::MAX] {
        page.offset = offset;
        reject_page(&page, Error::Offset);
        assert_eq!(
            GroundPage::from_slice(1, 1, &source, offset),
            Err(Error::Offset)
        );
    }
    page.offset = PAGE_SIZE;
    page.rows.clear();
    reject_page(&page, Error::PageLength);
    page.rows = rows(2);
    reject_page(&page, Error::PageLength);
    page.offset = 0;
    reject_page(&page, Error::PageLength);
    page.rows = source;
    reject_page(&page, Error::PageLength);
    assert_eq!(
        GroundPage::from_slice(1, 1, &page.rows[..INLINE_LIMIT], 0),
        Err(Error::Total)
    );
}

#[test]
fn checked_pages_match_construction_then_validation_and_wire_bytes() {
    let catalog = catalog();
    let mut source = rows(PAGE_SIZE + 3);
    source[PAGE_SIZE - 1] = tool(1);
    source[PAGE_SIZE] = tool(2);
    source[PAGE_SIZE + 1].item_id = "exa:unknown_17".into();
    let expected = state(LAST_TICK, source.len());
    let compare = |expected: GroundState, source: &[GroundItem3d], offset| {
        let reference = GroundPage::from_slice(expected.player_id, expected.tick, source, offset)
            .and_then(|page| {
                page.validate_for(expected, offset, &catalog)?;
                Ok(page)
            });
        let checked = GroundPage::from_slice_for(expected, source, offset, &catalog);
        assert_eq!(checked, reference);
        if let Ok(page) = &checked {
            let bytes = to_vec(page).unwrap();
            assert_eq!(bytes, to_vec(&reference.unwrap()).unwrap());
            let end = (offset + PAGE_SIZE).min(source.len());
            let wire = (
                expected.player_id,
                expected.tick,
                source.len(),
                offset,
                &source[offset..end],
            );
            assert_eq!(bytes, to_vec(&wire).unwrap());
        }
        checked
    };
    compare(expected, &source, 0).unwrap();
    compare(expected, &source, PAGE_SIZE).unwrap();
    assert_eq!(compare(expected, &source, usize::MAX), Err(Error::Offset));
    let invalid_player = GroundState {
        player_id: 0,
        ..expected
    };
    assert_eq!(compare(invalid_player, &source, 0), Err(Error::PlayerId));
    assert_eq!(
        compare(state(0, source.len()), &source, 0),
        Err(Error::Tick)
    );
    let wrong_total = state(LAST_TICK, PAGE_SIZE);
    assert_eq!(compare(wrong_total, &source, PAGE_SIZE), Err(Error::Total));

    // The first tail row fails only the catalog. Later structural errors
    // still win, even over a mismatch with the expected baseline size.
    source[PAGE_SIZE].instance.as_mut().unwrap().durability = 61;
    assert_eq!(compare(expected, &source, PAGE_SIZE), Err(Error::Instance));
    assert_eq!(compare(wrong_total, &source, PAGE_SIZE), Err(Error::Total));
    source[PAGE_SIZE + 2] = item(2);
    assert_eq!(
        compare(expected, &source, PAGE_SIZE),
        Err(Error::DuplicateId)
    );
    source[PAGE_SIZE + 2] = GroundItem3d {
        instance: tool(2).instance,
        ..tool(3)
    };
    assert_eq!(
        compare(expected, &source, PAGE_SIZE),
        Err(Error::DuplicateUuid)
    );
    source[PAGE_SIZE + 2].item_id.clear();
    assert_eq!(
        compare(wrong_total, &source, PAGE_SIZE),
        Err(Error::ItemKey)
    );
    source[PAGE_SIZE + 2].position[1] = -1.;
    assert_eq!(compare(expected, &source, PAGE_SIZE), Err(Error::Position));
    compare(expected, &source, 0).unwrap();
}

#[test]
fn received_pages_and_inline_validation_keep_row_order_for_mixed_errors() {
    let catalog = catalog();
    let mut page = GroundPage::from_slice(PLAYER, 1, &rows(LARGE), 0).unwrap();
    page.rows[0].item_id = CROWBAR.into();
    page.rows[1].position[1] = -1.;
    reject_page(&page, Error::Position);
    assert_eq!(
        page.validate_for(page.state, 0, &catalog),
        Err(Error::Instance)
    );
    assert_eq!(
        check_inline(&page.rows[..2], Some(&catalog)),
        Err(Error::Instance)
    );
}

#[test]
fn rows_reject_invalid_keys_positions_instances_and_local_duplicates_both_ways() {
    let mut page = GroundPage::from_slice(1, 1, &rows(LARGE), 0).unwrap();
    page.rows[0] = tool(0);
    let mut reject = |bad: GroundItem3d, error| {
        reject_inline(vec![tool(0), bad.clone()], error);
        page.rows[LARGE - 1] = bad;
        reject_page(&page, error);
    };
    reject(item(0), Error::DuplicateId);
    reject(
        GroundItem3d {
            instance: tool(0).instance,
            ..tool(1)
        },
        Error::DuplicateUuid,
    );
    for (uuid, durability) in [([0; 16], 1), ([1; 16], 0)] {
        reject(
            GroundItem3d {
                instance: Some(ItemInstance { uuid, durability }),
                ..tool(1)
            },
            Error::Instance,
        );
    }
    for key in [
        "".to_owned(),
        "legacy:".into(),
        format!("legacy:{}", "é".repeat(65)),
        format!("exa:{}", "x".repeat(61)),
        "exa:Bad".into(),
        "exa:utility/battery".into(),
        "instance:invalid".into(),
    ] {
        reject(
            GroundItem3d {
                item_id: key,
                ..item(1)
            },
            Error::ItemKey,
        );
    }
    for position in [
        [f32::INFINITY, 0., 0.],
        [0., f32::NAN, 0.],
        [0., -0.01, 0.],
        [0., WORLD_HEIGHT as f32, 0.],
        [0., 1., WORLD_LIMIT as f32],
    ] {
        reject(
            GroundItem3d {
                position,
                ..item(1)
            },
            Error::Position,
        );
    }
}

#[test]
fn catalog_checks_durable_items_without_requiring_known_inert_keys() {
    let catalog = catalog();
    let mut source = rows(LARGE);
    let mut one = tool(0);
    one.instance.as_mut().unwrap().durability = 1;
    source[0] = one;
    source[1] = tool(7);
    source[2].item_id = "legacy:旧物".into();
    source[3].item_id = "exa:unknown_17".into();
    source[4].item_id = format!("legacy:{}", "é".repeat(64));
    source[5].item_id = format!("exa:{}", "x".repeat(60));
    source[6] = item(u32::MAX);
    let validate = |source: &[GroundItem3d], result| {
        let page = GroundPage::from_slice(PLAYER, 1, source, 0).unwrap();
        let received = from_slice::<GroundPage>(&to_vec(&page).unwrap()).unwrap();
        assert_eq!(received.validate_for(state(1, LARGE), 0, &catalog), result);
        assert_eq!(received.into_rows(), source);
        let inline = InlineRows(source[..7].to_vec());
        let decoded = from_slice::<InlineRows>(&to_vec(&inline).unwrap()).unwrap();
        assert_eq!(decoded, inline);
        assert_eq!(
            GroundUpdate::Inline
                .validate_for(PLAYER, 1, &decoded.0, None, None, &catalog)
                .map(|_| ()),
            result
        );
    };
    validate(&source, Ok(()));
    let mut worn = tool(1);
    worn.instance.as_mut().unwrap().durability = 61;
    for bad in [
        worn,
        GroundItem3d {
            instance: None,
            ..tool(1)
        },
        GroundItem3d {
            item_id: FIELD_SUPPLIES.into(),
            ..tool(1)
        },
        GroundItem3d {
            item_id: "exa:unknown".into(),
            ..tool(1)
        },
        GroundItem3d {
            item_id: "legacy:tool".into(),
            ..tool(1)
        },
    ] {
        source[0] = bad;
        validate(&source, Err(Error::Instance));
    }
}

fn delta(base_tick: u64, before: usize, removed: Vec<u32>) -> GroundUpdate {
    GroundUpdate::Delta {
        base_tick,
        before,
        removed,
    }
}

#[test]
fn paged_then_explicit_carry_then_pickups_then_inline() {
    let catalog = catalog();
    let mut source = rows(LARGE + MAX_REMOVED);
    source[1] = item(0);
    let baseline = state(10, source.len());
    let paged = GroundUpdate::Paged {
        total: source.len(),
    };
    let first = paged
        .validate_for(PLAYER, 10, &[], Some(baseline), None, &catalog)
        .unwrap();
    assert_eq!(first, baseline);
    let carry = delta(10, first.total, vec![]);
    let second = carry
        .validate_for(PLAYER, 11, &[], None, Some(first), &catalog)
        .unwrap();
    assert_eq!(second, state(11, source.len()));
    let removed = source[..MAX_REMOVED].iter().map(|row| row.id).collect();
    let pickup = delta(11, second.total, removed);
    let third = pickup
        .validate_for(PLAYER, 12, &[], None, Some(second), &catalog)
        .unwrap();
    assert_eq!(third, state(12, LARGE));
    for update in [paged, carry, pickup, GroundUpdate::Inline] {
        assert_eq!(
            from_slice::<GroundUpdate>(&to_vec(&update).unwrap()).unwrap(),
            update
        );
    }
    let inline = |rows: &[GroundItem3d]| {
        GroundUpdate::Inline.validate_for(PLAYER, 13, rows, None, Some(third), &catalog)
    };
    assert_eq!(inline(&source[MAX_REMOVED..]), Err(Error::InlineItems));
    assert_eq!(
        inline(&source[MAX_REMOVED + 1..]),
        Ok(state(13, INLINE_LIMIT))
    );
    assert_eq!(
        inline(&source[MAX_REMOVED * 2..]),
        Ok(state(13, LARGE - MAX_REMOVED))
    );
    assert_eq!(inline(&source[MAX_REMOVED * 2 + 1..]), Err(Error::Removals));
    assert_eq!(inline(&[]), Err(Error::Removals));
    assert_eq!(
        GroundUpdate::Inline
            .validate_for(1, 1, &[], None, None, &catalog)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn reject_mixed_frames_wrong_recipient_clock_and_missing_or_stale_state() {
    let catalog = catalog();
    let baseline = state(1, LARGE);
    let staged = Some(baseline);
    let page = GroundUpdate::Paged { total: LARGE };
    for wrong in [
        None,
        Some(state(2, LARGE)),
        Some(state(1, LARGE + 1)),
        Some(GroundState {
            player_id: 7,
            ..baseline
        }),
    ] {
        assert_eq!(
            page.validate_for(PLAYER, 1, &[], wrong, None, &catalog),
            Err(Error::Staging)
        );
    }
    assert_eq!(
        page.validate_for(PLAYER, 2, &[], Some(state(2, LARGE)), staged, &catalog),
        Err(Error::Previous)
    );
    assert_eq!(
        page.validate_for(PLAYER, 1, &[item(0)], staged, None, &catalog),
        Err(Error::InlineItems)
    );
    let carry = delta(1, LARGE, vec![]);
    assert_eq!(
        carry.validate_for(PLAYER, 2, &[item(0)], None, staged, &catalog),
        Err(Error::InlineItems)
    );
    for update in [carry.clone(), GroundUpdate::Inline] {
        assert_eq!(
            update.validate_for(PLAYER, 2, &[], staged, staged, &catalog),
            Err(Error::Staging)
        );
    }
    for (id, tick, previous) in [
        (PLAYER, 2, None),
        (1, 2, staged),
        (PLAYER, 1, staged),
        (PLAYER, 3, staged),
        (PLAYER, 2, Some(state(1, LARGE + 1))),
        (PLAYER, 2, Some(state(1, INLINE_LIMIT))),
        (PLAYER, 3, Some(state(2, LARGE))),
    ] {
        assert_eq!(
            carry.validate_for(id, tick, &[], None, previous, &catalog),
            Err(Error::Previous)
        );
    }
    for (id, tick, error) in [
        (0, 1, Error::PlayerId),
        (PLAYER + 1, 1, Error::PlayerId),
        (1, 0, Error::Tick),
        (1, LAST_TICK + 1, Error::Tick),
    ] {
        assert_eq!(
            GroundUpdate::Inline.validate_for(id, tick, &[], None, None, &catalog),
            Err(error)
        );
    }
}

#[derive(Serialize)]
enum Unchecked {
    Paged(usize),
    Delta(u64, usize, Vec<u32>),
}

#[test]
fn invalid_updates_rejected_on_both_paths() {
    for total in [0, INLINE_LIMIT, MAX_ITEMS + 1, usize::MAX] {
        assert!(to_vec(&GroundUpdate::Paged { total }).is_err());
        assert!(from_slice::<GroundUpdate>(&to_vec(&Unchecked::Paged(total)).unwrap()).is_err());
    }
    for (base, before, removed, error) in [
        (0, LARGE, vec![], Error::Tick),
        (LAST_TICK, LARGE, vec![], Error::Tick),
        (u64::MAX, LARGE, vec![], Error::Tick),
        (1, MAX_ITEMS + 1, vec![1], Error::Total),
        (1, INLINE_LIMIT, vec![], Error::Total),
        (1, 0, vec![1], Error::Total),
        (1, LARGE, vec![0], Error::Total),
        (1, LARGE + 15, (0..16).collect(), Error::Total),
        (1, MAX_ITEMS, (0..17).collect(), Error::Removals),
        (
            1,
            MAX_ITEMS,
            vec![u32::MAX, 0, u32::MAX],
            Error::DuplicateId,
        ),
    ] {
        let raw = to_vec(&Unchecked::Delta(base, before, removed.clone())).unwrap();
        let bad = delta(base, before, removed);
        assert_eq!(bad.validate(), Err(error));
        assert!(to_vec(&bad).is_err());
        assert!(from_slice::<GroundUpdate>(&raw).is_err());
    }
    reject_inline(rows(LARGE), Error::InlineItems);
}

#[test]
fn declared_array_limits_checked_before_reading_any_rows() {
    fn forged<T: serde::de::DeserializeOwned + std::fmt::Debug>(mut bytes: Vec<u8>, limit: usize) {
        assert_eq!(bytes.pop(), Some(0x90));
        bytes.push(0xdd);
        for length in [limit as u32 + 1, u32::MAX] {
            let mut raw = bytes.clone();
            raw.extend_from_slice(&length.to_be_bytes());
            let err = from_slice::<T>(&raw).unwrap_err();
            assert!(
                err.to_string()
                    .contains(&format!("at most {limit} public rows")),
                "{err}"
            );
        }
    }
    forged::<GroundPage>(
        to_vec(&(1, 1, LARGE, 0, Vec::<GroundItem3d>::new())).unwrap(),
        PAGE_SIZE,
    );
    forged::<InlineRows>(to_vec(&InlineRows(vec![])).unwrap(), INLINE_LIMIT);
    forged::<GroundUpdate>(to_vec(&delta(1, LARGE, vec![])).unwrap(), MAX_REMOVED);
}

#[test]
fn reject_out_of_range_ids_truncation_and_unknown_update_tags() {
    for id in [-1_i64, i64::from(u32::MAX) + 1] {
        let row = (id, item(0).position, FIELD_SUPPLIES, None::<ItemInstance>);
        assert!(from_slice::<InlineRows>(&to_vec(&[row]).unwrap()).is_err());
        let mut raw = to_vec(&delta(1, MAX_ITEMS, vec![0])).unwrap();
        assert_eq!(raw.pop(), Some(0));
        raw.extend(to_vec(&id).unwrap());
        assert!(from_slice::<GroundUpdate>(&raw).is_err());
    }
    let page = GroundPage::from_slice(1, 1, &rows(LARGE), 0).unwrap();
    let raw = to_vec(&page).unwrap();
    assert!(from_slice::<GroundPage>(&raw[..raw.len() - 1]).is_err());
    assert!(from_slice::<GroundUpdate>(&to_vec(&"Carry").unwrap()).is_err());
    assert!(from_slice::<GroundUpdate>(&[0x90]).is_err());
}

#[test]
fn removed_count_enforced_even_without_a_length_hint() {
    use super::super::wire::Rows;
    use serde::de::value::{Error as ValueError, SeqDeserializer};
    for count in [MAX_REMOVED, MAX_REMOVED + 1] {
        let ids = (0..count as u32).filter(|_| true);
        let seq = SeqDeserializer::<_, ValueError>::new(ids);
        let result = Rows::<u32, MAX_REMOVED>::deserialize(seq);
        assert_eq!(result.is_ok(), count == MAX_REMOVED);
    }
}
