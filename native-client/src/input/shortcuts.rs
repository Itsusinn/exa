use super::{Capture, Context, Input, Modifiers, Output};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// 同一事件分别提供物理位置和布局解析后的键。Other 保留区别不同按键的编号。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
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
    Pause,
    Busy,
    Inventory,
    RequestingChest,
    Chest,
    Journal,
    Craft,
    Body,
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
            Home | SinglePlayer | Multiplayer | Settings | Pause | Busy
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

/// 一次按下最多产生一条命令。面板负责命中、选中项、草稿、校验和实际提交。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    Mine,
    Place,
    PipePoint,
    TogglePipe,
    Rotate,
    /// 按当前准星先查设备，再查箱子或家具。
    Interact,
    SelectSlot(u8),
    UseSlot(u8),
    Gather,
    ClaimProvisions,
    ToggleRest,
    Open(Panel),
    Close(Panel),
    ClearSelection,
    /// 打开日志，预填一个 / 并聚焦输入框。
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
        let inventory = matches!(panel, P::Inventory | P::Body | P::Journal | P::Craft);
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
                    P::Inspection | P::Design | P::Craft | P::Settings | P::Journal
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
                if matches!(panel, P::Inventory | P::Craft | P::Body)
                    && self.world.is_some_and(|w| !w.demo) =>
            {
                StartCommand
            }
            C if panel == P::Craft => Open(P::Inventory),
            C if panel == P::Inventory && self.craft_available => Open(P::Craft),
            B if panel == P::Body => Open(P::Inventory),
            B if panel == P::Inventory && self.body_available => Open(P::Body),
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
            // 等待上下车回执时仍允许退出车辆面板，不转发驾驶和世界动作。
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
