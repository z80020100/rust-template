// Standard
use std::fs;
use std::path::Path;
use std::process::{self, Command};

#[test]
fn reads_config_from_argument_then_environment_then_working_directory() {
    // Concurrent test runs share this directory
    let work_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{}", process::id()));
    fs::create_dir_all(&work_dir).unwrap();
    // The invalid level shows that the CLI read this file and stops the CLI
    let config = r#"
        [logger]
        console = { enable = true, level = "invalid" }
        file = { enable = true, level = "warn" }
    "#;
    fs::write(work_dir.join("found.toml"), config).unwrap();

    let exit_code = |env_path: Option<&str>, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rust-template"))
            .current_dir(&work_dir)
            .args(args)
            .env("APP_LOG_DIR", "custom-log")
            .env_remove("APP_CONFIG_PATH")
            .envs(env_path.map(|path| ("APP_CONFIG_PATH", path)))
            .output()
            .unwrap()
            .status
            .code()
    };
    const FOUND: Option<i32> = Some(2);
    const NOT_FOUND: Option<i32> = Some(1);
    assert_eq!(
        exit_code(Some("found.toml"), &["--config", "missing.toml"]),
        NOT_FOUND
    );
    assert_eq!(exit_code(Some("found.toml"), &[]), FOUND);
    assert_eq!(exit_code(None, &[]), NOT_FOUND);
    fs::create_dir(work_dir.join("configs")).unwrap();
    fs::write(work_dir.join("configs/main.toml"), config).unwrap();
    assert_eq!(exit_code(None, &[]), FOUND);

    assert!(work_dir.join("custom-log").is_dir());
    assert!(!work_dir.join("log").exists());
    fs::remove_dir_all(work_dir).unwrap();
}
