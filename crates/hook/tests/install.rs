//! Hooks hand-assembled functions in executable memory of this process and runs them.
#![cfg(windows)]

use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_hook::{Error, Hook};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

type Add = unsafe extern "C" fn(u64, u64) -> u64;

/// Executable memory holding `code`
fn executable(code: &[u8]) -> &'static [u8] {
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as *mut u8;
        assert!(!page.is_null());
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
    let constant_at = after_load + body.len() + 3; // keep K 8-aligned-ish after some padding
    code.extend_from_slice(&[0x48, 0x8b, 0x05]);
    code.extend_from_slice(&((constant_at - after_load) as i32).to_le_bytes());
    code.extend_from_slice(&body);
    code.extend_from_slice(&[0xcc; 3]);
    code.extend_from_slice(&1000u64.to_le_bytes());
    executable(&code)
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn doubled(a: u64, b: u64) -> u64 {
    let original: Add = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::SeqCst)) };
    2 * unsafe { original(a, b) }
}

#[test]
fn a_hooked_function_runs_the_detour_and_the_trampoline_runs_the_original() {
    let function = add_plus_thousand();
    let call: Add = unsafe { std::mem::transmute(function.as_ptr()) };
    assert_eq!(unsafe { call(1, 2) }, 1003);

    let mut hook = unsafe { Hook::install(&function[..function.len() - 11], doubled as *const () as usize) }.unwrap();
    ORIGINAL.store(hook.original(), Ordering::SeqCst);
    assert_eq!(unsafe { call(1, 2) }, 2006, "the call went through the detour");
    let original: Add = unsafe { std::mem::transmute(hook.original()) };
    assert_eq!(unsafe { original(5, 5) }, 1010, "the trampoline still loads the constant it did");
    let offset = hook.original().abs_diff(hook.target());
    assert!(offset < 0x8000_0000, "the trampoline is {offset:#x} away, out of rel32 reach");

    unsafe { hook.uninstall() }.unwrap();
    assert_eq!(unsafe { call(1, 2) }, 1003, "uninstalled, the original bytes are back");
    assert!(!hook.is_active());
}

#[test]
fn a_function_too_short_to_patch_is_left_alone() {
    // lea rax,[rcx+rdx]; ret
    let function = executable(&[0x48, 0x8d, 0x04, 0x11, 0xc3]);
    assert_eq!(unsafe { Hook::install(function, doubled as *const () as usize) }.err(), Some(Error::TooShort));
    let call: Add = unsafe { std::mem::transmute(function.as_ptr()) };
    assert_eq!(unsafe { call(2, 3) }, 5);
}
