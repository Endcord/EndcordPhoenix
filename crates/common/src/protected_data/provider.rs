use super::{Key, Provider, unavailable};
#[cfg(not(any(windows, target_os = "linux")))]
use std::io;

pub(super) struct Native;

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::io::{self, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::{Key, Native, Provider, unavailable};
    use zeroize::Zeroizing;

    const TOOL: &str = "/usr/bin/secret-tool";
    const TIMEOUT: Duration = Duration::from_secs(8);
    const OUTPUT_LIMIT: usize = 66;

    fn digit(n: u8) -> u8 {
        b"0123456789abcdef"[usize::from(n)]
    }

    fn hex(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
        let mut out = Zeroizing::new(Vec::with_capacity(bytes.len() * 2));
        for &byte in bytes {
            out.extend_from_slice(&[digit(byte >> 4), digit(byte & 15)]);
        }
        out
    }

    fn unhex(bytes: &[u8]) -> io::Result<Key> {
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        if bytes.len() != 64 {
            return Err(unavailable());
        }
        let nibble = |b| match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            _ => Err(unavailable()),
        };
        let mut key = Zeroizing::new([0; 32]);
        for (out, pair) in key.iter_mut().zip(bytes.as_chunks::<2>().0) {
            *out = nibble(pair[0])? * 16 + nibble(pair[1])?;
        }
        Ok(key)
    }

    fn trusted_tool() -> io::Result<()> {
        let meta = fs::symlink_metadata(TOOL).map_err(|_| unavailable())?;
        if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 || meta.mode() & 0o111 == 0 {
            return Err(unavailable());
        }
        Ok(())
    }

    fn run(verb: &str, install: [u8; 16], input: Option<&[u8]>) -> io::Result<Zeroizing<Vec<u8>>> {
        trusted_tool()?;
        let install = hex(&install);
        let id = std::str::from_utf8(&install).map_err(|_| unavailable())?;
        let mut command = Command::new(TOOL);
        command.env_clear().env("PATH", "/usr/bin:/bin");
        for name in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "HOME", "USER", "DISPLAY", "WAYLAND_DISPLAY"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command.arg(verb);
        if input.is_some() {
            command.arg("--label=Endcord Phoenix protected data");
        }
        let mut child = command
            .args(["application", "endcord-phoenix", "installation", id])
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| unavailable())?;
        let result = (|| {
            if let Some(input) = input {
                // One 64-byte line fits into an empty pipe without waiting for the keyring.
                let mut pipe = child.stdin.take().ok_or_else(unavailable)?;
                pipe.write_all(input).map_err(|_| unavailable())?;
            }
            let mut pipe = child.stdout.take().ok_or_else(unavailable)?;
            let fd = pipe.as_raw_fd();
            // SAFETY: fd is borrowed from the live child pipe, and both fcntl operations use an integer argument.
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags == -1 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == -1 {
                    return Err(unavailable());
                }
            }
            let deadline = Instant::now() + TIMEOUT;
            let mut answer = Zeroizing::new(Vec::with_capacity(OUTPUT_LIMIT));
            let mut buffer = Zeroizing::new([0u8; OUTPUT_LIMIT + 1]);
            loop {
                match pipe.read(buffer.as_mut()) {
                    Ok(n) if n > 0 => {
                        if answer.len() + n > OUTPUT_LIMIT {
                            return Err(unavailable());
                        }
                        answer.extend_from_slice(&buffer[..n]);
                    }
                    Ok(_) => {
                        if let Some(status) = child.try_wait().map_err(|_| unavailable())? {
                            return if status.success() { Ok(answer) } else { Err(unavailable()) };
                        }
                    }
                    Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(_) => return Err(unavailable()),
                }
                if Instant::now() >= deadline {
                    return Err(unavailable());
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        })();
        if result.is_err() {
            _ = child.kill();
            _ = child.wait();
        }
        result
    }

    impl Provider for Native {
        fn save(&self, installation: [u8; 16], key: &Key) -> io::Result<Vec<u8>> {
            let input = hex(key.as_ref());
            let _output = run("store", installation, Some(&input))?;
            Ok(Vec::new())
        }

        fn load(&self, installation: [u8; 16], reference: &[u8]) -> io::Result<Key> {
            if !reference.is_empty() {
                return Err(unavailable());
            }
            unhex(&run("lookup", installation, None)?)
        }
    }

    #[cfg(test)]
    #[test]
    fn key_encoding_is_strict_without_accessing_the_keyring() {
        let key = Zeroizing::new([0xab; 32]);
        let encoded = hex(key.as_ref());
        assert_eq!(unhex(&encoded).unwrap().as_ref(), key.as_ref());
        assert!(unhex(b"short").is_err());
        assert!(unhex(&[b'g'; 64]).is_err());
    }
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::ptr::{null, null_mut};

    use super::{Key, Native, Provider, unavailable};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};
    use zeroize::{Zeroize, Zeroizing};

    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
    }

    fn transform(input: &[u8], installation: [u8; 16], protect: bool) -> io::Result<Zeroizing<Vec<u8>>> {
        if input.is_empty() || input.len() > super::super::REFERENCE_LIMIT {
            return Err(unavailable());
        }
        let mut input = Zeroizing::new(input.to_vec());
        let mut entropy = installation;
        let source = blob(&input);
        let entropy_blob = blob(&entropy);
        let mut result = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
        // SAFETY: the source and entropy buffers remain live across the call; DPAPI allocates the result with LocalAlloc.
        // UI is forbidden, and CRYPTPROTECT_LOCAL_MACHINE is deliberately not set.
        let success = unsafe {
            if protect {
                CryptProtectData(&source, null(), &entropy_blob, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut result)
            } else {
                CryptUnprotectData(&source, null_mut(), &entropy_blob, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut result)
            }
        };
        input.zeroize();
        entropy.zeroize();
        if result.pbData.is_null() {
            return Err(unavailable());
        }
        let answer;
        // SAFETY: the non-null DPAPI result is an owned LocalAlloc buffer, containing exactly cbData bytes.
        // Copy only the expected bounded result, wipe the allocation and release it exactly once.
        unsafe {
            let bytes = std::slice::from_raw_parts_mut(result.pbData, result.cbData as usize);
            answer = if success != 0 && !bytes.is_empty() && bytes.len() <= super::super::REFERENCE_LIMIT {
                Ok(Zeroizing::new(bytes.to_vec()))
            } else {
                Err(unavailable())
            };
            bytes.zeroize();
            LocalFree(result.pbData.cast());
        }
        answer
    }

    impl Provider for Native {
        fn save(&self, installation: [u8; 16], key: &Key) -> io::Result<Vec<u8>> {
            Ok(transform(key.as_ref(), installation, true)?.to_vec())
        }

        fn load(&self, installation: [u8; 16], reference: &[u8]) -> io::Result<Key> {
            let bytes = transform(reference, installation, false)?;
            if bytes.len() != 32 {
                return Err(unavailable());
            }
            let mut key = Zeroizing::new([0; 32]);
            key.copy_from_slice(&bytes);
            Ok(key)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
impl Provider for Native {
    fn save(&self, _: [u8; 16], _: &Key) -> io::Result<Vec<u8>> {
        Err(unavailable())
    }
    fn load(&self, _: [u8; 16], _: &[u8]) -> io::Result<Key> {
        Err(unavailable())
    }
}
