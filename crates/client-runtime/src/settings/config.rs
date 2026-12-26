//! Text subset of ConfigFile. Read and write known Variant types. Preserve other fields verbatim,
//! including multiline arrays, dictionaries, quoted semicolons and comments, without creating Godot objects.
use super::{invalid, Antialiasing, Particles, Preset, Quality, Settings, Shadow, UiScale};
use std::{collections::BTreeMap, io, ops::Range};

pub(super) struct Document<'a> {
    text: &'a str,
    fields: BTreeMap<(&'a str, &'a str), Range<usize>>,
    ends: BTreeMap<&'a str, usize>,
}

impl<'a> Document<'a> {
    pub fn parse(text: &'a str) -> io::Result<Self> {
        if text.contains('\0') {
            return Err(invalid("NUL byte in settings file"));
        }
        let mut fields = BTreeMap::new();
        let mut ends = BTreeMap::new();
        let mut section = "";
        let mut offset = if text.starts_with('\u{feff}') { 3 } else { 0 };
        while offset < text.len() {
            let start = offset;
            let line = text[start..].split_inclusive('\n').next().unwrap();
            offset += line.len();
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            let bad = || {
                invalid(format!(
                    "invalid syntax on line {}",
                    text[..start].lines().count() + 1
                ))
            };
            if let Some(header) = trimmed.strip_prefix('[') {
                let (name, tail) = header.split_once(']').ok_or_else(bad)?;
                if !tail.trim().is_empty() && !tail.trim_start().starts_with(';') {
                    return Err(bad());
                }
                ends.insert(section, start);
                section = name.trim();
                continue;
            }
            let (key, rest) = line.split_once('=').ok_or_else(bad)?;
            let key = key.trim();
            if key.is_empty() || key.contains([';', '[', ']']) {
                return Err(bad());
            }
            let value_start = offset - rest.trim_start().len();
            if rest.trim().is_empty() {
                return Err(bad());
            }
            let len = variant_len(&text[value_start..]).ok_or_else(bad)?;
            let end = value_start + len;
            if fields.insert((section, key), value_start..end).is_some() {
                return Err(invalid(format!("duplicate setting [{section}] {key}")));
            }
            offset = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
        }
        ends.insert(section, text.len());
        Ok(Self { text, fields, ends })
    }

    fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.fields
            .get(&(section, key))
            .map(|r| &self.text[r.clone()])
    }

    pub fn settings(&self) -> io::Result<Settings> {
        let mut s = Settings::default();
        let boolean = |section, key, default| match self.get(section, key) {
            None => Ok(default),
            Some("true") => Ok(true),
            Some("false") => Ok(false),
            _ => Err(invalid(format!("[{section}] {key} requires a boolean"))),
        };
        let number = |section, key, default| match self.get(section, key) {
            None => Ok(default),
            Some(v) => v
                .parse::<f64>()
                .map_err(|_| invalid(format!("[{section}] {key} requires a number"))),
        };
        s.scale = match self.get("interface", "scale_percent") {
            Some("100") => UiScale::Percent100,
            Some("110") => UiScale::Percent110,
            Some("125") => UiScale::Percent125,
            _ => UiScale::Auto,
        };
        s.motion = boolean("interface", "motion", s.motion)?;
        s.survival_tutorial_complete = boolean("interface", "survival_tutorial_complete", false)?;
        s.ui_sound = boolean("audio", "ui_sound", s.ui_sound)?;
        s.world_muted = boolean("audio", "world_muted", s.world_muted)?;
        s.fullscreen = boolean("video", "fullscreen", s.fullscreen)?;
        s.set_fov(number("video", "fov", s.fov)?)?;
        s.set_world_volume(number("audio", "world_volume", s.world_volume)?)?;
        s.set_sensitivity(number("input", "sensitivity", s.sensitivity)?)?;
        s.bindings =
            crate::input::Bindings::load(|id| self.get("bindings", id)).unwrap_or_default();
        let active = self.quality("video");
        let preset = match self.get("video", "quality") {
            Some("\"low\"") => Preset::Low,
            Some("\"medium\"") => Preset::Medium,
            None | Some("\"high\"") => Preset::High,
            Some("\"ultra\"") => Preset::Ultra,
            _ => Preset::Custom,
        };
        if preset.values() == Some(active) {
            s.select(preset);
            if self.ends.contains_key("custom_quality") {
                s.custom = Some(self.quality("custom_quality"));
            }
        } else {
            // Older versions stored individual options. Explicit values override conflicting preset names.
            s.customize(active);
        }
        Ok(s)
    }

    fn quality(&self, section: &str) -> Quality {
        // Match quality.gd. Default mistyped or invalid options to high without overriding other fields from the preset.
        let mut q = Quality::HIGH;
        let get = |key| self.get(section, key);
        q.antialiasing = match get("antialiasing") {
            Some("\"off\"") => Antialiasing::Off,
            Some("\"fxaa\"") => Antialiasing::Fxaa,
            Some("\"msaa2\"") => Antialiasing::Msaa2,
            Some("\"taa\"") => Antialiasing::Taa,
            _ => Antialiasing::Msaa4,
        };
        q.gi = get("gi") != Some("false");
        q.shadow = match get("shadow") {
            Some("0") => Shadow::Low,
            Some("1") => Shadow::Medium,
            Some("3") => Shadow::Ultra,
            _ => Shadow::High,
        };
        q.particles = match get("particles") {
            Some("0") => Particles::Sparse,
            Some("1") => Particles::Medium,
            _ => Particles::Full,
        };
        q
    }

    pub fn encode(&self, s: &Settings) -> String {
        let mut fields = vec![
            ("interface", "scale_percent", (s.scale as u8).to_string()),
            ("interface", "motion", s.motion.to_string()),
            (
                "interface",
                "survival_tutorial_complete",
                s.survival_tutorial_complete.to_string(),
            ),
            ("audio", "ui_sound", s.ui_sound.to_string()),
            ("input", "sensitivity", format!("{:?}", s.sensitivity)),
            ("video", "fov", format!("{:?}", s.fov)),
            ("video", "fullscreen", s.fullscreen.to_string()),
            (
                "video",
                "quality",
                format!(
                    "{:?}",
                    ["low", "medium", "high", "ultra", "custom"][s.preset as usize]
                ),
            ),
            ("audio", "world_volume", format!("{:?}", s.world_volume)),
            ("audio", "world_muted", s.world_muted.to_string()),
        ];
        for action in crate::input::ACTIONS {
            let key = s.bindings.key(action.default).bind_name().unwrap();
            fields.push(("bindings", action.id, format!("{key:?}")));
        }
        let mut quality = |section, q: Quality| {
            let aa = ["off", "fxaa", "msaa2", "msaa4", "taa"][q.antialiasing as usize];
            fields.push((section, "antialiasing", format!("{aa:?}")));
            fields.push((section, "gi", q.gi.to_string()));
            fields.push((section, "shadow", (q.shadow as u8).to_string()));
            fields.push((section, "particles", (q.particles as u8).to_string()));
        };
        quality("video", s.quality());
        if let Some(q) = s.custom {
            quality("custom_quality", q);
        }
        self.edit(fields)
    }

    pub fn complete_tutorial(&self) -> String {
        self.edit([("interface", "survival_tutorial_complete", "true".into())])
    }

    fn edit(
        &self,
        fields: impl IntoIterator<Item = (&'static str, &'static str, String)>,
    ) -> String {
        let newline = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut edits = Vec::new();
        let mut missing = BTreeMap::<_, String>::new();
        for (section, key, value) in fields {
            if let Some(range) = self.fields.get(&(section, key)) {
                edits.push((range.clone(), value));
            } else {
                missing
                    .entry(section)
                    .or_default()
                    .push_str(&format!("{key}={value}{newline}"));
            }
        }
        // Complete existing sections before appending new sections at the same offset.
        let mut extra = String::new();
        for (section, values) in missing {
            if let Some(&end) = self.ends.get(section) {
                let prefix = if self.text[..end].ends_with('\n') {
                    ""
                } else {
                    newline
                };
                edits.push((end..end, format!("{prefix}{values}")));
            } else {
                extra.push_str(&format!("{newline}[{section}]{newline}{values}"));
            }
        }
        edits.sort_by_key(|(range, _)| range.start);
        let mut out = String::new();
        let mut pos = 0;
        for (range, value) in edits {
            out.push_str(&self.text[pos..range.start]);
            out.push_str(&value);
            pos = range.end;
        }
        out.push_str(&self.text[pos..]);
        if out.is_empty() {
            out.push_str(extra.trim_start());
        } else {
            out.push_str(&extra);
        }
        out
    }
}

// Scan one value at a time to avoid rewriting known-looking settings within unknown multiline values.
fn variant_len(text: &str) -> Option<usize> {
    let mut expected = Vec::new();
    let mut quoted = false;
    let mut escaped = false;
    let mut comment = false;
    let mut end = text.len();
    for (i, c) in text.char_indices() {
        if comment {
            if c == '\n' {
                comment = false;
            }
        } else if escaped {
            escaped = false;
        } else if quoted {
            match c {
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
        } else {
            match c {
                '"' => quoted = true,
                ';' | '\n' if expected.is_empty() => {
                    end = i;
                    break;
                }
                ';' => comment = true,
                '(' => expected.push(')'),
                '{' => expected.push('}'),
                '[' => expected.push(']'),
                ')' | '}' | ']' if expected.pop() != Some(c) => return None,
                _ => {}
            }
        }
    }
    let value = text[..end].trim_end();
    if quoted || !expected.is_empty() || value.is_empty() {
        return None;
    }
    // Distinguish valid but unsuitable values such as shadow=1.0 from invalid tokens such as gi=tru.
    // Check only composite Variant structure and return the original text to its owner.
    let scalar = matches!(value, "true" | "false" | "null" | "nil")
        || value.parse::<f64>().is_ok()
        || (value.ends_with('"') && value.starts_with(['"', '&', '^']));
    (scalar || value.ends_with([')', ']', '}'])).then_some(value.len())
}
