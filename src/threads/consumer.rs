// crates.io
use tokio::sync::{
    broadcast::{self, error::RecvError},
    mpsc,
};

// This library
use super::ThreadCommand;
use super::error::ThreadErrorCode;
use crate::logger::*; // debug, error, info, trace, warn

pub async fn start(
    mut cmd_receiver: broadcast::Receiver<ThreadCommand>,
    mut data_receiver: mpsc::UnboundedReceiver<i32>,
) -> Result<(), ThreadErrorCode> {
    let mut loop_running = true;
    while loop_running {
        tokio::select! {
            counter = data_receiver.recv() => {
                match counter {
                    Some(counter) => {
                        info!("Consume: {}", counter);
                    }
                    // A pending command means that the producer stopped first
                    None if !cmd_receiver.is_empty() => {}
                    None => {
                        let error_code = ThreadErrorCode::MpscUnboundChanRecvFail;
                        error!("{}", error_code);
                        return Err(error_code);
                    }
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

    #[tokio::test]
    async fn stops_cleanly_when_producer_stops_first() {
        // Repeat because select! picks a ready branch at random
        for _ in 0..100 {
            let (cmd_sender, cmd_receiver) = broadcast::channel(1);
            let (data_sender, data_receiver) = mpsc::unbounded_channel();
            cmd_sender.send(ThreadCommand::Stop).unwrap();
            drop(data_sender);
            assert!(start(cmd_receiver, data_receiver).await.is_ok());
        }
    }

    #[tokio::test]
    async fn fails_when_channel_closes_without_stop_command() {
        let (_cmd_sender, cmd_receiver) = broadcast::channel(1);
        let (data_sender, data_receiver) = mpsc::unbounded_channel();
        drop(data_sender);
        assert!(matches!(
            start(cmd_receiver, data_receiver).await,
            Err(ThreadErrorCode::MpscUnboundChanRecvFail)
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
