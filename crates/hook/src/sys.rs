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

// The hook only holds addresses; the code they point at is process-wide.
unsafe impl Send for Hook {}
unsafe impl Sync for Hook {}

impl Hook {
    /// Patches the function whose bytes `function` is, in place, to jump to `detour`.
    ///
    /// # Safety
    /// `function` must be the whole of one function in this process's executable memory, no thread may be running its
    /// first bytes while this writes them, and `detour` must take and return exactly what the function does.
    pub unsafe fn install(function: &[u8], detour: usize) -> Result<Self, Error> {
        let target = function.as_ptr() as usize;
        let moved = plan(function, target as u64)?;
        let length = covered(&moved);

        let page = unsafe { alloc_near(target, TRAMPOLINE_SIZE) }.ok_or(Error::Memory("reserving a trampoline within 2 GiB of the function"))?;
        let code = match relocate(&moved, page as u64, (target + length) as u64) {
            Ok(code) if code.len() <= TRAMPOLINE_SIZE => code,
            Ok(_) => return Err(unsafe { release(page, Error::Relocate("the trampoline outgrew its page".into())) }),
            Err(error) => return Err(unsafe { release(page, error) }),
        };
        unsafe { ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        if unsafe { VirtualProtect(page as *const c_void, TRAMPOLINE_SIZE, PAGE_EXECUTE_READ, &mut old) } == 0 {
            return Err(unsafe { release(page, Error::Memory("making the trampoline executable")) });
        }

        let mut patch = vec![0xcc; length];
        patch[..JUMP_LEN].copy_from_slice(&jump(detour as u64));
        let saved = function[..length].to_vec();
        if let Err(error) = unsafe { write_code(target, &patch) } {
            return Err(unsafe { release(page, error) });
        }
        Ok(Hook { target, saved, trampoline: page, active: true })
    }

    /// The original function: call it with the arguments the detour got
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
            unsafe { write_code(self.target, &self.saved) }?;
            self.active = false;
        }
        Ok(())
    }
}

unsafe fn release(page: usize, error: Error) -> Error {
    unsafe { VirtualFree(page as *mut c_void, 0, MEM_RELEASE) };
    error
}

/// Writes `bytes` over code at `at`, restoring the page's protection afterwards
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<(), Error> {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe { VirtualProtect(at as *const c_void, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(Error::Memory("making the function writable"));
    }
    // Image pages can come back copy-on-write, which is writable. Anything else must not be written, or the copy faults.
    let writable = unsafe { query(at) }
        .is_some_and(|info| matches!(info.Protect, PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY | PAGE_READWRITE | PAGE_WRITECOPY));
    if !writable {
        let mut ignored: PAGE_PROTECTION_FLAGS = 0;
        unsafe { VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored) };
        return Err(Error::Memory("making the function writable"));
    }
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // The patch must read back as written before the protection goes back. If it doesn't, nothing was patched, and the
    // caller must not treat the function as hooked.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe {
        VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, bytes.len());
    }
    if landed { Ok(()) } else { Err(Error::Memory("the patch landing in memory")) }
}

unsafe fn query(at: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
    let got = unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    (got != 0).then_some(info)
}

unsafe fn try_alloc(at: usize, size: usize) -> Option<usize> {
    let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
    (!page.is_null()).then_some(page as usize)
}

/// Read-write memory within `REACH` of `target`: free regions above it first, then below
unsafe fn alloc_near(target: usize, size: usize) -> Option<usize> {
    let align_up = |at: usize| (at + GRANULARITY - 1) & !(GRANULARITY - 1);
    let high = target.saturating_add(REACH);
    let low = target.saturating_sub(REACH).max(GRANULARITY);

    let mut at = align_up(target);
    while at + size < high {
        let info = unsafe { query(at) }?;
        let end = info.BaseAddress as usize + info.RegionSize;
        if info.State == MEM_FREE
            && end >= at + size
            && let Some(page) = unsafe { try_alloc(at, size) }
        {
            return Some(page);
        }
        at = align_up(end.max(at + 1));
    }

    let mut at = (target & !(GRANULARITY - 1)).saturating_sub(GRANULARITY);
    while at > low {
        let info = unsafe { query(at) }?;
        if info.State == MEM_FREE {
            if let Some(page) = unsafe { try_alloc(at, size) } {
                return Some(page);
            }
            at = at.saturating_sub(GRANULARITY);
        } else {
            at = (info.AllocationBase as usize & !(GRANULARITY - 1)).saturating_sub(GRANULARITY);
        }
    }
    None
}
