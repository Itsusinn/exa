//! Per-life profession selection and practice-based skill progression.

use serde::{Deserialize, Serialize};

pub const MAX_LEVEL: u8 = 3;
pub const MAX_EXPERIENCE: u8 = 60;
pub const EXPERIENCE_THRESHOLDS: [u8; 4] = [0, 10, 30, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skill {
    Carpentry,
    FirstAid,
    Mechanics,
}

impl Skill {
    const fn index(self) -> usize {
        match self {
            Self::Carpentry => 0,
            Self::FirstAid => 1,
            Self::Mechanics => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profession {
    Carpenter,
    Medic,
    Mechanic,
}

impl Profession {
    const fn starting_skill(self) -> Skill {
        match self {
            Self::Carpenter => Skill::Carpentry,
            Self::Medic => Skill::FirstAid,
            Self::Mechanic => Skill::Mechanics,
        }
    }
}

/// Stable saved facts for one positive character generation.
///
/// Keep UUID association in the containing save record. The experience array is
/// ordered by `Skill::index` and remains private so callers cannot bypass caps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ProgressionWire")]
pub struct Progression {
    generation: u32,
    profession: Option<Profession>,
    experience: [u8; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressionWire {
    generation: u32,
    profession: Option<Profession>,
    experience: [u8; 3],
}

impl TryFrom<ProgressionWire> for Progression {
    type Error = &'static str;

    fn try_from(value: ProgressionWire) -> Result<Self, Self::Error> {
        if value.generation == 0 {
            return Err("generation must be positive");
        }
        if value.experience.into_iter().any(|xp| xp > MAX_EXPERIENCE) {
            return Err("experience exceeds cap");
        }
        if value.profession.is_some_and(|profession| {
            value.experience[profession.starting_skill().index()] < EXPERIENCE_THRESHOLDS[1]
        }) {
            return Err("selected profession requires its starting skill experience");
        }
        Ok(Self {
            generation: value.generation,
            profession: value.profession,
            experience: value.experience,
        })
    }
}

impl Progression {
    pub fn new(generation: u32) -> Option<Self> {
        (generation > 0).then_some(Self {
            generation,
            profession: None,
            experience: [0; 3],
        })
    }

    pub const fn generation(&self) -> u32 {
        self.generation
    }

    pub const fn profession(&self) -> Option<Profession> {
        self.profession
    }

    pub const fn experience(&self, skill: Skill) -> u8 {
        self.experience[skill.index()]
    }

    pub fn level(&self, skill: Skill) -> u8 {
        level_for_experience(self.experience(skill))
    }

    /// Select once for this life, granting the chosen skill 10 starting XP.
    /// Existing practice is retained and all XP shares the same cap.
    pub fn select_profession(&mut self, profession: Profession) -> bool {
        if self.profession.is_some() {
            return false;
        }
        self.profession = Some(profession);
        self.add_experience(profession.starting_skill(), EXPERIENCE_THRESHOLDS[1]);
        true
    }

    /// Record positive XP for a successfully completed practice action.
    /// The caller owns action validation and award timing.
    pub fn practice(&mut self, skill: Skill, experience: u8) -> bool {
        if experience == 0 {
            return false;
        }
        self.add_experience(skill, experience);
        true
    }

    pub fn meets_level(&self, skill: Skill, minimum_level: u8) -> bool {
        minimum_level <= MAX_LEVEL && self.level(skill) >= minimum_level
    }

    fn add_experience(&mut self, skill: Skill, amount: u8) {
        let xp = &mut self.experience[skill.index()];
        *xp = xp.saturating_add(amount).min(MAX_EXPERIENCE);
    }
}

pub const fn level_for_experience(experience: u8) -> u8 {
    if experience >= EXPERIENCE_THRESHOLDS[3] {
        3
    } else if experience >= EXPERIENCE_THRESHOLDS[2] {
        2
    } else if experience >= EXPERIENCE_THRESHOLDS[1] {
        1
    } else {
        0
    }
}

/// Data-driven practice parameters for a stable recipe ID owned by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PracticeRuleWire")]
pub struct PracticeRule {
    skill: Skill,
    minimum_level: u8,
    base_duration_ticks: u16,
    success_experience: u8,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct PracticeRuleWire {
    skill: Skill,
    minimum_level: u8,
    base_duration_ticks: u16,
    success_experience: u8,
}

impl TryFrom<PracticeRuleWire> for PracticeRule {
    type Error = &'static str;

    fn try_from(value: PracticeRuleWire) -> Result<Self, Self::Error> {
        Self::new(
            value.skill,
            value.minimum_level,
            value.base_duration_ticks,
            value.success_experience,
        )
        .ok_or("invalid practice rule")
    }
}

impl PracticeRule {
    pub fn new(
        skill: Skill,
        minimum_level: u8,
        base_duration_ticks: u16,
        success_experience: u8,
    ) -> Option<Self> {
        if minimum_level > MAX_LEVEL
            || !(1..=1800).contains(&base_duration_ticks)
            || !(1..=10).contains(&success_experience)
        {
            return None;
        }
        Some(Self {
            skill,
            minimum_level,
            base_duration_ticks,
            success_experience,
        })
    }

    pub const fn skill(self) -> Skill {
        self.skill
    }

    pub const fn minimum_level(self) -> u8 {
        self.minimum_level
    }

    pub const fn base_duration_ticks(self) -> u16 {
        self.base_duration_ticks
    }

    pub const fn success_experience(self) -> u8 {
        self.success_experience
    }

    pub fn is_unlocked(self, progression: &Progression) -> bool {
        progression.meets_level(self.skill, self.minimum_level)
    }

    /// One skill level reduces the base duration by 10%, rounded upward.
    pub fn duration_ticks(self, progression: &Progression) -> u16 {
        let percent = 100 - u32::from(progression.level(self.skill)) * 10;
        let numerator = u32::from(self.base_duration_ticks) * percent;
        numerator.div_ceil(100).max(1) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profession_can_be_selected_once_without_losing_practice() {
        let mut state = Progression::new(1).unwrap();
        assert!(state.practice(Skill::Carpentry, 4));
        assert!(state.select_profession(Profession::Carpenter));
        assert_eq!(state.experience(Skill::Carpentry), 14);
        assert!(!state.select_profession(Profession::Carpenter));
        assert!(!state.select_profession(Profession::Medic));
        assert_eq!(state.profession(), Some(Profession::Carpenter));
        assert_eq!(state.experience(Skill::Carpentry), 14);
    }

    #[test]
    fn profession_choice_and_practice_order_produce_the_same_result() {
        let mut early = Progression::new(1).unwrap();
        assert!(early.select_profession(Profession::Medic));
        assert!(early.practice(Skill::FirstAid, 27));

        let mut late = Progression::new(1).unwrap();
        assert!(late.practice(Skill::FirstAid, 27));
        assert!(late.select_profession(Profession::Medic));
        assert_eq!(early, late);
    }

    #[test]
    fn any_skill_can_reach_all_levels_without_a_profession() {
        let mut state = Progression::new(1).unwrap();
        for skill in [Skill::Carpentry, Skill::FirstAid, Skill::Mechanics] {
            assert!(state.practice(skill, 60));
            assert_eq!(state.level(skill), 3);
        }
        assert_eq!(state.profession(), None);
    }

    #[test]
    fn thresholds_are_exact_and_experience_is_capped_per_skill() {
        for (xp, level) in [(0, 0), (9, 0), (10, 1), (29, 1), (30, 2), (59, 2), (60, 3)] {
            assert_eq!(level_for_experience(xp), level);
        }
        let mut state = Progression::new(1).unwrap();
        assert!(state.practice(Skill::Mechanics, 58));
        assert!(state.practice(Skill::Mechanics, 10));
        assert_eq!(state.experience(Skill::Mechanics), 60);
        assert!(!state.practice(Skill::Mechanics, 0));
    }

    #[test]
    fn skills_have_independent_recipe_gates_and_rounded_durations() {
        let carpentry = PracticeRule::new(Skill::Carpentry, 1, 11, 2).unwrap();
        let medical = PracticeRule::new(Skill::FirstAid, 1, 11, 2).unwrap();
        let mechanics = PracticeRule::new(Skill::Mechanics, 1, 11, 2).unwrap();
        let mut state = Progression::new(1).unwrap();
        assert!(!carpentry.is_unlocked(&state));
        assert!(!medical.is_unlocked(&state));
        assert!(!mechanics.is_unlocked(&state));
        assert_eq!(carpentry.duration_ticks(&state), 11);
        assert!(state.practice(Skill::Carpentry, 10));
        assert!(carpentry.is_unlocked(&state));
        assert!(!medical.is_unlocked(&state));
        assert!(!mechanics.is_unlocked(&state));
        assert_eq!(carpentry.duration_ticks(&state), 10);
        assert!(state.practice(Skill::Carpentry, 20));
        assert_eq!(carpentry.duration_ticks(&state), 9);
        assert!(state.practice(Skill::Carpentry, 30));
        assert_eq!(carpentry.duration_ticks(&state), 8);
        assert_eq!(PracticeRule::new(Skill::Mechanics, 4, 10, 1), None);
    }

    #[test]
    fn invalid_state_and_practice_parameters_are_rejected() {
        assert!(Progression::new(0).is_none());
        assert!(PracticeRule::new(Skill::Carpentry, 0, 0, 1).is_none());
        assert!(PracticeRule::new(Skill::Carpentry, 0, 1801, 1).is_none());
        assert!(PracticeRule::new(Skill::Carpentry, 0, 1, 0).is_none());
        assert!(PracticeRule::new(Skill::Carpentry, 0, 1, 11).is_none());
        assert!(PracticeRule::new(Skill::Carpentry, 0, 1800, 10).is_some());
        assert!(!Progression::new(1)
            .unwrap()
            .meets_level(Skill::Carpentry, 4));
    }

    #[test]
    fn a_new_generation_starts_empty_and_old_progress_remains_isolated() {
        let mut old = Progression::new(7).unwrap();
        assert!(old.select_profession(Profession::Mechanic));
        assert!(old.practice(Skill::FirstAid, 30));
        let next = Progression::new(old.generation() + 1).unwrap();
        assert_eq!(old.experience(Skill::Mechanics), 10);
        assert_eq!(old.experience(Skill::FirstAid), 30);
        assert_eq!(next.generation(), 8);
        assert_eq!(next.profession(), None);
        assert_eq!(next.experience, [0; 3]);
    }

    #[test]
    fn progression_wire_enforces_profession_experience_and_saved_bounds() {
        for (profession, skill_index) in [
            (Profession::Carpenter, Skill::Carpentry.index()),
            (Profession::Medic, Skill::FirstAid.index()),
            (Profession::Mechanic, Skill::Mechanics.index()),
        ] {
            for starting_experience in [0, 9] {
                let mut experience = [0; 3];
                experience[skill_index] = starting_experience;
                assert!(Progression::try_from(ProgressionWire {
                    generation: 1,
                    profession: Some(profession),
                    experience,
                })
                .is_err());
            }

            let mut experience = [0; 3];
            experience[skill_index] = 10;
            assert!(Progression::try_from(ProgressionWire {
                generation: 1,
                profession: Some(profession),
                experience,
            })
            .is_ok());
        }

        assert!(Progression::try_from(ProgressionWire {
            generation: 1,
            profession: None,
            experience: [0; 3],
        })
        .is_ok());
        assert!(Progression::try_from(ProgressionWire {
            generation: 1,
            profession: None,
            experience: [60, 60, 60],
        })
        .is_ok());
        assert!(Progression::try_from(ProgressionWire {
            generation: 1,
            profession: None,
            experience: [61, 0, 0],
        })
        .is_err());
        assert!(Progression::try_from(ProgressionWire {
            generation: 0,
            profession: None,
            experience: [0; 3],
        })
        .is_err());
    }

    #[test]
    fn practice_rule_wire_checks_each_parameter_boundary() {
        let valid = PracticeRuleWire {
            skill: Skill::Mechanics,
            minimum_level: 3,
            base_duration_ticks: 1800,
            success_experience: 10,
        };
        assert!(PracticeRule::try_from(valid).is_ok());

        for wire in [
            PracticeRuleWire {
                minimum_level: 4,
                ..valid
            },
            PracticeRuleWire {
                base_duration_ticks: 0,
                ..valid
            },
            PracticeRuleWire {
                base_duration_ticks: 1801,
                ..valid
            },
            PracticeRuleWire {
                success_experience: 0,
                ..valid
            },
            PracticeRuleWire {
                success_experience: 11,
                ..valid
            },
        ] {
            assert!(PracticeRule::try_from(wire).is_err());
        }
    }
}
