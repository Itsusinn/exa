use egui::{vec2, Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use exa_client_runtime::{
    controller::Intent,
    input::{self, Edge, Key},
    Controller,
};

pub(crate) fn key_event(key: Key, shift: bool, edge: Edge) -> input::Event<'static> {
    input::Event::Key {
        physical: key,
        logical: key,
        edge,
        modifiers: input::Modifiers {
            shift,
            ..Default::default()
        },
    }
}

pub(crate) fn tap(game: &mut Controller, key: Key, shift: bool) -> Intent<'static> {
    let event = |edge| key_event(key, shift, edge);
    let intent = game.event(event(Edge::Press), false).intent.unwrap();
    assert!(game.event(event(Edge::Release), true).intent.is_none());
    intent
}

fn raw_key(key: egui::Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

pub(crate) fn key_press(key: egui::Key, shift: bool) -> Event {
    let modifiers = Modifiers {
        shift,
        ..Modifiers::NONE
    };
    raw_key(key, true, modifiers)
}

pub(crate) fn keys(key: egui::Key) -> Vec<Event> {
    vec![key_press(key, false), raw_key(key, false, Modifiers::NONE)]
}

pub(crate) fn select_all(pressed: bool) -> Event {
    let modifiers = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };
    raw_key(egui::Key::A, pressed, modifiers)
}

pub(crate) fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

pub(crate) fn scaled_input(
    pixels: [u32; 2],
    ratio: f32,
    time: f64,
    events: Vec<Event>,
) -> RawInput {
    let size = vec2(pixels[0] as f32, pixels[1] as f32) / ratio;
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(time),
        events,
        ..Default::default()
    };
    raw.viewports
        .get_mut(&raw.viewport_id)
        .unwrap()
        .native_pixels_per_point = Some(ratio);
    raw
}
