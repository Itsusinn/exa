#[path = "../../../../tests/support/peer_launch.rs"]
mod peer_launch;

use super::{Path, Result};

pub(super) fn run(root: &Path, dir: &Path, phase: &str) -> Result<()> {
    peer_launch::run(
        root,
        dir,
        phase,
        peer_launch::Suite {
            prefix: "CRAFT",
            script: "crafting_peer",
            roles: ["1", "2"],
            save: "world3d.bin",
        },
    )
}
