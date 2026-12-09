//! A stand-in for Discord in the launcher's tests: waits a moment (300 ms, or the milliseconds it is given), then exits
//! with code 7 if it ran at all.

fn main() {
    let millis = std::env::args().nth(1).and_then(|arg| arg.parse().ok()).unwrap_or(300);
    std::thread::sleep(std::time::Duration::from_millis(millis));
    std::process::exit(7);
}
