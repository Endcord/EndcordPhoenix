//! Hooks hand-assembled functions in executable memory of this process and runs them.
#![cfg(any(windows, all(unix, target_arch = "x86_64")))]

use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_hook::{Error, Hook};

/// The functions below take their arguments in rcx and rdx, as Windows passes them
type Add = unsafe extern "win64" fn(u64, u64) -> u64;

/// Executable memory holding `code`
#[cfg(windows)]
fn executable(code: &[u8]) -> &'static [u8] {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    assert!(code.len() <= 0x1000);
    // SAFETY: a fresh read-write-execute page, checked non-null, that `code` fits in. It is never freed, so the slice can be 'static.
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
        assert!(!page.is_null());
        std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
        std::slice::from_raw_parts(page, code.len())
    }
}

/// Executable memory holding `code`
#[cfg(unix)]
fn executable(code: &[u8]) -> &'static [u8] {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn mmap(address: *mut c_void, length: usize, protection: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    }
    // PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS
    let anonymous = if cfg!(any(target_os = "linux", target_os = "android")) { 0x20 } else { 0x1000 };
    assert!(code.len() <= 0x1000);
    // SAFETY: a fresh read-write-execute mapping, checked, that `code` fits in. It is never unmapped, so the slice can be 'static.
    unsafe {
        let page = mmap(std::ptr::null_mut(), 0x1000, 7, 2 | anonymous, -1, 0) as *mut u8;
        assert!(!page.is_null() && page as usize != usize::MAX);
        std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
        std::slice::from_raw_parts(page, code.len())
    }
}

/// `a + b + 1000`, with a prologue and a RIP-relative load of the 1000 inside the bytes a hook moves:
/// push rbx; push rsi; sub rsp,28h; mov rax,[rip+K]; add rax,rcx; add rax,rdx; add rsp,28h; pop rsi; pop rbx; ret; K
fn add_plus_thousand() -> &'static [u8] {
    let mut code = vec![0x53, 0x56, 0x48, 0x83, 0xec, 0x28];
    let after_load = code.len() + 7;
    let body = [0x48, 0x01, 0xc8, 0x48, 0x01, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0x5e, 0x5b, 0xc3];
    let constant_at = after_load + body.len() + 3; // K follows three bytes of int3 padding
    code.extend_from_slice(&[0x48, 0x8b, 0x05]);
    code.extend_from_slice(&((constant_at - after_load) as i32).to_le_bytes());
    code.extend_from_slice(&body);
    code.extend_from_slice(&[0xcc; 3]);
    code.extend_from_slice(&1000u64.to_le_bytes());
    executable(&code)
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "win64" fn doubled(a: u64, b: u64) -> u64 {
    // SAFETY: the test stores the trampoline of the hooked `add_plus_thousand`, an Add, before any call can reach this detour.
    unsafe {
        let original: Add = std::mem::transmute(ORIGINAL.load(Ordering::SeqCst));
        2 * original(a, b)
    }
}

#[test]
fn a_hooked_function_runs_the_detour_and_the_trampoline_runs_the_original() {
    let function = add_plus_thousand();
    // SAFETY: `function` is the executable code built above, with Add's signature.
    let call: Add = unsafe { std::mem::transmute(function.as_ptr()) };
    // SAFETY: as above, not hooked yet.
    assert_eq!(unsafe { call(1, 2) }, 1003);

    // SAFETY: the slice ends before the int3 padding, so it is the whole function. Nothing else runs it, and `doubled` is an Add.
    let mut hook = unsafe { Hook::install(&function[..function.len() - 11], doubled as *const () as usize) }.unwrap();
    ORIGINAL.store(hook.original(), Ordering::SeqCst);
    // SAFETY: the hook jumps to `doubled`, which has the same signature and finds ORIGINAL already set.
    assert_eq!(unsafe { call(1, 2) }, 2006, "the call went through the detour");
    // SAFETY: the trampoline runs the original function, so it is an Add too.
    let original: Add = unsafe { std::mem::transmute(hook.original()) };
    // SAFETY: as above.
    assert_eq!(unsafe { original(5, 5) }, 1010, "the trampoline still loads the constant it did");
    let offset = hook.original().abs_diff(hook.target());
    assert!(offset < 0x8000_0000, "the trampoline is {offset:#x} away, out of rel32 reach");

    // SAFETY: this thread is the only one that runs `function`, and it is not inside it.
    unsafe { hook.uninstall() }.unwrap();
    // SAFETY: the original bytes are back, so this is the plain Add again.
    assert_eq!(unsafe { call(1, 2) }, 1003, "uninstalled, the original bytes are back");
    assert!(!hook.is_active());
}

#[test]
fn a_function_too_short_to_patch_is_left_alone() {
    // lea rax,[rcx+rdx]; ret
    let function = executable(&[0x48, 0x8d, 0x04, 0x11, 0xc3]);
    // SAFETY: `function` is the whole function and no other thread runs it. The install is expected to refuse.
    assert_eq!(unsafe { Hook::install(function, doubled as *const () as usize) }.err(), Some(Error::TooShort));
    // SAFETY: the refused install left the code alone, and it takes two u64 and returns one.
    let call: Add = unsafe { std::mem::transmute(function.as_ptr()) };
    // SAFETY: as above.
    assert_eq!(unsafe { call(2, 3) }, 5);
}
