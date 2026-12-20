use super::*;

#[test]
fn requests_are_bounded_and_receipts_also_correlate_rejections() {
    for id in [AID, CREW] {
        let panel = PanelKey {
            token: MAX,
            revision: BIG,
            id,
        };
        for action in [
            Action::View { id },
            Action::Close { panel },
            Action::Trade {
                panel,
                offer: Trade::Basic,
                expected_inventory_revision: 0,
            },
            Action::Trade {
                panel,
                offer: Trade::Trusted,
                expected_inventory_revision: MAX,
            },
            Action::Accept { panel, serial: BIG },
            Action::Deliver {
                panel,
                serial: BIG,
                expected_inventory_revision: 0,
            },
            Action::Deliver {
                panel,
                serial: MAX,
                expected_inventory_revision: BIG,
            },
        ] {
            let sent = roundtrip(&request(action), 112);
            assert_eq!(sent.action.id(), id);
            if !matches!(action, Action::View { .. }) {
                assert_eq!(sent.action.expected_panel(), Some(panel));
                assert_ne!(
                    sent.action.expected_panel(),
                    Some(PanelKey {
                        token: BIG,
                        ..panel
                    })
                );
            }
            for success in [true, false] {
                let receipt = Receipt {
                    player_id: sent.player_id,
                    generation: sent.generation,
                    request_id: sent.request_id,
                    id,
                    success,
                    message: "水".repeat(MESSAGE_BYTES / 3) + "ab",
                };
                assert_eq!(receipt.message.len(), MESSAGE_BYTES);
                let mut reply = roundtrip(&receipt, 160);
                assert!(reply.matches(&sent));
                assert!(!reply.matches(&Request {
                    generation: 1,
                    ..sent
                }));
                assert!(!reply.matches(&Request {
                    player_id: 1,
                    ..sent
                }));
                assert!(!reply.matches(&Request {
                    request_id: 1,
                    ..sent
                }));
                assert!(!reply.matches(&request(Action::View { id: id + 1 })));
                reply.request_id = 0;
                rejected(&reply);
            }
        }
    }
}

#[test]
fn receipt_text_is_bounded_on_both_send_and_receive() {
    for message in [
        "水".repeat(43),
        "a".repeat(MESSAGE_BYTES + 1),
        "首\0尾".into(),
        "首\n尾".into(),
        "首\r尾".into(),
        "首\t尾".into(),
        "首\u{85}尾".into(),
        "首\u{2028}尾".into(),
        "首\u{2029}尾".into(),
    ] {
        let reply = Receipt {
            player_id: 1,
            generation: 2,
            request_id: BIG,
            id: AID,
            success: false,
            message,
        };
        assert_eq!(reply.validate(), Err(Error::Message));
        assert!(rmp_serde::to_vec(&reply).is_err());
        // Craft a compact wire row independently of the checked sender.
        let bytes = rmp_serde::to_vec(&(1_u32, 2_u32, BIG, AID, false, &reply.message)).unwrap();
        assert!(rmp_serde::from_slice::<Receipt>(&bytes).is_err());
    }
}

#[test]
fn invalid_envelopes_angles_serials_and_revisions_are_rejected() {
    let panel = key(AID);
    let req = request(Action::View { id: AID });
    for bad in [
        Request {
            player_id: 0,
            ..req
        },
        Request {
            player_id: 0x8000_0000,
            ..req
        },
        Request {
            generation: 0,
            ..req
        },
        Request {
            request_id: 0,
            ..req
        },
        Request {
            request_id: MAX + 1,
            ..req
        },
        Request {
            yaw: f32::NAN,
            ..req
        },
        Request { yaw: 7., ..req },
        Request {
            pitch: f32::INFINITY,
            ..req
        },
        Request {
            pitch: -1.51,
            ..req
        },
    ] {
        assert!(bad.validate().is_err());
        rejected(&bad);
    }
    for action in [
        Action::View { id: 0 },
        Action::Close {
            panel: key(0x8100_0000),
        },
        Action::Trade {
            panel,
            offer: Trade::Basic,
            expected_inventory_revision: MAX + 1,
        },
        Action::Deliver {
            panel,
            serial: 1,
            expected_inventory_revision: MAX + 1,
        },
    ] {
        rejected(&request(action));
    }
    for bad in [0, MAX + 1] {
        rejected(&request(Action::Close {
            panel: PanelKey {
                token: bad,
                ..panel
            },
        }));
        rejected(&request(Action::Close {
            panel: PanelKey {
                revision: bad,
                ..panel
            },
        }));
        rejected(&request(Action::Accept { panel, serial: bad }));
        rejected(&request(Action::Deliver {
            panel,
            serial: bad,
            expected_inventory_revision: 0,
        }));
    }
}

#[test]
fn unknown_tags_missing_fields_and_extra_payloads_fail_closed() {
    #[derive(Serialize)]
    enum Malformed {
        View {
            id: u32,
            price: u32,
        },
        Accept {
            panel: PanelKey,
        },
        Deliver {
            panel: PanelKey,
            serial: u64,
            expected_inventory_revision: u64,
            tick: u64,
        },
        Unknown,
    }
    for action in [
        Malformed::View { id: AID, price: 1 },
        Malformed::Accept { panel: key(AID) },
        Malformed::Deliver {
            panel: key(AID),
            serial: 1,
            expected_inventory_revision: 0,
            tick: 8,
        },
        Malformed::Unknown,
    ] {
        for bytes in [
            rmp_serde::to_vec(&action).unwrap(),
            rmp_serde::to_vec_named(&action).unwrap(),
        ] {
            assert!(rmp_serde::from_slice::<Action>(&bytes).is_err());
        }
    }
    let extra = rmp_serde::to_vec(&(AID, 1_u8, FEET, 0_f32, true, [1_u8; 16])).unwrap();
    assert!(rmp_serde::from_slice::<Resident>(&extra).is_err());
    let too_wide = rmp_serde::to_vec(&(1_u32, 256_u32, 0_i8)).unwrap();
    assert!(rmp_serde::from_slice::<Scores>(&too_wide).is_err());
    let unknown = rmp_serde::to_vec("Unknown").unwrap();
    assert!(rmp_serde::from_slice::<Trade>(&unknown).is_err());
    assert!(rmp_serde::from_slice::<Holder>(&unknown).is_err());
    assert!(rmp_serde::from_slice::<Phase>(&unknown).is_err());
}

#[test]
fn panel_requires_consistent_identity_stock_and_restorable_phase() {
    let original = Panel::from_ledger(key(AID), fresh(ValleyAid), actor(9, 1)).unwrap();
    for bad in [
        Panel {
            key: key(CREW),
            ..original
        },
        Panel {
            faction: 0,
            ..original
        },
        Panel {
            stock: Supplies {
                scrap: 1,
                ..original.stock
            },
            ..original
        },
        Panel {
            stock: Supplies {
                planks: 65,
                ..original.stock
            },
            ..original
        },
        Panel {
            stock: Supplies {
                bandages: 1,
                ..original.stock
            },
            ..original
        },
        Panel {
            scores: Scores {
                road_crew: 3,
                ..original.scores
            },
            ..original
        },
        Panel {
            created_at: 1,
            ..original
        },
        Panel {
            tick: MAX + 1,
            ..original
        },
        Panel {
            serial: 0,
            ..original
        },
        Panel {
            serial: 2,
            ..original
        },
        Panel {
            tick: OFFER_TICKS,
            ..original
        },
        Panel {
            phase: Phase::Waiting { ready_at: 0 },
            ..original
        },
        Panel {
            phase: Phase::Waiting { ready_at: MAX + 1 },
            ..original
        },
    ] {
        assert!(bad.validate().is_err());
        rejected(&bad);
    }
    for phase in [
        Phase::Active {
            opened_at: 1,
            quantity: 2,
            holder: Holder::Posted,
        },
        Phase::Active {
            opened_at: 0,
            quantity: 0,
            holder: Holder::Posted,
        },
        Phase::Active {
            opened_at: 0,
            quantity: 3,
            holder: Holder::Posted,
        },
        Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder: Holder::Mine { accepted_at: 1 },
        },
        Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder: Holder::Other { accepted_at: MAX },
        },
    ] {
        rejected(&Panel { phase, ..original });
    }
    let claimed = Panel {
        phase: Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder: Holder::Mine { accepted_at: 0 },
        },
        ..original
    };
    rejected(&Panel {
        key: PanelKey {
            revision: 1,
            ..claimed.key
        },
        ..claimed
    });
    rejected(&Panel {
        tick: DELIVERY_TICKS,
        ..claimed
    });
}
