//! Serial R10 desktop replays. Never falls back to the input desktop.
#[cfg(windows)]
#[path = "replay_pair/launch.rs"]
mod launch;
#[cfg(windows)]
#[path = "replay_pair/native.rs"]
mod native;
#[cfg(any(windows, test))]
#[path = "../../../scripts/support/native_target.rs"]
mod native_target;
#[cfg(windows)]
#[path = "replay_pair/sampling.rs"]
mod sampling;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    launch::run()
}
#[cfg(not(windows))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("R10 desktop isolation unavailable outside Windows")
}

#[cfg(any(windows, test))]
#[path = "replay_pair/records.rs"]
pub mod records;
