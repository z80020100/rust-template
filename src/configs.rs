// Standard
use std::path::Path;

// crates.io
use config::{Config, Source};
use serde::Deserialize;

// This library
use crate::error::ErrorCode;
use crate::logger::*; // debug, error, info, trace, warn

pub const DEFAULT_PATH: &str = "configs/main.toml";

#[derive(Debug, Deserialize)]
pub struct MainConfig {
    pub logger: LoggerConfig,
}

#[derive(Debug, Deserialize)]
pub struct LoggerConfig {
    pub console: AppendersConfig,
    pub file: AppendersConfig,
}

#[derive(Debug, Deserialize)]
pub struct AppendersConfig {
    pub enable: bool,
    pub level: String,
}

fn log_config_err(config_error: config::ConfigError) -> ErrorCode {
    let error_code = ErrorCode::ConfigLoadFail(config_error);
    error!("{}", error_code);
    error_code
}

fn load(source: impl Source + Send + Sync + 'static) -> Result<MainConfig, ErrorCode> {
    Config::builder()
        .add_source(source)
        .build()
        .map_err(log_config_err)?
        .try_deserialize()
        .map_err(log_config_err)
}

pub fn init(path: &Path) -> Result<MainConfig, ErrorCode> {
    load(config::File::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use config::{ConfigError, File, FileFormat};

    #[test]
    fn init_loads_repo_config() {
        assert!(init(Path::new(DEFAULT_PATH)).is_ok());
    }

    #[test]
    fn loads_valid_toml() {
        let toml = r#"
            [logger.console]
            enable = true
            level = "info"

            [logger.file]
            enable = false
            level = "warn"
        "#;
        let logger = load(File::from_str(toml, FileFormat::Toml)).unwrap().logger;
        assert!(logger.console.enable);
        assert_eq!(logger.console.level, "info");
        assert!(!logger.file.enable);
        assert_eq!(logger.file.level, "warn");
    }

    #[test]
    fn fails_when_file_is_missing() {
        assert!(matches!(
            load(File::with_name("configs/missing.toml")),
            Err(ErrorCode::ConfigLoadFail(ConfigError::Foreign(_)))
        ));
    }

    #[test]
    fn fails_when_toml_is_malformed() {
        assert!(matches!(
            load(File::from_str("[logger", FileFormat::Toml)),
            Err(ErrorCode::ConfigLoadFail(ConfigError::FileParse { .. }))
        ));
    }

    #[test]
    fn fails_when_required_section_is_missing() {
        assert!(matches!(
            load(File::from_str("", FileFormat::Toml)),
            Err(ErrorCode::ConfigLoadFail(ConfigError::NotFound(_)))
        ));
    }
}
