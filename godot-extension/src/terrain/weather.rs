use super::GameBridge;
use exa_client::presentation::weather::sample;
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn weather_sample(&self, feet: Vector3i) -> VarDictionary {
        let Some(s) = sample(&self.session.model, [feet.x, feet.y, feet.z]) else {
            return VarDictionary::new();
        };
        vdict! {
            "origin" => Vector2i::new(s.origin[0], s.origin[1]),
            "heights" => &PackedInt32Array::from(s.heights.as_slice()).to_variant(),
            "forest" => s.forest, "water" => s.water,
            "cold" => s.cold, "floor_id" => s.floor_id.as_str()
        }
    }
}
