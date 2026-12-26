use super::{Capture, Context, Input, Modifiers, Output};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Provide physical position and layout key from the same event. Other preserves distinct key codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    I,
    L,
    M,
    N,
    O,
    Q,
    T,
    X,
    Y,
    W,
    A,
    S,
    D,
    F,
    G,
    E,
    R,
    P,
    B,
    J,
    U,
    H,
    K,
    Z,
    V,
    C,
    Arrow(Direction),
    Digit(u8),
    ShiftLeft,
    ShiftRight,
    CtrlLeft,
    CtrlRight,
    Space,
    Slash,
    Escape,
    Tab,
    Enter,
    NumpadEnter,
    PageUp,
    PageDown,
    F6,
    Other(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    None,
    Home,
    SinglePlayer,
    Multiplayer,
    Settings,
    Bindings,
    Pause,
    Busy,
    Inventory,
    RequestingChest,
    Chest,
    Journal,
    Craft,
    Body,
    Tasks,
    Inspection,
    Build,
    Design,
    Frontier,
}

impl Panel {
    pub(super) fn close_on_blur(self) -> bool {
        use Panel::*;
        matches!(
            self,
            RequestingChest | Chest | Craft | Inspection | Build | Design | Frontier
        )
    }

    fn menu(self) -> bool {
        use Panel::*;
        matches!(
            self,
            Home | SinglePlayer | Multiplayer | Settings | Bindings | Pause | Busy
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    None,
    Control,
    Slot,
    Text,
    Chat,
}

/// Each press emits at most one command. Panels handle hits, selection, drafts, validation and submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Mine,
    Place,
    PipePoint,
    TogglePipe,
    Rotate,
    /// Check equipment before containers or furniture under the crosshair.
    Interact,
    SelectSlot(u8),
    UseSlot(u8),
    Gather,
    ClaimProvisions,
    ToggleRest,
    Open(Panel),
    Close(Panel),
    ClearSelection,
    /// Open the journal with a slash and focus the input.
    StartCommand,
    Text(&'a str),
    SubmitChat,
    Page {
        backwards: bool,
    },
    Cycle {
        backwards: bool,
    },
    FocusHotbar,
    Navigate(Direction),
    Activate,
    ActivateSlot {
        secondary: bool,
        quick: bool,
    },
    Treat,
}

impl Context {
    pub(super) fn accepts_text(self) -> bool {
        match self.focus {
            Focus::Text => self.panel.menu() || self.playable(),
            Focus::Chat => {
                self.panel == Panel::Journal
                    && self.playable()
                    && self.world.is_some_and(|w| !w.demo)
            }
            _ => false,
        }
    }

    fn panel_key(self, key: Key, shift: bool) -> Option<Command<'static>> {
        use Command::*;
        use Key::*;
        use Panel as P;
        let panel = self.panel;
        let editing = matches!(self.focus, Focus::Text | Focus::Chat);
        let cycle = Cycle { backwards: shift };
        let inventory = matches!(
            panel,
            P::Inventory | P::Body | P::Tasks | P::Journal | P::Craft
        );
        let slots = matches!(panel, P::Inventory | P::Chest);
        let command = match key {
            Escape if matches!(panel, P::Home | P::Busy) => return None,
            Escape if slots && self.item_selected => ClearSelection,
            Escape if panel == P::None => Open(P::Pause),
            Escape => Close(panel),
            V if panel == P::Frontier && !editing => Close(panel),
            PageUp | PageDown
                if matches!(
                    panel,
                    P::Inspection | P::Design | P::Craft | P::Settings | P::Bindings | P::Journal
                ) =>
            {
                Page {
                    backwards: key == PageUp,
                }
            }
            F6 if matches!(panel, P::Craft | P::Build | P::Design) => cycle,
            Tab if panel.menu() || matches!(panel, P::Frontier | P::Inspection) => cycle,
            Tab if inventory => Close(panel),
            Tab => Open(P::Inventory),
            Enter | NumpadEnter if self.focus == Focus::Chat && self.accepts_text() => SubmitChat,
            Enter | NumpadEnter if self.focus == Focus::Text => Activate,
            _ if editing => return None,
            Slash
                if matches!(panel, P::Inventory | P::Craft | P::Body | P::Tasks)
                    && self.world.is_some_and(|w| !w.demo) =>
            {
                StartCommand
            }
            C if panel == P::Craft => Open(P::Inventory),
            C if matches!(panel, P::Inventory | P::Body | P::Tasks) && self.craft_available => {
                Open(P::Craft)
            }
            B if panel == P::Body => Open(P::Inventory),
            B if matches!(panel, P::Inventory | P::Tasks) => Open(P::Body),
            T if panel == P::Tasks => Open(P::Inventory),
            T if matches!(panel, P::Inventory | P::Body) => Open(P::Tasks),
            Arrow(_) if slots && self.focus == Focus::None => FocusHotbar,
            Arrow(direction) if panel != P::None => Navigate(direction),
            Enter | NumpadEnter if panel == P::Body => Treat,
            Enter | NumpadEnter | Space if slots && self.focus == Focus::Slot => ActivateSlot {
                secondary: key == Space,
                quick: shift,
            },
            Enter | NumpadEnter | Space if self.focus == Focus::Control => Activate,
            _ => return None,
        };
        Some(command)
    }
}

impl Input {
    pub(super) fn key(&mut self, physical: Key, key: Key, modifiers: Modifiers) -> Output<'static> {
        use Command::*;
        use Key::*;
        let ctx = self.context;
        let mut out = Output::default();
        if modifiers.alt || modifiers.meta {
            return out;
        }
        if !ctx.panel.menu() && !ctx.playable() {
            // Allow leaving the vehicle panel during pending seat changes. Block driving and world actions.
            if ctx.panel == Panel::Frontier
                && matches!(key, Escape | V)
                && ctx.world.is_some_and(|w| w.seat_pending && !w.dead)
            {
                out.command = Some(Close(Panel::Frontier));
            }
            return out;
        }
        if key == Escape
            && ctx.route_active
            && !ctx.panel.menu()
            && !matches!(ctx.panel, Panel::Frontier | Panel::Design)
        {
            out.cancel_route = true;
            return out;
        }
        if let Some(command) = ctx.panel_key(key, modifiers.shift) {
            if matches!(
                command,
                Open(Panel::Pause | Panel::Inventory) | StartCommand
            ) {
                out = self.release();
                out.cancel_route = ctx.route_active;
            }
            out.command = Some(command);
            return out;
        }
        if self.capture != Capture::Captured {
            return out;
        }
        let Some(world) = ctx.world else { return out };
        let key = if self.bindings != super::Bindings::default() && physical.bind_name().is_some() {
            self.bindings.action(physical)
        } else {
            self.bindings.action(key)
        };
        let physical = self.bindings.action(physical);
        let survival = world.life_generation > 0 && !world.demo;
        out.command = Some(match key {
            V if ctx.frontier_available => {
                out = self.release();
                out.cancel_route = ctx.route_active;
                Open(Panel::Frontier)
            }
            Slash if !world.demo => {
                out = self.release();
                out.cancel_route = ctx.route_active;
                StartCommand
            }
            J if !world.demo => Open(Panel::Design),
            B => Open(Panel::Build),
            P => TogglePipe,
            E => {
                out.cancel_route = ctx.route_active;
                Interact
            }
            R => Rotate,
            Digit(n @ 1..=9) => return self.select(n - 1),
            U if survival => UseSlot(self.slot),
            K if survival => ClaimProvisions,
            H if survival => Gather,
            Z if survival => ToggleRest,
            _ => {
                self.attack |= physical == F;
                self.pickup |= physical == G;
                return out;
            }
        });
        out
    }
}
