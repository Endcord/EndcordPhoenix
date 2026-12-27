use std::fs;
use std::process::Command;

#[test]
fn invalid_catalog_cannot_launch_or_write_a_home() {
    let scratch = std::env::temp_dir().join(format!("endcord-catalog-cli-{}", std::process::id()));
    fs::create_dir(&scratch).unwrap();
    let home = scratch.join("home");
    let index = scratch.join("index.json");
    let signature = scratch.join("index.sig");
    fs::write(&index, br#"{"schema":1,"plugins":[]}"#).unwrap();
    fs::write(&signature, [0; 8]).unwrap();
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_endcord-launch"));
        command.arg("--preview-plugin-catalog").arg(&index).arg(&signature).arg("--home").arg(&home);
        command
    };
    let result = command().output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("catalog signature is not trusted"));
    assert_eq!(command().arg("--restart").output().unwrap().status.code(), Some(2));
    assert!(!home.exists());
    fs::remove_dir_all(scratch).unwrap();
}
