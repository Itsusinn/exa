use super::display;
use egui::{epaint::Fonts, Context, FontData, FontDefinitions, FontFamily, FontId};
use std::{env, fs, io, path::Path};

const CANDIDATES: &[(&str, &str)] = &[
    ("msyh.ttc", "msyhbd.ttc"),
    ("NotoSansSC-VF.ttf", "NotoSansSC-Bold.ttf"),
    ("NotoSansCJKsc-Regular.otf", "NotoSansCJKsc-Bold.otf"),
    ("SourceHanSansSC-Regular.otf", "SourceHanSansSC-Bold.otf"),
    ("Deng.ttf", "Dengb.ttf"),
    ("simsun.ttc", "simhei.ttf"),
];

/// 只在宿主初始化时读取系统字体。未安装时向启动器返回具体路径。
pub fn install_windows(ctx: &Context) -> io::Result<()> {
    let root = env::var_os("SystemRoot").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "无法定位系统字体，请检查 SystemRoot 或指定中文字体目录",
        )
    })?;
    install(ctx, &Path::new(&root).join("Fonts"))
}

pub fn install(ctx: &Context, directory: &Path) -> io::Result<()> {
    for &(regular, bold) in CANDIDATES {
        if let Some(body) = read_face(directory, regular) {
            ctx.set_fonts(definitions(body, read_face(directory, bold)));
            super::style(ctx);
            return Ok(());
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("在 {} 未找到可读取的简体中文字体。请安装或修复微软雅黑（msyh.ttc）或 Noto Sans SC（NotoSansSC-VF.ttf），检查读取权限后重启。", directory.display()),
    ))
}

fn read_face(directory: &Path, file: &str) -> Option<FontData> {
    let mut face = FontData::from_owned(fs::read(directory.join(file)).ok()?);
    // 微软雅黑集合优先选择第二个字面 YaHei UI，旧版单字面文件退回第一个。
    let preferred = u32::from(file.starts_with("msyh") && face.bytes().starts_with(b"ttcf"));
    for index in (0..=preferred).rev() {
        face.index = index;
        let mut probe = FontDefinitions::empty();
        probe.font_data.insert("候选".into(), face.clone().into());
        probe
            .families
            .insert(FontFamily::Proportional, vec!["候选".into()]);
        if Fonts::new(Default::default(), probe).has_glyphs(
            &FontId::proportional(16.),
            "单人游戏设置世界静音Explorer0123456789",
        ) {
            return Some(face);
        }
    }
    None
}

fn definitions(body: FontData, bold: Option<FontData>) -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert("正文".into(), body.into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["正文".into()]);
    }
    let mut titles = vec!["正文".into()];
    if let Some(face) = bold {
        fonts.font_data.insert("标题".into(), face.into());
        titles.insert(0, "标题".into());
    }
    fonts.families.insert(display(20.).family, titles);
    fonts
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "需要 Windows 已安装的微软雅黑 UI 常规和粗体"]
fn windows_yahei_glyphs_and_regular_fallback() {
    let directory = Path::new(&env::var_os("SystemRoot").unwrap()).join("Fonts");
    let regular = read_face(&directory, "msyh.ttc").unwrap();
    let bold = read_face(&directory, "msyhbd.ttc").unwrap();
    assert_eq!((regular.index, bold.index), (1, 1));
    let sample = "单人游戏生存设置雨雪粒子证书流量世界静音视野范围Explorer0123456789.%×°↑↓";
    for heading in [Some(bold), None] {
        let mut fonts = Fonts::new(Default::default(), definitions(regular.clone(), heading));
        for font in [FontId::proportional(16.), display(30.)] {
            assert!(fonts.has_glyphs(&font, sample));
        }
    }
}
