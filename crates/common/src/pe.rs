//! Checks that downloaded bytes are the kind of binary they're named as (Windows PE or Linux ELF), so a
//! captive-portal page, an error body or a cut-off download is never installed as the loader or the launcher.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dll,
    Exe,
    So,
    Elf,
}

impl Kind {
    /// By file name: `.dll`, `.exe`, `.so`, or a Linux Endcord binary
    pub fn of(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".dll") {
            Some(Kind::Dll)
        } else if lower.ends_with(".exe") {
            Some(Kind::Exe)
        } else if lower.ends_with(".so") {
            Some(Kind::So)
        } else if matches!(lower.as_str(), "endcord-launch" | "endcord-check") {
            Some(Kind::Elf)
        } else {
            None
        }
    }
}

const AMD64: u16 = 0x8664;
const FILE_EXECUTABLE: u16 = 0x0002;
const FILE_DLL: u16 = 0x2000;
const PE32_PLUS: u16 = 0x20b;

const ELF_CLASS_64: u8 = 2;
const ELF_DATA_LE: u8 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 0x3e;
const EM_AARCH64: u16 = 0xb7;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// Ok when `bytes` is a complete 64-bit image of `kind`: the headers say so and every section/segment is present
pub fn check(bytes: &[u8], kind: Kind) -> Result<(), String> {
    if matches!(kind, Kind::So | Kind::Elf) {
        return check_elf(bytes, kind == Kind::So);
    }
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

fn check_elf(bytes: &[u8], shared: bool) -> Result<(), String> {
    if bytes.get(..4) != Some(b"\x7fELF") {
        return Err("it isn't a Linux ELF binary".into());
    }
    if bytes.len() < 64 {
        return Err("its ELF header is cut off".into());
    }
    if bytes[4] != ELF_CLASS_64 || bytes[5] != ELF_DATA_LE {
        return Err("it isn't a 64-bit little-endian ELF".into());
    }
    let kind = u16_at(bytes, 16).ok_or("its ELF header is cut off")?;
    let machine = u16_at(bytes, 18).ok_or("its ELF header is cut off")?;
    let expected_machine = if cfg!(target_arch = "aarch64") { EM_AARCH64 } else { EM_X86_64 };
    if machine != expected_machine {
        return Err(format!("it's built for ELF machine {machine:#06x}, not {expected_machine:#06x}"));
    }
    if shared && kind != ET_DYN {
        return Err("it isn't a shared library".into());
    }
    if !shared && !matches!(kind, ET_EXEC | ET_DYN) {
        return Err("it isn't an ELF executable".into());
    }
    let phoff = usize::try_from(u64_at(bytes, 32).ok_or("its ELF header is cut off")?).map_err(|_| "its program header table is cut off")?;
    let shoff = usize::try_from(u64_at(bytes, 40).ok_or("its ELF header is cut off")?).map_err(|_| "its section header table is cut off")?;
    let phentsize = usize::from(u16_at(bytes, 54).ok_or("its ELF header is cut off")?);
    let phnum = usize::from(u16_at(bytes, 56).ok_or("its ELF header is cut off")?);
    let shentsize = usize::from(u16_at(bytes, 58).ok_or("its ELF header is cut off")?);
    let shnum = usize::from(u16_at(bytes, 60).ok_or("its ELF header is cut off")?);
    if phnum == 0 {
        return Err("it has no program headers".into());
    }
    if phentsize < 56 {
        return Err("its program header entry is too small".into());
    }
    let table_end = phnum.checked_mul(phentsize).and_then(|size| phoff.checked_add(size)).ok_or("its program header table is cut off")?;
    if table_end > bytes.len() {
        return Err("its program header table is cut off".into());
    }
    for index in 0..phnum {
        let header = phoff + index * phentsize;
        let offset =
            usize::try_from(u64_at(bytes, header + 8).ok_or("its program header table is cut off")?).map_err(|_| "a segment runs past the end of the file")?;
        let filesz =
            usize::try_from(u64_at(bytes, header + 32).ok_or("its program header table is cut off")?).map_err(|_| "a segment runs past the end of the file")?;
        if filesz > 0 && offset.checked_add(filesz).is_none_or(|end| end > bytes.len()) {
            return Err("it's cut off: a segment runs past the end of the file".into());
        }
    }
    if shoff > 0 && shnum > 0 {
        if shentsize < 64 {
            return Err("its section header entry is too small".into());
        }
        let table_end = shnum.checked_mul(shentsize).and_then(|size| shoff.checked_add(size)).ok_or("its section header table is cut off")?;
        if table_end > bytes.len() {
            return Err("its section header table is cut off".into());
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
    fn only_a_whole_elf_of_the_right_kind_passes() {
        let make = |e_type: u16, machine: u16| {
            let mut bytes = vec![0u8; 0x120];
            bytes[..4].copy_from_slice(b"\x7fELF");
            bytes[4] = ELF_CLASS_64;
            bytes[5] = ELF_DATA_LE;
            bytes[16..18].copy_from_slice(&e_type.to_le_bytes());
            bytes[18..20].copy_from_slice(&machine.to_le_bytes());
            bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
            bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
            bytes[56..58].copy_from_slice(&1u16.to_le_bytes());
            // One program header covering 0x100..0x120
            bytes[64 + 8..64 + 16].copy_from_slice(&0x100u64.to_le_bytes());
            bytes[64 + 32..64 + 40].copy_from_slice(&0x20u64.to_le_bytes());
            bytes
        };
        let (host_arch, wrong_arch) = if cfg!(target_arch = "aarch64") { (EM_AARCH64, EM_X86_64) } else { (EM_X86_64, EM_AARCH64) };
        let so = make(ET_DYN, host_arch);
        let exe = make(ET_EXEC, host_arch);
        let wrong = make(ET_DYN, wrong_arch);
        let mut no_phdr = so.clone();
        no_phdr[56..58].copy_from_slice(&0u16.to_le_bytes());
        assert_eq!(check(&so, Kind::So), Ok(()));
        assert_eq!(check(&so, Kind::Elf), Ok(()));
        assert_eq!(check(&exe, Kind::Elf), Ok(()));
        assert!(check(&wrong, Kind::So).is_err(), "wrong arch");
        assert!(check(&no_phdr, Kind::So).is_err(), "no program headers");
        assert!(check(&exe, Kind::So).is_err());
        assert!(check(&so[..0x110], Kind::So).is_err(), "cut off");
        assert!(check(b"<!doctype html>", Kind::So).is_err());
        assert_eq!(Kind::of("libendcord.so"), Some(Kind::So));
        assert_eq!(Kind::of("endcord-launch"), Some(Kind::Elf));
        assert_eq!(Kind::of("endcord-check"), Some(Kind::Elf));
    }

    #[test]
    fn the_real_binaries_pass() {
        let exe = std::env::current_exe().unwrap();
        let bytes = std::fs::read(&exe).unwrap();
        if bytes.get(..2) == Some(b"MZ") && cfg!(target_arch = "x86_64") {
            assert_eq!(check(&bytes, Kind::Exe), Ok(()));
        } else if bytes.get(..4) == Some(b"\x7fELF") && cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) {
            assert_eq!(check(&bytes, Kind::Elf), Ok(()));
        }
    }
}
