//! Runs the `endcord-launch.exe` next to it with the same arguments and no console. Start with Windows uses this because
//! `endcord-launch` is a console program and would open a console at sign-in.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Some(launcher) = std::env::current_exe().ok().map(|exe| exe.with_file_name("endcord-launch.exe")).filter(|path| path.is_file()) else {
        return;
    };
    let directory = launcher.parent().map(std::path::Path::to_path_buf);
    let mut command = std::process::Command::new(&launcher);
    command.args(std::env::args_os().skip(1)).creation_flags(CREATE_NO_WINDOW);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    _ = command.spawn();
}

#[cfg(not(windows))]
fn main() {}
