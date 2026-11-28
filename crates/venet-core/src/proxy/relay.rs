//! Bidirectional copy between the client and the outbound connection, with
//! live byte counters (per connection and per exit).

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

const BUF_SIZE: usize = 32 * 1024;

async fn pipe(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    counters: [&AtomicU64; 2],
) -> std::io::Result<()> {
    let mut buf = vec![0u8; BUF_SIZE];
    loop {
        let n = from.read(&mut buf).await?;
        if n == 0 {
            // Half-close: forward EOF, keep the other direction running.
            let _ = to.shutdown().await;
            return Ok(());
        }
        to.write_all(&buf[..n]).await?;
        for c in counters {
            c.fetch_add(n as u64, Ordering::Relaxed);
        }
    }
}

/// Runs until both directions reach EOF, or either side errors (then both are dropped).
pub async fn relay(
    client: TcpStream,
    remote: TcpStream,
    up: [&AtomicU64; 2],
    down: [&AtomicU64; 2],
) -> std::io::Result<()> {
    let (cr, cw) = client.into_split();
    let (rr, rw) = remote.into_split();
    tokio::try_join!(pipe(cr, rw, up), pipe(rr, cw, down))?;
    Ok(())
}
