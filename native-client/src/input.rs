//! 窗口和回放共用的输入仲裁。进场、恢复焦点和关闭界面后，左击画面开始控制，
//! 再次左击才采掘。虚拟模式只改变本地状态。
//!
//! 宿主每次发布会话、焦点或界面变化时立即调用 [Input::sync]，包括同帧内的
//! 短暂座位等待。按顺序处理 [Input::event] 的结果，执行命令并同步实际打开的
//! 面板后再分发下一事件。B/J/E 可能打开失败，此时仍可控制世界。瞄准类命令
//! 使用事件当下的 [Input::view] 和当前展示的物品、修订。命中和提交归会话。
//!
//! 窗口和回放每显示帧取一次 [Input::take_frame]，按同名字段转为 PlayerInput，
//! 配对当前 scope 交给 Host::tick。宿主锁存 F/G 到首个 30 Hz 步，负责补步，
//! 并在轮询前后检查阶段、代次和座位等待。每次收到 [Output::release_controls]
//! 都要立即调用 Host::release_controls，下一事件重新取 scope。不能合并同帧焦点事件。

use std::collections::{HashMap, HashSet};

#[path = "input/shortcuts.rs"]
mod shortcuts;
pub use shortcuts::*;
#[cfg(test)]
#[path = "input/tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Native,
    Virtual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
}

/// 修饰键快照用于界面组合键。升降、冲刺单独跟踪左右物理键的按下和释放。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event<'a> {
    Key {
        physical: Key,
        logical: Key,
        edge: Edge,
        modifiers: Modifiers,
    },
    /// 仅传已提交的文本。快捷键已处理的同一按键不再派生文本（例如打开聊天的 /）。
    Text(&'a str),
    Button(Button, Edge),
    /// 原始相对位移，向右、向下为正，不随界面缩放。
    Motion {
        dx: f64,
        dy: f64,
    },
    /// 纵向滚动行数，向上为正。
    Wheel(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -0.10,
        }
    }
}

impl View {
    fn angles(yaw: f64, pitch: f64) -> Self {
        let yaw = yaw.rem_euclid(std::f64::consts::TAU) as f32;
        Self {
            yaw: if yaw >= std::f32::consts::TAU {
                0.0
            } else {
                yaw
            },
            pitch: pitch.clamp(-1.45, 1.45) as f32,
        }
    }
}

/// 仅在就绪时提供。新来源、新生命及复活时采纳出生朝向和快捷格，
/// 普通快照、纠正与上下车不覆盖本地即时转向。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct World {
    pub generation: u64,
    pub life_generation: u32,
    pub dead: bool,
    pub seat_pending: bool,
    pub demo: bool,
    pub spawn: View,
    pub selected_slot: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub focused: bool,
    pub world: Option<World>,
    pub panel: Panel,
    pub focus: Focus,
    pub route_active: bool,
    pub item_selected: bool,
    pub craft_available: bool,
    pub body_available: bool,
    pub frontier_available: bool,
}

impl Context {
    fn playable(self) -> bool {
        self.world.is_some_and(|w| !w.dead && !w.seat_pending)
    }

    fn can_capture(self) -> bool {
        self.focused && self.playable() && self.panel == Panel::None && self.focus == Focus::None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameInput {
    pub forward: f32,
    pub strafe: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub jump: bool,
    pub descend: bool,
    pub sprint: bool,
    pub attack: bool,
    pub pickup: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    Free,
    Pending(u64),
    Captured,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Request(u64),
    /// 只释放或撤销本次请求，防止旧回调释放新会话的光标。
    Release(u64),
}

#[must_use = "宿主需处理光标请求、取消铺管和输入命令"]
#[derive(Debug, Default, PartialEq)]
pub struct Output<'a> {
    pub cursor: Option<Cursor>,
    /// 即使是虚拟模式，也须让宿主丢弃之前交给它但尚未进入固定步的 F/G。
    pub release_controls: bool,
    pub cancel_route: bool,
    pub command: Option<Command<'a>>,
}

pub struct Input {
    mode: Mode,
    context: Context,
    capture: Capture,
    ticket: u64,
    view: View,
    sensitivity: f64,
    slot: u8,
    wheel: f64,
    // 已按下的物理键，以及该次按下是否获准控制移动。界面切换不能把旧按下变成移动。
    keys: HashMap<Key, bool>,
    buttons: HashSet<Button>,
    attack: bool,
    pickup: bool,
}

impl Input {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            context: Context::default(),
            capture: Capture::Free,
            ticket: 0,
            view: View::default(),
            sensitivity: 1.0,
            slot: 0,
            wheel: 0.0,
            keys: HashMap::new(),
            buttons: HashSet::new(),
            attack: false,
            pickup: false,
        }
    }

    pub fn set_sensitivity(&mut self, value: f64) {
        if value.is_finite() {
            self.sensitivity = value.clamp(0.5, 2.0);
        }
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn capture(&self) -> Capture {
        self.capture
    }

    /// 主动释放、系统丢失捕获或窗口关闭时调用。恢复焦点不会自动捕获。
    pub fn release(&mut self) -> Output<'static> {
        self.keys.clear();
        self.buttons.clear();
        self.attack = false;
        self.pickup = false;
        self.wheel = 0.0;
        let release_controls = self.capture != Capture::Free;
        let owned = self.mode == Mode::Native && release_controls;
        self.capture = Capture::Free;
        Output {
            cursor: owned.then_some(Cursor::Release(self.ticket)),
            release_controls,
            ..Output::default()
        }
    }

    pub fn sync(&mut self, next: Context) -> Output<'static> {
        let old = std::mem::replace(&mut self.context, next);
        let identity = |c: Context| c.world.map(|w| (w.generation, w.life_generation, w.dead));
        let changed = identity(old) != identity(next);
        let blur = old.focused && !next.focused;
        let mut out = Output::default();
        if changed {
            let world = next.world.unwrap_or_default();
            let View { yaw, pitch } = world.spawn;
            self.view = if yaw.is_finite() && pitch.is_finite() {
                View::angles(yaw.into(), pitch.into())
            } else {
                View::default()
            };
            self.slot = world.selected_slot.min(8);
        }
        if changed || blur || (!next.can_capture() && self.capture != Capture::Free) {
            out = self.release();
        }
        let opened = old.panel != next.panel && next.panel != Panel::None;
        out.cancel_route = old.route_active
            && (blur || changed || (opened && next.route_active) || !next.playable());
        if blur && next.panel == old.panel && old.panel.close_on_blur() {
            out.command = Some(Command::Close(old.panel));
        }
        out
    }

    /// 窗口按请求号回报。失败时保留自由光标，旧请求迟到成功时撤销旧锁定。
    pub fn capture_result(&mut self, ticket: u64, success: bool) -> Output<'static> {
        let mut out = Output::default();
        if self.mode == Mode::Native {
            if self.capture == Capture::Pending(ticket) {
                self.capture = if success {
                    Capture::Captured
                } else {
                    Capture::Free
                };
            } else if success && !(ticket == self.ticket && self.capture == Capture::Captured) {
                out.cursor = Some(Cursor::Release(ticket));
            }
        }
        out
    }

    /// 即使 UI 已消费，也传入释放事件以解除按键。系统合成的恢复按下不应重放。
    pub fn event<'a>(&mut self, event: Event<'a>, consumed: bool) -> Output<'a> {
        let mut out = Output::default();
        match event {
            Event::Key {
                physical,
                edge: Edge::Release,
                ..
            } => {
                self.keys.remove(&physical);
            }
            Event::Button(button, Edge::Release) => {
                self.buttons.remove(&button);
            }
            _ if consumed || !self.context.focused => {}
            Event::Key {
                physical,
                logical,
                edge: Edge::Press,
                modifiers,
            } => {
                if !self.keys.contains_key(&physical) {
                    out = self.key(physical, logical, modifiers);
                    let moving = self.capture == Capture::Captured
                        && !modifiers.alt
                        && !modifiers.meta
                        && out.command.is_none()
                        && !out.cancel_route;
                    self.keys.insert(physical, moving);
                }
            }
            Event::Text(text) if self.context.accepts_text() && !text.is_empty() => {
                out.command = Some(Command::Text(text));
            }
            Event::Button(button, Edge::Press) if self.buttons.insert(button) => {
                if self.capture == Capture::Captured {
                    out.command = match (self.context.route_active, button) {
                        (true, Button::Left) => None,
                        (true, Button::Right) => Some(Command::PipePoint),
                        (false, Button::Left) => Some(Command::Mine),
                        (false, Button::Right) => Some(Command::Place),
                    };
                } else if self.capture == Capture::Free
                    && self.context.can_capture()
                    && button == Button::Left
                {
                    match self.mode {
                        Mode::Virtual => self.capture = Capture::Captured,
                        Mode::Native => {
                            self.ticket = self.ticket.wrapping_add(1);
                            self.capture = Capture::Pending(self.ticket);
                            out.cursor = Some(Cursor::Request(self.ticket));
                        }
                    }
                }
            }
            Event::Motion { dx, dy }
                if self.capture == Capture::Captured && dx.is_finite() && dy.is_finite() =>
            {
                let rate = 0.0025 * self.sensitivity;
                self.view = View::angles(
                    self.view.yaw as f64 + dx * rate,
                    self.view.pitch as f64 - dy * rate,
                );
            }
            Event::Wheel(lines) if self.capture == Capture::Captured && lines.is_finite() => {
                let total = self.wheel + lines;
                self.wheel = total.fract();
                if total.abs() >= 1.0 {
                    let slot = (self.slot as i32 - (total.trunc() % 9.0) as i32).rem_euclid(9);
                    out = self.select(slot as u8);
                }
            }
            _ => {}
        }
        out
    }

    pub(crate) fn set_slot(&mut self, slot: u8) {
        self.slot = slot;
    }

    fn select(&mut self, slot: u8) -> Output<'static> {
        self.slot = slot;
        Output {
            command: Some(Command::SelectSlot(slot)),
            cancel_route: self.context.route_active,
            ..Output::default()
        }
    }

    /// 每显示帧交付一次，取走本帧 F/G 边沿，保留持续按键和朝向。
    /// 界面打开时交付中性输入。未就绪、死亡及等待座位时交付 None。
    pub fn take_frame(&mut self) -> Option<FrameInput> {
        if !self.context.playable() {
            return None;
        }
        let mut step = FrameInput {
            yaw: self.view.yaw,
            pitch: self.view.pitch,
            ..FrameInput::default()
        };
        if self.capture == Capture::Captured {
            use Direction::*;
            use Key::*;
            let down = |key| self.keys.get(&key) == Some(&true);
            let held = |a, b| down(a) || down(b);
            let axis =
                |positive: bool, negative: bool| (i8::from(positive) - i8::from(negative)) as f32;
            step.forward = axis(held(W, Arrow(Up)), held(S, Arrow(Down)));
            step.strafe = axis(held(D, Arrow(Right)), held(A, Arrow(Left)));
            step.jump = down(Space);
            step.descend = held(ShiftLeft, ShiftRight);
            step.sprint = held(CtrlLeft, CtrlRight);
            step.attack = std::mem::take(&mut self.attack);
            step.pickup = std::mem::take(&mut self.pickup);
        }
        Some(step)
    }
}
