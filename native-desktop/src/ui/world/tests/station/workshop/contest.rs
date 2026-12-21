//! Check simultaneous claims and seat acquisition.
mod route;

use super::{
    pair::{self, root, CLIENTS},
    *,
};
use std::{path::PathBuf, thread};

const ENTRY: &str = "ui::world::tests::station::workshop::contest::cargo_participant";

fn directory() -> Result<PathBuf> {
    Ok(root().join(format!("m9g-world-{}", number("EXA_CARGO_RUN")?)))
}

#[derive(Clone, Debug)]
struct Report {
    player: u32,
    plank: bool,
    boarded: bool,
    driver: u32,
    parked: [f32; 3],
    revision: u64,
}

fn verify([a, b]: &[Report; 2]) -> Result<()> {
    ensure!(a.player != b.player && a.player != 0 && b.player != 0);
    ensure!(
        a.plank != b.plank && a.boarded != b.boarded,
        "Expected one winner per contest"
    );
    ensure!(a.driver == b.driver && a.driver == if a.boarded { a.player } else { b.player });
    ensure!(a.revision == b.revision && a.revision > 9);
    ensure!(
        a.parked[2] < 16.3
            && a.parked
                .iter()
                .zip(b.parked)
                .all(|(x, y)| (x - y).abs() < 0.01)
    );
    Ok(())
}

fn reports(live: &Path) -> Result<()> {
    let report = |name: &str| -> Result<Report> {
        let (player, plank, boarded, driver, parked, revision) =
            serde_json::from_slice(&read(&live.join(name).join("report.json"), 1024)?)?;
        Ok(Report {
            player,
            plank,
            boarded,
            driver,
            parked,
            revision,
        })
    };
    let pair = [report(CLIENTS[0])?, report(CLIENTS[1])?];
    verify(&pair)?;
    eprintln!("Independent client reports {pair:?}");
    let winner = if pair[0].plank { 0 } else { 1 };
    fs::File::create_new(live.join(format!("{}-won-plank", CLIENTS[winner])))?;
    Ok(())
}

#[test]
#[ignore = "Requires a fresh EXA_CARGO_RUN and an isolated standalone server"]
fn cargo_race() -> Result<()> {
    pair::serve(directory()?, ENTRY, reports)
}

#[test]
#[ignore = "Only invoked by cargo_race in an isolated child process"]
fn cargo_participant() -> Result<()> {
    let (user, report) = pair::participate(directory()?, route::play)?;
    serde_json::to_writer(
        fs::File::create_new(user.join("report.json"))?,
        &(
            report.player,
            report.plank,
            report.boarded,
            report.driver,
            report.parked,
            report.revision,
        ),
    )?;
    Ok(())
}

#[test]
fn independently_observed_awards_must_agree() -> Result<()> {
    let a = Report {
        player: 1,
        plank: true,
        boarded: false,
        driver: 2,
        revision: 14,
        parked: [16.5, 7., 15.],
    };
    let b = Report {
        player: 2,
        plank: false,
        boarded: true,
        ..a.clone()
    };
    verify(&[a.clone(), b.clone()])?;
    for bad in [
        Report {
            plank: true,
            ..b.clone()
        },
        Report {
            boarded: false,
            ..b.clone()
        },
        Report {
            player: 1,
            ..b.clone()
        },
        Report {
            revision: 13,
            ..b.clone()
        },
        Report {
            parked: [16.5, 7., 15.02],
            ..b.clone()
        },
        Report { driver: 1, ..b },
    ] {
        ensure!(verify(&[a.clone(), bad]).is_err());
    }
    Ok(())
}
