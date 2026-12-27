//! Installing hooks in this process.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr;

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RELEASE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    PAGE_PROTECTION_FLAGS, PAGE_READWRITE, PAGE_WRITECOPY, VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::{Error, JUMP_LEN, covered, jump, plan, relocate};

/// Windows hands out address space in 64 KiB units
const GRANULARITY: usize = 0x1_0000;
/// Stays inside a rel32's reach from anywhere in the target's neighbourhood, with room for the trampoline itself
const REACH: usize = 0x7ff0_0000;
const TRAMPOLINE_SIZE: usize = 0x1000;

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
    /// `function` must be one whole function, no thread may run its first bytes during the write, and `detour` must match its signature.
    pub unsafe fn install(function: &[u8], detour: usize) -> Result<Self, Error> {
        let target = function.as_ptr() as usize;
        let moved = plan(function, target as u64)?;
        let length = covered(&moved);

        let page = alloc_near(target, TRAMPOLINE_SIZE).ok_or(Error::Memory("reserving a trampoline within 2 GiB of the function"))?;
        // SAFETY: only called before the patch is written, while no code can jump into `page`.
        let fail = |error| unsafe { release(page, error) };
        let code = match relocate(&moved, page as u64, (target + length) as u64) {
            Ok(code) if code.len() <= TRAMPOLINE_SIZE => code,
            Ok(_) => return Err(fail(Error::Relocate("the trampoline outgrew its page".into()))),
            Err(error) => return Err(fail(error)),
        };
        // SAFETY: `page` is a fresh read-write allocation of TRAMPOLINE_SIZE bytes and `code` fits, checked above.
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        // SAFETY: changes the protection of our own trampoline page only.
        if unsafe { VirtualProtect(page as *const c_void, TRAMPOLINE_SIZE, PAGE_EXECUTE_READ, &mut old) } == 0 {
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

    /// Puts the original bytes back. The trampoline stays allocated: a thread may still be inside it.
    ///
    /// # Safety
    /// No thread may be running the patched bytes while they are restored.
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
pub struct CallHook {
    site: usize,
    saved: Vec<u8>,
    stub: usize,
    original: usize,
    active: bool,
}

// SAFETY: a CallHook is plain addresses. The code they name is process-wide and the stub is never freed.
unsafe impl Send for CallHook {}
// SAFETY: the only method that writes memory takes `&mut self`.
unsafe impl Sync for CallHook {}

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
        let stub = alloc_near(site, TRAMPOLINE_SIZE).ok_or(Error::Memory("reserving a call stub within 2 GiB of the call site"))?;
        let code = crate::jump(detour as u64);
        // SAFETY: `stub` is a fresh read-write allocation of TRAMPOLINE_SIZE bytes and `code` fits in it.
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len()) };
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        // SAFETY: changes the protection of our own stub page only.
        if unsafe { VirtualProtect(stub as *const c_void, TRAMPOLINE_SIZE, PAGE_EXECUTE_READ, &mut old) } == 0 {
            // SAFETY: the stub was allocated just now and no code has entered it.
            return Err(unsafe { release(stub, Error::Memory("making the call stub executable")) });
        }
        let displacement = stub as i64 - (site as i64 + 5);
        let Ok(displacement) = i32::try_from(displacement) else {
            // SAFETY: the stub was allocated just now and no code has entered it.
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
            // SAFETY: the stub was allocated for this attempt, no code entered it and the call site was not changed.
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

    /// Puts the original call bytes back. The stub stays allocated: a thread may still be inside it.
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

/// # Safety
/// `page` must come from `alloc_near` and nothing may use it afterwards.
unsafe fn release(page: usize, error: Error) -> Error {
    // SAFETY: the caller hands over a page of ours that no code runs in.
    unsafe { VirtualFree(page as *mut c_void, 0, MEM_RELEASE) };
    error
}

/// Writes `bytes` over code at `at`, restoring the page's protection afterwards
///
/// # Safety
/// `at..at + bytes.len()` must be mapped code that no thread runs during the write.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<(), Error> {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: only loosens protection on the range the caller vouches for.
    if unsafe { VirtualProtect(at as *const c_void, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(Error::Memory("making the function writable"));
    }
    // Image pages can come back copy-on-write, which is writable. Anything else must not be written, or the copy faults.
    let writable = query(at).is_some_and(|info| matches!(info.Protect, PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY | PAGE_READWRITE | PAGE_WRITECOPY));
    if !writable {
        let mut ignored: PAGE_PROTECTION_FLAGS = 0;
        // SAFETY: puts back the protection VirtualProtect just reported for the same range.
        unsafe { VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored) };
        return Err(Error::Memory("making the function writable"));
    }
    // SAFETY: the range is mapped and writable, checked above, and the caller keeps threads out of it.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // If the patch doesn't read back as written, nothing was patched and the caller must not treat the function as hooked
    // SAFETY: the same range was just written, so it is mapped and readable.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: restores the saved protection on the same range and flushes it. No memory is read or written.
    unsafe {
        VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, bytes.len());
    }
    if landed { Ok(()) } else { Err(Error::Memory("the patch landing in memory")) }
}

fn query(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    // SAFETY: all zeroes is a valid MEMORY_BASIC_INFORMATION, and VirtualQuery takes any address and writes only `info`.
    unsafe {
        let mut info: MEMORY_BASIC_INFORMATION = zeroed();
        let got = VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>());
        (got != 0).then_some(info)
    }
}

fn try_alloc(at: usize, size: usize) -> Option<usize> {
    // SAFETY: MEM_RESERVE only maps free address space. If anything is already at `at`, the call fails.
    let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
    (!page.is_null()).then_some(page as usize)
}

/// Read-write memory within `REACH` of `target`: free regions above it first, then below
fn alloc_near(target: usize, size: usize) -> Option<usize> {
    let align_up = |at: usize| (at + GRANULARITY - 1) & !(GRANULARITY - 1);
    let high = target.saturating_add(REACH);
    let low = target.saturating_sub(REACH).max(GRANULARITY);

    let mut at = align_up(target);
    while at + size < high {
        let info = query(at)?;
        let end = info.BaseAddress as usize + info.RegionSize;
        if info.State == MEM_FREE
            && end >= at + size
            && let Some(page) = try_alloc(at, size)
        {
            return Some(page);
        }
        at = align_up(end.max(at + 1));
    }

    let mut at = (target & !(GRANULARITY - 1)).saturating_sub(GRANULARITY);
    while at > low {
        let info = query(at)?;
        if info.State == MEM_FREE {
            if let Some(page) = try_alloc(at, size) {
                return Some(page);
            }
            at = at.saturating_sub(GRANULARITY);
        } else {
            at = (info.AllocationBase as usize & !(GRANULARITY - 1)).saturating_sub(GRANULARITY);
        }
    }
    None
}
