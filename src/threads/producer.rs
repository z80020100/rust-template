// crates.io
use tokio::sync::{
    broadcast::{self, error::RecvError},
    mpsc,
};
use tokio::time::{self, Duration};

// This library
use super::ThreadCommand;
use super::error::ThreadErrorCode;
use crate::logger::*; // debug, error, info, trace, warn

pub async fn start(
    mut cmd_receiver: broadcast::Receiver<ThreadCommand>,
    data_sender: mpsc::UnboundedSender<i32>,
) -> Result<(), ThreadErrorCode> {
    let mut interval = time::interval(Duration::from_secs(1));
    let mut counter = 0;
    let mut loop_running = true;
    while loop_running {
        tokio::select! {
            _ = interval.tick() => {
                counter += 1;
                info!("Produce: {}", counter);
                // A pending command means that the consumer stopped first
                if let Err(err) = data_sender.send(counter)
                    && cmd_receiver.is_empty()
                {
                    let error_code = ThreadErrorCode::MpscUnboundChanI32SendFail(err);
                    error!("{}", error_code);
                    return Err(error_code);
                }
            }
            cmd = cmd_receiver.recv() => {
                loop_running = cmd_handler(cmd)?;
            }
        }
    }
    Ok(())
}

// Intentionally kept per-module for independent customization in template usage
fn cmd_handler(cmd: Result<ThreadCommand, RecvError>) -> Result<bool, ThreadErrorCode> {
    match cmd {
        Ok(cmd) => {
            info!("Receive command: {}", cmd);
            let loop_running = match cmd {
                ThreadCommand::Stop => false,
            };
            Ok(loop_running)
        }
        Err(err) => {
            let error_code = ThreadErrorCode::MpmcChanRecvFail(err);
            error!("{}", error_code);
            Err(error_code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Paused time makes the first tick ready at once
    #[tokio::test(start_paused = true)]
    async fn stops_cleanly_when_consumer_stops_first() {
        // Repeat because select! picks a ready branch at random
        for _ in 0..100 {
            let (cmd_sender, cmd_receiver) = broadcast::channel(1);
            let (data_sender, data_receiver) = mpsc::unbounded_channel();
            cmd_sender.send(ThreadCommand::Stop).unwrap();
            drop(data_receiver);
            assert!(start(cmd_receiver, data_sender).await.is_ok());
        }
    }

    #[tokio::test]
    async fn fails_when_channel_closes_without_stop_command() {
        let (_cmd_sender, cmd_receiver) = broadcast::channel(1);
        let (data_sender, data_receiver) = mpsc::unbounded_channel();
        drop(data_receiver);
        assert!(matches!(
            start(cmd_receiver, data_sender).await,
            Err(ThreadErrorCode::MpscUnboundChanI32SendFail(_))
        ));
    }

    #[test]
    fn cmd_handler_ends_loop_on_stop_command() {
        assert!(!cmd_handler(Ok(ThreadCommand::Stop)).unwrap());
    }

    #[test]
    fn cmd_handler_fails_on_receive_error() {
        assert!(matches!(
            cmd_handler(Err(RecvError::Closed)),
            Err(ThreadErrorCode::MpmcChanRecvFail(RecvError::Closed))
        ));
    }
}
