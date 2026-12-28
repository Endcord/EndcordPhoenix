//! Blocks Discord's native telemetry, analytics, metrics and crash-report HTTP requests before any socket or DNS
//! lookup is opened. Hooks `libdiscord_http`'s central request builder (resolved dynamically from `routes/science.rs`)
//! and redirects telemetry paths to an unparseable `http://[` URI so the HTTP client fails locally with zero traffic
//! and zero leaked futures.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use endcord_common::{HookStatus, Paths};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::scan::LazyIndex;

const SCIENCE_FILE: &str = "routes/science.rs";
/// Starts with `http://` so `HttpClient` skips prepending the API base, and contains an unclosed `[` so URL parsing
/// fails immediately in memory with zero DNS or network I/O.
const BLOCKED_URL: &[u8] = b"http://[";

#[repr(C)]
struct Pair(usize, usize);

/// The original is a Rust function. On Windows x64, C ABI returns a 16-byte struct through a hidden pointer while
/// Rust ABI returns it in RAX:RDX, so the detour and its call to the trampoline must keep the Rust ABI.
type SendRequest = unsafe extern "Rust" fn(usize, usize, *const u8, usize, usize, usize) -> Pair;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(true);
static BLOCKED_COUNT: AtomicU64 = AtomicU64::new(0);

/// Updated by startup and the config watch thread
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Number of Discord telemetry requests blocked in this session
pub fn blocked_count() -> u64 {
    BLOCKED_COUNT.load(Ordering::Relaxed)
}

/// Whether `path` is a Discord telemetry, analytics, metrics, or external crash-report route
pub fn is_telemetry_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let route = lower.split('?').next().unwrap_or(&lower);
    let trimmed = route.trim_end_matches('/');
    trimmed == "/science"
        || trimmed.starts_with("/science/")
        || trimmed == "/track"
        || trimmed.starts_with("/track/")
        || trimmed == "/metrics"
        || trimmed.starts_with("/metrics/")
        || trimmed.contains("/external-reports")
        || trimmed.contains("/crash-report")
        || trimmed.contains("/error-reporting")
        || trimmed.contains("/analytics")
        || lower.contains("sentry.io")
}

fn call_target(image: &Image<'_>, inst: &iced_x86::Instruction) -> Option<u32> {
    if inst.mnemonic() != Mnemonic::Call {
        return None;
    }
    match inst.op0_kind() {
        OpKind::NearBranch64 => u32::try_from(inst.near_branch64().checked_sub(image.image_base)?).ok(),
        OpKind::Memory if inst.is_ip_rel_memory_operand() => {
            let slot = u32::try_from(inst.ip_rel_memory_address().checked_sub(image.image_base)?).ok()?;
            let target = image.pointer(slot)?;
            u32::try_from(target.checked_sub(image.image_base)?).ok()
        }
        _ => None,
    }
}

/// Finds `HttpClient::send_request` by locating `routes/science.rs`'s `"/science"` caller and taking the first call
/// after it loads `"/science"`.
pub fn derive(index: &LazyIndex<'_, '_>) -> Result<Function, String> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let science_file = xrefs.functions_in_file(image, table, SCIENCE_FILE);
    let science_str = xrefs.functions_using_str(image, "/science");
    let candidates: Vec<Function> = science_file.into_iter().filter(|f| !f.guessed && science_str.iter().any(|s| s.begin == f.begin)).collect();
    if candidates.is_empty() {
        return Err("no function in routes/science.rs loads /science".into());
    }
    let mut targets = Vec::new();
    for func in candidates {
        let Some(bytes) = image.read(func.begin, (func.end - func.begin) as usize) else { continue };
        let mut decoder = Decoder::with_ip(64, bytes, image.image_base + u64::from(func.begin), DecoderOptions::NONE);
        let mut saw_science = false;
        while decoder.can_decode() {
            let inst = decoder.decode();
            if !saw_science {
                if inst.mnemonic() == Mnemonic::Lea
                    && inst.is_ip_rel_memory_operand()
                    && let Some(rva) = inst.ip_rel_memory_address().checked_sub(image.image_base).and_then(|v| u32::try_from(v).ok())
                    && image.read(rva, 8) == Some(b"/science")
                {
                    saw_science = true;
                }
                continue;
            }
            if let Some(target) = call_target(image, &inst)
                && let Some(callee) = image.function_containing(target)
                && callee.begin == target
                && !callee.guessed
            {
                targets.push(callee);
                break;
            }
        }
    }
    targets.sort();
    targets.dedup();
    match targets.as_slice() {
        [one] => Ok(*one),
        _ => Err(format!("found {} HTTP request targets from routes/science.rs, want 1", targets.len())),
    }
}

fn locate(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths) -> Result<Function, String> {
    crate::cached::function(index.image(), paths, "telemetry", fingerprint, || derive(index))
}

/// Installs the telemetry blocker hook on the live module (Windows). A miss is logged and never fatal.
///
/// # Safety
/// `index` is over Discord's live module and this runs in init, before Discord's main thread runs.
#[cfg(windows)]
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    // SAFETY: forwarded to `install_at`.
    unsafe { install_at(index, fingerprint, paths, log, None, hooks, statuses) };
}

/// Installs the telemetry blocker hook. A miss is logged and never fatal.
///
/// # Safety
/// `index` is over Discord's module and this runs in init, before Discord's main thread runs.
pub unsafe fn install_at(
    index: &LazyIndex<'_, '_>,
    fingerprint: &str,
    paths: &Paths,
    log: &Arc<Log>,
    base: Option<usize>,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) {
    if guard::held_back(Feature::Telemetry, "http.telemetry", statuses) {
        return;
    }
    let image: &Image<'_> = index.image();
    let started = Instant::now();
    let function = match locate(index, fingerprint, paths) {
        Ok(function) => function,
        Err(problem) => {
            log.warn(&format!("telemetry: not found on this build, so telemetry isn't blocked: {problem}"));
            statuses.push(HookStatus { name: "http.telemetry".into(), active: false, problem: Some(problem) });
            return;
        }
    };
    // SAFETY: forwarded from `install_at`.
    let Some(code) = (unsafe { crate::live_code(image, base, function.begin, function.end) }) else { return };
    // SAFETY: `code` is one whole verified function from unwind info, and no thread runs it during init.
    match unsafe { Hook::install(code, send_request_detour as *const () as usize) } {
        Ok(hook) => {
            ORIGINAL.store(hook.original(), Ordering::SeqCst);
            guard::trampoline(hook.original(), Feature::Telemetry);
            log.info(&format!("telemetry: hooked {:#x} in {} ms", function.begin, started.elapsed().as_millis()));
            statuses.push(HookStatus { name: "http.telemetry".into(), active: true, problem: None });
            hooks.push(hook);
        }
        Err(error) => {
            log.warn(&format!("telemetry: couldn't hook {:#x}: {error}", function.begin));
            statuses.push(HookStatus { name: "http.telemetry".into(), active: false, problem: Some(error.to_string()) });
        }
    }
}

unsafe extern "Rust" fn send_request_detour(client: usize, method: usize, path_ptr: *const u8, path_len: usize, query: usize, body: usize) -> Pair {
    let _scope = guard::enter(Feature::Telemetry);
    let mut ptr = path_ptr;
    let mut len = path_len;
    if ENABLED.load(Ordering::Relaxed) && !path_ptr.is_null() && path_len > 0 && path_len <= 512 && crate::settings::readable(path_ptr as usize, path_len) {
        // SAFETY: `path_ptr..path_ptr + path_len` was just verified readable.
        let slice = unsafe { std::slice::from_raw_parts(path_ptr, path_len) };
        if let Ok(path) = std::str::from_utf8(slice)
            && is_telemetry_path(path)
        {
            ptr = BLOCKED_URL.as_ptr();
            len = BLOCKED_URL.len();
            let count = BLOCKED_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
            if count.is_power_of_two()
                && let Some(log) = crate::running::early_log()
            {
                log.info(&format!("telemetry: blocked {count} request(s)"));
            }
        }
    }
    // SAFETY: `install_at` stores the trampoline before Discord's main thread runs.
    let original: SendRequest = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    // SAFETY: arguments match `HttpClient::send_request`, and `BLOCKED_URL` has `'static` lifetime.
    guard::discord(|| unsafe { original(client, method, ptr, len, query, body) })
}

#[cfg(test)]
mod tests {
    use super::{Pair, SendRequest, is_telemetry_path, send_request_detour};

    #[test]
    fn the_detour_and_the_trampoline_share_the_rust_return_abi() {
        let _: SendRequest = send_request_detour;
        unsafe extern "Rust" fn original(a: usize, b: usize, _: *const u8, _: usize, _: usize, _: usize) -> Pair {
            Pair(a, b)
        }
        let call: SendRequest = original;
        // SAFETY: `original` reads only its scalar arguments and returns them in the Rust ABI's two return words.
        let pair = unsafe { call(0x1111, 0x2222, std::ptr::null(), 0, 0, 0) };
        assert_eq!((pair.0, pair.1), (0x1111, 0x2222));
    }

    #[test]
    fn matches_telemetry_routes_only() {
        assert!(is_telemetry_path("/science"));
        assert!(is_telemetry_path("/science?foo=1"));
        assert!(is_telemetry_path("/metrics"));
        assert!(is_telemetry_path("/metrics/v2"));
        assert!(is_telemetry_path("/track"));
        assert!(is_telemetry_path("/external-reports/crash"));
        assert!(is_telemetry_path("https://o123.ingest.sentry.io/api/1/envelope/"));
        assert!(!is_telemetry_path("/channels/123/messages"));
        assert!(!is_telemetry_path("/users/@me"));
        assert!(!is_telemetry_path("/experiments"));
    }
}
