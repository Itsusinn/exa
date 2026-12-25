use super::{
    paging::{render, sample, step},
    *,
};
use exa_native_client::input::Key;

fn produced() -> Sample {
    let mut a = sample();
    a.status.n = 3;
    a.shortage = false;
    a.ledger.generator = true;
    a.ledger.reserve = 6;
    a.ledger.fuel = 958_200_000;
    a.ledger.moles = 0.25 / 0.01801528;
    a.ledger.energy = 20900.;
    a
}

fn portions(n: u32) -> Layout {
    render(false, Some(n), false, 0., true)
}

fn after_first_plus(start: &Startup) -> Result<Route> {
    let mut r = Route::before_shortage(produced());
    r.saved = 5;
    r.book.requests = 3;
    r.book.receipts = 3;
    r.stage = Stage::Produced;
    let l = portions(1);
    ensure!(step(&mut r, &l, produced())?.is_none());
    ensure!(matches!(
        step(&mut r, &l, produced())?,
        Some(Batch::Hover("+1", _))
    ));
    ensure!(r.take_enter().is_err());
    ensure!(matches!(
        step(&mut r, &l, produced())?,
        Some(Batch::Down("+1", _))
    ));
    ensure!(matches!(
        step(&mut r, &l, produced())?,
        Some(Batch::Up("+1"))
    ));
    ensure!(r.request() == 0);
    ensure!(r.action(start, None, "None", Panel::Inspection).is_err());
    r.action(start, None, "Inspection", Panel::Inspection)?;
    ensure!(step(&mut r, &l, produced())?.is_none());
    Ok(r)
}

#[test]
fn only_one_enter_between_mouse_adjustment_and_claim() -> Result<()> {
    let start = menu::startup(&isolated()?)?;
    let mut r = after_first_plus(&start)?;
    let two = portions(2);
    r.action(&start, None, "None", Panel::Inspection)?;
    ensure!(matches!(
        step(&mut r, &two, produced())?,
        Some(Batch::Key(Key::Enter))
    ));
    ensure!(r.stage == Stage::Three && r.request() == 0);
    ensure!(r
        .action(&start, None, "Inspection", Panel::Inspection)
        .is_err());
    r.take_enter()?;
    ensure!(r.take_enter().is_err());
    ensure!(r.action(&start, None, "None", Panel::Inspection).is_err());
    r.action(&start, None, "Inspection", Panel::Inspection)?;
    ensure!(step(&mut r, &two, produced())?.is_none());
    ensure!(r
        .action(&start, None, "Inspection", Panel::Inspection)
        .is_err());
    let three = portions(3);
    ensure!(
        matches!(
            step(&mut r, &three, produced())?,
            Some(Batch::Hover("整批领取 3 份饮用水", _))
        ),
        "Three-portion claim hover missing"
    );
    ensure!(r.request() == 0 && r.book.requests == 3 && r.saved == 6);
    ensure!(matches!(
        step(&mut r, &three, produced())?,
        Some(Batch::Down(_, _))
    ));
    ensure!(r.request() == 0);
    ensure!(matches!(
        step(&mut r, &three, produced())?,
        Some(Batch::Up(_))
    ));
    ensure!(r.request() == 4);
    Ok(())
}

#[test]
fn reject_wrong_or_skipped_adjustment_frames() -> Result<()> {
    let start = menu::startup(&isolated()?)?;
    let two = portions(2);
    for case in 0..10 {
        let mut r = after_first_plus(&start)?;
        let mut a = produced();
        let mut l = portions(2);
        match case {
            0 => a.target = Some(1),
            1 => a.inspection = Some(1),
            2 => a.status.pending = true,
            3 => a.ledger.reserve = 5,
            4 => l.consumes = false,
            5 => l = portions(3),
            6 => r.shot = Some(SHOTS[5]),
            _ => {
                step(&mut r, &two, produced())?;
                if case != 7 {
                    r.take_enter()?;
                }
                if case == 8 {
                    l = portions(3);
                }
                if case == 9 {
                    step(&mut r, &two, produced())?;
                }
            }
        }
        ensure!(step(&mut r, &l, a).is_err());
    }
    Ok(())
}
