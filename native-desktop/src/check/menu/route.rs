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

/// Read final-pass glyphs without recording arbitrary text or hardcoding control positions.
#[derive(Default)]
pub(crate) struct Layout {
    multiplayer: Option<[f32; 2]>,
    exit: Option<[f32; 2]>,
    pub preedit: bool,
    pub committed: bool,
    pub percent: bool,
    pub home_labels: usize,
    full_title: Option<Panel>,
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
            if clipped
                .clip_rect
                .contains_rect(text.galley.rect.translate(text.pos.to_vec2()))
            {
                match label {
                    "单人游戏" => layout.full_title = Some(Panel::SinglePlayer),
                    "多人游戏" => layout.full_title = Some(Panel::Multiplayer),
                    "设置" => layout.full_title = Some(Panel::Settings),
                    _ => {}
                }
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

    /// Forward only expected preference saves and exit. Even accidental world clicks cannot start sessions.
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
            (Stage::Saving | Stage::Exiting, _) => {
                anyhow::bail!("Expected save or exit action missing")
            }
            (_, None) => Ok("None"),
            _ => anyhow::bail!("Refusing unexpected menu action"),
        }
    }

    /// Input takes effect no earlier than next frame. Wait for actual layout before reading new page focus and positions.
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
                    ensure!(label == Some("单人游戏"), "Expected focus on single player");
                }
                if !saved {
                    self.stable.get_or_insert(seconds);
                    return Ok(None);
                }
                match self.stage {
                    Home => (River, None),
                    River => (Down, Some(Key(ArrowDown))),
                    _ => (
                        ExitPress,
                        Some(Press(layout.exit.context("Missing exit button")?)),
                    ),
                }
            }
            Down if state == (Main, Some("多人游戏")) => (Up, Some(Key(ArrowUp))),
            Up if state == (Main, Some("单人游戏")) => (OpenSingle, Some(Key(Enter))),
            OpenSingle if page == SinglePlayer => (Single, None),
            Single | Multi | Settings => {
                ensure!(
                    layout.home_labels == 1 && layout.full_title == Some(page),
                    "Missing or clipped menu title on {page:?}"
                );
                match self.stage {
                    Single => ensure!(
                        state == (SinglePlayer, Some("沙盒世界")),
                        "Expected sandbox selection"
                    ),
                    Multi => {
                        ensure!(
                            state == (Multiplayer, Some("玩家名称")),
                            "Expected player name focus"
                        );
                        ensure!(
                            layout.committed && !layout.preedit,
                            "Expected one player name submission"
                        );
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
                Some(Press(
                    layout.multiplayer.context("Missing multiplayer button")?,
                )),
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
            stage => anyhow::bail!("Unexpected page or focus in menu step {stage:?}: {state:?}"),
        };
        self.stable = (next == River).then_some(seconds);
        self.stage = next;
        Ok(input)
    }
}
