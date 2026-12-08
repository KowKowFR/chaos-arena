//! Serving the application and stopping it cleanly.

use std::future::Future;
use std::io;

use axum::Router;
use tokio::net::TcpListener;

use crate::bus::EventBus;

/// Serves `app` on `listener` until `shutdown` completes.
///
/// From then on no new connection is accepted, and the call returns once the
/// requests already in flight have been answered. There is no time limit: a
/// response that never ends keeps the call waiting, which is why the
/// shutdown of the referee is given through [`closing_streams`].
pub async fn serve<F>(listener: TcpListener, app: Router, shutdown: F) -> io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
}

/// Returns `shutdown` followed by the end of the open live streams.
///
/// An open `GET /api/live` is a request in flight that never finishes by
/// itself, and [`serve`] waits for those: without this the process would
/// stay up until it is killed. With it every stream ends when the shutdown
/// is requested, and the clients reconnect by themselves, to the next
/// referee.
pub async fn closing_streams<F>(shutdown: F, events: EventBus)
where
    F: Future<Output = ()> + Send + 'static,
{
    shutdown.await;
    events.close_streams();
}

/// Returns a future that completes when the process is asked to stop: on
/// SIGTERM (sent by Kubernetes) or SIGINT (ctrl-c).
///
/// The signal handlers are installed before this function returns, so a
/// failure to install them is reported at startup rather than ignored.
#[cfg(unix)]
pub fn shutdown_signal() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    use tokio::signal::unix::{signal, SignalKind};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;

    Ok(async move {
        let received = tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT",
        };
        tracing::info!(signal = received, "shutdown signal received");
    })
}

/// Returns a future that completes when the process is asked to stop with
/// ctrl-c.
#[cfg(not(unix))]
pub fn shutdown_signal() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    Ok(async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => tracing::info!(signal = "ctrl-c", "shutdown signal received"),
            Err(error) => {
                // Without a handler there is nothing to wait for: keep serving.
                tracing::error!(%error, "cannot listen for ctrl-c");
                std::future::pending::<()>().await;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::{oneshot, Notify};
    use tokio::time::timeout;

    use super::*;

    const DEADLINE: Duration = Duration::from_secs(10);

    /// Sends one `GET` over a fresh connection and returns the raw response.
    async fn http_get(addr: SocketAddr, path: &str) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();

        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn serve_answers_requests_until_shutdown_is_requested() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = crate::app(crate::test_support::state());
        let (stop, stopped) = oneshot::channel::<()>();
        let server = tokio::spawn(serve(listener, app, async {
            let _ = stopped.await;
        }));

        let response = timeout(DEADLINE, http_get(addr, "/healthz")).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with(r#"{"status":"ok"}"#), "{response}");

        stop.send(()).unwrap();
        timeout(DEADLINE, server).await.unwrap().unwrap().unwrap();
    }

    #[tokio::test]
    async fn serve_finishes_requests_in_flight_before_it_returns() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // A handler that signals when it starts, then waits to be released.
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let app = Router::new().route(
            "/slow",
            get({
                let started = Arc::clone(&started);
                let release = Arc::clone(&release);
                move || async move {
                    started.notify_one();
                    release.notified().await;
                    "done"
                }
            }),
        );

        let (stop, stopped) = oneshot::channel::<()>();
        let mut server = tokio::spawn(serve(listener, app, async {
            let _ = stopped.await;
        }));
        let client = tokio::spawn(async move { http_get(addr, "/slow").await });
        timeout(DEADLINE, started.notified()).await.unwrap();

        // Shutdown is requested while the request is still being handled:
        // the server must wait for it.
        stop.send(()).unwrap();
        let early = timeout(Duration::from_millis(200), &mut server).await;
        assert!(
            early.is_err(),
            "the server stopped with a request in flight"
        );

        release.notify_one();
        let response = timeout(DEADLINE, client).await.unwrap().unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        assert!(response.ends_with("done"), "{response}");
        timeout(DEADLINE, server).await.unwrap().unwrap().unwrap();
    }

    #[tokio::test]
    async fn an_open_live_stream_ends_with_the_shutdown_instead_of_delaying_it() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = crate::test_support::state();
        let events = state.events.clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let shutdown = closing_streams(
            async {
                let _ = stopped.await;
            },
            events.clone(),
        );
        let mut server = tokio::spawn(serve(listener, crate::app(state), shutdown));

        // A spectator whose stream is open and idle.
        let mut stream = TcpStream::connect(addr).await.unwrap();
        let request = format!("GET /api/live HTTP/1.1\r\nHost: {addr}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        while !response.contains(": open\n\n") {
            let mut buffer = [0; 1024];
            let read = timeout(DEADLINE, stream.read(&mut buffer))
                .await
                .unwrap()
                .unwrap();
            assert_ne!(read, 0, "the stream ended early: {response}");
            response.push_str(std::str::from_utf8(&buffer[..read]).unwrap());
        }
        assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
        let early = timeout(Duration::from_millis(200), &mut server).await;
        assert!(early.is_err(), "the server stopped by itself");

        stop.send(()).unwrap();

        // The response is ended properly, then the connection is closed.
        timeout(DEADLINE, stream.read_to_string(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(response.ends_with("\r\n0\r\n\r\n"), "{response:?}");
        timeout(DEADLINE, server).await.unwrap().unwrap().unwrap();
        // Only the streams were closed: the bus still takes events.
        events.flush().await.unwrap();
    }

    #[cfg(unix)]
    async fn assert_shutdown_on(signal: &str) {
        // The handlers are installed by this call, so from here the signal
        // no longer terminates the test process.
        let shutdown = shutdown_signal().unwrap();

        let pid = std::process::id().to_string();
        let status = std::process::Command::new("kill")
            .args([signal, &pid])
            .status()
            .unwrap();
        assert!(status.success());

        timeout(DEADLINE, shutdown).await.unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_signal_completes_on_sigterm() {
        assert_shutdown_on("-TERM").await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shutdown_signal_completes_on_sigint() {
        assert_shutdown_on("-INT").await;
    }
}
