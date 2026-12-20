use super::*;
use crate::{frontier::MAX_RESIDENTS, VIEW_RADIUS};

fn rejected(bad: Notice) {
    assert!(bad.validate().is_err(), "{bad:?}");
    assert!(to_vec(&bad).is_err(), "{bad:?}");
    assert!(to_vec_named(&bad).is_err(), "{bad:?}");
    // Bypass Notice::serialize so rejection on input is independently tested.
    let raw = (
        bad.id,
        bad.created_at,
        bad.tick,
        bad.serial,
        bad.next_supply,
        bad.state,
    );
    assert!(
        from_slice::<Notice>(&to_vec(&raw).unwrap()).is_err(),
        "{bad:?}"
    );
}

#[test]
fn first_cooldown_matches_resident_ledger_and_panel_at_the_last_timeout() {
    let visitor = actor(9, 1);
    for (id, faction) in BOTH {
        let npc = resident(id, faction);
        for created in [37, MAX - OFFER_TICKS - DELIVERY_TICKS - COOLDOWN_TICKS] {
            let last = created + OFFER_TICKS - 1;
            let due = last + DELIVERY_TICKS;
            let now = due + 1;
            let ready_at = due + COOLDOWN_TICKS;
            let accepted = fresh(faction, created)
                .advance(last, None)
                .unwrap()
                .after
                .accept(last, 1, visitor.owner)
                .unwrap();
            assert_eq!(accepted.deadline(), Some(due));
            let update = accepted.advance(now, Some(visitor)).unwrap();
            let latest = update.default.unwrap();
            let valid = update.after;
            valid.check_resident_cooldown().unwrap();
            let key = PanelKey {
                id,
                token: 7,
                revision: 3,
            };
            let view = Panel::from_ledger(key, valid, latest).unwrap();
            let decoded = from_slice::<Panel>(&to_vec(&view).unwrap()).unwrap();
            assert_eq!(decoded.preview_at(now).unwrap().0, valid);
            let row = project(id, valid);
            assert_eq!(row.state, Waiting { ready_at });
            assert_eq!(row.next_supply, ready_at + 1);
            row.validate_for(&npc, now, Some(&decoded), None).unwrap();

            // Change only the close by one tick. It is still no later than
            // now and even the later ready time fits the signed wire range.
            let late = ready_at + 1;
            assert_eq!(late - COOLDOWN_TICKS, now);
            assert!(late <= MAX);
            let shifted = Relief::restore(
                relief::Fields {
                    phase: relief::Phase::Waiting { ready_at: late },
                    ..valid.fields()
                },
                now,
                None,
            )
            .unwrap();
            assert_eq!(shifted.next_supply(), row.next_supply);
            assert_eq!(
                shifted.check_resident_cooldown(),
                Err(relief::Error::InvalidState)
            );
            assert_eq!(Panel::from_ledger(key, shifted, latest), Err(Error::Ledger));
            let bad_view = Panel {
                phase: Phase::Waiting { ready_at: late },
                ..view
            };
            assert_eq!(bad_view.preview_at(now), Err(Error::Ledger));
            assert!(from_slice::<Panel>(&to_vec(&bad_view).unwrap()).is_err());
            assert!(row.validate_for(&npc, now, Some(&bad_view), None).is_err());
            assert_eq!(Notice::from_ledger(id, shifted), Err(Error::Time));
            let bad = Notice {
                state: Waiting { ready_at: late },
                ..row
            };
            assert!(bad.validate_for(&npc, now, None, None).is_err());
            rejected(bad);
        }

        // A later serial can legitimately close beyond the first window.
        let next = 37 + SUPPLY_TICKS;
        let second = fresh(faction, 37)
            .advance(next, None)
            .unwrap()
            .after
            .accept(next, 2, visitor.owner)
            .unwrap();
        let due = next + DELIVERY_TICKS;
        let expired = second.advance(due, Some(visitor)).unwrap();
        expired.after.check_resident_cooldown().unwrap();
        let view = panel(id, expired.after, expired.default.unwrap());
        let row = project(id, expired.after);
        assert_eq!(row.serial, 2);
        assert_eq!(
            row.state,
            Waiting {
                ready_at: due + COOLDOWN_TICKS
            }
        );
        row.validate_for(&npc, due, Some(&view), None).unwrap();
    }
}

#[test]
fn identity_serial_and_caravan_bounds_in_both_directions() {
    let first = project(AID, fresh(Faction::ValleyAid, 53));
    for id in [0, 1, 0x8100_0000, 0x8400_0000, u32::MAX] {
        rejected(Notice { id, ..first });
    }
    for serial in [0, 2, MAX, MAX + 1, u64::MAX] {
        rejected(Notice { serial, ..first });
    }
    for next_supply in [
        0,
        first.tick,
        first.tick + 1,
        first.next_supply - 1,
        first.next_supply + 1,
        first.next_supply + SUPPLY_TICKS,
        MAX + 1,
        u64::MAX,
    ] {
        rejected(Notice {
            next_supply,
            ..first
        });
    }
    rejected(Notice {
        created_at: first.tick + 1,
        ..first
    });
    rejected(Notice {
        created_at: u64::MAX,
        ..first
    });
    rejected(Notice {
        tick: u64::MAX,
        ..first
    });
    let waiting = Notice {
        tick: SUPPLY_TICKS - 1,
        next_supply: SUPPLY_TICKS,
        created_at: 0,
        state: Waiting {
            ready_at: SUPPLY_TICKS,
        },
        ..first
    };
    waiting.validate().unwrap();
    let second = project(
        AID,
        fresh(Faction::ValleyAid, 0)
            .advance(SUPPLY_TICKS, None)
            .unwrap()
            .after,
    );
    for quantity in [0, 3, u32::MAX] {
        rejected(Notice {
            state: Posted {
                quantity,
                deadline: SUPPLY_TICKS + OFFER_TICKS,
            },
            ..second
        });
        rejected(Notice {
            state: Claimed {
                quantity,
                deadline: SUPPLY_TICKS + DELIVERY_TICKS,
            },
            ..second
        });
    }
    rejected(Notice {
        tick: SUPPLY_TICKS,
        ..waiting
    });
    rejected(Notice {
        next_supply: SUPPLY_TICKS + 1,
        ..waiting
    });
}

#[test]
fn exclusive_deadlines_start_times_quantity_and_first_issue() {
    let first = project(CREW, fresh(Faction::RoadCrew, 0));
    for quantity in [0, 1, 3, u32::MAX] {
        rejected(Notice {
            state: Posted {
                quantity,
                deadline: OFFER_TICKS,
            },
            ..first
        });
        rejected(Notice {
            state: Claimed {
                quantity,
                deadline: DELIVERY_TICKS,
            },
            ..first
        });
    }
    for deadline in [
        0,
        OFFER_TICKS - 1,
        OFFER_TICKS + 1,
        DELIVERY_TICKS,
        MAX + 1,
        u64::MAX,
    ] {
        rejected(Notice {
            state: Posted {
                quantity: 2,
                deadline,
            },
            ..first
        });
    }
    for deadline in [
        0,
        OFFER_TICKS,
        DELIVERY_TICKS - 1,
        DELIVERY_TICKS + 1,
        MAX + 1,
        u64::MAX,
    ] {
        rejected(Notice {
            state: Claimed {
                quantity: 2,
                deadline,
            },
            ..first
        });
    }
    rejected(Notice {
        tick: 1,
        state: Posted {
            quantity: 2,
            deadline: OFFER_TICKS + 1,
        },
        ..first
    });
    rejected(Notice {
        tick: OFFER_TICKS,
        ..first
    });
    rejected(Notice {
        tick: OFFER_TICKS,
        state: Claimed {
            quantity: 2,
            deadline: OFFER_TICKS + DELIVERY_TICKS,
        },
        ..first
    });
    rejected(Notice {
        tick: DELIVERY_TICKS,
        next_supply: DELIVERY_TICKS + SUPPLY_TICKS,
        state: Claimed {
            quantity: 2,
            deadline: DELIVERY_TICKS,
        },
        ..first
    });
    for state in [
        Posted {
            quantity: 2,
            deadline: OFFER_TICKS + COOLDOWN_TICKS - 1,
        },
        Claimed {
            quantity: 2,
            deadline: DELIVERY_TICKS + COOLDOWN_TICKS - 1,
        },
        Waiting {
            ready_at: 2 * COOLDOWN_TICKS - 1,
        },
    ] {
        rejected(Notice {
            tick: COOLDOWN_TICKS,
            serial: 2,
            state,
            ..first
        });
    }
    for ready_at in [0, COOLDOWN_TICKS - 1, COOLDOWN_TICKS + 1, MAX + 1, u64::MAX] {
        rejected(Notice {
            state: Waiting { ready_at },
            ..first
        });
    }
    let late = OFFER_TICKS + DELIVERY_TICKS;
    rejected(Notice {
        tick: late,
        next_supply: late + COOLDOWN_TICKS,
        state: Waiting {
            ready_at: late + COOLDOWN_TICKS,
        },
        ..first
    });
}

#[test]
fn signed_boundary_includes_derived_times() {
    let faction = Faction::RoadCrew;
    let owner = actor(3, 1).owner;
    let last = MAX - SUPPLY_TICKS;
    let base = fresh(faction, last);
    assert_eq!(project(CREW, base).next_supply, MAX);
    for birth in [last + 1, MAX, MAX + 1, relief::MAX_TICK] {
        assert!(Notice::from_ledger(CREW, fresh(faction, birth)).is_err());
    }
    rejected(Notice {
        created_at: last + 1,
        tick: last + 1,
        next_supply: MAX + 1,
        state: Posted {
            quantity: 2,
            deadline: last + 1 + OFFER_TICKS,
        },
        ..project(CREW, base)
    });
    let now = MAX - DELIVERY_TICKS;
    let claim = fresh(faction, now).accept(now, 1, owner).unwrap();
    let row = project(CREW, claim);
    assert_eq!(
        row.state,
        Claimed {
            quantity: 2,
            deadline: MAX
        }
    );
    let overflow = fresh(faction, now + 1).accept(now + 1, 1, owner).unwrap();
    assert_eq!(Notice::from_ledger(CREW, overflow), Err(Error::Time));
    rejected(Notice {
        tick: now + 1,
        state: Claimed {
            quantity: 2,
            deadline: MAX + 1,
        },
        ..row
    });
    let waiting = Notice {
        tick: MAX - 1,
        state: Waiting { ready_at: MAX },
        ..project(CREW, base)
    };
    waiting.validate().unwrap();
    rejected(Notice {
        state: Waiting { ready_at: MAX + 1 },
        ..waiting
    });
}

#[test]
fn truncated_unknown_missing_extra_and_wrong_width_payloads() {
    let row = project(AID, fresh(Faction::ValleyAid, 0));
    let bytes = to_vec(&row).unwrap();
    assert_eq!(
        bytes,
        to_vec(&(AID, 0, 0, 1, SUPPLY_TICKS, row.state)).unwrap()
    );
    for end in 0..bytes.len() {
        assert!(from_slice::<Notice>(&bytes[..end]).is_err());
    }
    #[derive(Serialize)]
    enum Invalid {
        Posted {
            quantity: u32,
        },
        Claimed {
            quantity: u32,
            deadline: u64,
            owner: u8,
        },
        Unknown,
    }
    for state in [
        Invalid::Posted { quantity: 2 },
        Invalid::Claimed {
            quantity: 2,
            deadline: DELIVERY_TICKS,
            owner: 7,
        },
        Invalid::Unknown,
    ] {
        let raw = (AID, 0, 0, 1, SUPPLY_TICKS, state);
        for encoded in [to_vec(&raw).unwrap(), to_vec_named(&raw).unwrap()] {
            assert!(from_slice::<Notice>(&encoded).is_err());
        }
    }
    for invalid in [
        to_vec(&(AID, 0, 0, 1, SUPPLY_TICKS)).unwrap(),
        to_vec(&(AID, 0, 0, 1, SUPPLY_TICKS, row.state, 42)).unwrap(),
        to_vec(&(u64::MAX, 0, 0, 1, SUPPLY_TICKS, row.state)).unwrap(),
        to_vec(&(AID, 0, -1, 1, SUPPLY_TICKS, row.state)).unwrap(),
    ] {
        assert!(from_slice::<Notice>(&invalid).is_err());
    }
}

#[test]
fn compact_samples_are_rows_only_without_the_outer_scene() {
    let start = (1_u64 << 53) + 1;
    let now = start + (1_u64 << 40) * SUPPLY_TICKS;
    let mut rows = Vec::new();
    for (id, faction) in BOTH {
        let active = fresh(faction, start).advance(now, None).unwrap().after;
        let claimed = active
            .accept(now, active.fields().serial, actor(7, 3).owner)
            .unwrap();
        let waiting = active.advance(now + OFFER_TICKS, None).unwrap().after;
        for sample in [fresh(faction, 0), active, claimed, waiting] {
            let row = project(id, sample);
            let len = to_vec(&row).unwrap().len();
            println!("compact single {:?}: {len} bytes", row.state);
            assert!(len <= 80);
        }
        for x in -VIEW_RADIUS..=VIEW_RADIUS {
            for z in -VIEW_RADIUS..=VIEW_RADIUS {
                let home = (id & 0xff00_0000) | (((x + 2048) as u32) << 12) | (z + 2048) as u32;
                rows.push(Notice::from_ledger(home, claimed).unwrap());
            }
        }
    }
    assert_eq!(rows.len(), MAX_RESIDENTS);
    assert!(rows.is_sorted_by(|a, b| a.id < b.id));
    let bytes = to_vec(&rows).unwrap();
    println!("compact {} notices only: {} bytes", rows.len(), bytes.len());
    assert!(bytes.len() <= 3 + MAX_RESIDENTS * 80);
    assert_eq!(from_slice::<Vec<Notice>>(&bytes).unwrap(), rows);
}
