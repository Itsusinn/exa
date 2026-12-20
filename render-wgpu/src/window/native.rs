//! Single owning thread, one window for the lifetime of this process.
use anyhow::{ensure, Context, Result};
use std::{
    cell::Cell,
    num::NonZeroIsize,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::{
            LibraryLoader::GetModuleHandleW, StationsAndDesktops::*, Threading::GetCurrentThreadId,
        },
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
};

fn desktop_name(handle: HDESK) -> Result<String> {
    let mut name = [0u16; 256];
    let mut bytes = 0;
    // SAFETY: storage and size are in bytes, the borrowed desktop stays open.
    unsafe {
        ensure!(
            !handle.is_null()
                && GetUserObjectInformationW(
                    handle,
                    UOI_NAME,
                    name.as_mut_ptr().cast(),
                    std::mem::size_of_val(&name) as u32,
                    &mut bytes
                ) != 0,
            "cannot verify desktop: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(String::from_utf16(
        &name[..name.iter().position(|&v| v == 0).context("desktop name")?],
    )?)
}

pub fn verify_desktop() -> Result<String> {
    ensure!(!std::env::var("EXA_R10_ADAPTER")
        .context("set EXA_R10_ADAPTER to full hardware name")?
        .is_empty());
    let expected = std::env::var("EXA_R10_DESKTOP")
        .context("requires isolated lpDesktop and EXA_R10_DESKTOP")?;
    // SAFETY: thread desktop is borrowed, only the read-only input handle is owned.
    unsafe {
        let current = desktop_name(GetThreadDesktop(GetCurrentThreadId()))?;
        let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        ensure!(!input.is_null(), "cannot check input desktop");
        let name = desktop_name(input);
        ensure!(CloseDesktop(input) != 0);
        ensure!(
            expected == current
                && current.is_ascii()
                && !current.eq_ignore_ascii_case("Default")
                && !current.eq_ignore_ascii_case(&name?),
            "requires isolated non-input desktop"
        );
        Ok(current)
    }
}

#[derive(Copy, Clone, Default)]
struct Events {
    sizes: u32,
    last: [u32; 2],
    close: bool,
    destroyed: bool,
    activated: bool,
}
thread_local! {
    static EVENTS: Cell<Events> = Cell::default();
}

// No allocations or mutable borrows across synchronous Win32 callbacks.
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let mut e = EVENTS.get();
    match msg {
        WM_SIZE => {
            e.sizes = e.sizes.saturating_add(1);
            e.last = [l as u32 & 0xffff, (l as u32 >> 16) & 0xffff];
        }
        WM_SETFOCUS => e.activated = true,
        WM_ACTIVATE if w & 0xffff != WA_INACTIVE as usize => e.activated = true,
        WM_CLOSE => e.close = true, // Never destroy while wgpu borrows our HWND.
        WM_DESTROY => {
            e.destroyed = true;
            unsafe { PostQuitMessage(0) };
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    EVENTS.set(e);
    0
}

pub struct Window(HWND);

impl Window {
    pub fn new([width, height]: [u32; 2]) -> Result<Self> {
        verify_desktop()?;
        // SAFETY: module and static UTF-16 class name outlive the single window.
        // A borderless client has the exact requested physical extent.
        unsafe {
            ensure!(
                !SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null()
            );
            let class = WNDCLASSW {
                hInstance: GetModuleHandleW(null()),
                lpszClassName: w!("exa-r10-replay"),
                lpfnWndProc: Some(procedure),
                ..Default::default()
            };
            ensure!(!class.hInstance.is_null() && RegisterClassW(&class) != 0);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                class.lpszClassName,
                WS_POPUP,
                0,
                0,
                width as i32,
                height as i32,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            ensure!(
                !hwnd.is_null(),
                "CreateWindowExW: {}",
                std::io::Error::last_os_error()
            );
            let window = Self(hwnd);
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            ensure!(window.size()? == [width, height] && IsWindowVisible(hwnd) != 0);
            Ok(window)
        }
    }

    pub fn surface(&self, gpu: &crate::Gpu) -> Result<wgpu::Surface<'_>> {
        let mut raw =
            wgpu::rwh::Win32WindowHandle::new(NonZeroIsize::new(self.0 as isize).context("HWND")?);
        // SAFETY: the borrowed window cannot be closed until the surface drops.
        // WM_CLOSE only sets a flag. All creation and destruction is on this thread.
        unsafe {
            raw.hinstance = NonZeroIsize::new(GetModuleHandleW(null()) as isize);
            Ok(gpu
                .instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: raw.into(),
                    raw_display_handle: Some(wgpu::rwh::WindowsDisplayHandle::new().into()),
                })?)
        }
    }

    fn pump(&self) -> Result<()> {
        // SAFETY: process only our own thread queue on the window thread.
        unsafe {
            let mut message = MSG::default();
            for _ in 0..1024 {
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    return Ok(());
                }
                ensure!(message.message != WM_QUIT, "unexpected WM_QUIT");
                DispatchMessageW(&message);
            }
        }
        anyhow::bail!("message queue did not settle")
    }

    pub fn size(&self) -> Result<[u32; 2]> {
        self.pump()?;
        let e = EVENTS.get();
        ensure!(
            !e.close && !e.destroyed && !e.activated,
            "unexpected close or focus"
        );
        let mut r = RECT::default();
        // SAFETY: owned live HWND and writable client rect.
        unsafe {
            ensure!(GetClientRect(self.0, &mut r) != 0 && IsWindowVisible(self.0) != 0);
            if IsIconic(self.0) != 0 {
                return Ok([0, 0]);
            }
        }
        Ok([r.right.try_into()?, r.bottom.try_into()?])
    }

    pub fn size_events(&self) -> u32 {
        EVENTS.get().sizes
    }

    pub fn resize(&self, size: [u32; 2]) -> Result<()> {
        let before = self.size_events();
        // SAFETY: only resize this window. WM_SIZE is delivered synchronously.
        unsafe {
            ensure!(
                SetWindowPos(
                    self.0,
                    null_mut(),
                    0,
                    0,
                    size[0] as i32,
                    size[1] as i32,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER
                ) != 0
            );
        }
        ensure!(
            self.size()? == size && self.size_events() > before && EVENTS.get().last == size,
            "missing WM_SIZE"
        );
        Ok(())
    }

    pub fn close(mut self) -> Result<()> {
        self.size()?;
        // SAFETY: consuming self requires all surface borrows to have ended.
        unsafe {
            ensure!(PostMessageW(self.0, WM_CLOSE, 0, 0) != 0);
            self.pump()?;
            ensure!(EVENTS.get().close && DestroyWindow(self.0) != 0);
            let hwnd = std::mem::replace(&mut self.0, null_mut());
            let mut quit = MSG::default();
            ensure!(
                EVENTS.get().destroyed
                    && !EVENTS.get().activated
                    && IsWindow(hwnd) == 0
                    && PeekMessageW(&mut quit, null_mut(), WM_QUIT, WM_QUIT, PM_REMOVE) != 0
                    && quit.message == WM_QUIT
                    && quit.wParam == 0
            );
        }
        Ok(())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        if !self.0.is_null() && !EVENTS.get().destroyed {
            // SAFETY: error cleanup on the owning thread, after surface drop.
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
}
