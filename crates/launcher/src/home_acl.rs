//! Read-only, conservative check of a custom Windows data folder's root DACL. No ACL is changed.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Assessment {
    ExpectedPrincipals,
    OtherOwner,
    OtherGrant,
    NoDacl,
    Unknown,
}

const SYSTEM: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn sid_at(bytes: &[u8], at: usize) -> Option<&[u8]> {
    let header = bytes.get(at..at.checked_add(8)?)?;
    if header[0] != 1 || header[1] > 15 {
        return None;
    }
    bytes.get(at..at.checked_add(8 + 4 * usize::from(header[1]))?)
}

fn assess(descriptor: &[u8], current_user: &[u8]) -> Assessment {
    inspect(descriptor, current_user).unwrap_or(Assessment::Unknown)
}

fn inspect(descriptor: &[u8], current_user: &[u8]) -> Option<Assessment> {
    const SELF_RELATIVE: u16 = 0x8000;
    const DACL_PRESENT: u16 = 0x0004;
    if descriptor.len() < 20 || descriptor[0] != 1 || u16_at(descriptor, 2)? & SELF_RELATIVE == 0 || sid_at(current_user, 0)? != current_user {
        return None;
    }
    let owner = usize::try_from(u32_at(descriptor, 4)?).ok()?;
    if owner < 20 || owner % 4 != 0 {
        return None;
    }
    if sid_at(descriptor, owner)? != current_user {
        return Some(Assessment::OtherOwner);
    }
    let dacl = usize::try_from(u32_at(descriptor, 16)?).ok()?;
    if u16_at(descriptor, 2)? & DACL_PRESENT == 0 || dacl == 0 {
        return Some(Assessment::NoDacl);
    }
    if dacl < 20 || dacl % 4 != 0 || !matches!(*descriptor.get(dacl)?, 2 | 4) {
        return None;
    }
    let size = usize::from(u16_at(descriptor, dacl.checked_add(2)?)?);
    let count = usize::from(u16_at(descriptor, dacl.checked_add(4)?)?);
    if size < 8 || count > (size - 8) / 8 {
        return None;
    }
    let acl = descriptor.get(dacl..dacl.checked_add(size)?)?;
    let mut at = 8usize;
    let mut owner_allowed = false;
    for _ in 0..count {
        let kind = *acl.get(at)?;
        let flags = *acl.get(at.checked_add(1)?)?;
        let size = usize::from(u16_at(acl, at.checked_add(2)?)?);
        if size < 16 || size % 4 != 0 || flags & !0x1f != 0 || !matches!(kind, 0 | 1) {
            // Callback/object/conditional ACEs need an effective-access check, not an ordinary SID comparison.
            return None;
        }
        let ace = acl.get(at..at.checked_add(size)?)?;
        let sid = sid_at(ace, 8)?;
        if sid.len() != size - 8 {
            return None;
        }
        if kind == 0 && u32_at(ace, 4)? != 0 {
            if sid != current_user && sid != SYSTEM && sid != ADMINISTRATORS {
                // Includes inherit-only grants: children of this folder may inherit them.
                return Some(Assessment::OtherGrant);
            }
            owner_allowed |= sid == current_user && flags & 0x08 == 0;
        }
        at = at.checked_add(size)?;
    }
    owner_allowed.then_some(Assessment::ExpectedPrincipals)
}

#[cfg(windows)]
pub fn warning(path: &std::path::Path) -> &'static str {
    match windows::check(path) {
        Assessment::ExpectedPrincipals => {
            "Custom data folder root DACL has ordinary allow entries only for your account, SYSTEM and Administrators. Child ACLs and effective access were not verified; no permissions changed."
        }
        Assessment::OtherOwner => {
            "Custom data folder owner is not the current account. Review Windows folder Security settings or use Endcord's default data folder."
        }
        Assessment::OtherGrant => {
            "Custom data folder DACL includes a grant to another identity. Review Windows folder Security settings or use Endcord's default data folder."
        }
        Assessment::NoDacl => "Custom data folder has no restrictive DACL. Review Windows folder Security settings or use Endcord's default data folder.",
        Assessment::Unknown => "Custom data folder ACL could not be verified. Review Windows folder Security settings or use Endcord's default data folder.",
    }
}

#[cfg(windows)]
mod windows {
    use super::{Assessment, assess, sid_at};
    use std::fs::{self, File, OpenOptions};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::{Component, Path, PathBuf, Prefix};

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetTokenInformation, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetDriveTypeW, READ_CONTROL,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    const MAX_DESCRIPTOR: u32 = 1 << 20;
    const MAX_TOKEN: u32 = 1 << 16;

    fn local_directory(path: &Path) -> Option<File> {
        let mut components = path.components();
        let Component::Prefix(prefix) = components.next()? else { return None };
        let Prefix::Disk(letter) = prefix.kind() else { return None };
        if components.next()? != Component::RootDir {
            return None;
        }
        let root = format!("{}:\\", char::from(letter));
        let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
        // SAFETY: this is a NUL-terminated drive root, not a UNC or user-supplied device path.
        if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 {
            return None; // DRIVE_FIXED; avoid mapped network/removable drives.
        }
        let mut checked = PathBuf::from(root);
        for component in components {
            let Component::Normal(part) = component else { return None };
            checked.push(part);
            let meta = fs::symlink_metadata(&checked).ok()?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return None;
            }
        }
        let file = OpenOptions::new()
            .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(checked)
            .ok()?;
        let meta = file.metadata().ok()?;
        (meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0).then_some(file)
    }

    fn words(bytes: u32, max: u32) -> Option<Vec<usize>> {
        (bytes != 0 && bytes <= max).then(|| vec![0; (bytes as usize).div_ceil(size_of::<usize>())])
    }

    fn token_user() -> Option<Vec<u8>> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: current process pseudo-handle; OpenProcessToken writes one owned handle.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 || token.is_null() {
            return None;
        }
        // SAFETY: OpenProcessToken returned a real owned handle, closed when this value drops.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut bytes = 0;
        // SAFETY: null/zero buffer asks the OS for the necessary length only.
        unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, std::ptr::null_mut(), 0, &mut bytes) };
        let mut buffer = words(bytes, MAX_TOKEN)?;
        let capacity = u32::try_from(buffer.len() * size_of::<usize>()).ok()?;
        // SAFETY: buffer is aligned for TOKEN_USER and has the passed capacity; OS writes only that storage.
        if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, buffer.as_mut_ptr().cast(), capacity, &mut bytes) } == 0 || bytes > capacity {
            return None;
        }
        // TOKEN_USER starts with SID_AND_ATTRIBUTES.Sid, a pointer to a SID inside this same buffer.
        let offset = buffer[0].checked_sub(buffer.as_ptr() as usize)?;
        let data: Vec<u8> = buffer.into_iter().flat_map(usize::to_ne_bytes).collect();
        Some(sid_at(data.get(..bytes as usize)?, offset)?.to_vec())
    }

    fn descriptor(file: &File) -> Option<Vec<u8>> {
        let mut bytes = 0;
        let information = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        // SAFETY: handle refers to a directory opened with READ_CONTROL; null buffer is the size query.
        unsafe { GetKernelObjectSecurity(file.as_raw_handle(), information, std::ptr::null_mut(), 0, &mut bytes) };
        let mut buffer = words(bytes, MAX_DESCRIPTOR)?;
        let capacity = u32::try_from(buffer.len() * size_of::<usize>()).ok()?;
        // SAFETY: OS writes at most the supplied aligned buffer length. We parse the returned bytes without pointer dereferences.
        if unsafe { GetKernelObjectSecurity(file.as_raw_handle(), information, buffer.as_mut_ptr().cast(), capacity, &mut bytes) } == 0 || bytes > capacity {
            return None;
        }
        let mut data: Vec<u8> = buffer.into_iter().flat_map(usize::to_ne_bytes).collect();
        data.truncate(bytes as usize);
        Some(data)
    }

    pub(super) fn check(path: &Path) -> Assessment {
        let Some(file) = local_directory(path) else { return Assessment::Unknown };
        let Some(user) = token_user() else { return Assessment::Unknown };
        let Some(descriptor) = descriptor(&file) else { return Assessment::Unknown };
        assess(&descriptor, &user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 42, 0, 0, 0];
    const OTHER: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];

    fn descriptor(owner: &[u8], aces: &[(u8, u8, &[u8])]) -> Vec<u8> {
        let mut sd = vec![0; 20];
        sd[0] = 1;
        sd[2..4].copy_from_slice(&0x8004u16.to_le_bytes());
        sd[4..8].copy_from_slice(&20u32.to_le_bytes());
        sd.extend_from_slice(owner);
        let at = sd.len();
        sd[16..20].copy_from_slice(&(at as u32).to_le_bytes());
        sd.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 0]);
        for (kind, flags, sid) in aces {
            sd.extend_from_slice(&[*kind, *flags]);
            sd.extend_from_slice(&((sid.len() + 8) as u16).to_le_bytes());
            sd.extend_from_slice(&0x001f01ffu32.to_le_bytes());
            sd.extend_from_slice(sid);
        }
        let size = (sd.len() - at) as u16;
        sd[at + 2..at + 4].copy_from_slice(&size.to_le_bytes());
        sd[at + 4..at + 6].copy_from_slice(&(aces.len() as u16).to_le_bytes());
        sd
    }

    #[test]
    fn root_grants_are_checked_against_owner_system_and_administrators() {
        assert_eq!(assess(&descriptor(USER, &[(0, 0, USER), (0, 0x13, SYSTEM), (0, 0x13, ADMINISTRATORS)]), USER), Assessment::ExpectedPrincipals);
        assert_eq!(assess(&descriptor(USER, &[(0, 0, USER), (0, 8, OTHER)]), USER), Assessment::OtherGrant);
        assert_eq!(assess(&descriptor(OTHER, &[(0, 0, USER)]), USER), Assessment::OtherOwner);
        assert_eq!(assess(&descriptor(USER, &[(1, 0, OTHER), (0, 0, USER)]), USER), Assessment::ExpectedPrincipals);
        assert_eq!(assess(&descriptor(USER, &[(0, 8, USER)]), USER), Assessment::Unknown);
    }

    #[test]
    fn null_missing_complex_and_damaged_dacls_are_not_accepted() {
        let mut null = descriptor(USER, &[]);
        null[16..20].fill(0);
        assert_eq!(assess(&null, USER), Assessment::NoDacl);
        let mut missing = descriptor(USER, &[]);
        missing[2..4].copy_from_slice(&0x8000u16.to_le_bytes());
        assert_eq!(assess(&missing, USER), Assessment::NoDacl);
        assert_eq!(assess(&descriptor(USER, &[(0, 0, USER), (9, 0, USER)]), USER), Assessment::Unknown);
        assert_eq!(assess(&descriptor(USER, &[]), USER), Assessment::Unknown);
        let valid = descriptor(USER, &[(0, 0, USER)]);
        for at in 0..valid.len() {
            assert_ne!(assess(&valid[..at], USER), Assessment::ExpectedPrincipals);
        }
        let mut bad = valid;
        bad[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(assess(&bad, USER), Assessment::Unknown);
    }
}
