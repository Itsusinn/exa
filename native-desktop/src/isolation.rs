use anyhow::Result;
#[cfg(windows)]
use anyhow::{ensure, Context};

#[cfg(windows)]
pub fn verify() -> Result<String> {
    use windows_sys::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};

    fn name(desktop: HDESK) -> Result<String> {
        let mut buf = [0u16; 256];
        let mut written = 0;
        // SAFETY: The handle stays valid during the call and the buffer length is in bytes.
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
                "Could not read desktop name: {}",
                std::io::Error::last_os_error()
            );
        }
        let end = buf
            .iter()
            .position(|&v| v == 0)
            .context("Desktop name too long")?;
        Ok(String::from_utf16(&buf[..end])?)
    }

    let expected = std::env::var("EXA_R10_DESKTOP")?;
    // SAFETY: Borrow the thread desktop. Close the read-only input desktop handle even if the query fails.
    unsafe {
        let current = name(GetThreadDesktop(GetCurrentThreadId()))?;
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        ensure!(!input.is_null(), "Could not verify input desktop");
        let active = name(input);
        ensure!(
            CloseDesktop(input) != 0,
            "Could not close input desktop handle"
        );
        ensure!(
            isolated(&expected, &current, &active?),
            "Checks must run on the designated isolated non-input desktop"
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
    anyhow::bail!("Desktop isolation requires Windows")
}
