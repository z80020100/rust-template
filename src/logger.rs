// Standard
use std::io;
use std::panic;
use std::path::{Path, PathBuf};
use std::str::FromStr;

// crates.io
use serde::Serialize;
#[cfg(all(feature = "tauri", debug_assertions))]
use time::OffsetDateTime;
use time::{UtcOffset, format_description};
use tokio::sync::mpsc as tokio_mpsc;
use tracing::Level;
pub use tracing::{debug, error, info, trace, warn};
use tracing_appender::{non_blocking, rolling};
use tracing_panic::panic_hook;
use tracing_subscriber::fmt::time::OffsetTime;
use tracing_subscriber::{
    Layer, filter::LevelFilter, fmt, layer::SubscriberExt, reload, util::SubscriberInitExt,
};

// This library
use crate::configs::{AppendersConfig, LoggerConfig};
use crate::error::ErrorCode;

pub const DEFAULT_LOG_DIR: &str = "log";

// Type-erased reload handle to avoid deeply nested generic types
trait LevelFilterReloader: Send + Sync {
    fn reload(&self, new_filter: LevelFilter) -> Result<(), reload::Error>;
}

impl<S> LevelFilterReloader for reload::Handle<LevelFilter, S>
where
    LevelFilter: Layer<S> + 'static,
    S: tracing::Subscriber + 'static,
{
    fn reload(&self, new_filter: LevelFilter) -> Result<(), reload::Error> {
        self.reload(new_filter)
    }
}

#[derive(Clone, Serialize)]
pub struct LogRecord {
    pub level: String,
    pub message: String,
    pub target: String,
    pub timestamp: String,
}

#[cfg(all(feature = "tauri", debug_assertions))]
struct MessageVisitor<'a>(&'a mut String);

#[cfg(all(feature = "tauri", debug_assertions))]
impl tracing::field::Visit for MessageVisitor<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            use std::fmt::Write;
            write!(self.0, "{:?}", value).ok();
        }
    }
}

#[cfg(all(feature = "tauri", debug_assertions))]
struct EventLayer {
    sender: tokio_mpsc::UnboundedSender<LogRecord>,
    utc_offset: UtcOffset,
}

#[cfg(all(feature = "tauri", debug_assertions))]
impl EventLayer {
    fn new(sender: tokio_mpsc::UnboundedSender<LogRecord>, utc_offset: UtcOffset) -> Self {
        Self { sender, utc_offset }
    }

    fn format_timestamp(&self) -> String {
        let now = OffsetDateTime::now_utc().to_offset(self.utc_offset);
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second(),
            now.millisecond()
        )
    }
}

#[cfg(all(feature = "tauri", debug_assertions))]
impl<S> Layer<S> for EventLayer
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let metadata = event.metadata();
        let mut message = String::new();
        event.record(&mut MessageVisitor(&mut message));
        let record = LogRecord {
            level: metadata.level().to_string(),
            message,
            target: metadata.target().to_string(),
            timestamp: self.format_timestamp(),
        };
        let _ = self.sender.send(record);
    }
}

pub struct Logger {
    pub guard: non_blocking::WorkerGuard,
    pub console_enable: bool,
    pub console_level: Level,
    console_level_reload_handle: Box<dyn LevelFilterReloader>,
    pub file_enable: bool,
    pub file_level: Level,
    pub file_path_prefix: PathBuf,
    file_level_reload_handle: Box<dyn LevelFilterReloader>,
    pub utc_offset: UtcOffset,
    event_receiver: Option<tokio_mpsc::UnboundedReceiver<LogRecord>>,
}

impl Logger {
    pub fn new(console_level: Level, file_level: Level, file_path_prefix: PathBuf) -> Self {
        let format = "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:3]";
        // UtcOffset::current_local_offset() may fail on Unix/Linux in multi-threaded
        // processes. The `time` crate (since 0.3.9) returns Err(IndeterminateOffset)
        // instead of calling libc::localtime_r, because localtime_r internally uses
        // getenv("TZ") which is not thread-safe — a concurrent setenv/putenv call
        // from another thread would cause a data race (undefined behavior).
        // macOS is exempt as its localtime_r implementation is considered thread-safe.
        //
        // Currently Logger is constructed in main() before the Tokio runtime starts
        // (single-threaded), so this typically succeeds. However, to avoid a panic if
        // the initialization order changes, we fall back to UTC.
        //
        // References:
        // - https://docs.rs/time/latest/time/struct.UtcOffset.html#method.current_local_offset
        // - https://github.com/time-rs/time/issues/293
        // - https://github.com/time-rs/time/blob/main/time/src/utc_offset.rs
        let utc_offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
        let timer = OffsetTime::new(
            utc_offset,
            format_description::parse_borrowed::<1>(format).unwrap(),
        );

        let (file_level_filter, file_level_reload_handle) =
            reload::Layer::new(LevelFilter::from_level(file_level));
        let directory = file_path_prefix.parent().unwrap();
        let file_name_prefix = file_path_prefix.file_name().unwrap();
        let file_appender = rolling::daily(directory, file_name_prefix);
        let (non_blocking_appender, guard) = non_blocking(file_appender);
        let file_layer = fmt::layer()
            .with_ansi(false)
            .with_file(true)
            .with_line_number(true)
            .with_timer(timer.clone())
            .with_thread_names(true)
            .with_writer(non_blocking_appender)
            .with_filter(file_level_filter);

        let (console_level_filter, console_level_reload_handle) =
            reload::Layer::new(LevelFilter::from_level(console_level));
        let stdeer_layer = fmt::layer()
            .with_ansi(true)
            .with_file(true)
            .with_line_number(true)
            .with_timer(timer.clone())
            .with_thread_names(true)
            .with_writer(io::stderr)
            .with_filter(console_level_filter);

        #[cfg(all(feature = "tauri", debug_assertions))]
        let event_receiver = {
            let (tx, rx) = tokio_mpsc::unbounded_channel::<LogRecord>();
            let event_layer = EventLayer::new(tx, utc_offset);
            tracing_subscriber::Registry::default()
                .with(file_layer)
                .with(stdeer_layer)
                .with(event_layer)
                .init();
            Some(rx)
        };

        #[cfg(not(all(feature = "tauri", debug_assertions)))]
        let event_receiver: Option<tokio_mpsc::UnboundedReceiver<LogRecord>> = {
            tracing_subscriber::Registry::default()
                .with(file_layer)
                .with(stdeer_layer)
                .init();
            None
        };

        // https://docs.rs/tracing-panic/0.1.1/tracing_panic/fn.panic_hook.html
        panic::set_hook(Box::new(panic_hook));

        let logger = Self {
            guard,
            console_enable: true,
            console_level,
            console_level_reload_handle: Box::new(console_level_reload_handle),
            file_enable: true,
            file_level,
            file_path_prefix,
            file_level_reload_handle: Box::new(file_level_reload_handle),
            utc_offset,
            event_receiver,
        };
        trace!(
            console_enable = logger.console_enable,
            console_level = logger.console_level.to_string(),
            file_enable = logger.file_enable,
            file_level = logger.file_level.to_string(),
            file_path_prefix = ?logger.file_path_prefix,
            utc_offset = logger.utc_offset_str(),
            "Logger initialized:"
        );
        logger
    }

    pub fn in_dir(log_dir: &Path) -> Self {
        let file_name = format!("{}.log", env!("CARGO_PKG_NAME")).replace('-', "_");
        Self::new(Level::TRACE, Level::TRACE, log_dir.join(file_name))
    }

    pub fn get_guard(&self) -> &non_blocking::WorkerGuard {
        &self.guard
    }

    pub fn take_event_receiver(&mut self) -> Option<tokio_mpsc::UnboundedReceiver<LogRecord>> {
        self.event_receiver.take()
    }

    fn utc_offset_str(&self) -> String {
        let (h, m, _) = self.utc_offset.as_hms();
        format!("{:+03}:{:02}", h, m.unsigned_abs())
    }

    fn parse_level_filter(config: &AppendersConfig) -> Result<LevelFilter, ErrorCode> {
        if config.enable {
            LevelFilter::from_str(&config.level).map_err(|err| {
                let error_code = ErrorCode::LoggerLevelParseFail(err);
                error!("{}", error_code);
                error_code
            })
        } else {
            Ok(LevelFilter::OFF)
        }
    }

    pub fn reconfig(&mut self, logger_config: LoggerConfig) -> Result<(), ErrorCode> {
        // Parse and validate new levels before making any changes
        let console_filter = Self::parse_level_filter(&logger_config.console)?;
        let file_filter = Self::parse_level_filter(&logger_config.file)?;

        let new_console_level = console_filter.into_level().unwrap_or(self.console_level);
        let new_file_level = file_filter.into_level().unwrap_or(self.file_level);

        // Log before applying changes to ensure visibility under old filter levels
        warn!(
            console_enable = logger_config.console.enable,
            console_level = new_console_level.to_string(),
            file_enable = logger_config.file.enable,
            file_level = new_file_level.to_string(),
            file_path_prefix = ?self.file_path_prefix,
            utc_offset = self.utc_offset_str(),
            "Logger reconfiguring:"
        );

        // Save old console filter for potential rollback
        let old_console_filter = if self.console_enable {
            LevelFilter::from_level(self.console_level)
        } else {
            LevelFilter::OFF
        };

        // Apply filter changes
        if let Err(err) = self.console_level_reload_handle.reload(console_filter) {
            let error_code = ErrorCode::LoggerLevelReloadFail(err);
            error!("{}", error_code);
            return Err(error_code);
        }
        if let Err(err) = self.file_level_reload_handle.reload(file_filter) {
            if let Err(rollback_err) = self.console_level_reload_handle.reload(old_console_filter) {
                warn!("Failed to rollback console filter: {}", rollback_err);
            }
            let error_code = ErrorCode::LoggerLevelReloadFail(err);
            error!("{}", error_code);
            return Err(error_code);
        }

        // Update state only after successful reload
        self.console_enable = logger_config.console.enable;
        self.console_level = new_console_level;
        self.file_enable = logger_config.file.enable;
        self.file_level = new_file_level;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(enable: bool, level: &str) -> Result<LevelFilter, ErrorCode> {
        Logger::parse_level_filter(&AppendersConfig {
            enable,
            level: level.into(),
        })
    }

    #[test]
    fn parses_valid_levels() {
        for (level, filter) in [
            ("error", LevelFilter::ERROR),
            ("warn", LevelFilter::WARN),
            ("info", LevelFilter::INFO),
            ("debug", LevelFilter::DEBUG),
            ("trace", LevelFilter::TRACE),
        ] {
            assert_eq!(parse(true, level).unwrap(), filter);
        }
    }

    #[test]
    fn fails_when_level_is_invalid() {
        assert!(matches!(
            parse(true, "invalid"),
            Err(ErrorCode::LoggerLevelParseFail(_))
        ));
    }

    #[test]
    fn turns_off_when_disabled() {
        assert_eq!(parse(false, "info").unwrap(), LevelFilter::OFF);
    }
}
