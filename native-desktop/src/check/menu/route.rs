use super::{
    input::{Input, NAME, PREEDIT},
    RESIZED,
};
use anyhow::{ensure, Context, Result};
use exa_native_client::{
    input::Panel,
    settings::{Settings, UiScale},
};
use exa_native_ui::{egui::Shape, Action, Output};
use winit::keyboard::NamedKey;

pub(super) const LARGE: [u32; 2] = [1280, 800];
pub(super) const SHOTS: [&str; 6] = [
    "home.png",
    "river.png",
    "single.png",
    "multiplayer.png",
    "settings.png",
    "small.png",
];

/// 读取最后一遍实际布局的字形。不记录任意文本或把控件位置写死在脚本里。
#[derive(Default)]
pub(crate) struct Layout {
    multiplayer: Option<[f32; 2]>,
    exit: Option<[f32; 2]>,
    pub preedit: bool,
    pub committed: bool,
    pub percent: bool,
    pub home_labels: usize,
}

impl Layout {
    pub fn inspect(out: &Output) -> Self {
        let mut layout = Self::default();
        for clipped in &out.full.shapes {
            let Shape::Text(text) = &clipped.shape else {
                continue;
            };
            let center = text.pos + text.galley.size() * 0.5;
            if !clipped.clip_rect.contains(center) {
                continue;
            }
            let pos = center.to_vec2() * out.full.pixels_per_point;
            let pixel = [pos.x, pos.y];
            let label = text.galley.text();
            if matches!(label, "单人游戏" | "多人游戏" | "设置" | "退出游戏") {
                layout.home_labels += 1;
            }
            match label {
                "多人游戏" => layout.multiplayer = Some(pixel),
                "退出游戏" => layout.exit = Some(pixel),
                PREEDIT => layout.preedit = true,
                NAME => layout.committed = true,
                "100%" => layout.percent = true,
                _ => {}
            }
        }
        layout
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Stage {
    #[default]
    Focus,
    Home,
    River,
    Down,
    Up,
    OpenSingle,
    Single,
    BackSingle,
    MultiplayerButton,
    MultiplayerPress,
    OpenMulti,
    Server,
    Name,
    Selected,
    Composing,
    Multi,
    BackMulti,
    ToSettings,
    SettingsButton,
    OpenSettings,
    Auto,
    Saving,
    Settings,
    Resizing,
    BackSettings,
    Small,
    ExitPress,
    Exiting,
    Done,
}

#[derive(Default)]
pub(super) struct Route {
    pub stage: Stage,
    stable: Option<f32>,
    last: f32,
}

impl Route {
    pub fn shot(&self, size: [u32; 2]) -> Option<&'static str> {
        use Stage::*;
        let index = match self.stage {
            Home => 0,
            River => 1,
            Single => 2,
            Multi => 3,
            Settings => 4,
            Small => 5,
            _ => return None,
        };
        let expected = if index == 5 { RESIZED } else { LARGE };
        let delay = if index == 1 { 1. } else { 0.2 };
        (size == expected && self.last - self.stable? >= delay).then_some(SHOTS[index])
    }

    /// 只允许预期的设置保存和退出进入宿主。即使误点世界按钮也不能启动会话。
    pub fn action(&self, action: Option<&Action>, settings: &Settings) -> Result<&'static str> {
        match (self.stage, action) {
            (Stage::Saving, Some(Action::Settings(next))) => {
                ensure!(settings.scale == UiScale::Auto);
                let mut expected = settings.clone();
                expected.scale = UiScale::Percent100;
                ensure!(*next == expected);
                Ok("Settings")
            }
            (Stage::Exiting, Some(Action::RequestExit)) => Ok("RequestExit"),
            (Stage::Saving | Stage::Exiting, _) => anyhow::bail!("缺少预期的保存或退出操作"),
            (_, None) => Ok("None"),
            _ => anyhow::bail!("拒绝派发意外菜单操作"),
        }
    }

    /// 每个输入批次最早在下一帧生效。切页后先等新页实际布局，再读取焦点和坐标。
    pub fn advance(
        &mut self,
        size: [u32; 2],
        seconds: f32,
        page: Panel,
        label: Option<&str>,
        layout: &Layout,
        saved: bool,
    ) -> Result<Option<Input>> {
        use Input::{Key, Press, Release};
        use NamedKey::{ArrowDown, ArrowRight, ArrowUp, Enter, Escape, Tab};
        use Panel::{Home as Main, Multiplayer, Settings as Prefs, SinglePlayer};
        use Stage::*;
        ensure!(seconds.is_finite() && seconds >= self.last);
        ensure!(saved == self.shot(size).is_some());
        self.last = seconds;
        let state = (page, label);
        let (next, input) = match self.stage {
            Focus => (Home, Some(Input::Focus)),
            Home | River | Small => {
                ensure!(page == Main && layout.home_labels == 4);
                if self.stage != Small {
                    ensure!(label == Some("单人游戏"));
                }
                if !saved {
                    self.stable.get_or_insert(seconds);
                    return Ok(None);
                }
                match self.stage {
                    Home => (River, None),
                    River => (Down, Some(Key(ArrowDown))),
                    _ => (ExitPress, Some(Press(layout.exit.context("缺少退出按钮")?))),
                }
            }
            Down if state == (Main, Some("多人游戏")) => (Up, Some(Key(ArrowUp))),
            Up if state == (Main, Some("单人游戏")) => (OpenSingle, Some(Key(Enter))),
            OpenSingle if page == SinglePlayer => (Single, None),
            Single | Multi | Settings => {
                match self.stage {
                    Single => ensure!(state == (SinglePlayer, Some("沙盒世界"))),
                    Multi => {
                        ensure!(state == (Multiplayer, Some("玩家名称")));
                        ensure!(layout.committed && !layout.preedit, "玩家名称提交不唯一");
                    }
                    _ => ensure!(page == Prefs && layout.percent),
                }
                if !saved {
                    self.stable.get_or_insert(seconds);
                    return Ok(None);
                }
                match self.stage {
                    Single => (BackSingle, Some(Key(Escape))),
                    Multi => (BackMulti, Some(Key(Escape))),
                    _ => (Resizing, Some(Input::Resize)),
                }
            }
            BackSingle if page == Main => (MultiplayerButton, None),
            MultiplayerButton if page == Main => (
                MultiplayerPress,
                Some(Press(layout.multiplayer.context("缺少多人按钮")?)),
            ),
            MultiplayerPress if page == Main => (OpenMulti, Some(Release)),
            OpenMulti if page == Multiplayer => (Server, None),
            Server if state == (Multiplayer, Some("服务器地址与端口")) => {
                (Name, Some(Key(Tab)))
            }
            Name if state == (Multiplayer, Some("玩家名称")) => {
                (Selected, Some(Input::SelectAll))
            }
            Selected if state == (Multiplayer, Some("玩家名称")) => {
                (Composing, Some(Input::Preedit))
            }
            Composing if layout.preedit && !layout.committed => (Multi, Some(Input::Commit)),
            BackMulti if page == Main => (ToSettings, None),
            ToSettings if state == (Main, Some("多人游戏")) => {
                (SettingsButton, Some(Key(ArrowDown)))
            }
            SettingsButton if state == (Main, Some("设置")) => (OpenSettings, Some(Key(Enter))),
            OpenSettings if page == Prefs => (Auto, None),
            Auto if state == (Prefs, Some("界面缩放")) => (Saving, Some(Key(ArrowRight))),
            Saving if page == Prefs => (Settings, None),
            Resizing if page == Prefs && size != RESIZED => return Ok(None),
            Resizing if page == Prefs => (BackSettings, Some(Key(Escape))),
            BackSettings if page == Main => (Small, None),
            ExitPress if page == Main => (Exiting, Some(Release)),
            Exiting if page == Panel::None => (Done, None),
            stage => anyhow::bail!("菜单步骤 {stage:?} 的页面或焦点异常 {state:?}"),
        };
        self.stable = (next == River).then_some(seconds);
        self.stage = next;
        Ok(input)
    }
}
