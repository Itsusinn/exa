//! A press belongs to the control in the last layout. Resolve it once after all
//! egui passes, using the final hit list and the click from the first pass.
use egui::{Event, PointerButton, Rect};

#[derive(Default)]
pub(crate) enum Activation<T> {
    #[default]
    Idle,
    Held(T),
    Released(Option<T>),
    Queued(T),
    Conflict,
}

pub(crate) enum Policy {
    // Form shortcuts take precedence over a simultaneous pointer action.
    KeyboardFirst,
    // Actions bound to a vehicle, resident or device reject mixed input.
    Exclusive { revealing: bool },
}

impl<T: Clone + PartialEq> Activation<T> {
    pub fn pointer(&mut self, event: &Event, hits: &[(T, Rect)], policy: Policy) {
        match event {
            Event::PointerGone | Event::WindowFocused(false) => match self {
                Self::Held(_) => *self = Self::Idle,
                Self::Released(key) => *key = None,
                _ => {}
            },
            Event::PointerButton {
                button: PointerButton::Primary,
                pos,
                pressed,
                ..
            } => {
                if let Policy::Exclusive { revealing } = policy {
                    if revealing || matches!(self, Self::Queued(_)) {
                        *self = Self::Conflict;
                        return;
                    }
                }
                *self = match (std::mem::take(self), *pressed) {
                    // Never pair an earlier release with a later press in the same batch.
                    (Self::Released(_), true) => Self::Conflict,
                    (Self::Idle | Self::Held(_), true) => hits
                        .iter()
                        .find(|(_, rect)| rect.contains(*pos))
                        .map_or(Self::Idle, |(key, _)| Self::Held(key.clone())),
                    (Self::Held(key), false) => Self::Released(Some(key)),
                    (Self::Idle, false) => Self::Released(None),
                    (state, _) => state,
                };
            }
            _ => {}
        }
    }

    /// A keyboard activation conflicts with a pointer even if its focus is hidden.
    pub fn confirm(&mut self, key: Option<T>) {
        match self {
            Self::Idle | Self::Queued(_) => {
                if let Some(key) = key {
                    *self = Self::Queued(key);
                }
            }
            _ => *self = Self::Conflict,
        }
    }

    pub fn finish(&mut self, click: Option<T>, keep_held: impl FnOnce(&T) -> bool) -> Option<T> {
        match std::mem::take(self) {
            Self::Queued(key) => Some(key),
            Self::Released(key) => click.filter(|b| Some(b) == key.as_ref()),
            Self::Held(key) if keep_held(&key) => {
                *self = Self::Held(key);
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_input::pointer;

    #[test]
    fn release_then_press_in_one_batch_cannot_redirect_the_click() {
        let hits = [(2, Rect::EVERYTHING)];
        let event = |pressed| pointer(egui::Pos2::ZERO, pressed);
        let mut activation = Activation::Held(1);
        for pressed in [false, true] {
            activation.pointer(&event(pressed), &hits, Policy::KeyboardFirst);
        }
        assert_eq!(activation.finish(Some(2), |_| true), None);
        activation.pointer(&event(false), &hits, Policy::KeyboardFirst);
        assert_eq!(activation.finish(Some(2), |_| true), None);
        for pressed in [true, false] {
            activation.pointer(&event(pressed), &hits, Policy::KeyboardFirst);
        }
        assert_eq!(activation.finish(Some(2), |_| true), Some(2));
        assert_eq!(activation.finish(Some(2), |_| true), None);
    }

    #[test]
    fn mixed_input_respects_the_panel_policy() {
        for (policy, expected) in [
            (Policy::KeyboardFirst, Some(1)),
            (Policy::Exclusive { revealing: false }, None),
        ] {
            let mut activation = Activation::Queued(1);
            activation.pointer(
                &pointer(egui::Pos2::ZERO, true),
                &[(2, Rect::EVERYTHING)],
                policy,
            );
            assert_eq!(activation.finish(Some(2), |_| true), expected);
            assert!(matches!(activation, Activation::Idle));
        }
    }
}
