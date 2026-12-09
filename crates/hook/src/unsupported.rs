//! Where no backend exists yet (AArch64 anywhere, other systems): the same API, refusing every install.

use crate::Error;

/// A function patched to jump to a detour. Never made here: `install` always fails.
pub struct Hook {
    target: usize,
    trampoline: usize,
}

impl Hook {
    /// Refuses: inline hooks are only implemented for x86-64 on Windows, Linux, Android and macOS.
    ///
    /// # Safety
    /// None needed here; the signature matches the real backends.
    pub unsafe fn install(_function: &[u8], _detour: usize) -> Result<Self, Error> {
        Err(Error::Unsupported("no backend installs hooks on this target yet; AArch64 has only a planner"))
    }

    pub fn original(&self) -> usize {
        self.trampoline
    }

    pub fn target(&self) -> usize {
        self.target
    }

    pub fn is_active(&self) -> bool {
        false
    }

    /// # Safety
    /// None needed here; the signature matches the real backends.
    pub unsafe fn uninstall(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
