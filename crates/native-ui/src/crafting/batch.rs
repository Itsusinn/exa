//! Store the recipe and progress only. Every next unit needs a fresh catalog action,
//! local selection ticket and server request. No automatic retry on any error.
use super::{Book, Crafting, Event, Request, Tab, View};
use exa_protocol::CraftStatus;

pub(super) const LIMIT: u8 = 10;

#[derive(Clone, Copy)]
pub(super) struct Series {
    pub row: usize,
    pub total: u8,
    pub submitted: u8,
}

pub(super) struct Batch {
    pub series: Series,
    pub request: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait,
    Next,
    Stop,
}

impl Batch {
    fn step(&self, state: &View<'_>, recipe: &str) -> Step {
        let Some(owner) = state.owner else {
            return Step::Stop;
        };
        if state.unavailable.is_some() || state.selection.is_some() {
            return Step::Stop;
        }
        let id = self.request;
        if state.pending_id == Some(id) && owner.request_id < id && owner.active.is_none() {
            return Step::Wait;
        }
        if state.pending_id.is_some()
            || owner.request_id != id
            || !owner
                .result
                .as_ref()
                .is_some_and(|r| r.request_id == id && r.status == CraftStatus::Success)
        {
            return Step::Stop;
        }
        match (&owner.active, state.event) {
            (Some(job), Some(Event::Started))
                if job.action_id == id && job.recipe_id == recipe && job.target_slot.is_none() =>
            {
                Step::Wait
            }
            (None, Some(Event::Completed)) => Step::Next,
            _ => Step::Stop,
        }
    }
}

impl Crafting {
    pub(super) fn advance(&mut self, book: &Book<'_>) -> Option<Request> {
        let batch = self.batch.take()?;
        let series = batch.series;
        let row = book.rows.get(series.row)?;
        if self.tab != Tab::Make || self.row != Some(series.row) || Tab::of(row) != Tab::Make {
            return None;
        }
        match batch.step(&book.state, &row.id) {
            Step::Wait => self.batch = Some(batch),
            Step::Stop => self.controls.top(false),
            Step::Next if series.submitted >= series.total => self.controls.top(false),
            Step::Next => {
                if let Some(action) = row.prepare {
                    return Some(Request {
                        epoch: self.epoch,
                        frame: self.frame,
                        scope: book.frame.scope,
                        action,
                        series: Some(series),
                    });
                }
                self.notice = format!(
                    "已完成 {} / {} 次，后续已停止。{}",
                    series.submitted,
                    series.total,
                    row.reason.as_deref().unwrap_or("请重新核对制作条件。")
                );
                self.controls.top(false);
            }
        }
        None
    }
}

#[test]
fn only_the_matching_successful_completion_advances() {
    use exa_protocol::{CraftActionView, CraftResult, CraftView, Progression};
    let batch = Batch {
        series: Series {
            row: 2,
            total: 3,
            submitted: 1,
        },
        request: 8,
    };
    let mut owner = CraftView {
        progression: Progression::new(1).unwrap(),
        active: None,
        request_id: 8,
        result: Some(CraftResult {
            request_id: 8,
            status: CraftStatus::Success,
            message: String::new(),
        }),
    };
    let check = |owner: &CraftView, event, pending_id| {
        batch.step(
            &View {
                scope: Default::default(),
                unavailable: None,
                owner: Some(owner),
                skills: &[],
                selection: None,
                pending_id,
                cancel: None,
                event: Some(event),
            },
            "exa:plank_from_pine_log",
        )
    };
    assert_eq!(check(&owner, Event::Completed, None), Step::Next);
    assert_eq!(check(&owner, Event::Profession, None), Step::Stop);
    assert_eq!(check(&owner, Event::Started, None), Step::Stop);
    assert_eq!(check(&owner, Event::Completed, Some(9)), Step::Stop);
    owner.request_id = 9;
    assert_eq!(check(&owner, Event::Completed, None), Step::Stop);
    owner.request_id = 8;
    owner.result.as_mut().unwrap().request_id = 7;
    assert_eq!(check(&owner, Event::Completed, None), Step::Stop);
    owner.result.as_mut().unwrap().request_id = 8;
    for (status, event) in [
        (CraftStatus::Interrupted, Event::Interrupted),
        (CraftStatus::Rejected, Event::Rejected),
    ] {
        owner.result.as_mut().unwrap().status = status;
        assert_eq!(check(&owner, event, None), Step::Stop);
        assert_eq!(check(&owner, Event::Completed, None), Step::Stop);
    }
    owner.result.as_mut().unwrap().status = CraftStatus::Success;
    owner.active = Some(CraftActionView {
        recipe_id: "exa:plank_from_pine_log".into(),
        action_id: 8,
        target_slot: None,
        remaining_ticks: 1,
        total_ticks: 60,
    });
    assert_eq!(check(&owner, Event::Started, None), Step::Wait);
    assert_eq!(check(&owner, Event::Completed, None), Step::Stop);
    owner.active.as_mut().unwrap().recipe_id = "exa:craft_bandage".into();
    assert_eq!(check(&owner, Event::Started, None), Step::Stop);
}
