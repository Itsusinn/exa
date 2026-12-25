//! E retains the event-time target. Process controls and utilities share one layout and presentation.
use super::{Controls, Panel, Pointer, Request, Scope, Status, Ui};
use exa_native_client::{
    audio::Cue,
    controller::{Effects, Intent},
    input::Focus,
    inspection::Target,
    Controller,
};
use exa_native_ui::{
    egui,
    inspection::{self, Inspection},
    utility::{self, Utility},
    Output,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Page {
    ui: Inspection<utility::Action>,
    utility: Utility,
    opening: bool,
    layout: u64,
    unpresented: bool,
    restore_focus: bool,
}

pub(crate) struct Action {
    layout: u64,
    scope: Scope,
    target: Option<Target>,
    request: Option<inspection::Request<utility::Action>>,
    next: Option<Ui>,
    unavailable: bool,
}

fn controls() -> Ui {
    Ui {
        panel: Panel::Inspection,
        focus: Focus::Control,
        ..Ui::default()
    }
}

impl Controls {
    /// Only equipment shortcuts returned by inventory reach this point. Preserve capture and input ownership on open failure.
    pub fn open_inspection(&mut self, intent: &Intent<'_>, pointer: &impl Pointer) {
        self.sync_ui(pointer);
        if self.ui.consumes() {
            return;
        }
        let Ok(effects) = self.game.open_inspection(intent) else {
            self.ui.warn(
                "Inspection target changed or cannot be inspected",
                "设备已变化或无法检查，请重新瞄准。".into(),
            );
            return;
        };
        self.apply(effects, pointer);
        self.ui.input.reset(&self.ui.context);
        self.ui.world.page(controls());
        let page = &mut self.ui.world.inspection;
        page.opening = true;
        // open_inspection released capture with no focus. Enable button navigation before processing more input in this batch.
        let effects = page.ui.set_ui(&mut self.game, controls());
        self.apply(effects, pointer);
        self.sync_ui(pointer);
    }
}

impl Page {
    pub fn reset(&mut self) {
        self.ui.reset();
        self.utility.reset();
        self.opening = false;
        self.unpresented = false;
        self.restore_focus = false;
    }

    // Even without a button request, a dropped press cannot pair with the next frame's release.
    // Keep Utility's repeated-click protection. The session tracks outstanding requests.
    fn discard_unpresented(&mut self) {
        if std::mem::take(&mut self.unpresented) {
            self.restore_focus = !self.ui.discard_unpresented();
        }
    }

    pub fn intent(&mut self, intent: &Intent<'_>) {
        self.discard_unpresented();
        self.ui.intent(intent);
    }

    /// Call before borrowing Frame. begin_with also filters extra rows by the full Target.
    pub fn supplement(
        &mut self,
        game: &mut Controller,
        raw: &mut egui::RawInput,
    ) -> Option<inspection::Supplement<utility::Action>> {
        self.discard_unpresented();
        self.utility.supplement(game, raw)
    }

    pub fn begin<'a>(
        &'a mut self,
        game: &'a Controller,
        raw: &mut egui::RawInput,
        sound: bool,
        v5: bool,
        extra: Option<inspection::Supplement<utility::Action>>,
    ) -> inspection::Pass<'a, utility::Action> {
        self.layout = self.layout.wrapping_add(1);
        self.unpresented = true;
        self.ui.begin_with(game, raw, sound, v5, extra)
    }

    pub fn collect(
        &mut self,
        result: inspection::Output<utility::Action>,
        output: &mut Output,
        game: &Controller,
        focus: Focus,
        sound: bool,
    ) -> Option<Request> {
        output.consumed |= result.consumed;
        let opening = std::mem::take(&mut self.opening);
        output.cue = result
            .cue
            .or_else(|| (opening && sound && result.error.is_none()).then_some(Cue::Click));
        let restore = std::mem::take(&mut self.restore_focus) && focus == Focus::Text;
        let next = result.ui.or_else(|| restore.then(controls));
        if result.request.is_none() && next.is_none() {
            return None;
        }
        Some(Request::Inspection(Box::new(Action {
            layout: self.layout,
            scope: result.scope,
            target: game.inspection_target(),
            request: result.request,
            next,
            unavailable: result.error.is_some(),
        })))
    }
}

impl Status {
    /// Call from finish_ui even on idle and press-only frames.
    pub(in crate::ui) fn inspection_presented(&mut self) {
        let page = &mut self.world.inspection;
        if std::mem::take(&mut page.unpresented) {
            page.ui.presented();
        }
    }

    pub(super) fn dispatch_inspection(
        &mut self,
        game: &mut Controller,
        action: Action,
    ) -> Effects<'static> {
        let page = &mut self.world.inspection;
        if !self.focused
            || self.menu.visible()
            || self.world.hud.consumes(None)
            || self.world.ui.panel != Panel::Inspection
            || !page.unpresented
            || page.layout != action.layout
            || game.frame().scope != action.scope
            || game.inspection_target() != action.target
        {
            return Effects::default();
        }
        if let Some(request) = action.request {
            if let Err(error) = page.utility.dispatch(request, &mut page.ui, game) {
                // The page shows detailed diagnostics. Avoid duplicating errors in the title bar.
                eprintln!("Device operation not submitted: {error:?}");
            }
        }
        let Some(next) = action.next else {
            return Effects::default();
        };
        self.input.reset(&self.context);
        let effects = page.ui.set_ui(game, next);
        if next.panel == Panel::Inspection {
            // Numeric focus changes scope. Keep only state rebound by the inspection page.
            self.world.ui = next;
            self.world.scope = Some(game.frame().scope);
        } else {
            self.world.page(next);
            self.blocked = true;
            if action.unavailable {
                self.warn(
                    "Inspection target is no longer available",
                    "设备已不可用，请重新瞄准。".into(),
                );
            }
        }
        effects
    }
}
