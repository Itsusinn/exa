//! Standalone compact bodies only. Measure the actual outer ServerMessage
//! separately when it exists. The four-byte frame prefix is extra.

use super::*;
use exa_codec::frame;
use std::fmt::Debug;

// Row tuple, uint32, xyz, str8, then instance tuple with array16 of
// high-bit UUID bytes and uint32 durability. None costs only one byte.
const ROW_BOUND: usize = 1 + 5 + (1 + 3 * 5) + (2 + MAX_ITEM_KEY) + (1 + 3 + 16 * 2 + 5);
const PAGE_HEADER: usize = 1 + 5 + 9 + 5 + 5 + 3;
const PAGE_BOUND: usize = PAGE_HEADER + PAGE_SIZE * ROW_BOUND;

fn roundtrip<T: Serialize + serde::de::DeserializeOwned + PartialEq + Debug>(
    value: &T,
) -> (T, usize) {
    let bytes = to_vec(value).unwrap();
    let (prefix, body) = frame::encode(&bytes).expect("ground body exceeded frame");
    assert_eq!(u32::from_be_bytes(prefix) as usize, bytes.len());
    assert_eq!(body, bytes.as_slice());
    let decoded: T = from_slice(body).unwrap();
    assert_eq!(&decoded, value);
    (decoded, bytes.len())
}

fn measure<T: Serialize + serde::de::DeserializeOwned + PartialEq + Debug>(
    label: &str,
    value: &T,
) -> usize {
    let (_, size) = roundtrip(value);
    println!("{label} bytes={size} remaining={}", frame::MAX_BODY - size);
    size
}

#[test]
fn full_legacy_and_tool_pages_inline_and_sixteen_pickups_fit() {
    assert_eq!(frame::MAX_BODY, 1_048_576);
    assert_eq!(ROW_BOUND, 200);
    assert_eq!(PAGE_BOUND, 819_228);
    println!(
        "row_bound={ROW_BOUND} page_bound={PAGE_BOUND} remaining={}",
        frame::MAX_BODY - PAGE_BOUND
    );

    let catalog = exa_item_catalog::registry().unwrap();
    let expected = state(LAST_TICK, MAX_ITEMS);
    let key = format!("legacy:{}", "x".repeat(128));
    assert_eq!(key.len(), MAX_ITEM_KEY);
    let mut page = GroundPage {
        state: expected,
        offset: PAGE_SIZE * 16,
        rows: rows(PAGE_SIZE),
    };
    for row in &mut page.rows {
        row.item_id.clone_from(&key);
    }
    page.validate_for(expected, page.offset, catalog).unwrap();
    let legacy = measure("legacy_row", &page.rows[0]);
    assert_eq!(legacy, 160);
    assert_eq!(
        measure("legacy_page", &page),
        PAGE_HEADER + PAGE_SIZE * legacy
    );

    let inline = InlineRows(page.rows[..INLINE_LIMIT].to_vec());
    GroundUpdate::Inline
        .validate_for(PLAYER, LAST_TICK, &inline.0, None, None, catalog)
        .unwrap();
    assert_eq!(to_vec(&inline).unwrap(), to_vec(&inline.0).unwrap());
    assert_eq!(measure("legacy_inline", &inline), 3 + INLINE_LIMIT * legacy);

    // Select distinct IDs whose four bytes all take two bytes as u8.
    for (i, row) in page.rows.iter_mut().enumerate() {
        let i = i as u32;
        *row = tool(0xffff_8080 | ((i / 128) << 8) | (i % 128));
    }
    page.validate_for(expected, page.offset, catalog).unwrap();
    let durable = measure("tool_row", &page.rows[0]);
    assert_eq!(durable, 71);
    assert_eq!(
        measure("tool_page", &page),
        PAGE_HEADER + PAGE_SIZE * durable
    );
    let removed = page
        .rows
        .iter()
        .take(MAX_REMOVED)
        .map(|row| row.id)
        .collect();
    let update = delta(LAST_TICK - 1, MAX_ITEMS, removed);
    let previous = Some(state(LAST_TICK - 1, MAX_ITEMS));
    let next = update
        .validate_for(PLAYER, LAST_TICK, &[], None, previous, catalog)
        .unwrap();
    assert_eq!(next, state(LAST_TICK, MAX_ITEMS - MAX_REMOVED));
    assert_eq!(measure("delta_16", &update), 1 + 6 + 1 + 9 + 5 + 3 + 16 * 5);
    measure("inline_marker", &GroundUpdate::Inline);
    measure("paged_marker", &GroundUpdate::Paged { total: MAX_ITEMS });
}

#[test]
fn saved_limit_roundtrips_in_original_order_one_page_at_a_time() {
    let catalog = exa_item_catalog::registry().unwrap();
    let mut source = rows(MAX_ITEMS);
    source[PAGE_SIZE - 1] = tool(0);
    source[PAGE_SIZE] = tool(1);
    source[MAX_ITEMS - 1].item_id = "legacy:末件".into();
    let expected = state(1, MAX_ITEMS);
    let mut received = 0;
    let mut count = 0;
    let mut bytes = 0;
    let mut ids = HashSet::new();
    let mut uuids = HashSet::new();
    for offset in (0..source.len()).step_by(PAGE_SIZE) {
        let sent = GroundPage::from_slice(PLAYER, 1, &source, offset).unwrap();
        sent.validate_for(expected, offset, catalog).unwrap();
        let (page, size) = roundtrip(&sent);
        assert!(size <= PAGE_BOUND);
        page.validate_for(expected, received, catalog).unwrap();
        let rows = page.into_rows();
        assert_eq!(rows.len(), if count == 24 { 1696 } else { PAGE_SIZE });
        for row in rows {
            assert_eq!(row, source[received]);
            assert!(ids.insert(row.id));
            if let Some(tool) = row.instance {
                assert!(uuids.insert(tool.uuid));
            }
            received += 1;
        }
        count += 1;
        bytes += size;
    }
    assert_eq!(received, 100_000);
    assert_eq!(ids.len(), received);
    assert_eq!(uuids.len(), 2);
    assert_eq!(count, MAX_PAGES);
    assert_eq!(count, 25);
    let marker = GroundUpdate::Paged { total: received };
    let (decoded, _) = roundtrip(&marker);
    assert_eq!(
        decoded.validate_for(PLAYER, 1, &[], Some(expected), None, catalog),
        Ok(expected)
    );
    println!("ground_items={received} pages={count} total_page_bytes={bytes}");
    source.push(item(2));
    assert_eq!(
        GroundPage::from_slice(PLAYER, 1, &source, 0),
        Err(Error::Total)
    );
}
