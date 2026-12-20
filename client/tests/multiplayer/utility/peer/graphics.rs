//! Run only with two distinct pumped, invisible 1280x800 Windows parents.
//! Set GODOT_BIN and EXA_UTILITY_WID_1/2. No existing fixture is accepted.
#[path = "../../../../../tests/support/peer_launch.rs"]
mod peer_launch;

use super::{fs, inspect, peer_root, prepare, Path, Result, NAMES};

#[test]
#[ignore = "requires built standalone server, installed extension and two hidden Windows parents"]
fn utility_graphics() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let (_, id) = prepare()?;
    let dir = peer_root(&id)?;
    println!("UTILITY_PEER={id}");
    println!("UTILITY_EVIDENCE={}", dir.display());
    let roles = ["alice", "bob"];
    let identities =
        roles.map(|role| fs::read_to_string(dir.join(format!("{role}.uuid"))).unwrap());
    for phase in ["live", "reopen"] {
        peer_launch::run(
            root,
            &dir,
            phase,
            peer_launch::Suite {
                prefix: "UTILITY",
                script: "utility_peer",
                roles,
                save: "world.bin",
            },
        )?;
        let [loader, collector] = inspect(&id, true)?.unwrap();
        for ((role, name), uuid) in roles.into_iter().zip(NAMES).zip(&identities) {
            assert_eq!(fs::read_to_string(dir.join(format!("{role}.uuid")))?, *uuid);
            for (race, winner) in [("load", loader), ("collect", collector)] {
                let result = fs::read_to_string(dir.join(format!("live-{race}-won-{role}")))?;
                assert_eq!(
                    result,
                    (name == winner).to_string(),
                    "{phase} {race} {name}"
                );
            }
        }
        println!("DISK {phase} loader={loader} collector={collector}");
    }
    assert_ne!(
        fs::read(dir.join("live.der"))?,
        fs::read(dir.join("reopen.der"))?
    );
    println!("UTILITY_PEER_AUDIT=PASS");
    Ok(())
}
