use crate::{
    controls::{Controls, SystemPointer},
    ui::UiAction,
};
use exa_native_ui::egui::pos2;
use serde_json::{json, Value};

pub(super) fn tool() -> Value {
    json!({
        "name":"exa_ui",
        "description":"Inspect the presented UI or queue virtual UI input. Targets include visible text. Click, move and scroll use physical x/y pixels. Scroll uses signed lines (positive up). Text requires a focused editor. Wait for a fresh frame after input.",
        "inputSchema":{
            "type":"object","additionalProperties":false,"required":["action"],
            "properties":{
                "action":{"type":"string","enum":["inspect","click","move","scroll","text"]},
                "x":{"type":"number","minimum":0},"y":{"type":"number","minimum":0},
                "lines":{"type":"number"},"text":{"type":"string","minLength":1}
            }
        }
    })
}

pub(super) fn call(
    args: &Value,
    controls: &mut Controls,
    pointer: &SystemPointer<'_>,
) -> Result<Value, String> {
    let fields = args.as_object().ok_or("expected UI arguments")?;
    if fields
        .keys()
        .any(|k| !matches!(k.as_str(), "action" | "x" | "y" | "lines" | "text"))
    {
        return Err("unsupported UI argument".into());
    }
    let number = |name: &str| {
        args[name]
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("{name} must be a finite number"))
    };
    let position = || -> Result<_, String> { Ok(pos2(number("x")?, number("y")?)) };
    let action = match args["action"].as_str() {
        Some("inspect") => UiAction::Inspect,
        Some("click") => UiAction::Click(position()?),
        Some("move") => UiAction::Move(position()?),
        Some("scroll") => {
            let lines = number("lines")?;
            let speed = controls
                .ui
                .context
                .options(|o| o.input_options.line_scroll_speed);
            if !(lines * speed).is_finite() {
                return Err("scroll delta is too large".into());
            }
            UiAction::Scroll(position()?, lines)
        }
        Some("text") => {
            let text = args["text"]
                .as_str()
                .filter(|s| !s.is_empty() && !s.contains(char::is_control))
                .ok_or("text must be non-empty and contain no control characters")?;
            UiAction::Text(text.to_owned())
        }
        _ => return Err("unknown UI action".into()),
    };
    let window = pointer.0;
    if window.is_minimized().unwrap_or(false) {
        return Err("window is minimized".into());
    }
    controls.ui.virtual_ui(
        &controls.game,
        window.inner_size().into(),
        window.scale_factor(),
        action,
    )
}
