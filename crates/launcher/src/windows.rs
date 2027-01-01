use std::ffi::{OsStr, OsString, c_void};
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use endcord_common::HOME_VARIABLE;
use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::LibraryLoader::{DONT_RESOLVE_DLL_REFERENCES, GetModuleHandleW, GetProcAddress, LoadLibraryExW};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx};
use windows_sys::Win32::System::ProcessStatus::{EnumProcessModules, GetModuleBaseNameW};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, CreateRemoteThread, GetExitCodeThread, OpenProcess, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, ResumeThread, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

use crate::{Error, Init, Launch, Launched, command_line};

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

/// A handle this module opened and alone closes
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: a valid handle of ours, closed once, here.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// This process's environment with `ENDCORD_HOME` set, as a CreateProcess block
fn environment(home: &Path) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(name, _)| !name.eq_ignore_ascii_case(HOME_VARIABLE)).collect();
    vars.push((HOME_VARIABLE.into(), home.as_os_str().to_owned()));
    vars.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let mut block = Vec::new();
    for (name, value) in vars {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// Starts Discord with the loader. Err only if Discord itself didn't start.
pub fn launch(launch: &Launch<'_>) -> Result<Launched, Error> {
    let exe = wide(launch.exe.as_os_str());
    let mut line = wide(OsStr::new(&command_line(launch.exe, launch.args)));
    // A bare file name has an empty parent, which CreateProcess refuses, so Discord then starts in our folder
    let directory = launch.exe.parent().filter(|dir| !dir.as_os_str().is_empty()).map(|dir| wide(dir.as_os_str()));
    let env = launch.home.map(environment);

    let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut info = PROCESS_INFORMATION::default();
    let flags = CREATE_SUSPENDED | if env.is_some() { CREATE_UNICODE_ENVIRONMENT } else { 0 };
    // SAFETY: `exe` and `directory` end in a zero, `line` is a writable copy CreateProcessW may change, and the
    // environment block ends in two zeros as CREATE_UNICODE_ENVIRONMENT expects. All of them outlive the call.
    let created = unsafe {
        CreateProcessW(
            exe.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            flags,
            env.as_ref().map_or(null(), |env| env.as_ptr() as *const c_void),
            directory.as_ref().map_or(null(), |dir| dir.as_ptr()),
            &startup,
            &mut info,
        )
    };
    if created == 0 {
        return Err(Error::Start(std::io::Error::last_os_error().to_string()));
    }
    let process = Owned(info.hProcess);
    let thread = Owned(info.hThread);

    // SAFETY: `process` is the suspended process just created and only ever runs code there, never in ours.
    let init = match unsafe { inject(process.0, launch.dll, launch.init_timeout) } {
        Ok(init) => init,
        Err(why) => Init::NotInjected(why),
    };
    // SAFETY: both handles came from CreateProcessW above and stay open until `process` and `thread` drop.
    unsafe {
        if launch.dry_run {
            TerminateProcess(process.0, 0);
            WaitForSingleObject(process.0, 10_000);
        } else {
            ResumeThread(thread.0);
        }
    }
    Ok(Launched { pid: info.dwProcessId, init })
}

/// Runs `start` at `parameter` in the process and waits for its exit code
///
/// # Safety
/// `start` must be the address, in `process`, of a function taking one pointer-sized argument, and `parameter` what it
/// expects there. Nothing runs in this process.
unsafe fn remote_call(process: HANDLE, start: usize, parameter: *const c_void, timeout: Duration, late: Duration) -> Result<Option<u32>, String> {
    // SAFETY: never called here, only passed as the remote thread's start. Both callers pass a non-zero address.
    let routine: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(start) };
    // SAFETY: the caller vouches for `start` and `parameter` inside `process`, a handle it holds open.
    let thread = unsafe { CreateRemoteThread(process, null(), 0, Some(routine), parameter, 0, null_mut()) };
    if thread.is_null() {
        return Err(format!("CreateRemoteThread: {}", std::io::Error::last_os_error()));
    }
    let thread = Owned(thread);
    let mut code = 0u32;
    // SAFETY: `thread` is open until it drops, and GetExitCodeThread writes only `code`.
    unsafe {
        let millis = |duration: Duration| duration.as_millis().min(u32::MAX as u128 - 1) as u32;
        // Past the timeout, init may be halfway through patching Discord's code, and resuming Discord then would run
        // it half-patched. A slow first scan gets more time to finish before Discord goes on regardless.
        if WaitForSingleObject(thread.0, millis(timeout)) != WAIT_OBJECT_0 && (late.is_zero() || WaitForSingleObject(thread.0, millis(late)) != WAIT_OBJECT_0) {
            return Ok(None);
        }
        GetExitCodeThread(thread.0, &mut code);
    }
    Ok(Some(code))
}

/// How much longer a remote call that ran past its timeout is waited for
const LATE_INIT: Duration = Duration::from_secs(90);

/// Loads `dll` into the process and runs its `endcord_init` there
///
/// # Safety
/// `process` must be a handle with full access to a process whose main thread hasn't run yet.
unsafe fn inject(process: HANDLE, dll: &Path, timeout: Duration) -> Result<Init, String> {
    let dll = std::path::absolute(dll).map_err(|error| format!("{}: {error}", dll.display()))?;
    if !dll.is_file() {
        return Err(format!("{} doesn't exist", dll.display()));
    }
    let path = wide(dll.as_os_str());
    let bytes = path.len() * 2;
    // SAFETY: allocates in the other process, through the handle the caller holds.
    let remote = unsafe { VirtualAllocEx(process, null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
    if remote.is_null() {
        return Err(format!("VirtualAllocEx: {}", std::io::Error::last_os_error()));
    }
    // SAFETY: copies all of `path`, `bytes` long, into the remote block of the same size. Our side is only read.
    let written = unsafe { WriteProcessMemory(process, remote, path.as_ptr() as *const c_void, bytes, null_mut()) };
    if written == 0 {
        // SAFETY: the block is ours and nothing there uses it.
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(format!("WriteProcessMemory: {}", std::io::Error::last_os_error()));
    }

    // kernel32 sits at the same address in every process of this boot
    // SAFETY: the name ends in a zero and lives to the end of the statement. kernel32 is loaded in every process.
    let kernel32 = unsafe { GetModuleHandleW(wide(OsStr::new("kernel32.dll")).as_ptr()) };
    // SAFETY: a NUL-terminated name looked up in a loaded module.
    let load_library = unsafe { GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8) }.ok_or("LoadLibraryW not found")? as usize;
    // SAFETY: LoadLibraryW takes one pointer, and `remote` holds the NUL-terminated path in that process.
    let loaded = unsafe { remote_call(process, load_library, remote, timeout, Duration::ZERO) };
    // A thread still inside LoadLibraryW may read the path yet, so the block is only freed once the call has returned
    if !matches!(loaded, Ok(None)) {
        // SAFETY: no remote thread uses the block any more.
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
    }
    let name = dll.file_name().ok_or("the library has no file name")?;
    match loaded? {
        // The exit code is only the low 32 bits of the module's address and can be 0 for a loaded module, so ask the
        // module list. PSAPI uses the process handle directly; Toolhelp32 snapshots fail with ERROR_BAD_LENGTH on
        // suspended Phoenix 2.0 processes.
        Some(0) if module_base(process, name).is_none() => return Err("LoadLibraryW failed inside Discord".into()),
        None => return Err("LoadLibraryW didn't return in time".into()),
        Some(_) => {}
    }
    let base = module_base(process, name).ok_or("the library loaded but isn't in Discord's module list")?;
    let offset = export_offset(&dll, c"endcord_init").ok_or("the library has no endcord_init")?;
    // SAFETY: the same library is mapped there at `base`, so this is its `endcord_init`, which takes one pointer it ignores.
    Ok(match unsafe { remote_call(process, base + offset, null(), timeout, LATE_INIT) }? {
        Some(0) => Init::Running,
        Some(1) => Init::Refused,
        Some(_) => Init::Failed,
        None => Init::TimedOut,
    })
}

/// Where `name` is loaded in process `process`
fn module_base(process: HANDLE, name: &OsStr) -> Option<usize> {
    let wanted = name.to_string_lossy().to_lowercase();
    // 2048 entries leave room for a normal process; the loop grows it if a build loads more modules.
    let mut modules = vec![null_mut::<c_void>(); 2048];
    loop {
        let bytes = modules.len().checked_mul(size_of::<HMODULE>()).and_then(|bytes| u32::try_from(bytes).ok())?;
        let mut needed = 0u32;
        // SAFETY: `modules` is writable for `bytes`, and `needed` is the sole output written besides the array.
        let ok = unsafe { EnumProcessModules(process, modules.as_mut_ptr(), bytes, &mut needed) };
        let needed = usize::try_from(needed).ok()?;
        if ok == 0 || needed > modules.len() * size_of::<HMODULE>() {
            let count = needed / size_of::<HMODULE>();
            if count <= modules.len() || count > 16_384 {
                return None;
            }
            modules.resize(count, null_mut());
            continue;
        }
        let count = (needed / size_of::<HMODULE>()).min(modules.len());
        let mut buffer = vec![0u16; 1024];
        for &module in &modules[..count] {
            if module.is_null() {
                continue;
            }
            // SAFETY: `process` is open, `module` came from its module list, and `buffer` has `buffer.len()` units.
            let length = unsafe { GetModuleBaseNameW(process, module, buffer.as_mut_ptr(), buffer.len() as u32) };
            if length == 0 || length as usize > buffer.len() {
                continue;
            }
            if OsString::from_wide(&buffer[..length as usize]).to_string_lossy().to_lowercase() == wanted {
                return Some(module as usize);
            }
        }
        return None;
    }
}

/// An export's offset in its library, found by mapping the library here without running it
fn export_offset(dll: &Path, export: &std::ffi::CStr) -> Option<usize> {
    // SAFETY: DONT_RESOLVE_DLL_REFERENCES maps the file without calling its entry point or loading its imports, so none
    // of its code runs here. The name ends in a zero and lives to the end of the statement.
    let module = unsafe { LoadLibraryExW(wide(dll.as_os_str()).as_ptr(), null_mut(), DONT_RESOLVE_DLL_REFERENCES) };
    if module.is_null() {
        return None;
    }
    // SAFETY: the export name is a C string, looked up in the module mapped above, which is unmapped right after.
    unsafe {
        let address = GetProcAddress(module, export.as_ptr() as *const u8).map(|function| function as usize);
        FreeLibrary(module);
        address.map(|address| address - module as usize)
    }
}

/// Process ids of every running `exe`, compared by full path
pub fn running(exe: &Path) -> Vec<u32> {
    let Some(file_name) = exe.file_name().map(|name| name.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let wanted = std::path::absolute(exe).unwrap_or_else(|_| exe.to_path_buf()).to_string_lossy().to_lowercase();
    // SAFETY: takes no pointers. The snapshot is closed when `snapshot` drops.
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) });
    if snapshot.0 == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the snapshot is open, and `entry` carries its own size, so the call writes only that much.
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) } != 0;
    while more {
        let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        if OsString::from_wide(&entry.szExeFile[..length]).to_string_lossy().to_lowercase() == file_name
            && image_path(entry.th32ProcessID).is_some_and(|path| path.to_string_lossy().to_lowercase() == wanted)
        {
            found.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &mut entry) } != 0;
    }
    found
}

fn image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: takes no pointers. The handle is closed when `process` drops.
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` starts as the buffer's size in u16s, and on success comes back as the count written, less than that.
    if unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}

/// Ends the processes and waits up to `timeout` for each. Returns the ones that are still there.
pub fn stop(pids: &[u32], timeout: Duration) -> Vec<u32> {
    let mut left = Vec::new();
    for &pid in pids {
        // SAFETY: takes no pointers. The handle is closed when `process` drops.
        let process = Owned(unsafe { OpenProcess(PROCESS_TERMINATE | windows_sys::Win32::System::Threading::PROCESS_SYNCHRONIZE, 0, pid) });
        if process.0.is_null() {
            continue;
        }
        // SAFETY: the handle was just opened with the rights both calls need.
        let ended = unsafe {
            TerminateProcess(process.0, 0);
            WaitForSingleObject(process.0, timeout.as_millis() as u32) == WAIT_OBJECT_0
        };
        if !ended {
            left.push(pid);
        }
    }
    left
}

/// Waits up to `timeout` for `pid`'s main window (visible, titled, unowned) and minimizes it, again if Discord restores
/// it while starting. Returns whether a window was minimized.
pub fn minimize_when_shown(pid: u32, timeout: Duration) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_MINIMIZE, ShowWindow,
    };

    struct Search {
        pid: u32,
        found: HWND,
    }
    // Window functions check the handle they get, so one that has closed since it was found only makes them fail
    unsafe extern "system" fn each(window: HWND, data: LPARAM) -> i32 {
        // SAFETY: `find` lends its `Search` for the EnumWindows call, which calls back on the same thread before returning.
        let search = unsafe { &mut *(data as *mut Search) };
        let mut owner = 0u32;
        // SAFETY: handle checks only. `owner` is the one thing written.
        let main = unsafe {
            GetWindowThreadProcessId(window, &mut owner);
            owner == search.pid && IsWindowVisible(window) != 0 && GetWindow(window, GW_OWNER).is_null() && GetWindowTextLengthW(window) > 0
        };
        if main {
            search.found = window;
            return 0;
        }
        1
    }
    let find = || {
        let mut search = Search { pid, found: std::ptr::null_mut() };
        // SAFETY: `each` takes `search` back from the LPARAM and uses it only until EnumWindows returns.
        unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
        (!search.found.is_null()).then_some(search.found)
    };

    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        if let Some(window) = find() {
            // SAFETY: a window handle, checked by the call.
            unsafe { ShowWindow(window, SW_MINIMIZE) };
            // Discord may restore the window as it applies its saved size and position, so check again after a moment
            std::thread::sleep(Duration::from_millis(1500));
            if let Some(window) = find()
                // SAFETY: as above.
                && unsafe { IsIconic(window) } == 0
            {
                // SAFETY: as above.
                unsafe { ShowWindow(window, SW_MINIMIZE) };
            }
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Per-user install folder for the release zip and `endcord-launch --install`
fn install_folder() -> Result<PathBuf, String> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA isn't set")?;
    Ok(PathBuf::from(local).join("Programs").join("EndcordPhoenix"))
}

fn start_menu_shortcut() -> Result<PathBuf, String> {
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA isn't set")?;
    Ok(PathBuf::from(appdata).join("Microsoft/Windows/Start Menu/Programs/Endcord Phoenix.lnk"))
}

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\EndcordPhoenix";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Endcord Phoenix";

fn wide_string(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn powershell(command: &str) -> Result<(), String> {
    let status = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", command])
        .status()
        .map_err(|error| format!("couldn't run PowerShell: {error}"))?;
    if !status.success() {
        return Err(format!("PowerShell failed ({status})"));
    }
    Ok(())
}

fn write_uninstall_entries(folder: &Path, launcher: &Path) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyExW, RegSetValueExW};
    let key = wide_string(UNINSTALL_KEY);
    let mut handle = std::ptr::null_mut();
    // SAFETY: `key` is NUL-terminated, and `handle` is the sole output written by the call. No security attributes.
    let result =
        unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, std::ptr::null(), 0, KEY_WRITE, std::ptr::null(), &mut handle, std::ptr::null_mut()) };
    if result != 0 {
        return Err(format!("couldn't create the uninstall registry key (error {result})"));
    }
    let set = |name: &str, value: &str| -> Result<(), String> {
        let data = wide_string(value);
        let name = wide_string(name);
        // SAFETY: `handle` is open, both strings end in a zero, and `data` stays valid for the call.
        let result = unsafe { RegSetValueExW(handle, name.as_ptr(), 0, REG_SZ, data.as_ptr() as *const u8, (data.len() * 2) as u32) };
        if result != 0 { Err(format!("couldn't write uninstall entry {name:?} (error {result})")) } else { Ok(()) }
    };
    let set_dword = |name: &str, value: u32| -> Result<(), String> {
        let name = wide_string(name);
        // SAFETY: `handle` is open, `name` ends in a zero, and `value` is one DWORD.
        let result = unsafe { RegSetValueExW(handle, name.as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4) };
        if result != 0 { Err(format!("couldn't write uninstall entry {name:?} (error {result})")) } else { Ok(()) }
    };
    let result = (|| {
        set("DisplayName", "Endcord Phoenix")?;
        set("Publisher", "Endcord")?;
        set("DisplayVersion", env!("CARGO_PKG_VERSION"))?;
        set("InstallLocation", &folder.display().to_string())?;
        set("DisplayIcon", &launcher.display().to_string())?;
        set("UninstallString", &format!("\"{}\" --uninstall", launcher.display()))?;
        set("QuietUninstallString", &format!("\"{}\" --uninstall --quiet", launcher.display()))?;
        set_dword("NoModify", 1)?;
        set_dword("NoRepair", 1)
    })();
    // SAFETY: `handle` came from RegCreateKeyExW and is closed once.
    unsafe { RegCloseKey(handle) };
    result
}

fn remove_uninstall_entries() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyValueW, RegDeleteTreeW};
    let key = wide_string(UNINSTALL_KEY);
    // SAFETY: the subkey name is NUL-terminated. Missing keys are ignored.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    let run = wide_string(RUN_KEY);
    let value = wide_string(RUN_VALUE);
    // SAFETY: both strings are NUL-terminated.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, run.as_ptr(), value.as_ptr()) };
}

/// The Start menu shortcut starts the launcher without pinning one Discord channel. The launcher picks the current
/// Stable, Canary, PTB or Development executable on every start.
fn shortcut_arguments(home: &Path) -> String {
    format!("--restart --home \"{}\"", home.display())
}

/// `endcord-launch --install` and `--uninstall` on Windows. Installs next to the user's other programs and adds a Start
/// menu shortcut and Apps & Features entry. `endcord-launch --uninstall` removes them again.
pub fn install_windows(paths: &endcord_common::Paths, install: bool) -> Result<String, String> {
    let folder = install_folder()?;
    let shortcut = start_menu_shortcut()?;
    if !install {
        let shortcut_gone = match std::fs::remove_file(&shortcut) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(format!("couldn't remove {}: {error}", shortcut.display())),
        };
        remove_uninstall_entries();
        let current = std::env::current_exe().ok();
        let inside = current.as_ref().is_some_and(|exe| exe.starts_with(&folder));
        if inside {
            // The running launcher can't delete itself: let a short-lived shell remove the folder after it exits
            let command = format!("timeout /t 2 /nobreak >nul & rmdir /S /Q \"{}\"", folder.display());
            let _ =
                std::process::Command::new("cmd.exe").args(["/C", &command]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            return Ok(format!(
                "removed the Start menu shortcut{}; the installed files will be removed in a moment",
                if shortcut_gone { "" } else { " (there wasn't one)" }
            ));
        }
        if folder.is_dir() {
            std::fs::remove_dir_all(&folder).map_err(|error| format!("couldn't remove {}: {error}", folder.display()))?;
        }
        return Ok(format!("uninstalled Endcord from {}", folder.display()));
    }
    let self_exe = std::env::current_exe().map_err(|error| format!("couldn't locate endcord-launch: {error}"))?;
    let source = self_exe.parent().ok_or("couldn't locate endcord-launch's folder")?;
    std::fs::create_dir_all(&folder).map_err(|error| format!("couldn't create {}: {error}", folder.display()))?;
    for name in ["endcord-launch.exe", "endcord-start.exe", "endcord-check.exe", endcord_common::LOADER_FILE] {
        let src = source.join(name);
        if !src.is_file() {
            if name == "endcord-check.exe" {
                continue;
            }
            return Err(format!("missing {}", src.display()));
        }
        let dst = folder.join(name);
        if src.canonicalize().ok() == dst.canonicalize().ok() {
            continue;
        }
        if dst.exists() {
            // A running Discord keeps endcord.dll open, so a failure here tells the user to close it first
            std::fs::remove_file(&dst).map_err(|error| format!("couldn't replace {} (close Discord and try again): {error}", dst.display()))?;
        }
        std::fs::copy(&src, &dst).map_err(|error| format!("couldn't copy {} to {}: {error}", src.display(), dst.display()))?;
    }
    let starter = folder.join("endcord-start.exe");
    let _ = std::fs::create_dir_all(shortcut.parent().unwrap_or(&folder));
    let arguments = shortcut_arguments(&paths.root);
    let icon = crate::phoenix_exe().unwrap_or_else(|| starter.clone());
    let script = format!(
        "$w = New-Object -ComObject WScript.Shell; $s = $w.CreateShortcut({}); $s.TargetPath = {}; $s.Arguments = {}; $s.WorkingDirectory = {}; $s.IconLocation = {}; $s.Description = 'Discord Phoenix with Endcord'; $s.Save()",
        ps_quote(&shortcut.display().to_string()),
        ps_quote(&starter.display().to_string()),
        ps_quote(&arguments),
        ps_quote(&folder.display().to_string()),
        ps_quote(&format!("{},0", icon.display())),
    );
    powershell(&script).map_err(|error| format!("couldn't create the Start menu shortcut: {error}"))?;
    write_uninstall_entries(&folder, &folder.join("endcord-launch.exe"))?;
    Ok(format!("installed Endcord to {} and wrote {}", folder.display(), shortcut.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_main_module_through_the_process_handle() {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap();
        // SAFETY: GetCurrentProcess returns a pseudo handle to this process, valid for its lifetime.
        let process = unsafe { GetCurrentProcess() };
        assert!(module_base(process, name).is_some());
        assert!(module_base(process, OsStr::new("no-such-endcord-module.dll")).is_none());
    }

    #[test]
    fn shortcut_arguments_do_not_pin_a_discord_executable() {
        let args = shortcut_arguments(Path::new(r"C:\Users\a\AppData\Roaming\EndcordPhoenix"));
        assert_eq!(args, r#"--restart --home "C:\Users\a\AppData\Roaming\EndcordPhoenix""#);
        assert!(!args.contains("--exe"));
    }
}
