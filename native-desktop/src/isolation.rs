use anyhow::{ensure, Context, Result};

#[cfg(windows)]
pub fn verify() -> Result<String> {
    use windows_sys::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};

    fn name(desktop: HDESK) -> Result<String> {
        let mut buf = [0u16; 256];
        let mut written = 0;
        // SAFETY: 调用期间句柄有效，缓冲长度以字节传入。
        unsafe {
            ensure!(
                !desktop.is_null()
                    && GetUserObjectInformationW(
                        desktop,
                        UOI_NAME,
                        buf.as_mut_ptr().cast(),
                        std::mem::size_of_val(&buf) as u32,
                        &mut written,
                    ) != 0,
                "无法读取桌面名称 {}",
                std::io::Error::last_os_error()
            );
        }
        let end = buf.iter().position(|&v| v == 0).context("桌面名称过长")?;
        Ok(String::from_utf16(&buf[..end])?)
    }

    let expected = std::env::var("EXA_R10_DESKTOP")?;
    // SAFETY: 线程桌面仅借用。只打开输入桌面的只读句柄，读取失败也关闭。
    unsafe {
        let current = name(GetThreadDesktop(GetCurrentThreadId()))?;
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        ensure!(!input.is_null(), "无法核实输入桌面");
        let active = name(input);
        ensure!(CloseDesktop(input) != 0, "无法关闭输入桌面句柄");
        ensure!(
            isolated(&expected, &current, &active?),
            "验收必须在指定的独立非输入桌面运行"
        );
        Ok(current)
    }
}

#[cfg(windows)]
fn isolated(expected: &str, current: &str, input: &str) -> bool {
    !current.is_empty()
        && current.is_ascii()
        && expected == current
        && !input.is_empty()
        && !current.eq_ignore_ascii_case("Default")
        && !current.eq_ignore_ascii_case(input)
}

#[cfg(windows)]
#[test]
fn rejects_wrong_or_input_desktop_without_opening_handles() {
    assert!(isolated("test", "test", "Default"));
    assert!(!isolated("test", "Test", "Default"));
    assert!(!isolated("test", "test", "TEST"));
    assert!(!isolated("Default", "Default", "test"));
    assert!(!isolated("test", "test", ""));
}

#[cfg(not(windows))]
pub fn verify() -> Result<String> {
    anyhow::bail!("隔离桌面仅支持 Windows")
}
