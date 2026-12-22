// crates.io
use config::{Config, Source};
use serde::Deserialize;

// This library
use crate::error::ErrorCode;
use crate::logger::*; // debug, error, info, trace, warn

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

pub fn init() -> Result<MainConfig, ErrorCode> {
    load(config::File::with_name("configs/main.toml"))
}
