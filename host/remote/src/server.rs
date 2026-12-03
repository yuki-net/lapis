use std::{
    error::Error,
    fmt,
    net::SocketAddr,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant as StdInstant},
};

use axum::{
    Router,
    extract::{
        ConnectInfo, State,
        ws::{CloseFrame, Message, WebSocketUpgrade, close_code},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::any,
};
use axum_server::{Handle, tls_rustls::RustlsConfig};
use protocol_wire::{
    ClientMessage, ErrorCode, EventEnvelope, INTERNAL, PROTOCOL_ERROR, ProtocolError,
    REMOTE_WEBSOCKET_PATH, REMOTE_WEBSOCKET_PROTOCOL, ResponseBody, ResponseEnvelope,
    ServerMessage, UNAUTHORIZED,
};
use tokio::time::{Instant as TokioInstant, timeout};

use crate::{
    RemoteEventReceiver, RemoteLimits, RemoteRequestHandler, Tls13ServerConfig, protocol_error,
    rate_limit::AuthenticationAttemptLimiter,
    session::{ConnectionSession, SharedRemoteAuth},
    socket::RemoteSocket,
};

use connection::run_server;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub struct RemoteServerConfig {
    pub bind_address: SocketAddr,
    pub tls: Tls13ServerConfig,
    pub limits: RemoteLimits,
}

impl RemoteServerConfig {
    pub fn new(bind_address: SocketAddr, tls: Tls13ServerConfig, limits: RemoteLimits) -> Self {
        Self {
            bind_address,
            tls,
            limits,
        }
    }
}

pub struct RemoteServer {
    listening_address: SocketAddr,
    handle: Handle<SocketAddr>,
    thread: Option<thread::JoinHandle<Result<(), String>>>,
}

impl RemoteServer {
    pub fn start(
        config: RemoteServerConfig,
        auth: SharedRemoteAuth,
        handler: Arc<dyn RemoteRequestHandler>,
    ) -> Result<Self, RemoteServerError> {
        if !auth
            .lock()
            .map_err(|_| RemoteServerError::AuthenticationStateUnavailable)?
            .is_enabled()
        {
            return Err(RemoteServerError::RemoteDisabled);
        }

        let handle = Handle::new();
        let thread_handle = handle.clone();
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("lapis-remote".to_owned())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .thread_name("lapis-remote-worker")
                    .build()
                    .map_err(|error| error.to_string())?;
                runtime.block_on(run_server(config, auth, handler, thread_handle, started_tx))
            })
            .map_err(RemoteServerError::ThreadSpawn)?;

        match started_rx.recv_timeout(STARTUP_TIMEOUT) {
            Ok(Ok(listening_address)) => Ok(Self {
                listening_address,
                handle,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                handle.shutdown();
                let _ = thread.join();
                Err(RemoteServerError::Startup(error))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                handle.shutdown();
                let _ = thread.join();
                Err(RemoteServerError::StartupTimeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                handle.shutdown();
                let result = thread.join();
                let detail = match result {
                    Ok(Ok(())) => "remote thread ended before listening".to_owned(),
                    Ok(Err(error)) => error,
                    Err(_) => "remote thread panicked before listening".to_owned(),
                };
                Err(RemoteServerError::Startup(detail))
            }
        }
    }

    pub fn listening_address(&self) -> SocketAddr {
        self.listening_address
    }

    pub fn shutdown(mut self) -> Result<(), RemoteServerError> {
        self.handle.graceful_shutdown(Some(SHUTDOWN_TIMEOUT));
        self.join_thread()
    }

    fn join_thread(&mut self) -> Result<(), RemoteServerError> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        match thread.join() {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(RemoteServerError::Runtime(error)),
            Err(_) => Err(RemoteServerError::ThreadPanicked),
        }
    }
}

impl Drop for RemoteServer {
    fn drop(&mut self) {
        if self.thread.is_some() {
            self.handle.shutdown();
            let _ = self.join_thread();
        }
    }
}

#[derive(Debug)]
pub enum RemoteServerError {
    RemoteDisabled,
    AuthenticationStateUnavailable,
    ThreadSpawn(std::io::Error),
    StartupTimeout,
    Startup(String),
    Runtime(String),
    ThreadPanicked,
}

impl fmt::Display for RemoteServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RemoteDisabled => formatter.write_str("remote access is disabled"),
            Self::AuthenticationStateUnavailable => {
                formatter.write_str("remote authentication state is unavailable")
            }
            Self::ThreadSpawn(error) => write!(formatter, "failed to start remote thread: {error}"),
            Self::StartupTimeout => formatter.write_str("remote server startup timed out"),
            Self::Startup(error) => write!(formatter, "remote server failed to start: {error}"),
            Self::Runtime(error) => write!(formatter, "remote server failed: {error}"),
            Self::ThreadPanicked => formatter.write_str("remote server thread panicked"),
        }
    }
}

impl Error for RemoteServerError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ThreadSpawn(error) => Some(error),
            _ => None,
        }
    }
}

mod connection;

#[cfg(test)]
mod tests;

pub(crate) use connection::{EndpointState, handle_socket};
