use super::*;

#[test]
fn both_directions_reject_unsorted_duplicate_or_shared_ids() {
    let a = vehicle(1, Some(5));
    let b = vehicle(2, None);
    let mut same = b;
    same.target.id = 1;
    same.target.revision -= 1;
    rejected(vec![b, a], vec![], Error::VehicleOrder);
    rejected(vec![a, same], vec![], Error::VehicleOrder);
    rejected(
        vec![a, b, vehicle(3, Some(5))],
        vec![],
        Error::DuplicateDriver,
    );

    let aid = resident(ValleyAid, 0, 0);
    let crew = resident(RoadCrew, 0, 0);
    rejected(vec![], vec![crew, aid], Error::ResidentOrder);
    rejected(
        vec![],
        vec![
            aid,
            Resident {
                greeting: true,
                ..aid
            },
        ],
        Error::ResidentOrder,
    );
}

#[test]
fn occupied_broken_axle_must_stop_and_all_rows_must_be_valid() {
    let mut stopped = vehicle(1, Some(5));
    stopped.durability[0] = Some(0);
    let scene = PublicScene::new(vec![stopped], vec![]).unwrap();
    assert_eq!(scene.validate_for(FEET, &[player(5)]), Ok(()));
    roundtrip(&scene);
    rejected(
        vec![VehicleSnapshot {
            speed_mm_s: 1,
            ..stopped
        }],
        vec![],
        Error::InvalidVehicle,
    );
    stopped.durability[0] = None;
    rejected(vec![stopped], vec![], Error::InvalidVehicle);
    let mut bad_seat = vehicle(2, Some(6));
    bad_seat.durability[2] = Some(0);
    rejected(
        vec![vehicle(1, None), bad_seat],
        vec![],
        Error::InvalidVehicle,
    );
    rejected(
        vec![VehicleSnapshot {
            speed_mm_s: -1,
            ..vehicle(1, None)
        }],
        vec![],
        Error::InvalidVehicle,
    );
    rejected(
        vec![vehicle(1, Some(0x8200_0000))],
        vec![],
        Error::InvalidVehicle,
    );
    let aid = resident(ValleyAid, -1, -1);
    for bad in [
        Resident {
            position: [0., 24., 0.],
            ..aid
        },
        Resident {
            faction: RoadCrew as u8,
            ..aid
        },
        Resident {
            yaw: f32::NAN,
            ..aid
        },
    ] {
        rejected(vec![vehicle(1, None)], vec![bad], Error::InvalidResident);
    }
}

#[test]
fn exceeds_each_collection_by_one_without_truncation() {
    let cars = (1..=MAX_VEHICLES as u64 + 1)
        .map(|id| vehicle(id, None))
        .collect();
    rejected(cars, vec![], Error::TooManyVehicles);
    let people = (0..=MAX_RESIDENTS as i32)
        .map(|x| resident(ValleyAid, x, 0))
        .collect();
    rejected(vec![], people, Error::TooManyResidents);
}

#[test]
fn oversized_array_headers_fail_before_any_row_is_requested() {
    for (prefix, max) in [
        (&[0x92][..], MAX_VEHICLES),
        (&[0x92, 0x90][..], MAX_RESIDENTS),
    ] {
        for len in [max as u32 + 1, u32::MAX] {
            let mut bytes = prefix.to_vec();
            bytes.push(0xdd);
            bytes.extend(len.to_be_bytes());
            let err = rmp_serde::from_slice::<PublicScene>(&bytes).unwrap_err();
            assert!(
                err.to_string()
                    .contains(&format!("at most {max} public rows")),
                "{err}"
            );
        }
    }
}

#[test]
fn malformed_envelope_and_truncated_arrays_are_rejected() {
    for bytes in [
        &[0x91, 0x90][..],
        &[0x93, 0x90, 0x90, 0xc0],
        &[0x92, 0x91],
        &[0x92, 0x90, 0x91],
        &[0x92, 0xdc, 0x10, 0x00],
        &[0x92, 0x90, 0xdc, 0x00, 0x62],
        &[0x92, 0xc0, 0x90],
    ] {
        assert!(
            rmp_serde::from_slice::<PublicScene>(bytes).is_err(),
            "{bytes:?}"
        );
    }
}
