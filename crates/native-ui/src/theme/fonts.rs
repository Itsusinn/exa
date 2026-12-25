use super::display;
use egui::{epaint::Fonts, Context, FontData, FontDefinitions, FontFamily, FontId};
use std::{env, fs, io, path::Path};

#[cfg(all(test, target_os = "linux"))]
pub(crate) use install_linux as install_for_test;
#[cfg(all(test, not(target_os = "linux")))]
pub(crate) use install_windows as install_for_test;

const CANDIDATES: &[(&str, &str)] = &[
    ("msyh.ttc", "msyhbd.ttc"),
    ("NotoSansSC-VF.ttf", "NotoSansSC-Bold.ttf"),
    ("NotoSansCJKsc-Regular.otf", "NotoSansCJKsc-Bold.otf"),
    ("SourceHanSansSC-Regular.otf", "SourceHanSansSC-Bold.otf"),
    ("Deng.ttf", "Dengb.ttf"),
    ("simsun.ttc", "simhei.ttf"),
];

/// Read system fonts only at host startup. Return the missing path to the launcher.
pub fn install_windows(ctx: &Context) -> io::Result<()> {
    let root = env::var_os("SystemRoot").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Cannot locate the system fonts directory. Check SystemRoot.",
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
        format!("No readable Simplified Chinese font in {}. Install Microsoft YaHei (msyh.ttc) or Noto Sans SC (NotoSansSC-VF.ttf), check access permissions and restart.", directory.display()),
    ))
}

#[cfg(target_os = "linux")]
pub fn install_linux(ctx: &Context) -> io::Result<()> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{index}\n%{file}", "sans:lang=zh-cn"])
        .output()
        .map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Cannot start fc-match. Install fontconfig. {e}"),
            )
        })?;
    let missing = || {
        io::Error::new(
            io::ErrorKind::NotFound,
            "Install a Simplified Chinese font such as Noto Sans CJK SC and refresh fontconfig.",
        )
    };
    if !output.status.success() {
        return Err(missing());
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| missing())?;
    let (index, path) = text.split_once('\n').ok_or_else(missing)?;
    // Fontconfig stores a named variable font instance in the upper 16 bits.
    let index = index.parse::<u32>().map_err(|_| missing())? & 0xffff;
    let face =
        checked_face(FontData::from_owned(fs::read(path)?), index..=index).ok_or_else(missing)?;
    ctx.set_fonts(definitions(face, None));
    super::style(ctx);
    Ok(())
}

fn read_face(directory: &Path, file: &str) -> Option<FontData> {
    let face = FontData::from_owned(fs::read(directory.join(file)).ok()?);
    // Prefer YaHei UI at face index one. Use the first face for older single-face files.
    let preferred = u32::from(file.starts_with("msyh") && face.bytes().starts_with(b"ttcf"));
    checked_face(face, (0..=preferred).rev())
}

fn checked_face(mut face: FontData, indices: impl Iterator<Item = u32>) -> Option<FontData> {
    for index in indices {
        face.index = index;
        let mut probe = FontDefinitions::empty();
        probe
            .font_data
            .insert("candidate".into(), face.clone().into());
        probe
            .families
            .insert(FontFamily::Proportional, vec!["candidate".into()]);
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
    fonts.font_data.insert("body".into(), body.into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec!["body".into()]);
    }
    let mut titles = vec!["body".into()];
    if let Some(face) = bold {
        fonts.font_data.insert("title".into(), face.into());
        titles.insert(0, "title".into());
    }
    fonts.families.insert(display(20.).family, titles);
    fonts
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires installed Microsoft YaHei UI regular and bold faces"]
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
