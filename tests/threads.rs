// Standard
use std::fs::{self, File};
use std::path::Path;
use std::process;

// crates.io
use tokio::sync::broadcast;
use tokio::time::{self, Duration};

// Custom library
use rust_template::constant;
use rust_template::threads::{self, ThreadsConfig};

#[tokio::test(start_paused = true)]
async fn consumer_receives_all_data_until_stop_command() {
    // Concurrent test runs share this directory
    let log_name = format!("threads-{}.log", process::id());
    let log_path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(log_name);
    // The log is the only output of the consumer
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(File::create(&log_path).unwrap())
        .init();

    let (cmd_sender, _) = broadcast::channel(constant::BROADCAST_CHANNEL_CAPACITY);
    let threads_config = ThreadsConfig::default();
    let (threads_result, stop_result) = tokio::join!(
        threads::start_threads(cmd_sender.clone(), &threads_config),
        async {
            // The producer sends at 0 s and 1 s and 2 s
            time::sleep(Duration::from_millis(2500)).await;
            threads::stop_threads(&cmd_sender).await
        }
    );
    stop_result.unwrap();
    threads_result.unwrap();

    let log = fs::read_to_string(&log_path).unwrap();
    let consumed: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once("Consume: "))
        .map(|(_, counter)| counter)
        .collect();
    assert_eq!(consumed, ["1", "2", "3"]);
    fs::remove_file(log_path).unwrap();
}
