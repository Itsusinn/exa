//! One input route for CPU layout checks and native window presentation.
use exa_native_client::input::Key;
use Step::*;

pub(super) const SHOTS: [&str; 20] = [
    "no-load.png",
    "without-power-6.png",
    "without-power-8.png",
    "powered.png",
    "closed-valve.png",
    "pumping.png",
    "wire-live.png",
    "wire-cut.png",
    "outage-pump.png",
    "wire-preview.png",
    "wire-restored.png",
    "generator-off.png",
    "protected.png",
    "batch.png",
    "collected.png",
    "drank.png",
    "pond.png",
    "direct-drink.png",
    "claim.png",
    "reopened-generator.png",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step {
    Focus,
    Single,
    Survival,
    Enter,
    Capture,
    Close,
    Pause,
    Home,
    Stop,
    Exit,
    Walk([f32; 2]),
    Select(u8),
    Aim(u64),
    Inspect(u64),
    Adjust(&'static str),
    Submit(u64, &'static str, u64),
    Control(u64, bool),
    Verify(&'static str),
    Remove(u64),
    Rewire,
    Connect,
    DrinkTarget,
    Need(Key, u64),
    Mark(&'static str),
    Photo(usize),
}

impl Step {
    pub(super) fn stage(self) -> &'static str {
        match self {
            Focus => "Focus",
            Single => "Single",
            Survival => "Survival",
            Enter => "Enter",
            Capture => "Capture",
            Close => "Close",
            Pause => "Pause",
            Home => "Home",
            Stop => "Stop",
            Exit => "Exit",
            Walk(_) => "Walk",
            Select(_) => "Select",
            Aim(_) => "Aim",
            Inspect(_) => "Inspect",
            Adjust(_) => "Adjust",
            Submit(..) => "Submit",
            Control(..) => "Control",
            Verify(_) => "Verify",
            Remove(_) => "Remove",
            Rewire => "Rewire",
            Connect => "Connect",
            DrinkTarget => "DrinkTarget",
            Need(..) => "Need",
            Mark(_) => "Mark",
            Photo(_) => "Photo",
        }
    }
}

const NORTH: Step = Walk([30.5, 34.5]);
const EAST: Step = Walk([35.5, 34.5]);
const SOUTH: Step = Walk([35.5, 43.5]);
const VALVE: Step = Walk([30.5, 43.5]);
const PUMP: Step = Walk([29.5, 43.5]);
const MAIN: Step = Walk([30.5, 41.5]);
const INTAKE: Step = Walk([27.5, 34.5]);
const PURIFIER: Step = Walk([32.5, 34.5]);
const POND: Step = Walk([25.5, 34.5]);

#[rustfmt::skip]
pub(super) const ROUTE: &[Step] = &[
    Focus, Single, Survival, Enter, Mark("initial"), Capture,
    NORTH, Aim(15), Inspect(15),
    Adjust("第 10 格 ·"), Submit(15, "装入第 10 格", 1), Mark("load-slot-9"),
    Adjust("第 15 格 ·"), Submit(15, "装入第 15 格", 2), Mark("load-slot-14"),
    Submit(15, "启动", 3), Mark("no-load"), Photo(0), Submit(15, "停机", 4),
    Close, Capture, INTAKE, Walk([27.5, 36.5]), Aim(6), Inspect(6),
    Submit(6, "启动", 5), Verify("供电不足"), Mark("without-power-6"), Photo(1),
    Close, Capture, INTAKE, PURIFIER, Walk([32.5, 36.5]), Aim(8), Inspect(8),
    Submit(8, "启动", 6), Verify("原水不足"), Mark("without-power-8"), Photo(2),
    Close, Capture, PURIFIER, Mark("unpowered"), NORTH, Aim(15), Inspect(15),
    Submit(15, "启动", 7), Mark("powered"), Photo(3),
    Close, Capture, EAST, SOUTH, VALVE, Aim(3), Inspect(3),
    Control(3, false), Mark("control-3-false"),
    Close, Capture, PUMP, Aim(2), Inspect(2), Control(2, true), Mark("control-2-true"),
    Close, Capture, VALVE, Aim(3), Inspect(3), Mark("closed-valve"), Photo(4),
    Control(3, true), Mark("control-3-true"),
    Close, Capture, PUMP, Aim(2), Inspect(2), Mark("pumping"), Photo(5),
    Close, Capture, VALVE, MAIN, Aim(12), Photo(6), Remove(12), Mark("wire-cut"), Photo(7),
    VALVE, PUMP, Aim(2), Inspect(2), Verify("供电不足"), Mark("outage"), Photo(8),
    Close, Capture, VALVE, MAIN, Select(6), Rewire, Photo(9), Connect, Mark("restored"),
    Select(2), Aim(16), Photo(10),
    VALVE, SOUTH, EAST, NORTH, Aim(15), Inspect(15),
    Submit(15, "停机", 8), Mark("generator-off"), Photo(11),
    Close, Capture, Aim(15), Remove(15), Photo(12),
    PURIFIER, Walk([32.5, 36.5]), Aim(8), Inspect(8),
    Adjust("+10"), Adjust("单份"), Adjust("+10"), Verify("整批领取 11 份"), Photo(13),
    Submit(8, "整批领取 11 份", 9), Mark("collected"), Verify("上次本人请求 #9 已完成"), Photo(14),
    Close, Capture, Select(0), Need(Key::U, 1), Mark("U"), Photo(15),
    PURIFIER, POND, Walk([25.5, 37.5]), DrinkTarget, Mark("pond"), Photo(16),
    Need(Key::H, 2), Mark("H"), Photo(17), Need(Key::K, 3), Mark("K"), Photo(18),
    POND, Walk([26., 35.]), Select(1), Walk([34.5, 35.]), NORTH,
    Mark("before-restart"), Pause, Home, Stop,
    Single, Survival, Enter, Mark("reopened"), Capture, Aim(15), Inspect(15),
    Mark("final"), Photo(19), Close, Capture, Pause, Home, Stop, Exit,
];

#[test]
fn timeline_and_capture_order_match_the_station_contract() {
    use super::record::ORDER;
    let mut marks = Vec::new();
    let mut photos = Vec::new();
    let mut requests = Vec::new();
    let mut needs = Vec::new();
    let mut controls = Vec::new();
    let mut target = None;
    let mut stops = 0;
    for &step in ROUTE {
        match step {
            Mark(label) => marks.push(label),
            Photo(i) => photos.push(i),
            Aim(id) => target = Some(id),
            Submit(id, _, seq) => {
                assert_eq!(target, Some(id));
                requests.push((id, seq));
            }
            Need(k, seq) => needs.push((k, seq)),
            Control(id, on) => {
                assert_eq!(target, Some(id));
                controls.push((id, on));
            }
            Inspect(id) | Remove(id) => assert_eq!(target, Some(id)),
            Close | Walk(_) | DrinkTarget => target = None,
            Stop => stops += 1,
            _ => {}
        }
    }
    assert_eq!(marks, ORDER);
    assert!(photos.into_iter().eq(0..SHOTS.len()));
    assert_eq!(
        requests,
        [
            (15, 1),
            (15, 2),
            (15, 3),
            (15, 4),
            (6, 5),
            (8, 6),
            (15, 7),
            (15, 8),
            (8, 9)
        ]
    );
    assert_eq!(needs, [(Key::U, 1), (Key::H, 2), (Key::K, 3)]);
    assert_eq!(controls, [(3, false), (2, true), (3, true)]);
    assert_eq!(stops, 2);
}
