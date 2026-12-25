use super::*;
use crate::host::utility::tests::device;
use exa_protocol::MaterialAmount;
use UtilityAction::{DiscardFuel, DrainWater};

fn controls(d: &Equipment) -> Controls<'_> {
    Controls::new(Scope::default(), d, &[])
}

#[test]
fn switch_is_absolute_and_only_the_three_machines_offer_it() {
    for kind in [
        Kind::Generator,
        Kind::WaterIntake,
        Kind::WaterPurifier,
        Kind::Tank,
        Kind::Cable,
        Kind::Pump,
    ] {
        let mut d = device(1, kind, [0; 3]);
        for enabled in [true, false] {
            d.enabled = enabled;
            let toggle = controls(&d).toggle().map(|a| a.click);
            let supported = UtilityAction::SetEnabled { enabled: !enabled }.supports(kind);
            assert_eq!(
                toggle,
                supported.then_some(Click::Prepare(UtilityIntent::SetEnabled(!enabled), None))
            );
        }
    }
}

#[test]
fn ordinary_click_pins_the_slot_and_batch_and_cannot_be_replayed() {
    let mut d = device(1, Kind::Generator, [0; 3]);
    let fuel = [Fuel {
        slot: 35,
        entry: InventoryEntry {
            item_id: "exa:wood".into(),
            quantity: 2,
            instance: None,
        },
        summary: "原木".into(),
    }];
    let mut review = Review::default();
    let c = Controls::new(review.version(), &d, &fuel);
    assert!(c.load(0).is_none() && c.load(36).is_none());
    assert!(c.collect(1).is_none());
    let load = c.load(35).unwrap();
    let decision = review
        .click(load, |intent| {
            assert_eq!(intent, UtilityIntent::LoadFuel(35));
            Ok((
                7,
                UtilityAction::LoadFuel {
                    slot: 35,
                    expected_inventory_revision: 10,
                },
            ))
        })
        .unwrap();
    assert!(matches!(decision, Decision::Submit(7)));
    assert!(review.click(load, |_| unreachable!()).is_err());

    d = device(2, Kind::WaterPurifier, [0; 3]);
    for n in [0, 1, 3, 64, 65, u32::MAX] {
        let c = Controls::new(review.version(), &d, &[]);
        let action = c.collect(n);
        assert_eq!(action.is_some(), (1..=64).contains(&n));
        if let Some(action) = action {
            let result = review.click(action, |intent| {
                assert_eq!(intent, UtilityIntent::CollectWater(n));
                Err("饮用水不足".into())
            });
            assert!(
                result.err().as_deref() == Some("饮用水不足"),
                "Wrong water shortage error"
            );
            assert!(review.plan().is_none());
        }
    }
}

fn discard(mj: u64) -> UtilityAction {
    DiscardFuel {
        expected_millijoules: mj,
    }
}

fn generator() -> Equipment {
    let mut d = device(2, Kind::Generator, [0; 3]);
    d.utility = Some(UtilityInventory::Fuel(11));
    d
}

#[test]
fn discard_requires_a_distinct_click_and_returns_the_same_checked_plan_once() {
    let mut d = generator();
    d.enabled = true;
    assert!(controls(&d).review_loss().is_none());
    d.enabled = false;
    let mut review = Review::default();
    let first = Controls::new(review.version(), &d, &[])
        .review_loss()
        .unwrap();
    let plan = Box::new(17);
    let ptr = std::ptr::from_ref(plan.as_ref());
    let result = review
        .click(first, |intent| {
            assert_eq!(intent, UtilityIntent::DiscardFuel);
            Ok((plan, discard(11)))
        })
        .unwrap();
    assert!(matches!(result, Decision::Local));
    assert!(review.click(first, |_| unreachable!()).is_err());
    let confirm = review.button(Click::Confirm);
    review.check(Ok).unwrap();
    let Decision::Submit(original) = review.click(confirm, |_| unreachable!()).unwrap() else {
        panic!("confirmation must return the original plan");
    };
    assert!(std::ptr::eq(ptr, original.as_ref()));
    assert!(review.click(confirm, |_| unreachable!()).is_err());
}

#[test]
fn unchanged_revision_cannot_refresh_fuel_moles_or_energy_from_new_readings() {
    let mut tank = device(3, Kind::Tank, [0; 3]);
    tank.contents.push(MaterialAmount {
        material: "water".into(),
        moles: 1.0,
    });
    tank.internal_energy_j = 3.0;
    let drain = |moles, energy| DrainWater {
        expected_moles: moles,
        expected_internal_energy_j: energy,
    };
    for (d, actual) in [
        (&generator(), discard(10)),
        (&tank, drain(1.0_f64.next_up(), 3.0)),
        (&tank, drain(1.0, 3.0_f64.next_up())),
    ] {
        let mut review = Review::default();
        let first = Controls::new(review.version(), d, &[])
            .review_loss()
            .unwrap();
        assert!(review.click(first, |_| Ok((1, actual))).is_err());
        assert!(review.plan().is_none());
    }
    let mut review = Review::default();
    let action = Controls::new(review.version(), &tank, &[])
        .review_loss()
        .unwrap();
    let decision = review
        .click(action, |intent| {
            assert_eq!(intent, UtilityIntent::DrainWater);
            Ok((4, drain(1.0, 3.0)))
        })
        .unwrap();
    assert!(matches!(decision, Decision::Local));
    let confirm = review.button(Click::Confirm);
    let cancel = review.button(Click::Cancel);
    assert!(matches!(
        review.click(cancel, |_| unreachable!()),
        Ok(Decision::Local)
    ));
    assert!(review.click(confirm, |_| unreachable!()).is_err());
}

#[test]
fn failed_revalidation_consumes_the_plan_and_old_confirm_cannot_accept_its_replacement() {
    let mut review = Review::default();
    let d = generator();
    let prepare = |review: &mut Review<u8>| {
        let first = Controls::new(review.version(), &d, &[])
            .review_loss()
            .unwrap();
        review.click(first, |_| Ok((9, discard(11)))).unwrap();
        review.button(Click::Confirm)
    };
    let expired = prepare(&mut review);
    let error = review.check(|_| Err("操作已过期，请重新选择。".into()));
    assert!(error.unwrap_err().contains("过期"), "Missing expiry notice");
    assert!(review.plan().is_none());
    let next = prepare(&mut review);
    assert_ne!(next, expired);
    assert!(review.click(expired, |_| unreachable!()).is_err());
}
