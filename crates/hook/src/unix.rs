//! Installing hooks in this process on Linux, Android and macOS, x86-64 and AArch64.
//!
//! The trampoline is mapped read-write, filled, then made read-execute. On macOS a hardened runtime refuses to make
//! anonymous memory executable unless the app has `com.apple.security.cs.allow-unsigned-executable-memory`, and
//! patching signed code needs `com.apple.security.cs.disable-executable-page-protection`. iOS allows neither, so an
//! install fails there with `Error::Memory`.

use std::ffi::c_void;
use std::ptr;

use crate::Error;

const PROT_READ: i32 = 1;
const PROT_WRITE: i32 = 2;
const PROT_EXEC: i32 = 4;
const MAP_PRIVATE: i32 = 2;
#[cfg(any(target_os = "linux", target_os = "android"))]
const MAP_ANONYMOUS: i32 = 0x20;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const MAP_ANONYMOUS: i32 = 0x1000;
/// Fails rather than moving or replacing. Kernels before 4.17 ignore it and take the address as a hint.
#[cfg(all(target_arch = "x86_64", any(target_os = "linux", target_os = "android")))]
const MAP_FIXED_NOREPLACE: i32 = 0x10_0000;
/// Elsewhere the address is only a hint, so a mapping that lands too far is given back
#[cfg(all(target_arch = "x86_64", not(any(target_os = "linux", target_os = "android"))))]
const MAP_FIXED_NOREPLACE: i32 = 0;
const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

/// While the patch is written. Linux keeps the pages executable, so other code in them keeps running; macOS allows
/// writable or executable, not both, so nothing may run in those pages until they are executable again.
#[cfg(not(target_vendor = "apple"))]
const WRITING: i32 = PROT_READ | PROT_WRITE | PROT_EXEC;
#[cfg(target_vendor = "apple")]
const WRITING: i32 = PROT_READ | PROT_WRITE;

/// Stays inside a rel32's reach from anywhere in the target's neighbourhood, with room for the trampoline itself
#[cfg(target_arch = "x86_64")]
const REACH: usize = 0x7ff0_0000;
/// How far apart the addresses tried for a trampoline are
#[cfg(target_arch = "x86_64")]
const STEP: usize = 0x10_0000;
/// Below this Linux refuses to map anything by default (vm.mmap_min_addr)
#[cfg(target_arch = "x86_64")]
const LOWEST: usize = 0x1_0000;
/// Comfortably more than either architecture's trampoline, and rounded up to a whole page by the kernel
const TRAMPOLINE_SIZE: usize = 0x1000;

unsafe extern "C" {
    fn mmap(address: *mut c_void, length: usize, protection: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> i32;
    fn mprotect(address: *mut c_void, length: usize, protection: i32) -> i32;
    fn getpagesize() -> i32;
}

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
unsafe extern "C" {
    fn sys_icache_invalidate(start: *mut c_void, length: usize);
}

/// 4 KiB on x86-64, but 16 KiB on Apple silicon and 4, 16 or 64 KiB on ARM Linux
fn page_size() -> usize {
    // SAFETY: takes nothing and only reads a constant of the system.
    usize::try_from(unsafe { getpagesize() }).ok().filter(|size| size.is_power_of_two()).unwrap_or(0x1000)
}

/// Makes code just written at `start..start + length` visible to instruction fetch. x86 keeps its caches coherent.
///
/// # Safety
/// The range must be mapped.
#[cfg(target_arch = "x86_64")]
unsafe fn flush(_start: usize, _length: usize) {}

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
unsafe fn flush(start: usize, length: usize) {
    // SAFETY: the caller vouches the range is mapped.
    unsafe { sys_icache_invalidate(start as *mut c_void, length) };
}

#[cfg(all(target_arch = "aarch64", not(target_vendor = "apple")))]
unsafe fn flush(start: usize, length: usize) {
    use std::arch::asm;

    let end = start + length;
    let ctr: u64;
    // SAFETY: Linux lets user space read CTR_EL0, the cache type register, and reading it changes nothing.
    unsafe { asm!("mrs {}, ctr_el0", out(reg) ctr, options(nomem, nostack, preserves_flags)) };
    let data_line = 4usize << ((ctr >> 16) & 0xf);
    let code_line = 4usize << (ctr & 0xf);
    let mut at = start & !(data_line - 1);
    while at < end {
        // SAFETY: cleans a data cache line of the mapped range to the point of unification; no memory changes.
        unsafe { asm!("dc cvau, {}", in(reg) at, options(nostack, preserves_flags)) };
        at += data_line;
    }
    // SAFETY: a barrier, which only orders the cleaning above before the invalidation below.
    unsafe { asm!("dsb ish", options(nostack, preserves_flags)) };
    let mut at = start & !(code_line - 1);
    while at < end {
        // SAFETY: invalidates an instruction cache line of the mapped range; no memory changes.
        unsafe { asm!("ic ivau, {}", in(reg) at, options(nostack, preserves_flags)) };
        at += code_line;
    }
    // SAFETY: barriers, so this thread fetches the new instructions from here on.
    unsafe { asm!("dsb ish", "isb", options(nostack, preserves_flags)) };
}

/// What an install writes: the trampoline's code at `page` and the patch over the function's first `length` bytes
struct Planned {
    page: usize,
    trampoline: Vec<u8>,
    patch: Vec<u8>,
}

/// x86-64: `jmp [rip+0]` over whole instructions, and a trampoline within rel32 reach for the moved RIP-relative ones
#[cfg(target_arch = "x86_64")]
fn prepare(function: &[u8], target: usize, detour: usize) -> Result<Planned, Error> {
    use crate::{JUMP_LEN, covered, jump, plan, relocate};

    let moved = plan(function, target as u64)?;
    let length = covered(&moved);
    let page = alloc_near(target, TRAMPOLINE_SIZE).ok_or(Error::Memory("mapping a trampoline within 2 GiB of the function"))?;
    match relocate(&moved, page as u64, (target + length) as u64) {
        Ok(trampoline) => {
            let mut patch = vec![0xcc; length];
            patch[..JUMP_LEN].copy_from_slice(&jump(detour as u64));
            Ok(Planned { page, trampoline, patch })
        }
        // SAFETY: mapped just now and not handed out.
        Err(error) => Err(unsafe { release(page, error) }),
    }
}

/// AArch64: `LDR X16, #8; BR X16` and the address, so the trampoline can be anywhere
#[cfg(target_arch = "aarch64")]
fn prepare(function: &[u8], target: usize, detour: usize) -> Result<Planned, Error> {
    use crate::aarch64::{jump, plan, relocate};

    let moved = plan(function, target as u64)?;
    // SAFETY: an anonymous private mapping wherever the kernel likes; it never replaces anything.
    let page = unsafe { mmap(ptr::null_mut(), TRAMPOLINE_SIZE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) };
    if page == MAP_FAILED || page.is_null() {
        return Err(Error::Memory("mapping a trampoline"));
    }
    let page = page as usize;
    match relocate(&moved, target as u64, page as u64) {
        Ok(trampoline) => Ok(Planned { page, trampoline, patch: jump(detour as u64).to_vec() }),
        // SAFETY: mapped just now and not handed out.
        Err(error) => Err(unsafe { release(page, error) }),
    }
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
        let Planned { page, trampoline: code, patch } = prepare(function, target, detour)?;
        // SAFETY: only called before the patch is written, while no code can jump into `page`.
        let fail = |error| unsafe { release(page, error) };
        if code.len() > TRAMPOLINE_SIZE {
            return Err(fail(Error::Relocate("the trampoline outgrew its page".into())));
        }
        // SAFETY: `page` is a fresh read-write mapping of TRAMPOLINE_SIZE bytes and `code` fits, checked above.
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
        // SAFETY: changes the protection of our own trampoline page only.
        if unsafe { mprotect(page as *mut c_void, TRAMPOLINE_SIZE, PROT_READ | PROT_EXEC) } != 0 {
            return Err(fail(Error::Memory("making the trampoline executable")));
        }
        // SAFETY: the trampoline page is mapped and holds `code`.
        unsafe { flush(page, code.len()) };

        let saved = function[..patch.len()].to_vec();
        // SAFETY: the planner covered `patch.len()` bytes of `function`, so the patch stays inside it, and the caller
        // keeps threads out.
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

/// One x86-64 call instruction patched to run a detour through a near stub. The call's arguments, stack and return
/// address stay as they were; `original` is the address the call reached before.
#[cfg(target_arch = "x86_64")]
pub struct CallHook {
    site: usize,
    saved: Vec<u8>,
    stub: usize,
    original: usize,
    active: bool,
}

// SAFETY: a CallHook is plain addresses. The code they name is process-wide and the stub is never freed.
#[cfg(target_arch = "x86_64")]
unsafe impl Send for CallHook {}
// SAFETY: the only method that writes memory takes `&mut self`.
#[cfg(target_arch = "x86_64")]
unsafe impl Sync for CallHook {}

#[cfg(target_arch = "x86_64")]
impl CallHook {
    /// Patches one `call rel32` (`E8`) or `call [rip+disp32]` (`FF 15`) instruction to call `detour` through a stub
    /// within 2 GiB. `call` must be that complete call instruction in live code, `original` must be the function it
    /// reached, and `detour` must take the same arguments and return the same result.
    ///
    /// # Safety
    /// No thread may run `call` while it is patched, and all three addresses must be mapped executable code.
    pub unsafe fn install(call: &[u8], detour: usize, original: usize) -> Result<Self, Error> {
        let direct = call.len() == 5 && call.first() == Some(&0xE8);
        let indirect = call.len() == 6 && call.get(..2) == Some(&[0xFF, 0x15]);
        if (!direct && !indirect) || detour == 0 || original == 0 {
            return Err(Error::Undecodable(0));
        }
        let site = call.as_ptr() as usize;
        let stub = alloc_near(site, TRAMPOLINE_SIZE).ok_or(Error::Memory("mapping a call stub within 2 GiB of the call site"))?;
        let code = crate::jump(detour as u64);
        // SAFETY: `stub` is a fresh read-write mapping of TRAMPOLINE_SIZE bytes and `code` fits in it.
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len()) };
        // SAFETY: changes the protection of our own stub mapping only.
        if unsafe { mprotect(stub as *mut c_void, TRAMPOLINE_SIZE, PROT_READ | PROT_EXEC) } != 0 {
            // SAFETY: the stub was mapped just now and no code has entered it.
            return Err(unsafe { release(stub, Error::Memory("making the call stub executable")) });
        }
        // SAFETY: the stub mapping is readable and holds the code just written.
        unsafe { flush(stub, code.len()) };
        let displacement = stub as i64 - (site as i64 + 5);
        let Ok(displacement) = i32::try_from(displacement) else {
            // SAFETY: the stub was mapped just now and no code has entered it.
            return Err(unsafe { release(stub, Error::Memory("the call stub is out of rel32 reach")) });
        };
        let saved = call.to_vec();
        let mut patch = saved.clone();
        patch[0] = 0xE8;
        patch[1..5].copy_from_slice(&displacement.to_le_bytes());
        for byte in &mut patch[5..] {
            *byte = 0x90;
        }
        // SAFETY: the caller vouches for the call instruction's code and keeps threads out while it is patched.
        if let Err(error) = unsafe { write_code(site, &patch) } {
            // SAFETY: the stub was mapped for this attempt, no code entered it and the call site was not changed.
            return Err(unsafe { release(stub, error) });
        }
        Ok(Self { site, saved, stub, original, active: true })
    }

    /// The function the call reached before patching
    pub fn original(&self) -> usize {
        self.original
    }

    /// The patched call instruction
    pub fn site(&self) -> usize {
        self.site
    }

    /// The near stub that jumps to the detour
    pub fn stub(&self) -> usize {
        self.stub
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Puts the original call bytes back. The stub stays mapped: a thread may still be inside it.
    ///
    /// # Safety
    /// No thread may run the patched call bytes while they are restored.
    pub unsafe fn uninstall(&mut self) -> Result<(), Error> {
        if self.active {
            // SAFETY: `saved` was read from `site` at install, so this writes back the same range, and the caller keeps threads out.
            unsafe { write_code(self.site, &self.saved) }?;
            self.active = false;
        }
        Ok(())
    }
}

/// One call instruction patched to run a detour. AArch64 has no call patch backend yet.
#[cfg(not(target_arch = "x86_64"))]
pub struct CallHook {
    site: usize,
    stub: usize,
    original: usize,
}

#[cfg(not(target_arch = "x86_64"))]
impl CallHook {
    /// # Safety
    /// None needed here; the signature matches the x86-64 backend.
    pub unsafe fn install(_call: &[u8], _detour: usize, _original: usize) -> Result<Self, Error> {
        Err(Error::Unsupported("no call hook backend on this target yet"))
    }

    pub fn original(&self) -> usize {
        self.original
    }

    pub fn site(&self) -> usize {
        self.site
    }

    pub fn stub(&self) -> usize {
        self.stub
    }

    pub fn is_active(&self) -> bool {
        false
    }

    /// # Safety
    /// None needed here; the signature matches the x86-64 backend.
    pub unsafe fn uninstall(&mut self) -> Result<(), Error> {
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
    let page = page_size();
    let start = at & !(page - 1);
    let length = (at + bytes.len()).next_multiple_of(page) - start;
    // SAFETY: the caller vouches for the range, and nothing runs in it until it is executable again below.
    if !unsafe { unprotect(start, length) } {
        return Err(Error::Memory("making the function writable"));
    }
    // SAFETY: the range is mapped and now writable, and the caller keeps threads out of it.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // If the patch doesn't read back as written, nothing was patched and the caller must not treat the function as hooked
    // SAFETY: the same range was just written, so it is mapped and readable.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    // SAFETY: restores code protection on the pages just made writable.
    if unsafe { mprotect(start as *mut c_void, length, PROT_READ | PROT_EXEC) } != 0 {
        return Err(Error::Memory("making the function executable again"));
    }
    // SAFETY: the range is mapped, and was just written.
    unsafe { flush(at, bytes.len()) };
    if landed { Ok(()) } else { Err(Error::Memory("the patch landing in memory")) }
}

#[cfg(target_arch = "x86_64")]
fn try_map(at: usize, size: usize) -> Option<usize> {
    // SAFETY: an anonymous private mapping. Without MAP_FIXED the kernel never replaces what is already mapped.
    let page = unsafe { mmap(at as *mut c_void, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) };
    (page != MAP_FAILED && !page.is_null()).then_some(page as usize)
}

/// Read-write memory within `REACH` of `target`, trying addresses ever further above and below it
#[cfg(target_arch = "x86_64")]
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
