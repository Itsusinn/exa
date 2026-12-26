//! Decode an entire batch before sending any virtual input to the controller.
use super::{state, transport::Outcome};
use crate::controls::{Controls, SystemPointer};
use exa_client_runtime::input::{Button, Direction, Edge, Event, Key, Modifiers};
use serde_json::{json, Value};

const MAX_EVENTS: usize = 256;

pub(super) fn tool() -> Value {
    json!({
        "name":"exa_input",
        "description":"Send virtual key or button edges, relative motion (dx,dy), wheel lines or text through the game controls. Use exa_ui for absolute UI input.",
        "inputSchema":{
            "type":"object","required":["events"],"additionalProperties":false,
            "properties":{"events":{
                "type":"array","maxItems":MAX_EVENTS,
                "items":{"type":"object","required":["type"],"properties":{
                    "type":{"type":"string","enum":["key","button","motion","wheel","text"]},
                    "key":{"type":"string"},"button":{"type":"string","enum":["left","right"]},
                    "edge":{"type":"string","enum":["press","release","repeat","down","up"]},
                    "modifiers":{"type":"object","properties":{
                        "ctrl":{"type":"boolean"},"shift":{"type":"boolean"},
                        "alt":{"type":"boolean"},"meta":{"type":"boolean"}
                    }},
                    "dx":{"type":"number"},"dy":{"type":"number"},
                    "lines":{"type":"number"},"text":{"type":"string"}
                }}
            }}
        }
    })
}

pub(super) fn send(args: &Value, controls: &mut Controls, pointer: &SystemPointer<'_>) -> Outcome {
    let events = args
        .get("events")
        .and_then(Value::as_array)
        .ok_or_else(|| "events must be an array".to_owned())?;
    if events.len() > MAX_EVENTS {
        return Err(format!("at most {MAX_EVENTS} events per call"));
    }
    let parsed = events
        .iter()
        .map(parse_event)
        .collect::<Result<Vec<_>, _>>()?;
    let mut handled = 0_u32;
    for event in parsed {
        if controls.mcp_event(event, pointer) {
            handled += 1;
        }
    }
    Ok(json!({"accepted":events.len(),"handled":handled,"state":state(controls)}))
}

fn parse_event(value: &Value) -> Result<Event<'_>, String> {
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let number = |name: &str| {
        value[name]
            .as_f64()
            .filter(|v| (*v as f32).is_finite())
            .ok_or_else(|| format!("{kind}.{name} must be a finite number"))
    };
    match kind {
        "key" => {
            let key = parse_key(value.get("key").and_then(Value::as_str).unwrap_or_default())?;
            let edge = parse_edge(value.get("edge").and_then(Value::as_str).unwrap_or("press"))?;
            let modifiers = value
                .get("modifiers")
                .map(parse_modifiers)
                .unwrap_or_default();
            Ok(Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers,
            })
        }
        "button" => {
            let button = match value
                .get("button")
                .and_then(Value::as_str)
                .unwrap_or("left")
            {
                "left" => Button::Left,
                "right" => Button::Right,
                other => return Err(format!("unknown button {other}")),
            };
            Ok(Event::Button(
                button,
                parse_edge(value.get("edge").and_then(Value::as_str).unwrap_or("press"))?,
            ))
        }
        "motion" => Ok(Event::Motion {
            dx: number("dx")?,
            dy: number("dy")?,
        }),
        "wheel" => Ok(Event::Wheel(number("lines")?)),
        "text" => Ok(Event::Text(
            value
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )),
        other => Err(format!("unknown input event {other}")),
    }
}

fn parse_edge(value: &str) -> Result<Edge, String> {
    match value {
        "press" | "down" => Ok(Edge::Press),
        "release" | "up" => Ok(Edge::Release),
        "repeat" => Ok(Edge::Repeat),
        other => Err(format!("unknown edge {other}")),
    }
}

fn parse_modifiers(value: &Value) -> Modifiers {
    Modifiers {
        shift: value.get("shift").and_then(Value::as_bool).unwrap_or(false),
        ctrl: value.get("ctrl").and_then(Value::as_bool).unwrap_or(false),
        alt: value.get("alt").and_then(Value::as_bool).unwrap_or(false),
        meta: value.get("meta").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn parse_key(value: &str) -> Result<Key, String> {
    let key = match value.to_ascii_lowercase().as_str() {
        "space" => Key::Space,
        "slash" | "/" => Key::Slash,
        "escape" | "esc" => Key::Escape,
        "tab" => Key::Tab,
        "enter" => Key::Enter,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "f6" => Key::F6,
        "shiftleft" => Key::ShiftLeft,
        "shiftright" => Key::ShiftRight,
        "ctrlleft" => Key::CtrlLeft,
        "ctrlright" => Key::CtrlRight,
        "up" | "arrowup" => Key::Arrow(Direction::Up),
        "down" | "arrowdown" => Key::Arrow(Direction::Down),
        "left" | "arrowleft" => Key::Arrow(Direction::Left),
        "right" | "arrowright" => Key::Arrow(Direction::Right),
        digit if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
            Key::Digit(digit.parse().unwrap())
        }
        other => Key::bind_key(&other.to_ascii_uppercase())
            .ok_or_else(|| format!("unknown key {other}"))?,
    };
    Ok(key)
}

pub(super) fn window(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
) -> Outcome {
    match args["action"].as_str() {
        Some("focus") => {
            controls.focus(
                args["focused"]
                    .as_bool()
                    .ok_or("focused must be a boolean")?,
                pointer,
            );
            Ok(state(controls))
        }
        Some("resize") => {
            let dimension = |key: &str, min: u64| {
                args[key]
                    .as_u64()
                    .filter(|n| (min..=4096).contains(n))
                    .map(|v| v as u32)
                    .ok_or_else(|| format!("invalid {key}"))
            };
            let size =
                winit::dpi::PhysicalSize::new(dimension("width", 320)?, dimension("height", 240)?);
            let _ = pointer.0.request_inner_size(size);
            Ok(json!({"requested":[size.width,size.height]}))
        }
        _ => Err("expected focus or resize".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keys_edges_and_text_without_leaking() {
        assert_eq!(parse_key("W").expect("w"), Key::W);
        assert_eq!(parse_key("t").expect("tasks"), Key::T);
        for letter in 'a'..='z' {
            let name = letter.to_string();
            assert_eq!(
                parse_key(&name).unwrap().bind_name().unwrap(),
                name.to_ascii_uppercase()
            );
        }
        assert_eq!(
            parse_key("arrowleft").expect("left"),
            Key::Arrow(Direction::Left)
        );
        assert_eq!(parse_key("7").expect("digit"), Key::Digit(7));
        assert_eq!(parse_edge("down").expect("edge"), Edge::Press);
        assert_eq!(parse_edge("up").expect("edge"), Edge::Release);
        assert_eq!(parse_edge("repeat").expect("edge"), Edge::Repeat);
        assert!(parse_key("unknown").is_err());
        assert!(parse_edge("unknown").is_err());
        let value = json!({"type":"text", "text":"hello"});
        assert!(matches!(
            parse_event(&value).expect("text"),
            Event::Text("hello")
        ));
    }
}
