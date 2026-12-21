//! Windows-only process lifetime and desktop isolation for the two fixed hosts.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs::File,
    io,
    mem::{size_of, size_of_val},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG},
    System::{JobObjects::*, StationsAndDesktops::*, Threading::*},
    UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsWindowVisible},
};

pub const LIMIT: u64 = 240;
pub fn limit(profile: &Value) -> u64 {
    if profile == "r10-live-r6-long-v1" {
        2520
    } else {
        LIMIT
    }
}

// Only retain loopback UDP bindings of the job's own visible Godot PID.
// The single-player server binds 127.0.0.1:0; the client binds 0.0.0.0:0.
fn loopback(pid: u32) -> Result<Vec<u16>> {
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetExtendedUdpTable(
            table: *mut u32,
            size: *mut u32,
            sort: i32,
            family: u32,
            class: i32,
            reserved: u32,
        ) -> u32;
    }
    // MIB_UDPTABLE_OWNER_PID: DWORD count, then (IPv4, port, PID) DWORDs.
    let mut data = vec![0u32; 1024];
    loop {
        let mut size = (data.len() * 4) as u32;
        // SAFETY: writable DWORD-aligned buffer of size bytes. AF_INET, UDP_TABLE_OWNER_PID.
        let rc = unsafe { GetExtendedUdpTable(data.as_mut_ptr(), &mut size, 0, 2, 1, 0) };
        if rc == ERROR_INSUFFICIENT_BUFFER && size <= 16 << 20 && size as usize > data.len() * 4 {
            data.resize((size as usize).div_ceil(4), 0);
            continue;
        }
        ensure!(rc == 0, "UDP owner table error {rc}");
        let rows = data
            .get(1..1 + data[0] as usize * 3)
            .context("UDP table length")?;
        return Ok(rows
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|r| r[2] == pid && r[0].to_ne_bytes() == [127, 0, 0, 1])
            .map(|r| u16::from_be(r[1] as u16))
            .collect());
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct Desktop(HDESK);
impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: Desktop owns a successfully opened handle, never attached to this thread.
        unsafe {
            CloseDesktop(self.0);
        }
    }
}
impl Desktop {
    fn name(&self) -> Result<String> {
        let mut buf = [0u16; 256];
        let mut bytes = 0;
        // SAFETY: the size is in bytes and the handle remains live.
        unsafe {
            check(GetUserObjectInformationW(
                self.0,
                UOI_NAME,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf) as u32,
                &mut bytes,
            ))?;
        }
        Ok(String::from_utf16(
            &buf[..buf.iter().position(|x| *x == 0).context("desktop name")?],
        )?)
    }
    fn create(name: &str) -> Result<Self> {
        let raw = wide(name);
        // SAFETY: NUL-terminated unique name. No inheritable desktop handles,
        // switching rights, global hooks, or changes to the caller's desktop.
        unsafe {
            let input = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
            ensure!(
                !input.is_null(),
                "input desktop unknown: {}",
                io::Error::last_os_error()
            );
            let input = Desktop(input);
            SetLastError(0);
            let h = CreateDesktopW(
                raw.as_ptr(),
                null(),
                null(),
                0,
                DESKTOP_CREATEWINDOW | DESKTOP_READOBJECTS | DESKTOP_ENUMERATE,
                null(),
            );
            let err = GetLastError();
            ensure!(!h.is_null(), "CreateDesktopW error {err}");
            let desk = Desktop(h);
            ensure!(
                err != ERROR_ALREADY_EXISTS
                    && desk.name()? == name
                    && !input.name()?.eq_ignore_ascii_case(name),
                "desktop isolation failed"
            );
            Ok(desk)
        }
    }
}

pub fn random_name() -> Result<String> {
    let mut bytes = [0u8; 16];
    // SAFETY: buffer has 16 writable bytes, using the system RNG.
    unsafe {
        ensure!(
            BCryptGenRandom(
                null_mut(),
                bytes.as_mut_ptr(),
                16,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG
            ) == 0,
            "desktop name RNG"
        );
    }
    Ok(format!("exa-r10-{:032x}", u128::from_ne_bytes(bytes)))
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialized once on the aligned allocation held by this Vec.
        unsafe {
            DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast());
        }
    }
}

// Keep an open handle to the actual GUI process. Godot's console wrapper
// can create a second process whose exit also needs to be checked.
struct Observer {
    job: HANDLE,
    gui: Option<(u32, OwnedHandle)>,
    access: u32,
}
unsafe extern "system" fn observe(hwnd: HWND, arg: LPARAM) -> i32 {
    // SAFETY: EnumDesktopWindows calls synchronously with our exclusive pointer.
    // Only query process membership and visibility on the newly created desktop.
    unsafe {
        let state = &mut *(arg as *mut Observer);
        let mut pid = 0;
        if state.gui.is_none()
            && IsWindowVisible(hwnd) != 0
            && GetWindowThreadProcessId(hwnd, &mut pid) != 0
        {
            let h = OpenProcess(state.access, 0, pid);
            if !h.is_null() {
                let process = OwnedHandle::from_raw_handle(h);
                let mut member = 0;
                if IsProcessInJob(h, state.job, &mut member) != 0 && member != 0 {
                    state.gui = Some((pid, process));
                }
            }
        }
    }
    1
}

fn exit(process: &OwnedHandle) -> Result<u32> {
    let mut code = 0;
    // SAFETY: live process handle with query access, valid out parameter.
    unsafe {
        check(GetExitCodeProcess(process.as_raw_handle(), &mut code))?;
    }
    Ok(code)
}

// A private job normally contains just the wrapper and the engine. Reject a
// truncated snapshot instead of selecting the first of unknown candidates.
fn engine(job: HANDLE, wrapper: u32, expected: &Path) -> Result<Option<OwnedHandle>> {
    #[repr(C)]
    #[derive(Default)]
    struct Members {
        assigned: u32,
        count: u32,
        ids: [usize; 32],
    }
    let mut members = Members::default();
    // SAFETY: layout of JOBOBJECT_BASIC_PROCESS_ID_LIST with space for 32 PIDs.
    unsafe {
        check(QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            (&raw mut members).cast(),
            size_of_val(&members) as u32,
            null_mut(),
        ))
        .context("job process list")?;
    }
    ensure!(members.assigned == members.count, "incomplete job list");
    let mut found = None;
    for &id in members
        .ids
        .get(..members.count as usize)
        .context("oversized job list")?
    {
        let id = u32::try_from(id)?;
        if id == wrapper {
            continue;
        }
        // SAFETY: own successful opens, recheck membership before reading the
        // image to guard against PID reuse between enumeration and OpenProcess.
        unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                id,
            );
            ensure!(
                !raw.is_null(),
                "open job member: {}",
                io::Error::last_os_error()
            );
            let handle = OwnedHandle::from_raw_handle(raw);
            let mut member = 0;
            check(IsProcessInJob(raw, job, &mut member))?;
            ensure!(member != 0, "job membership changed");
            let mut name = vec![0u16; 32768];
            let mut len = name.len() as u32;
            check(QueryFullProcessImageNameW(
                raw,
                0,
                name.as_mut_ptr(),
                &mut len,
            ))?;
            let actual =
                PathBuf::from(String::from_utf16(&name[..len as usize])?).canonicalize()?;
            if actual == expected {
                ensure!(found.is_none(), "ambiguous Godot engine processes");
                found = Some(handle);
            }
        }
    }
    Ok(found)
}

fn godot_image(app: &str) -> Result<PathBuf> {
    // launch::host already verified the case-insensitive _console.exe suffix.
    let stem = app
        .get(..app.len().saturating_sub("_console.exe".len()))
        .context("Godot console path")?;
    Ok(PathBuf::from(format!("{stem}.exe")).canonicalize()?)
}

pub fn run(
    app: &str,
    cmd: &str,
    desktop: &str,
    env: &[u16],
    dir: &Path,
    report: &mut Value,
    mut monitor: Option<&mut crate::sampling::Monitor>,
) -> Result<()> {
    let desk = Desktop::create(desktop)?;
    let mut expected = None;
    if let Some(m) = monitor.as_deref_mut() {
        if report["host"] == "godot" {
            match godot_image(app) {
                Ok(path) => expected = Some(path),
                Err(e) => m.fail(e.context("expected Godot engine")),
            }
        }
    }
    let mut name = wide(desktop);
    let exe = wide(app);
    let mut args = wide(cmd);
    let cwd = wide(dir.to_str().context("run directory")?);
    let stdin = File::open("NUL")?;
    let log = File::create_new(dir.join("stdout.log"))?;
    let streams = [stdin.as_raw_handle(), log.as_raw_handle()];
    // SAFETY: the attribute list references these two arrays only through
    // CreateProcessW. Neither the job nor the desktop is inherited. Atomic job
    // assignment covers descendants even if the launcher exits during spawn.
    let (job, process, pid) = unsafe {
        let raw = CreateJobObjectW(null(), null());
        ensure!(!raw.is_null(), "create job: {}", io::Error::last_os_error());
        let job = OwnedHandle::from_raw_handle(raw);
        let jobs = [raw];
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        let mut bytes = 0;
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
        ensure!(bytes > 0);
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 2, 0, &mut bytes))?;
        let _attrs = Attributes(storage);
        for h in streams {
            check(SetHandleInformation(
                h,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
        }
        for (key, handles) in [
            (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &streams[..]),
            (PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs[..]),
        ] {
            check(UpdateProcThreadAttribute(
                list,
                0,
                key as usize,
                handles.as_ptr().cast(),
                size_of_val(handles),
                null_mut(),
                null(),
            ))?;
        }
        let mut si = STARTUPINFOEXW {
            lpAttributeList: list,
            ..Default::default()
        };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.lpDesktop = name.as_mut_ptr();
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES | STARTF_FORCEOFFFEEDBACK;
        si.StartupInfo.hStdInput = streams[0];
        si.StartupInfo.hStdOutput = streams[1];
        si.StartupInfo.hStdError = streams[1];
        let mut pi = PROCESS_INFORMATION::default();
        if let Some(m) = monitor.as_deref_mut() {
            m.launch();
        }
        check(CreateProcessW(
            exe.as_ptr(),
            args.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        ))
        .context("isolated CreateProcessW")?;
        drop(OwnedHandle::from_raw_handle(pi.hThread));
        (
            job,
            OwnedHandle::from_raw_handle(pi.hProcess),
            pi.dwProcessId,
        )
    };
    drop(stdin);
    drop(log);
    report["pid"] = json!(pid);
    let start = Instant::now();
    if let Some(m) = monitor.as_deref_mut() {
        if report["host"] == "wgpu" {
            m.bind(&process, app);
        }
    }
    let mut state = Observer {
        job: job.as_raw_handle(),
        gui: None,
        access: PROCESS_QUERY_LIMITED_INFORMATION
            | if monitor.is_some() {
                PROCESS_SYNCHRONIZE
            } else {
                0
            },
    };
    let mut poll = start;
    let live = report["mode"]
        .as_str()
        .is_some_and(|m| m.starts_with("live-"));
    let mut ports = Vec::new();
    let mut last_udp = start;
    loop {
        // Only the Godot engine search uses a shorter poll. Window observation
        // remains independent and mandatory, including on sampler failure.
        if let (Some(m), Some(image)) = (monitor.as_deref_mut(), &expected) {
            if m.pending() {
                if start.elapsed() >= Duration::from_secs(5) {
                    m.fail(anyhow::anyhow!("Godot engine search timeout"));
                } else {
                    match engine(state.job, pid, image) {
                        Ok(Some(h)) => m.bind(&h, &image.to_string_lossy()),
                        Ok(None) => (),
                        Err(e) => m.fail(e),
                    }
                }
                if m.pending() && Instant::now() < poll {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
            }
        }
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: our private job and desktop live throughout this poll.
        unsafe {
            check(QueryInformationJobObject(
                state.job,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            ))
            .context("job accounting")?;
            if info.ActiveProcesses == 0 {
                if let Some(m) = monitor.as_deref_mut() {
                    m.job_empty();
                }
                break;
            }
            if state.gui.is_none() {
                // Before creation an empty desktop can return FALSE with no error.
                // Success still requires a visible member window before job exit.
                SetLastError(0);
                let found = EnumDesktopWindows(desk.0, Some(observe), (&raw mut state) as isize);
                if found == 0 && GetLastError() != 0 {
                    return Err(io::Error::last_os_error()).context("enumerate isolated desktop");
                }
                if let (Some(m), Some((id, handle))) = (monitor.as_deref_mut(), &state.gui) {
                    m.discover(*id, handle);
                }
            }
        }
        if live && last_udp.elapsed() >= Duration::from_millis(100) {
            if let Some((pid, _)) = state.gui.as_ref() {
                for port in loopback(*pid)? {
                    if !ports.contains(&port) {
                        ports.push(port);
                        report["loopback_udp_ports"] = json!(ports);
                    }
                }
            }
            last_udp = Instant::now();
        }
        if start.elapsed() >= Duration::from_secs(limit(&report["profile"])) {
            report["timeout"] = json!(true);
            // Closing the private job on return also covers a failed termination.
            unsafe {
                check(TerminateJobObject(state.job, 124))?;
            }
            anyhow::bail!("isolated job timeout");
        }
        let interval = Duration::from_millis(25);
        poll = Instant::now() + interval;
        if !monitor.as_ref().is_some_and(|m| m.pending()) {
            std::thread::sleep(interval);
        }
    }
    let status = exit(&process)?;
    report["exit"] = json!(status);
    std::fs::write(dir.join("exit.txt"), format!("{status}\n"))?;
    ensure!(status == 0, "launcher exit {status}");
    if report["host"] == "wgpu" && report["mode"] == "capture" {
        ensure!(state.gui.is_none(), "unexpected visible offscreen window");
        return Ok(());
    }
    let (gui_pid, gui) = state
        .gui
        .context("no visible job window on isolated desktop")?;
    ensure!(
        (gui_pid == pid) == (report["host"] == "wgpu"),
        "unexpected window owner"
    );
    let code = exit(&gui)?;
    report["window_pid"] = json!(gui_pid);
    report["window_exit"] = json!(code);
    ensure!(code == 0, "window process exit {code}");
    Ok(())
}
