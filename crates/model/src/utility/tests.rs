use super::*;

#[test]
fn every_fuel_loads_one_item_and_sawing_preserves_work() {
    let mut boards = GeneratorFuel::default();
    for _ in 0..4 {
        assert_eq!(boards.load_one("exa:plank"), Some(60_000_000));
    }
    for log in ["exa:wood", "exa:birch_wood", "exa:pine_wood"] {
        let mut fuel = GeneratorFuel::default();
        assert_eq!(fuel.load_one(log), Some(240_000_000));
        assert_eq!(fuel, boards);
    }
    assert_eq!(boards.load_one("exa:coal_ore"), Some(960_000_000));
    assert_eq!(boards.remaining_millijoules(), 1_200_000_000);
}

#[test]
fn wrong_items_and_partial_loads_leave_fuel_unchanged() {
    let mut fuel = GeneratorFuel::from_millijoules(1).unwrap();
    for id in [
        "",
        "wood",
        "game:wood",
        "exa:Wood",
        "exa:coal",
        PURIFIER_PRODUCT,
    ] {
        assert_eq!(fuel_millijoules(id), None);
        assert_eq!(fuel.load_one(id), None);
        assert_eq!(fuel.remaining_millijoules(), 1);
    }
    for _ in 0..3 {
        assert_eq!(fuel.load_one("exa:coal_ore"), Some(960_000_000));
    }
    let before = fuel;
    assert_eq!(fuel.load_one("exa:coal_ore"), None);
    assert_eq!(fuel, before);
    assert!(fuel.consume_step(1));
    assert_eq!(fuel.load_one("exa:coal_ore"), Some(960_000_000));
    assert_eq!(fuel.remaining_millijoules(), 3_840_000_000);
    assert_eq!(fuel.load_one("exa:plank"), None);
    assert_eq!(GeneratorFuel::from_millijoules(3_840_000_000), Some(fuel));
    assert_eq!(GeneratorFuel::from_millijoules(3_840_000_001), None);
    assert_eq!(GeneratorFuel::from_millijoules(u64::MAX), None);
}

#[test]
fn step_respects_power_and_fuel_limits_and_discard_is_accounted_once() {
    let mut fuel = GeneratorFuel::from_millijoules(800_003).unwrap();
    assert_eq!(fuel.available_step_millijoules(), 800_000);
    assert!(fuel.consume_step(0));
    assert!(!fuel.consume_step(800_001));
    assert!(!fuel.consume_step(u64::MAX));
    assert_eq!(fuel.remaining_millijoules(), 800_003);
    assert!(fuel.consume_step(800_000));
    assert_eq!(fuel.available_step_millijoules(), 3);
    assert!(!fuel.consume_step(4));
    let mut restored = GeneratorFuel::from_millijoules(fuel.remaining_millijoules()).unwrap();
    assert_eq!(restored.discard(), 3);
    assert_eq!(restored.discard(), 0);
    assert!(restored.consume_step(0));
    assert!(!restored.consume_step(1));
    assert_eq!(restored, GeneratorFuel::default());
}

#[test]
fn small_positive_steps_never_run_for_free() {
    let mut fuel = GeneratorFuel::from_millijoules(1000).unwrap();
    for _ in 0..1000 {
        assert!(fuel.consume_step(joules_to_millijoules_ceil(0.000_001).unwrap()));
    }
    assert_eq!(fuel.remaining_millijoules(), 0);
    assert!(!fuel.consume_step(1));
}

#[test]
fn joules_round_up_and_reject_invalid_or_overflowing_work() {
    // Adjacent f64 values here are 4 J apart. The first overflow and its
    // predecessor must give different results even after scaling to mJ.
    let overflow = 18_446_744_073_709_552.0_f64;
    for (joules, expected) in [
        (0.0, 0),
        (-0.0, 0),
        (f64::from_bits(1), 1),
        (0.001, 1),
        (0.001_001, 2),
        (1.0, 1000),
        (800.0, 800_000),
        (800.000_001, 800_001),
        (10_000_000_000_000.125, 10_000_000_000_000_125),
        (overflow.next_down(), 18_446_744_073_709_548_000),
    ] {
        assert_eq!(joules_to_millijoules_ceil(joules), Some(expected));
    }
    for joules in [
        -f64::from_bits(1),
        -1.0,
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::MAX,
        overflow,
    ] {
        assert_eq!(joules_to_millijoules_ceil(joules), None);
    }
}

#[test]
fn purifier_fills_one_at_a_time_and_withdraws_only_whole_requests() {
    assert_eq!(PurifierStock::from_servings(65), None);
    assert_eq!(PurifierStock::from_servings(u32::MAX), None);
    let mut stock = PurifierStock::default();
    assert!(!stock.take(1));
    for servings in 1..=64 {
        assert!(stock.produce_one());
        assert_eq!(stock.servings(), servings);
    }
    assert!(!stock.produce_one());
    for invalid in [0, 65, u32::MAX] {
        assert!(!stock.take(invalid));
        assert_eq!(stock.servings(), 64);
    }
    assert_eq!(PurifierStock::from_servings(64), Some(stock));
    assert!(stock.take(17));
    let mut restored = PurifierStock::from_servings(stock.servings()).unwrap();
    assert!(!restored.take(48));
    assert!(restored.take(47));
    assert_eq!(restored, PurifierStock::default());
    assert!(stock.produce_one());
    assert_eq!(stock.servings(), 48);
}

#[test]
fn water_costs_use_delivered_liters_and_finished_servings() {
    assert_eq!(PURIFIER_PRODUCT, "exa:drinking_water");
    assert_eq!(PURIFIER_LITERS_PER_SERVING, 0.5);
    assert_eq!(PURIFIER_MILLIJOULES_PER_SERVING, 300_000);
    assert_eq!(INTAKE_TEMPERATURE_K, 293.15);
    assert_eq!(INTAKE_LITERS_PER_STEP, 10.0);
    for (liters, cost) in [(0.0, 0), (0.25, 5_000), (INTAKE_LITERS_PER_STEP, 200_000)] {
        assert_eq!(
            joules_to_millijoules_ceil(liters * INTAKE_J_PER_LITER),
            Some(cost)
        );
    }
}
