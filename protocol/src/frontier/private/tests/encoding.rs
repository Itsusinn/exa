use super::*;
use crate::frontier::wire::Rows;
use serde::de::value::{Error as ValueError, SeqDeserializer};

#[test]
fn page_request_has_no_limit_or_authority_and_requires_its_own_positive_id() {
    let base = PageRequest {
        player_id: PLAYER,
        generation: LIFE,
        request_id: MAX,
        after: None,
    };
    for after in [None, Some(0), Some(BASE - 1), Some(u32::MAX)] {
        let r = PageRequest { after, ..base };
        let bytes = rmp_serde::to_vec(&r).unwrap();
        assert_eq!(
            bytes,
            rmp_serde::to_vec(&(PLAYER, LIFE, MAX, after)).unwrap()
        );
        assert_eq!(rmp_serde::from_slice::<PageRequest>(&bytes).unwrap(), r);
        r.validate_for(PLAYER, LIFE).unwrap();
        assert_eq!(r.validate_for(PLAYER - 1, LIFE), Err(Error::Recipient));
        assert_eq!(r.validate_for(PLAYER, LIFE - 1), Err(Error::Recipient));
    }
    for r in [
        PageRequest {
            player_id: 0,
            ..base
        },
        PageRequest {
            player_id: PLAYER + 1,
            ..base
        },
        PageRequest {
            generation: 0,
            ..base
        },
        PageRequest {
            request_id: 0,
            ..base
        },
        PageRequest {
            request_id: MAX + 1,
            ..base
        },
    ] {
        assert!(rmp_serde::to_vec(&r).is_err());
        let raw = rmp_serde::to_vec(&(r.player_id, r.generation, r.request_id, r.after)).unwrap();
        assert!(rmp_serde::from_slice::<PageRequest>(&raw).is_err());
    }
    for raw in [
        rmp_serde::to_vec(&(PLAYER, LIFE, 1, 0, 16)).unwrap(),
        rmp_serde::to_vec(&(PLAYER, LIFE, 1)).unwrap(),
    ] {
        assert!(rmp_serde::from_slice::<PageRequest>(&raw).is_err());
    }
}

#[test]
fn scores_rows_and_display_must_share_one_life_and_clock() {
    let mut s = snapshot(BASE, 0);
    s.elapsed_ticks = 0;
    roundtrip(&s);
    s.elapsed_ticks = MAX;
    roundtrip(&s);
    s.elapsed_ticks += 1;
    reject(&s, Error::Clock);
    let s = snapshot(BASE, 1);
    for player_id in [0, PLAYER + 1] {
        reject(
            &PrivateSnapshot {
                player_id,
                ..s.clone()
            },
            Error::Recipient,
        );
    }
    reject(
        &PrivateSnapshot {
            generation: 0,
            ..s.clone()
        },
        Error::Recipient,
    );
    for scores in [
        Scores {
            generation: LIFE - 1,
            ..s.scores
        },
        Scores {
            road_crew: -3,
            ..s.scores
        },
    ] {
        reject(
            &PrivateSnapshot {
                scores,
                ..s.clone()
            },
            Error::Scores,
        );
    }
    let mut s = s;
    s.tracking.request_id = MAX + 1;
    reject(&s, Error::Request);
    s.tracking.request_id = 0;
    let original = s.tracking.rows[0];
    for bad in [
        Tracking {
            generation: LIFE - 1,
            ..original
        },
        Tracking {
            tick: NOW + 1,
            ..original
        },
        Tracking {
            deadline: NOW,
            ..original
        },
        Tracking {
            faction: 2,
            ..original
        },
        Tracking {
            serial: 0,
            ..original
        },
    ] {
        s.tracking.rows[0] = bad;
        reject(&s, Error::Tracking);
    }
    s.tracking.rows[0] = original;
    let Selection::Resident(p) = panel(BASE, claim(BASE, me().owner), me()) else {
        unreachable!()
    };
    for bad in [
        Panel {
            scores: Scores {
                valley_aid: 0,
                ..s.scores
            },
            ..p
        },
        Panel { tick: NOW + 1, ..p },
        Panel { faction: 2, ..p },
        Panel {
            stock: crate::community::Supplies {
                planks: u32::MAX,
                ..p.stock
            },
            ..p
        },
        Panel {
            key: PanelKey { token: 0, ..p.key },
            ..p
        },
    ] {
        s.selection = Some(Selection::Resident(bad));
        reject(&s, Error::Panel);
    }
}

#[test]
fn malformed_page_headers_fail_before_reading_rows_and_truncation_never_yields_a_prefix() {
    // Array(8), player, generation, tick, scores, page(5), echo, after, total.
    let prefix = [0x98, 1, 1, 0, 0x93, 1, 0, 0, 0x95, 0, 0xc0, 0, 0xdd];
    for count in [17, u32::MAX] {
        let mut bad = prefix.to_vec();
        bad.extend(count.to_be_bytes());
        let err = rmp_serde::from_slice::<PrivateSnapshot>(&bad).unwrap_err();
        assert!(err.to_string().contains("at most 16 private rows"), "{err}");
    }
    let bytes = roundtrip(&snapshot(BASE, 2));
    for end in 0..bytes.len() {
        assert!(rmp_serde::from_slice::<PrivateSnapshot>(&bytes[..end]).is_err());
    }
}

#[test]
fn unknown_lengths_cannot_bypass_the_private_row_limit() {
    type PageRows = Rows<u8, TRACKING_PAGE_SIZE, true>;
    for len in [16, 17] {
        let rows = (0..len as u8).filter(|_| true);
        assert_eq!(rows.size_hint().0, 0);
        let result = PageRows::deserialize(SeqDeserializer::<_, ValueError>::new(rows));
        assert_eq!(result.is_ok(), len == 16);
    }
}

#[test]
fn receipt_ownership_and_both_independent_envelopes_are_checked_in_both_directions() {
    let mut s = snapshot(BASE, 0);
    let r = Receipt {
        player_id: PLAYER,
        generation: LIFE,
        request_id: 1,
        id: BASE,
        success: false,
        message: "目标已离开".into(),
    };
    for bad in [
        Receipt {
            player_id: PLAYER - 1,
            ..r.clone()
        },
        Receipt {
            generation: LIFE - 1,
            ..r.clone()
        },
        Receipt {
            request_id: 0,
            ..r.clone()
        },
        Receipt { id: 0, ..r.clone() },
    ] {
        s.receipt = Some(bad);
        reject(&s, Error::Receipt);
    }
    s.receipt = Some(r);
    let v = VehicleResult {
        request_id: 1,
        id: None,
        revision: None,
        success: true,
        message: "关闭".into(),
    };
    for bad in [
        VehicleResult {
            request_id: MAX + 1,
            ..v.clone()
        },
        VehicleResult {
            id: Some(0),
            ..v.clone()
        },
        VehicleResult {
            revision: Some(4),
            ..v.clone()
        },
    ] {
        s.vehicle_result = Some(bad);
        reject(&s, Error::VehicleResult);
    }
    s.vehicle_result = Some(v);
    roundtrip(&s);
}

#[test]
fn oversize_receipt_strings_are_rejected_even_when_the_sender_is_bypassed() {
    let mut s = snapshot(BASE, 0);
    let text = "水".repeat(43);
    let r = (PLAYER, LIFE, 1, BASE, true, &text);
    let v = (1, true, None::<u64>, None::<u64>, &text);
    for (receipt, result) in [(Some(r), None), (None, Some(v))] {
        let raw = rmp_serde::to_vec(&(
            PLAYER,
            LIFE,
            NOW,
            s.scores,
            (0, None::<u32>, 0, &s.tracking.rows, None::<u32>),
            None::<Selection>,
            receipt,
            result,
        ))
        .unwrap();
        assert!(rmp_serde::from_slice::<PrivateSnapshot>(&raw).is_err());
    }
    s.receipt = Some(Receipt {
        player_id: PLAYER,
        generation: LIFE,
        request_id: 1,
        id: BASE,
        success: true,
        message: text.clone(),
    });
    assert!(rmp_serde::to_vec(&s).is_err());
    s.receipt = None;
    s.vehicle_result = Some(VehicleResult {
        request_id: 1,
        success: true,
        id: None,
        revision: None,
        message: text,
    });
    assert!(rmp_serde::to_vec(&s).is_err());
}
