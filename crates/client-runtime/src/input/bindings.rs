//! World bindings use stable names in settings. Menu navigation and text editing are independent.
use super::Key;
use Key::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: &'static str,
    pub label: &'static str,
    pub default: Key,
}

const fn binding(id: &'static str, label: &'static str, default: Key) -> Binding {
    Binding { id, label, default }
}

pub const ACTIONS: [Binding; 17] = [
    binding("forward", "前进", W),
    binding("back", "后退", S),
    binding("left", "向左", A),
    binding("right", "向右", D),
    binding("jump", "跳跃 / 飞行上升", Space),
    binding("melee", "近战", F),
    binding("pickup", "拾取", G),
    binding("interact", "开箱 / 查看设备", E),
    binding("use_item", "使用食水", U),
    binding("gather", "饮水 / 采果", H),
    binding("provisions", "领取补给", K),
    binding("rest", "短休", Z),
    binding("frontier", "车辆与居民", V),
    binding("rotate", "旋转设备", R),
    binding("pipe", "铺管", P),
    binding("build", "建造规格", B),
    binding("design", "蒸馏设计", J),
];

const LETTERS: [Key; 26] = [
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
];

impl Key {
    pub fn bind_name(self) -> Option<&'static str> {
        if self == Space {
            return Some("Space");
        }
        let i = LETTERS.iter().position(|k| *k == self)?;
        Some(&"ABCDEFGHIJKLMNOPQRSTUVWXYZ"[i..i + 1])
    }

    pub fn bind_key(name: &str) -> Option<Self> {
        match name.as_bytes() {
            [n @ b'A'..=b'Z'] => Some(LETTERS[(n - b'A') as usize]),
            b"Space" => Some(Space),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bindings([Key; ACTIONS.len()]);

impl Default for Bindings {
    fn default() -> Self {
        Self(ACTIONS.map(|a| a.default))
    }
}

impl Bindings {
    pub(crate) fn load<'a>(get: impl Fn(&'static str) -> Option<&'a str>) -> Option<Self> {
        let mut keys = Self::default();
        for (i, action) in ACTIONS.iter().enumerate() {
            if let Some(name) = get(action.id) {
                keys.0[i] = Key::bind_key(name.strip_prefix('"')?.strip_suffix('"')?)?;
            }
            if keys.0[..i].contains(&keys.0[i]) {
                return None;
            }
        }
        Some(keys)
    }

    pub fn key(&self, default: Key) -> Key {
        ACTIONS
            .iter()
            .position(|a| a.default == default)
            .map_or(default, |i| self.0[i])
    }

    pub fn assign(&mut self, action: Binding, key: Key) -> Result<(), &'static str> {
        if key.bind_name().is_none() {
            return Err("请按 A–Z 或空格键");
        }
        let i = ACTIONS
            .iter()
            .position(|a| *a == action)
            .ok_or("未知操作")?;
        if let Some(other) = self.0.iter().position(|k| *k == key) {
            if other != i {
                return Err(ACTIONS[other].label);
            }
        }
        self.0[i] = key;
        Ok(())
    }

    /// Translate only captured gameplay. Suppress a vacated default even when another key now owns that action.
    pub(super) fn action(&self, key: Key) -> Key {
        if let Some(i) = self.0.iter().position(|k| *k == key) {
            ACTIONS[i].default
        } else if ACTIONS.iter().any(|a| a.default == key) {
            Other(0)
        } else {
            key
        }
    }

    /// Only apply to authored world key prompts, never to chat, telemetry or user text.
    pub fn hint(&self, text: &str) -> String {
        if *self == Self::default() {
            return text.to_owned();
        }
        let mut result = String::new();
        let separator = |c: char| {
            c.is_whitespace() || matches!(c, '，' | '。' | '、' | '（' | '）' | '/' | '·')
        };
        for token in text.split_inclusive(separator) {
            let word = token.trim_end_matches(separator);
            if word == "WASD" {
                let keys = [W, A, S, D].map(|k| self.key(k).bind_name().unwrap());
                result.push_str(&keys.join(if keys.contains(&"Space") { " / " } else { "" }));
            } else if let Some(key) = Key::bind_key(word) {
                result.push_str(self.key(key).bind_name().unwrap());
            } else {
                result.push_str(word);
            }
            result.push_str(&token[word.len()..]);
        }
        result
    }
}
