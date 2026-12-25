//! Print the schedule. Simulated acknowledgements are NOT coverage measurements.
use exa_render_replay::{Replay, Step};

fn main() -> Result<(), String> {
    let bytes = match std::env::args_os().nth(1) {
        Some(path) => std::fs::read(path).map_err(|e| e.to_string())?,
        None => include_bytes!("synthetic.json").to_vec(),
    };
    let replay = Replay::from_json(&bytes)?;
    let mut cursor = replay.playback();
    let mut count = 0_u64;
    println!(
        "Schedule only, simulated readiness. {:?}",
        replay.recording().snapshot
    );
    loop {
        match cursor.step() {
            Step::Frame(frame) => {
                count += 1;
                if frame.cut || !frame.events.is_empty() || frame.gate.is_some() {
                    println!("{frame:?}");
                }
            }
            Step::Waiting(gate) => assert!(cursor.confirm(gate, gate.checkpoint.require)),
            Step::Done => break,
        }
    }
    println!("{count} ticks");
    Ok(())
}
