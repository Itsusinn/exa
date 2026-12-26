use super::*;

const REACH: f32 = 2.8;

impl Player {
    pub(super) fn melee_ready(&self, mode: GameMode, tick: u64) -> bool {
        let cooldown = match mode {
            GameMode::Survival => self.melee_ticks(),
            GameMode::Sandbox => 12,
        };
        tick.saturating_sub(self.actions.attack_tick) >= u64::from(cooldown)
    }
}

impl ActionView<'_> {
    pub(super) fn melee(self, npcs: &npcs::Npcs, input: PlayerInput) -> Melee {
        let [x, y, z] = self.position;
        let eye = [x, y + exa_simulation::EYE_HEIGHT, z];
        let direction = [
            input.yaw.sin() * input.pitch.cos(),
            input.pitch.sin(),
            -input.yaw.cos() * input.pitch.cos(),
        ];
        npcs.nearby(self.position, REACH)
            .filter_map(|(handle, n)| {
                let [x, y, z] = n.body.position;
                let center = [x, y + 1.0, z];
                let d = distance(eye, center);
                let dot = (0..3)
                    .map(|i| (center[i] - eye[i]) * direction[i])
                    .sum::<f32>()
                    / d.max(0.001);
                (d < REACH && dot > 0.65 && self.visible(eye, center))
                    .then_some((n.actor.id, d, handle))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
            .map_or(Melee::Miss, |(_, _, handle)| Melee::Hit(handle))
    }
}

// Return whether the selected crowbar broke. Reject before changing either field.
fn wear_crowbar(bag: &mut PlayerInventory) -> Option<bool> {
    let held = bag.slots.get_mut(usize::from(bag.selected))?;
    let Some(tool) = held.as_mut().filter(|i| i.item_id == CROWBAR) else {
        return Some(false);
    };
    let instance = tool.instance.as_mut()?;
    let next = inventory::next_revision(bag.revision).ok()?;
    let remaining = instance.durability.checked_sub(1)?;
    instance.durability = remaining;
    bag.revision = next;
    if remaining == 0 {
        *held = None;
    }
    Some(remaining == 0)
}

pub(crate) fn commit_swing(
    player: &mut Player,
    npcs: &mut npcs::Npcs,
    mode: GameMode,
    tick: u64,
    target: Option<hecs::Entity>,
) -> Option<(String, bool)> {
    // Even a rejected tool transaction consumes the cooldown, but emits no sound.
    player.actions.attack_tick = tick;
    let Some(target) = target else {
        player.swing(tick);
        return None;
    };
    let broken = wear_crowbar(&mut player.character.inventory)?;
    if mode == GameMode::Survival {
        player.character.recovery.hit();
    }
    npcs.update(target, |n| n.actor.hp -= 10);
    let killed = npcs.npc(target).actor.hp <= 0;
    if killed {
        npcs.despawn(target);
    }
    player.swing(tick);
    Some((
        format!(
            "hit a zombie for 10{}",
            if killed { " (defeated)." } else { "." }
        ),
        broken,
    ))
}
