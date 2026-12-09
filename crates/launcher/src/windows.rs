use std::ffi::{OsStr, OsString, c_void};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::Duration;

use endcord_common::HOME_VARIABLE;
use windows_sys::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{DONT_RESOLVE_DLL_REFERENCES, GetModuleHandleW, GetProcAddress, LoadLibraryExW};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAllocEx, VirtualFreeEx};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, CreateRemoteThread, GetExitCodeThread, OpenProcess, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, ResumeThread, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

use crate::{Error, Init, Launch, Launched, command_line};

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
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
    // A bare file name has an empty parent, which CreateProcess refuses as a folder: then Discord starts in ours
    let directory = launch.exe.parent().filter(|dir| !dir.as_os_str().is_empty()).map(|dir| wide(dir.as_os_str()));
    let env = launch.home.map(environment);

    let mut startup: STARTUPINFOW = unsafe { zeroed() };
    startup.cb = size_of::<STARTUPINFOW>() as u32;
    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
    let flags = CREATE_SUSPENDED | if env.is_some() { CREATE_UNICODE_ENVIRONMENT } else { 0 };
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

    let init = match unsafe { inject(process.0, info.dwProcessId, launch.dll, launch.init_timeout) } {
        Ok(init) => init,
        Err(why) => Init::NotInjected(why),
    };
    if launch.dry_run {
        unsafe { TerminateProcess(process.0, 0) };
        unsafe { WaitForSingleObject(process.0, 10_000) };
    } else {
        unsafe { ResumeThread(thread.0) };
    }
    Ok(Launched { pid: info.dwProcessId, init })
}

/// Runs `start` at `parameter` in the process and waits for its exit code
unsafe fn remote_call(process: HANDLE, start: usize, parameter: *const c_void, timeout: Duration) -> Result<Option<u32>, String> {
    let routine: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(start) };
    let thread = unsafe { CreateRemoteThread(process, null(), 0, Some(routine), parameter, 0, null_mut()) };
    if thread.is_null() {
        return Err(format!("CreateRemoteThread: {}", std::io::Error::last_os_error()));
    }
    let thread = Owned(thread);
    if unsafe { WaitForSingleObject(thread.0, timeout.as_millis().min(u32::MAX as u128 - 1) as u32) } != WAIT_OBJECT_0 {
        return Ok(None);
    }
    let mut code = 0u32;
    unsafe { GetExitCodeThread(thread.0, &mut code) };
    Ok(Some(code))
}

unsafe fn inject(process: HANDLE, pid: u32, dll: &Path, timeout: Duration) -> Result<Init, String> {
    let dll = std::path::absolute(dll).map_err(|error| format!("{}: {error}", dll.display()))?;
    if !dll.is_file() {
        return Err(format!("{} doesn't exist", dll.display()));
    }
    let path = wide(dll.as_os_str());
    let bytes = path.len() * 2;
    let remote = unsafe { VirtualAllocEx(process, null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
    if remote.is_null() {
        return Err(format!("VirtualAllocEx: {}", std::io::Error::last_os_error()));
    }
    let written = unsafe { WriteProcessMemory(process, remote, path.as_ptr() as *const c_void, bytes, null_mut()) };
    if written == 0 {
        unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
        return Err(format!("WriteProcessMemory: {}", std::io::Error::last_os_error()));
    }

    // kernel32 sits at the same address in every process of this boot
    let kernel32 = unsafe { GetModuleHandleW(wide(OsStr::new("kernel32.dll")).as_ptr()) };
    let load_library = unsafe { GetProcAddress(kernel32, c"LoadLibraryW".as_ptr() as *const u8) }.ok_or("LoadLibraryW not found")? as usize;
    let loaded = unsafe { remote_call(process, load_library, remote, timeout) };
    unsafe { VirtualFreeEx(process, remote, 0, MEM_RELEASE) };
    let name = dll.file_name().ok_or("the library has no file name")?;
    match loaded? {
        // The thread's exit code holds only the low 32 bits of the module's address, which can be 0 for a module that
        // did load: the module list says which
        Some(0) if unsafe { module_base(pid, name) }.is_none() => return Err("LoadLibraryW failed inside Discord".into()),
        None => return Err("LoadLibraryW didn't return in time".into()),
        Some(_) => {}
    }
    let base = unsafe { module_base(pid, name) }.ok_or("the library loaded but isn't in Discord's module list")?;
    let offset = unsafe { export_offset(&dll, c"endcord_init") }.ok_or("the library has no endcord_init")?;
    Ok(match unsafe { remote_call(process, base + offset, null(), timeout) }? {
        Some(0) => Init::Running,
        Some(1) => Init::Refused,
        Some(_) => Init::Failed,
        None => Init::TimedOut,
    })
}

/// Where `name` is loaded in process `pid`
unsafe fn module_base(pid: u32, name: &OsStr) -> Option<usize> {
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) });
    if snapshot.0 == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut entry: MODULEENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
    let wanted = name.to_string_lossy().to_lowercase();
    let mut more = unsafe { Module32FirstW(snapshot.0, &mut entry) } != 0;
    while more {
        let length = entry.szModule.iter().position(|&c| c == 0).unwrap_or(entry.szModule.len());
        if OsString::from_wide(&entry.szModule[..length]).to_string_lossy().to_lowercase() == wanted {
            return Some(entry.modBaseAddr as usize);
        }
        more = unsafe { Module32NextW(snapshot.0, &mut entry) } != 0;
    }
    None
}

/// An export's distance from the start of its library, read by mapping the library here without running it
unsafe fn export_offset(dll: &Path, export: &std::ffi::CStr) -> Option<usize> {
    let module = unsafe { LoadLibraryExW(wide(dll.as_os_str()).as_ptr(), null_mut(), DONT_RESOLVE_DLL_REFERENCES) };
    if module.is_null() {
        return None;
    }
    let address = unsafe { GetProcAddress(module, export.as_ptr() as *const u8) }.map(|function| function as usize);
    let offset = address.map(|address| address - module as usize);
    unsafe { FreeLibrary(module) };
    offset
}

/// Process ids of every running `exe`, compared by full path
pub fn running(exe: &Path) -> Vec<u32> {
    let Some(file_name) = exe.file_name().map(|name| name.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let wanted = std::path::absolute(exe).unwrap_or_else(|_| exe.to_path_buf()).to_string_lossy().to_lowercase();
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) });
    if snapshot.0 == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) } != 0;
    while more {
        let length = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        if OsString::from_wide(&entry.szExeFile[..length]).to_string_lossy().to_lowercase() == file_name
            && image_path(entry.th32ProcessID).is_some_and(|path| path.to_string_lossy().to_lowercase() == wanted)
        {
            found.push(entry.th32ProcessID);
        }
        more = unsafe { Process32NextW(snapshot.0, &mut entry) } != 0;
    }
    found
}

fn image_path(pid: u32) -> Option<PathBuf> {
    let process = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
    if process.0.is_null() {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut length) } == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buffer[..length as usize])))
}

/// Ends the processes and waits up to `timeout` for each. Returns the ones that are still there.
pub fn stop(pids: &[u32], timeout: Duration) -> Vec<u32> {
    let mut left = Vec::new();
    for &pid in pids {
        let process = Owned(unsafe { OpenProcess(PROCESS_TERMINATE | windows_sys::Win32::System::Threading::PROCESS_SYNCHRONIZE, 0, pid) });
        if process.0.is_null() {
            continue;
        }
        unsafe { TerminateProcess(process.0, 0) };
        if unsafe { WaitForSingleObject(process.0, timeout.as_millis() as u32) } != WAIT_OBJECT_0 {
            left.push(pid);
        }
    }
    left
}

/// Minimizes `pid`'s main window once it shows: waits up to `timeout` for a visible, titled, unowned top-level window of
/// that process, minimizes it, and does it once more should Discord restore it while it finishes starting. Returns
/// whether a window was minimized.
pub fn minimize_when_shown(pid: u32, timeout: Duration) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_MINIMIZE, ShowWindow,
    };

    struct Search {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn each(window: HWND, data: LPARAM) -> i32 {
        let search = unsafe { &mut *(data as *mut Search) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        let main = owner == search.pid
            && unsafe { IsWindowVisible(window) } != 0
            && unsafe { GetWindow(window, GW_OWNER) }.is_null()
            && unsafe { GetWindowTextLengthW(window) } > 0;
        if main {
            search.found = window;
            return 0;
        }
        1
    }
    let find = || {
        let mut search = Search { pid, found: std::ptr::null_mut() };
        unsafe { EnumWindows(Some(each), &mut search as *mut Search as LPARAM) };
        (!search.found.is_null()).then_some(search.found)
    };

    let started = std::time::Instant::now();
    while started.elapsed() < timeout {
        if let Some(window) = find() {
            unsafe { ShowWindow(window, SW_MINIMIZE) };
            // Discord may put its window back as it restores its last size and place; give that a moment, then again
            std::thread::sleep(Duration::from_millis(1500));
            if let Some(window) = find()
                && unsafe { IsIconic(window) } == 0
            {
                unsafe { ShowWindow(window, SW_MINIMIZE) };
            }
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}
