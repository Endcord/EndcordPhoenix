//! Checks that downloaded bytes are the kind of Windows binary they're named as, so a captive-portal page, an error
//! body or a cut-off download is never installed as the loader or the launcher.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dll,
    Exe,
}

impl Kind {
    /// By file name: `.dll` or `.exe`
    pub fn of(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".dll") {
            Some(Kind::Dll)
        } else if lower.ends_with(".exe") {
            Some(Kind::Exe)
        } else {
            None
        }
    }
}

const AMD64: u16 = 0x8664;
const FILE_EXECUTABLE: u16 = 0x0002;
const FILE_DLL: u16 = 0x2000;
const PE32_PLUS: u16 = 0x20b;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// Ok when `bytes` is a complete x86-64 PE image of `kind`: the headers say so and every section's raw data is there
pub fn check(bytes: &[u8], kind: Kind) -> Result<(), String> {
    if bytes.get(..2) != Some(b"MZ") {
        return Err("it isn't a Windows binary".into());
    }
    let pe = u32_at(bytes, 0x3c).ok_or("its DOS header is cut off")? as usize;
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("it has no PE header".into());
    }
    let file = pe + 4;
    let machine = u16_at(bytes, file).ok_or("its PE header is cut off")?;
    if machine != AMD64 {
        return Err(format!("it's built for machine {machine:#06x}, not x86-64"));
    }
    let sections = usize::from(u16_at(bytes, file + 2).ok_or("its PE header is cut off")?);
    let optional_size = usize::from(u16_at(bytes, file + 16).ok_or("its PE header is cut off")?);
    let characteristics = u16_at(bytes, file + 18).ok_or("its PE header is cut off")?;
    let optional = file + 20;
    if u16_at(bytes, optional) != Some(PE32_PLUS) {
        return Err("it isn't a 64-bit image".into());
    }
    if characteristics & FILE_EXECUTABLE == 0 {
        return Err("it isn't marked executable".into());
    }
    match (kind, characteristics & FILE_DLL != 0) {
        (Kind::Dll, false) => return Err("it's a program, not a DLL".into()),
        (Kind::Exe, true) => return Err("it's a DLL, not a program".into()),
        _ => {}
    }
    let table = optional + optional_size;
    for index in 0..sections {
        let header = table + index * 40;
        let size = u32_at(bytes, header + 16).ok_or("its section table is cut off")? as usize;
        let offset = u32_at(bytes, header + 20).ok_or("its section table is cut off")? as usize;
        if size > 0 && offset.checked_add(size).is_none_or(|end| end > bytes.len()) {
            return Err("it's cut off: a section runs past the end of the file".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal x86-64 image: DOS header, PE header, optional header magic, one section with 16 bytes of data
    fn image(characteristics: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
        bytes[0x84..0x86].copy_from_slice(&AMD64.to_le_bytes());
        bytes[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        bytes[0x94..0x96].copy_from_slice(&0xf0u16.to_le_bytes());
        bytes[0x96..0x98].copy_from_slice(&characteristics.to_le_bytes());
        bytes[0x98..0x9a].copy_from_slice(&PE32_PLUS.to_le_bytes());
        let section = 0x98 + 0xf0;
        bytes[section + 16..section + 20].copy_from_slice(&16u32.to_le_bytes());
        bytes[section + 20..section + 24].copy_from_slice(&0x1f0u32.to_le_bytes());
        bytes
    }

    #[test]
    fn only_a_whole_x86_64_binary_of_the_right_kind_passes() {
        let dll = image(FILE_EXECUTABLE | FILE_DLL);
        let exe = image(FILE_EXECUTABLE);
        assert_eq!(check(&dll, Kind::Dll), Ok(()));
        assert_eq!(check(&exe, Kind::Exe), Ok(()));
        assert!(check(&dll, Kind::Exe).is_err());
        assert!(check(&exe, Kind::Dll).is_err());
        assert!(check(b"<!doctype html><title>Sign in to the Wi-Fi</title>", Kind::Dll).is_err(), "a captive portal's page");
        assert!(check(&dll[..0x1f8], Kind::Dll).is_err(), "cut off");
        let mut arm = dll.clone();
        arm[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
        assert!(check(&arm, Kind::Dll).is_err());
        assert_eq!(Kind::of("endcord.DLL"), Some(Kind::Dll));
        assert_eq!(Kind::of("README.md"), None);
    }

    #[test]
    fn a_damaged_download_is_refused_not_a_panic() {
        let dll = image(FILE_EXECUTABLE | FILE_DLL);
        for width in [2usize, 4, 8] {
            for at in (0..dll.len() - width + 1).step_by(width) {
                for edge in [u64::MAX, 0x8000_0000_0000_0000, 0xffff_ffff, 0x7fff_ffff, 0] {
                    let mut damaged = dll.clone();
                    damaged[at..at + width].copy_from_slice(&edge.to_le_bytes()[..width]);
                    let checked = std::panic::catch_unwind(|| check(&damaged, Kind::Dll));
                    assert!(checked.is_ok(), "{edge:#x} in the {width} bytes at {at:#x} made the check panic");
                }
            }
        }
        for length in 0..dll.len() {
            assert!(check(&dll[..length], Kind::Dll).is_err(), "cut off at {length:#x}");
        }
    }

    #[test]
    fn the_real_binaries_pass() {
        let exe = std::env::current_exe().unwrap();
        let bytes = std::fs::read(&exe).unwrap();
        if bytes.get(..2) == Some(b"MZ") && cfg!(target_arch = "x86_64") {
            assert_eq!(check(&bytes, Kind::Exe), Ok(()));
        }
    }
}
