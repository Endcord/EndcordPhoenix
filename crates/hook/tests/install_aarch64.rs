//! Hooks a hand-assembled AArch64 function in this process and runs it. CI runs this on its Apple silicon runner.
#![cfg(all(unix, target_arch = "aarch64", not(target_os = "ios")))]

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_hook::{Error, Hook};

type Add = unsafe extern "C" fn(u64, u64) -> u64;

unsafe extern "C" {
    fn mmap(address: *mut c_void, length: usize, protection: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn mprotect(address: *mut c_void, length: usize, protection: i32) -> i32;
}

#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    fn sys_icache_invalidate(start: *mut c_void, length: usize);
}

/// Makes freshly written code visible to instruction fetch
#[cfg(target_vendor = "apple")]
fn flush(start: *mut u8, length: usize) {
    // SAFETY: the range is a mapping this test just wrote.
    unsafe { sys_icache_invalidate(start.cast(), length) };
}

#[cfg(not(target_vendor = "apple"))]
fn flush(start: *mut u8, length: usize) {
    use std::arch::asm;
    let (start, end) = (start as usize, start as usize + length);
    // SAFETY: reads the cache type register, which Linux lets user space read, then does cache maintenance by address
    // over a mapping this test just wrote; no memory changes.
    unsafe {
        let ctr: u64;
        asm!("mrs {}, ctr_el0", out(reg) ctr);
        let (data_line, code_line) = (4usize << ((ctr >> 16) & 0xf), 4usize << (ctr & 0xf));
        let mut at = start & !(data_line - 1);
        while at < end {
            asm!("dc cvau, {}", in(reg) at);
            at += data_line;
        }
        asm!("dsb ish");
        let mut at = start & !(code_line - 1);
        while at < end {
            asm!("ic ivau, {}", in(reg) at);
            at += code_line;
        }
        asm!("dsb ish", "isb");
    }
}

/// Executable memory holding `words`. Mapped writable, filled, then made executable, since Apple silicon never allows both.
fn executable(words: &[u32]) -> &'static [u8] {
    let code: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    let anonymous = if cfg!(any(target_os = "linux", target_os = "android")) { 0x20 } else { 0x1000 };
    let size = 0x4000;
    // SAFETY: a fresh read-write mapping, checked, that `code` fits in, then made read-execute. It is never unmapped, so
    // the slice can be 'static.
    unsafe {
        let page = mmap(std::ptr::null_mut(), size, 3, 2 | anonymous, -1, 0) as *mut u8;
        assert!(!page.is_null() && page as usize != usize::MAX);
        std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
        assert_eq!(mprotect(page.cast(), size, 5), 0);
        flush(page, code.len());
        std::slice::from_raw_parts(page, code.len())
    }
}

const NOP: u32 = 0xd503_201f;
const RET: u32 = 0xd65f_03c0;

/// `a + b + 1000`, with the 1000 read by a literal load inside the instructions a hook moves:
/// ldr x2, =1000; add x0, x0, x1; add x0, x0, x2; nop; ret; nop; 1000
fn add_plus_thousand() -> &'static [u8] {
    executable(&[0x5800_0000 | (6 << 5) | 2, 0x8b01_0000, 0x8b02_0000, NOP, RET, NOP, 1000, 0])
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn doubled(a: u64, b: u64) -> u64 {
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

    // SAFETY: the first five instructions are the whole function. Nothing else runs it, and `doubled` is an Add.
    let mut hook = unsafe { Hook::install(&function[..20], doubled as *const () as usize) }.unwrap();
    ORIGINAL.store(hook.original(), Ordering::SeqCst);
    // SAFETY: the hook jumps to `doubled`, which has the same signature and finds ORIGINAL already set.
    assert_eq!(unsafe { call(1, 2) }, 2006, "the call went through the detour");
    // SAFETY: the trampoline runs the original function, so it is an Add too.
    let original: Add = unsafe { std::mem::transmute(hook.original()) };
    // SAFETY: as above.
    assert_eq!(unsafe { original(5, 5) }, 1010, "the trampoline still loads the constant it did");

    // SAFETY: this thread is the only one that runs `function`, and it is not inside it.
    unsafe { hook.uninstall() }.unwrap();
    // SAFETY: the original bytes are back, so this is the plain Add again.
    assert_eq!(unsafe { call(1, 2) }, 1003, "uninstalled, the original bytes are back");
    assert!(!hook.is_active());
}

#[test]
fn a_function_too_short_to_patch_is_left_alone() {
    // add x0, x0, x1; ret
    let function = executable(&[0x8b01_0000, RET]);
    // SAFETY: `function` is the whole function and no other thread runs it. The install is expected to refuse.
    assert_eq!(unsafe { Hook::install(function, doubled as *const () as usize) }.err(), Some(Error::TooShort));
    // SAFETY: the refused install left the code alone, and it takes two u64 and returns one.
    let call: Add = unsafe { std::mem::transmute(function.as_ptr()) };
    // SAFETY: as above.
    assert_eq!(unsafe { call(2, 3) }, 5);
}
