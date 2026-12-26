use super::{
    Book, Button, Crafting, Drawing, Event, Frame, Recipe, RecipeOperation, RecipeOutput, Tab,
};
use crate::theme::{self, ACCENT, DANGER, GOOD, MUTED, PAPER};
use egui::{ProgressBar, RichText, Ui};
use exa_client_runtime::crafting::{Item, Training};
use exa_client_runtime::item_name;
use exa_protocol::{
    CraftResult, CraftStatus, CraftView, EXPERIENCE_THRESHOLDS, HOTBAR_SLOTS, MAX_EXPERIENCE,
    TICKS_PER_SECOND,
};

fn slot(index: u8) -> String {
    let n = usize::from(index) + 1;
    if n <= HOTBAR_SLOTS {
        format!("快捷栏 {n}")
    } else {
        format!("背包 {}", n - HOTBAR_SLOTS)
    }
}

fn instance(f: &Frame<'_>, item: &Item) -> String {
    let e = &item.entry;
    let mut text = format!(
        "{}　{} ×{}",
        slot(item.slot),
        item_name(f.world, &e.item_id),
        e.quantity
    );
    if let Some(tool) = e.instance {
        let max = item
            .durability_max
            .map_or_else(|| "未知".into(), |n| n.to_string());
        let id = u128::from_be_bytes(tool.uuid);
        text.push_str(&format!(
            "　耐久 {}/{max}　#{:08x}",
            tool.durability, id as u32
        ));
    }
    text
}

// Keep the full instance ID available even when a repair is disabled.
pub(super) fn identify_target(response: egui::Response, uuid: [u8; 16]) {
    let show = |ui: &mut Ui| {
        ui.monospace(format!("{:032x}", u128::from_be_bytes(uuid)));
    };
    if response.enabled() {
        response.on_hover_ui(show);
    } else {
        response.on_disabled_hover_ui(show);
    }
}

fn product(f: &Frame<'_>, output: &RecipeOutput) -> String {
    match output {
        RecipeOutput::Ordinary(item) => {
            format!("{} ×{}", item_name(f.world, &item.item_id), item.quantity)
        }
        RecipeOutput::NewTool { item_id } => {
            format!("{} ×1（新工具）", item_name(f.world, item_id))
        }
    }
}

// Read the login catalog without building the crafting page or running preflight in the HUD.
pub(crate) fn job_label(f: &Frame<'_>, id: &str) -> Option<String> {
    let (recipe, _) = f.world.recipe_table().ok()?.get(id)?;
    Some(match &recipe.operation {
        RecipeOperation::Craft { outputs } => product(f, outputs.first()?),
        RecipeOperation::Dismantle { target, .. } => format!("拆解 {}", item_name(f.world, target)),
        RecipeOperation::Repair { target, restore } => {
            format!("{} +{restore} 耐久", item_name(f.world, target))
        }
    })
}

pub(crate) fn retry(result: &CraftResult) -> String {
    let reason = result.message.trim_end_matches('。');
    match result.status {
        CraftStatus::Interrupted if reason.starts_with("已取消") => reason.into(),
        CraftStatus::Interrupted => format!("{reason} · 站稳后重新准备"),
        CraftStatus::Rejected => format!("{reason} · 核对制作条件"),
        CraftStatus::Success => result.message.clone(),
    }
}

pub(super) fn title(f: &Frame<'_>, r: &Recipe) -> String {
    match &r.operation {
        RecipeOperation::Craft { outputs } => {
            let mut label = outputs
                .first()
                .map_or_else(|| r.id.clone(), |o| product(f, o));
            if let [one] = r.materials.as_slice() {
                label.push_str(&format!("  ·  {}", item_name(f.world, &one.item_id)));
            }
            label
        }
        RecipeOperation::Dismantle { target, .. } => {
            format!("拆解 {} ×1", item_name(f.world, target))
        }
        RecipeOperation::Repair { target, restore } => {
            let kind = if r.id.ends_with("_small") {
                "小修"
            } else if r.id.ends_with("_standard") {
                "常修"
            } else {
                "修理"
            };
            format!("{kind} {}  +{restore} 耐久", item_name(f.world, target))
        }
    }
}

fn heading(ui: &mut Ui, text: String) {
    ui.label(RichText::new(text).font(theme::display(19.)).color(ACCENT));
}

fn meter(ui: &mut Ui, value: f32) {
    ui.add(ProgressBar::new(value).desired_height(7.).fill(GOOD));
}

fn seconds(ticks: u16) -> f32 {
    f32::from(ticks) / TICKS_PER_SECOND as f32
}

pub(super) fn receipt(
    owner: &CraftView,
    event: Event,
    job: Option<&(u64, String)>,
) -> Option<String> {
    let result = owner.result.as_ref()?;
    let id = result.request_id;
    let kind = match event {
        Event::Profession => "职业已确认",
        Event::Started => "已开工",
        Event::Interrupted => "行动中断",
        Event::Rejected => "请求被拒绝",
        Event::Completed => "已完成",
    };
    let name = job
        .filter(|(n, _)| *n == id)
        .map_or("", |(_, label)| label.as_str());
    let mut line = format!("最近回执 #{id}　{name} {kind}");
    if !matches!(event, Event::Completed | Event::Started) {
        line.push_str(&format!("　{}", retry(result)));
    }
    Some(line)
}

fn skill_progress(skill: &Training) -> (String, f32) {
    if let Some(next) = skill.next_xp {
        let base = EXPERIENCE_THRESHOLDS[usize::from(skill.level)];
        (
            format!("下一级 {next} 经验"),
            f32::from(skill.xp - base) / f32::from(next - base),
        )
    } else {
        ("已满级".into(), 1.)
    }
}

impl Drawing {
    pub(super) fn status(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>) {
        let v = &book.state;
        if !page.notice.is_empty() {
            ui.colored_label(DANGER, &page.notice);
        }
        if let Some(error) = v.unavailable {
            ui.colored_label(DANGER, error.to_string());
        }
        let Some(owner) = v.owner else { return };
        if let Some(batch) = &page.batch {
            let run = batch.series;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ACCENT,
                    format!("连续制作　第 {} / {} 次", run.submitted, run.total),
                );
                if run.submitted < run.total {
                    self.button(ui, "停止后续", Some(Button::Stop), false);
                }
            });
        } else if page.tab == Tab::Make
            && owner.active.is_none()
            && v.pending_id.is_none()
            && v.selection.is_none()
        {
            if let Some((i, r, action)) = page.last_make.and_then(|i| {
                let row = book.rows.get(i)?;
                Some((i, row, row.prepare?))
            }) {
                self.button(
                    ui,
                    &format!("再做一次 · {}（先准备）", title(&book.frame, r)),
                    Some(Button::Again(i, action)),
                    false,
                );
            }
        }
        if let Some(job) = &owner.active {
            let label = page.job.as_ref().map_or(&job.recipe_id, |(_, label)| label);
            let target = job.target_slot.map(slot).unwrap_or_default();
            heading(
                ui,
                format!(
                    "行动 #{}　{label}　{target}　剩余 {:.1} 秒",
                    job.action_id,
                    seconds(job.remaining_ticks)
                ),
            );
            meter(
                ui,
                1. - f32::from(job.remaining_ticks) / f32::from(job.total_ticks.max(1)),
            );
            ui.label("保持静止。收起后仅继续当前行动。");
        }
        if let Some(id) = v.pending_id {
            ui.colored_label(ACCENT, format!("请求 #{id} 已提交，等待服务器确认…"));
        } else if page.notice.is_empty() && v.selection.is_none() && page.profession.is_none() {
            if let Some(event) = v.event {
                if let Some(line) = receipt(owner, event, page.job.as_ref()) {
                    let warning = matches!(event, Event::Rejected | Event::Interrupted);
                    ui.colored_label(if warning { DANGER } else { GOOD }, line);
                }
            }
        }
        if let Some(cancel) = v.cancel {
            self.button(ui, "取消行动", Some(Button::Cancel(cancel)), false);
            ui.separator();
        }
    }

    pub(super) fn details(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>) {
        self.status(ui, page, book);
        let Some(owner) = book.state.owner else {
            return;
        };
        if page.tab == Tab::Skills {
            self.skills(ui, page, book, owner);
        } else if let Some(row) = page.row.and_then(|i| book.rows.get(i)) {
            self.recipe(ui, page, book, row);
        } else {
            ui.label("没有匹配的配方。试试其他名称，或重置筛选。");
        }
    }

    fn skills(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>, owner: &CraftView) {
        let skills = book.state.skills;
        let current = owner.progression.profession();
        let name = skills
            .iter()
            .find(|s| Some(s.profession) == current)
            .map_or("未选择职业", |s| s.profession_name);
        heading(
            ui,
            format!("第 {} 代　·　{name}", owner.progression.generation()),
        );
        ui.label(
            "每代只能选择一次职业，只增加初始经验，不发装备。可以先练习再选，继任后重新练习。",
        );
        if let Some(skill) = skills
            .iter()
            .find(|s| s.select.is_some() && s.select == page.profession)
        {
            ui.colored_label(
                ACCENT,
                format!(
                    "本代确定选择{}？{}经验 +{}，确认后不能更换。",
                    skill.profession_name, skill.skill_name, skill.bonus_xp
                ),
            );
            self.button(ui, "返回", Some(Button::Undo), false);
            self.button(
                ui,
                &format!("确定选为{}", skill.profession_name),
                skill.select.map(Button::Confirm),
                false,
            );
        }
        for skill in skills {
            ui.separator();
            let (progress, fraction) = skill_progress(skill);
            ui.label(format!(
                "{}  {} 级　{} 经验　·　{progress}",
                skill.skill_name, skill.level, skill.xp
            ));
            meter(ui, fraction);
            if current.is_none() && page.profession.is_none() {
                let text = format!(
                    "{}　+{} {}经验",
                    skill.profession_name, skill.bonus_xp, skill.skill_name
                );
                self.button(ui, &text, skill.select.map(Button::Choose), false);
            }
        }
        ui.colored_label(MUTED, "练习能提升技能、缩短耗时并解锁进阶配方。");
    }

    fn recipe(&mut self, ui: &mut Ui, page: &Crafting, book: &Book<'_>, r: &Recipe) {
        let f = &book.frame;
        let v = &book.state;
        let label = title(f, r);
        let name = page.tab.name();
        heading(ui, label);
        if let Some(skill) = v.skills.iter().find(|s| s.skill == r.skill) {
            let room = MAX_EXPERIENCE.saturating_sub(skill.xp);
            let reward = if room == 0 {
                "经验已满".into()
            } else if room < r.experience {
                format!("完成最多 +{room} 经验")
            } else {
                format!("完成 +{} 经验", r.experience)
            };
            let text = format!(
                "{} {} 级 / 需要 {} 级　·　{:.1} 秒　·　{reward}",
                skill.skill_name,
                r.current_level,
                r.required_level,
                seconds(r.duration_ticks)
            );
            ui.colored_label(
                if r.current_level < r.required_level {
                    DANGER
                } else {
                    PAPER
                },
                text,
            );
        }
        if let Some(selection) = &v.selection {
            self.button(ui, "撤销准备", Some(Button::Clear(selection.clear)), false);
            if selection.recipe_id == r.id {
                let target = r
                    .targets
                    .iter()
                    .find(|t| Some(t.item.slot) == selection.target_slot);
                if let Some(t) = target {
                    let mut text = format!("已选　{}", instance(f, &t.item));
                    if page.tab == Tab::Dismantle {
                        text.push_str("　·　本次只拆 1 件");
                    }
                    let response = ui.colored_label(ACCENT, text);
                    if let Some(tool) = t.item.entry.instance {
                        identify_target(response, tool.uuid);
                    }
                }
                ui.colored_label(
                    ACCENT,
                    "已在本地准备，尚未开工。请核对材料与工具，完成时才结算。",
                );
                let confirm = if page.tab == Tab::Make && page.extra > 0 {
                    let count = page.extra + 1;
                    ui.colored_label(ACCENT, format!("连续制作 {count} 次，下方为每次用量和产物。逐次检查条件，离页、切换、失焦或中断即停止后续。"));
                    format!("确认连续制作 {count} 次")
                } else {
                    format!("开始{name}")
                };
                self.button(ui, &confirm, Some(Button::Confirm(selection.start)), false);
            }
        }
        if let RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } =
            &r.operation
        {
            let prefix = if page.tab == Tab::Make {
                "产物"
            } else {
                "回收"
            };
            for output in outputs {
                ui.colored_label(GOOD, format!("{prefix}　{}", product(f, output)));
            }
        }
        if !r.materials.is_empty() {
            ui.separator();
            let multiple = page.tab == Tab::Make && page.extra > 0;
            ui.colored_label(
                MUTED,
                if multiple {
                    "随身材料　已有 / 每次需要"
                } else {
                    "随身材料　已有 / 需要"
                },
            );
            for m in &r.materials {
                let mut text = format!(
                    "{}　{} / {}",
                    item_name(f.world, &m.item_id),
                    m.have,
                    m.required
                );
                let need = u64::from(m.required) * u64::from(page.extra + 1);
                if multiple {
                    text.push_str(&format!("　共需 {need}"));
                    if m.have < need {
                        text.push_str(" · 用料不足时停止");
                    }
                }
                ui.colored_label(if m.have >= need { GOOD } else { DANGER }, text);
            }
        }
        for tool in &r.tools {
            ui.separator();
            ui.label(format!(
                "所需工具　{}　磨损 {} 点耐久",
                item_name(f.world, &tool.item_id),
                tool.wear
            ));
            if tool.instances.is_empty() {
                ui.colored_label(DANGER, "未携带");
            }
            for item in &tool.instances {
                let enough = item
                    .entry
                    .instance
                    .is_some_and(|t| t.durability >= tool.wear);
                let response =
                    ui.colored_label(if enough { GOOD } else { DANGER }, instance(f, item));
                if let Some(tool) = item.entry.instance {
                    identify_target(response, tool.uuid);
                }
            }
        }
        if v.selection.is_none()
            && v.pending_id.is_none()
            && v.owner.is_some_and(|o| o.active.is_none())
        {
            ui.separator();
            if !r.targets.is_empty() {
                ui.label("选择随身目标，每次只处理该格的一件。");
            }
            for t in &r.targets {
                let key = t
                    .prepare
                    .as_ref()
                    .ok()
                    .map(|&a| Button::Target(t.item.slot, a));
                let selected = page.target.is_some_and(|(n, _)| n == t.item.slot);
                let response = self.button(ui, &instance(f, &t.item), key, selected);
                if let Some(tool) = t.item.entry.instance {
                    identify_target(response, tool.uuid);
                }
                if let Err(reason) = &t.prepare {
                    ui.colored_label(DANGER, reason);
                }
            }
            if let Some(reason) = &r.reason {
                let missing = r.materials.iter().find(|m| m.have < u64::from(m.required));
                if let Some(m) = missing {
                    let item = item_name(f.world, &m.item_id);
                    let count = u64::from(m.required) - m.have;
                    ui.colored_label(DANGER, format!("{reason} 还需带上{item} ×{count}。"));
                } else {
                    ui.colored_label(DANGER, reason);
                }
            }
            if page.tab == Tab::Make && r.prepare.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("次数");
                    self.button(ui, "−", (page.extra > 0).then_some(Button::Less), false);
                    ui.strong(format!("{} / {}", page.extra + 1, super::batch::LIMIT));
                    self.button(
                        ui,
                        "+",
                        (page.extra + 1 < super::batch::LIMIT).then_some(Button::More),
                        false,
                    );
                });
            }
            let choice = r.prepare.or(page.target.map(|(_, action)| action));
            self.button(
                ui,
                &if page.extra > 0 {
                    format!("准备{name} {} 次", page.extra + 1)
                } else {
                    format!("准备{name}")
                },
                choice.map(Button::Prepare),
                false,
            );
        }
        ui.colored_label(MUTED, "只用随身物品，完成时才消耗材料、磨损工具并获得经验。移动、离地、攻击或受伤会打断行动。");
    }
}
