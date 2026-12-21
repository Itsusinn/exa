//! 只用真实控制器和桌面路由。离线检查拒绝与失效，成功操作由独立沙盒覆盖。
use super::*;
use crate::ui::{
    tests::{Driver, Forbidden},
    world::tests::label,
};
use exa_native_client::input::{Capture, Edge, Event, Key, Modifiers};
use winit::keyboard::{Key as Logical, ModifiersState, NamedKey};

mod online;

fn key(d: &mut Driver, key: Key, shift: bool, synthetic: bool) {
    // winit 的 KeyEvent 含私有字段，按普通入口顺序交给文本服务和物理键路由。
    let logical = match key {
        Key::J => Logical::Character("j".into()),
        Key::F6 => Logical::Named(NamedKey::F6),
        Key::Escape => Logical::Named(NamedKey::Escape),
        Key::Tab => Logical::Named(NamedKey::Tab),
        _ => unreachable!(),
    };
    for edge in [Edge::Press, Edge::Release] {
        let c = &mut d.controls;
        c.sync_ui(&Forbidden);
        let ui = &mut c.ui;
        let consumed = ui.consumes();
        if consumed && !synthetic && ui.focused && !ui.blocked {
            if shift {
                ui.input.modifiers(ModifiersState::SHIFT);
            }
            ui.input.key(
                &logical,
                logical.to_text(),
                edge == Edge::Press,
                false,
                ui.editing(),
                &ui.platform,
            );
            if shift {
                ui.input.modifiers(ModifiersState::empty());
            }
        }
        c.translated(
            Event::Key {
                physical: key,
                logical: key,
                edge,
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
            },
            consumed,
            synthetic,
            &Forbidden,
        );
    }
}

fn relayout(d: &Driver) {
    d.controls.ui.context.on_end_pass(
        "设计页重排",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("检查多遍布局只提交一次");
            }
        }),
    );
}

fn draft(d: &mut Driver) -> (Output, Option<Request>) {
    let c = &mut d.controls;
    let (mut out, request) = c.ui.layout(&mut c.game, [1280, 800], 1.);
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    out.full.textures_delta.clear();
    (out, request)
}

#[test]
fn demo_rejects_design_and_inventory_owns_the_batch() {
    let mut d = Driver::new(&["--demo"]);
    relayout(&d);
    d.click();
    key(&mut d, Key::J, false, false);
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    key(&mut d, Key::Tab, false, false);
    key(&mut d, Key::J, false, false);
    d.idle();
    let (out, request) = draft(&mut d);
    assert!(request.is_none() && label(&out, "二元蒸馏设计器").is_none());
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    assert!(d.controls.game.design().is_none());
    assert_eq!(
        d.controls.ui.design_shutdown(Shutdown::Exit),
        Some(Shutdown::Exit)
    );
    d.finish(out);
}

#[test]
fn absent_design_rejects_late_layout_and_releases_the_modal() {
    let mut d = Driver::new(&["--demo"]);
    relayout(&d);
    // 只设置桌面遗留面板。真实离线控制器没有设计，界面须交还关闭请求。
    d.controls.ui.world.page(Ui {
        panel: Panel::Design,
        focus: Focus::Control,
        ..Ui::default()
    });
    let (first, old) = draft(&mut d);
    assert!(first.consumed && first.cue.is_none());
    let (second, next) = draft(&mut d);
    let Some(Request::Design(old)) = old else {
        panic!("设计不可用，应产生收页请求")
    };
    // 单独检查过期派发，避免后续 sync_panel 对缺失的设计执行正常收页。
    let c = &mut d.controls;
    assert_eq!(c.ui.dispatch_design(&mut c.game, *old), Effects::default());
    assert_eq!(c.ui.world.ui.panel, Panel::Design);
    d.controls.dispatch_world(next.unwrap(), &Forbidden);
    assert_eq!(d.controls.ui.world.ui, Ui::default());
    d.finish(second);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.idle();
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
}
