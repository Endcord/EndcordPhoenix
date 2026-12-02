//! A stand-in for Discord in the launcher's tests: waits a moment, then exits with code 7 if it ran at all.

fn main() {
    std::thread::sleep(std::time::Duration::from_millis(300));
    std::process::exit(7);
}
