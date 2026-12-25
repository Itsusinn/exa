//! Drive ambience, birdsong and local footsteps from weather and actual displacement each frame.
use super::pcm::{self, Bank, Voice};
use super::{finite, travel, unit, World};

pub(super) struct Environment {
    pub layers: [Voice; 4],
    pub bird: Voice,
    pub foot: Voice,
    pub next_call: f32,
    baseline: Option<[f32; 3]>,
    distance: f32,
    random: Random,
}

// Use repeatable local timbre variation independent of simulation and server randomness.
struct Random(u64);

impl Random {
    fn range(&mut self, low: f32, high: f32) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        let fraction = (self.0 >> 40) as f32 / 16_777_216.0;
        low + fraction * (high - low)
    }

    fn trigger(&mut self, voice: &mut Voice, base: usize, level: f32) {
        let mut pick = self.range(0.0, 3.0) as usize;
        if base + pick == voice.clip {
            pick = (pick + 1) % 3;
        }
        *voice = Voice::start(base + pick, level, self.range(0.94, 1.06) as f64);
    }
}

impl Environment {
    pub fn new(seed: u64) -> Self {
        let mut random = Random(seed);
        Self {
            layers: [Voice::default(); 4],
            bird: Voice::default(),
            foot: Voice::default(),
            next_call: random.range(4.0, 10.0),
            baseline: None,
            distance: 0.0,
            random,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.random.0);
    }

    pub fn present(&mut self, bank: &Bank, world: &World<'_>, delta: f32) {
        let dt = delta.clamp(0.0, 0.25);
        let w = world.weather;
        let solar = (std::f64::consts::TAU * (w.seconds / 86400.0 - 0.25)).sin();
        let t = unit((solar as f32 + 0.14) / 0.36);
        let day = t * t * (3.0 - 2.0 * t);
        let exposure = unit(w.exposure);
        let outside = 0.09 + 0.91 * exposure;
        let wind = unit(w.wind);
        let forest = unit(w.forest);
        let rain = unit(w.rain);
        let blend = 1.0 - (-dt * 1.5).exp();
        let targets = [
            (0.045 + 0.19 * wind) * (1.0 - 0.17 * day),
            unit(w.water) * 0.23,
            forest * (0.05 + 0.11 * wind) * (0.72 + 0.28 * day),
            rain * 0.25,
        ];
        for (i, layer) in self.layers.iter_mut().enumerate() {
            let target = outside * targets[i];
            let gain = layer.gain + blend * (target - layer.gain);
            if target == 0.0 && gain < 0.0001 {
                *layer = Voice::default();
            } else if layer.playing {
                layer.gain = gain;
            } else {
                *layer = Voice::start(i, gain, 1.0);
                layer.position = self.random.range(0.0, 1.0) as f64 * bank.samples(i).len() as f64;
            }
        }
        let habitat = day * forest * exposure * (1.0 - rain.max(unit(w.snow)));
        self.next_call -= dt;
        if self.next_call <= 0.0 {
            self.next_call = self.random.range(12.0, 34.0);
            if habitat > 0.18 {
                self.random
                    .trigger(&mut self.bird, pcm::BIRD, 0.1 * habitat);
            }
        }
        self.bird.gain = self.bird.gain.min(0.1 * habitat);
        self.walk(world, delta);
    }

    fn walk(&mut self, w: &World<'_>, delta: f32) {
        if w.dead {
            self.foot.playing = false;
        }
        let valid = !w.dead && w.grounded && !w.flying && !w.floor_id.is_empty() && finite(w.body);
        let previous = self.baseline;
        self.baseline = valid.then_some(w.body);
        let Some(last) = previous.filter(|_| valid) else {
            self.distance = 0.0;
            return;
        };
        let [x, y, z] = travel(w.body, last);
        let metres = x.hypot(z);
        // Allow about one 30 Hz step of frame jitter above the 4.2 m/s limit.
        if delta <= 0.0 || delta > 0.25 || y.abs() > 0.1 || metres > 4.2 * delta + 0.15 {
            self.distance = 0.0;
            return;
        }
        self.distance += metres;
        if self.distance >= 1.05 {
            self.distance -= 1.05;
            let gain = self.random.range(0.31, 0.37);
            self.random
                .trigger(&mut self.foot, surface(w.floor_id), gain);
        }
    }

    pub fn mix(&mut self, bank: &Bank, ratio: f64, gain: f32, out: &mut [[f32; 2]]) {
        for voice in &mut self.layers {
            voice.mix(bank, ratio, [gain; 2], out);
        }
        self.bird.mix(bank, ratio, [gain; 2], out);
        self.foot.mix(bank, ratio, [gain; 2], out);
    }
}

fn surface(id: &str) -> usize {
    match id {
        "exa:grass" | "exa:dirt" | "exa:leaves" | "exa:birch_leaves" | "exa:pine_leaves" => {
            pcm::GRASS
        }
        "exa:wood" | "exa:pine_wood" | "exa:birch_wood" | "exa:plank" | "exa:chest" => pcm::WOOD,
        "exa:snow" => pcm::SNOW,
        "exa:sand" | "exa:gravel" | "exa:clay" => pcm::SAND,
        _ => pcm::STONE,
    }
}
