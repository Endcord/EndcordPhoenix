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
    let source = scratch.join("fixture.js");
    fs::write(&source, "export default definePlugin({});").unwrap();
    for flag in ["--list-plugin-catalog", "--install-plugin-catalog"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_endcord-launch"));
        command.arg(flag).arg(&index).arg(&signature);
        if flag == "--install-plugin-catalog" {
            command.arg("catalog-fixture").arg(&source);
        }
        let result = command.arg("--home").arg(&home).output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&result.stderr).contains("catalog signature is not trusted"));
    }
    let result =
        Command::new(env!("CARGO_BIN_EXE_endcord-launch")).args(["--rollback-plugin-catalog", "catalog-fixture", "--home"]).arg(&home).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("no catalog installation"));
    assert!(!home.exists());
    fs::remove_dir_all(scratch).unwrap();
}
