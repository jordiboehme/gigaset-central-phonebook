//! `phonebook` starts the server, `phonebook healthcheck` asks a running one.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpStream};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use phonebook::{Login, Store, router};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{info, warn};

/// An environment variable. Empty is the same as not set.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn main() -> ExitCode {
    let port = env("PORT").unwrap_or_else(|| "3000".into());
    let Ok(port) = port.trim().parse() else {
        eprintln!("phonebook: PORT must be a number from 0 to 65535, not {port}");
        return ExitCode::from(2);
    };
    let result = match std::env::args().nth(1).as_deref() {
        None => serve(port),
        Some("healthcheck") => healthcheck(port),
        Some("--version") => {
            println!("phonebook {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(_) => {
            eprintln!("Usage: phonebook [healthcheck | --version]");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = result {
        eprintln!("phonebook: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// IPv6 includes IPv4, but some systems have no IPv6.
async fn listen(port: u16) -> io::Result<TcpListener> {
    match TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)).await {
        Err(e) if e.kind() != io::ErrorKind::AddrInUse => {
            TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await
        }
        result => result,
    }
}

#[tokio::main]
async fn serve(port: u16) -> io::Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    let dir = std::path::absolute(env("DATA_DIR").unwrap_or_else(|| "data".into()))?;
    let login = env("AUTH_USER")
        .zip(env("AUTH_PASS"))
        .map(|(user, password)| Login { user, password });

    let listener = listen(port)
        .await
        .map_err(|e| io::Error::new(e.kind(), format!("Failed to start on port {port}: {e}")))?;
    info!(
        "Gigaset Central Phonebook {} running on port {port}",
        env!("CARGO_PKG_VERSION")
    );
    info!("Data directory: {}", dir.display());
    info!("Phonebook XML: http://localhost:{port}/phonebook.xml");
    if login.is_some() {
        info!("Basic authentication enabled");
    } else {
        warn!("No authentication configured");
    }

    let (mut term, mut int) = (
        signal(SignalKind::terminate())?,
        signal(SignalKind::interrupt())?,
    );
    let (stop, stopping) = tokio::sync::oneshot::channel::<()>();
    let app = router(Arc::new(Store::new(dir)), login);
    let server = axum::serve(listener, app).with_graceful_shutdown(async {
        let _ = stopping.await;
    });
    let server = tokio::spawn(server.into_future());
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
    info!("Shutting down");
    let _ = stop.send(());
    let _ = tokio::time::timeout(Duration::from_secs(3), server).await;
    // Don't wait for a device that doesn't answer
    std::process::exit(0);
}

fn healthcheck(port: u16) -> io::Result<()> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(
        b"GET /phonebook.xml HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    if answer.starts_with(b"HTTP/1.1 200") {
        return Ok(());
    }
    let answer = String::from_utf8_lossy(&answer);
    let status = answer.lines().next().unwrap_or_default();
    Err(io::Error::other(format!("unhealthy: {status}")))
}
