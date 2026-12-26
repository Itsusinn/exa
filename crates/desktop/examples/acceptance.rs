//! Windows desktop acceptance. Never falls back to the input desktop.
#[cfg(windows)]
#[path = "acceptance/launch.rs"]
mod launch;
#[cfg(windows)]
#[path = "acceptance/native.rs"]
mod native;
#[cfg(any(windows, test))]
#[path = "../../../scripts/support/native_target.rs"]
mod native_target;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    launch::run()
}
#[cfg(not(windows))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("R10 desktop isolation unavailable outside Windows")
}

#[cfg(any(windows, test))]
#[path = "acceptance/records.rs"]
pub mod records;
