//! Installing hooks in this process on Linux, Android and macOS, x86-64.
//!
//! The trampoline is mapped read-write, filled, then made read-execute. On macOS a hardened runtime refuses to make
//! anonymous memory executable unless the app has `com.apple.security.cs.allow-unsigned-executable-memory`, and
//! patching signed code needs `com.apple.security.cs.disable-executable-page-protection`.

use std::ffi::c_void;
use std::ptr;

use crate::{Error, JUMP_LEN, covered, jump, plan, relocate};

const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const PROT_EXEC: i32 = 4;
const MAP_PRIVATE: i32 = 2;
#[cfg(any(target_os = "linux", target_os = "android"))]
const MAP_ANONYMOUS: i32 = 0x20;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const MAP_ANONYMOUS: i32 = 0x1000;
/// Fails rather than moving or replacing. Kernels before 4.17 ignore it and take the address as a hint.
#[cfg(any(target_os = "linux", target_os = "android"))]
const MAP_FIXED_NOREPLACE: i32 = 0x10_0000;
/// Elsewhere the address is only a hint, so a mapping that lands too far is given back
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const MAP_FIXED_NOREPLACE: i32 = 0;
const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

/// While the patch is written. Linux keeps the pages executable, so other code in them keeps running; macOS allows
/// writable or executable, not both, so nothing may run in those pages until they are executable again.
#[cfg(not(target_vendor = "apple"))]
const WRITING: i32 = PROT_READ | PROT_WRITE | PROT_EXEC;
#[cfg(target_vendor = "apple")]
const WRITING: i32 = PROT_READ | PROT_WRITE;

const PAGE: usize = 0x1000;
/// Stays inside a rel32's reach from anywhere in the target's neighbourhood, with room for the trampoline itself
const REACH: usize = 0x7ff0_0000;
/// How far apart the addresses tried for a trampoline are
const STEP: usize = 0x10_0000;
/// Below this Linux refuses to map anything by default (vm.mmap_min_addr)
const LOWEST: usize = 0x1_0000;
const TRAMPOLINE_SIZE: usize = 0x1000;

unsafe extern "C" {
    fn mmap(address: *mut c_void, length: usize, protection: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> i32;
    fn mprotect(address: *mut c_void, length: usize, protection: i32) -> i32;
}

#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_vm_protect(task: u32, address: u64, size: u64, set_maximum: i32, protection: i32) -> i32;
}

/// A function patched to jump to a detour. The trampoline it keeps runs the original.
pub struct Hook {
    target: usize,
    saved: Vec<u8>,
    trampoline: usize,
    active: bool,
}

// SAFETY: a Hook is plain addresses. The code they name is process-wide and the trampoline is never freed.
unsafe impl Send for Hook {}
// SAFETY: the only method that writes memory takes `&mut self`.
unsafe impl Sync for Hook {}

impl Hook {
    /// Patches `function` in place to jump to `detour`.
    ///
    /// # Safety
    /// `function` must be one whole function, no thread may run its first bytes during the write (on macOS, nothing in
    /// the pages they are on), and `detour` must match its signature.
    pub unsafe fn install(function: &[u8], detour: usize) -> Result<Self, Error> {
        let target = function.as_ptr() as usize;
        let moved = plan(function, target as u64)?;
        let length = covered(&moved);

        let page = alloc_near(target, TRAMPOLINE_SIZE).ok_or(Error::Memory("mapping a trampoline within 2 GiB of the function"))?;
        // SAFETY: only called before the patch is written, while no code can jump into `page`.
        let fail = |error| unsafe { release(page, error) };
        let code = match relocate(&moved, page as u64, (target + length) as u64) {
            Ok(code) if code.len() <= TRAMPOLINE_SIZE => code,
            Ok(_) => return Err(fail(Error::Relocate("the trampoline outgrew its page".into()))),
            Err(error) => return Err(fail(error)),
        };
        // SAFETY: `page` is a fresh read-write mapping of TRAMPOLINE_SIZE bytes and `code` fits, checked above.
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
        // SAFETY: changes the protection of our own trampoline page only.
        if unsafe { mprotect(page as *mut c_void, TRAMPOLINE_SIZE, PROT_READ | PROT_EXEC) } != 0 {
            return Err(fail(Error::Memory("making the trampoline executable")));
        }

        let mut patch = vec![0xcc; length];
        patch[..JUMP_LEN].copy_from_slice(&jump(detour as u64));
        let saved = function[..length].to_vec();
        // SAFETY: `plan` decoded `length` bytes from `function`, so the patch stays inside it, and the caller keeps threads out.
        if let Err(error) = unsafe { write_code(target, &patch) } {
            return Err(fail(error));
        }
        Ok(Hook { target, saved, trampoline: page, active: true })
    }

    /// The trampoline, which runs the original function
    pub fn original(&self) -> usize {
        self.trampoline
    }

    pub fn target(&self) -> usize {
        self.target
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Puts the original bytes back. The trampoline stays mapped: a thread may still be inside it.
    ///
    /// # Safety
    /// No thread may be running the patched bytes while they are restored (on macOS, nothing in their pages).
    pub unsafe fn uninstall(&mut self) -> Result<(), Error> {
        if self.active {
            // SAFETY: `saved` was read from `target` at install, so this writes back the same range, and the caller keeps threads out.
            unsafe { write_code(self.target, &self.saved) }?;
            self.active = false;
        }
        Ok(())
    }
}

/// # Safety
/// `page` must come from `alloc_near` and nothing may use it afterwards.
unsafe fn release(page: usize, error: Error) -> Error {
    // SAFETY: the caller hands over a mapping of ours that no code runs in.
    unsafe { munmap(page as *mut c_void, TRAMPOLINE_SIZE) };
    error
}

/// Makes the pages of `start..start + length` writable, through a private copy if their maximum protection forbids it
///
/// # Safety
/// The range must be mapped code that nothing runs while it is not executable.
unsafe fn unprotect(start: usize, length: usize) -> bool {
    // SAFETY: only loosens protection on the range the caller vouches for.
    if unsafe { mprotect(start as *mut c_void, length, WRITING) } == 0 {
        return true;
    }
    #[cfg(target_vendor = "apple")]
    {
        const VM_PROT_COPY: i32 = 0x10;
        // SAFETY: mach_task_self_ is this task's port, set before main. Copy-on-write gives the range a private,
        // writable copy, the same as mprotect would for a page whose maximum protection allowed it.
        if unsafe { mach_vm_protect(mach_task_self_, start as u64, length as u64, 0, PROT_READ | PROT_WRITE | VM_PROT_COPY) } == 0 {
            return true;
        }
    }
    false
}

/// Writes `bytes` over code at `at`, leaving its pages read-execute
///
/// # Safety
/// `at..at + bytes.len()` must be mapped code that no thread runs during the write.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<(), Error> {
    let start = at & !(PAGE - 1);
    let length = (at + bytes.len()).next_multiple_of(PAGE) - start;
    // SAFETY: the caller vouches for the range, and nothing runs in it until it is executable again below.
    if !unsafe { unprotect(start, length) } {
        return Err(Error::Memory("making the function writable"));
    }
    // SAFETY: the range is mapped and now writable, and the caller keeps threads out of it.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // If the patch doesn't read back as written, nothing was patched and the caller must not treat the function as hooked
    // SAFETY: the same range was just written, so it is mapped and readable.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    // SAFETY: restores code protection on the pages just made writable. x86 needs no instruction cache flush.
    if unsafe { mprotect(start as *mut c_void, length, PROT_READ | PROT_EXEC) } != 0 {
        return Err(Error::Memory("making the function executable again"));
    }
    if landed { Ok(()) } else { Err(Error::Memory("the patch landing in memory")) }
}

fn try_map(at: usize, size: usize) -> Option<usize> {
    // SAFETY: an anonymous private mapping. Without MAP_FIXED the kernel never replaces what is already mapped.
    let page = unsafe { mmap(at as *mut c_void, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) };
    (page != MAP_FAILED && !page.is_null()).then_some(page as usize)
}

/// Read-write memory within `REACH` of `target`, trying addresses ever further above and below it
fn alloc_near(target: usize, size: usize) -> Option<usize> {
    let base = target & !(STEP - 1);
    for distance in (STEP..REACH).step_by(STEP) {
        for at in [base.checked_add(distance), base.checked_sub(distance)].into_iter().flatten().filter(|&at| at >= LOWEST) {
            let Some(page) = try_map(at, size) else { continue };
            if page.abs_diff(target) + size < REACH {
                return Some(page);
            }
            // SAFETY: mapped just now and not handed out.
            unsafe { munmap(page as *mut c_void, size) };
        }
    }
    None
}
