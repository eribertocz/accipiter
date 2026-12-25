//! The TCP connection of a client, which sees every byte the client takes (LIM-7.3).
//!
//! The system tells that a socket takes more data only once a good part of its buffer is free,
//! and that buffer grows to megabytes: a client that reads slowly, but reads, would look as one
//! that reads nothing. So a write that waits is tried again every [`RETRY`] on the socket itself,
//! which takes what fits in it.

use std::io::{self, IoSlice, Write};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Sleep;

/// How often a write that waits is tried again.
const RETRY: Duration = Duration::from_secs(1);

/// The connection of a client.
pub struct ClientStream {
    stream: TcpStream,
    /// The next try of the write that waits.
    retry: Option<Pin<Box<Sleep>>>,
    /// The same socket, without the state that tells whether it takes more data; made for the
    /// first try.
    socket: Option<std::net::TcpStream>,
}

impl ClientStream {
    /// The connection `stream`.
    pub(crate) const fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            retry: None,
            socket: None,
        }
    }

    /// Goes on with a write that `written` left waiting: it tries `write` on the socket whenever
    /// it is time to.
    fn go_on(
        &mut self,
        context: &mut Context<'_>,
        written: Poll<io::Result<usize>>,
        mut write: impl FnMut(&mut std::net::TcpStream) -> io::Result<usize>,
    ) -> Poll<io::Result<usize>> {
        if written.is_ready() {
            self.retry = None;
            return written;
        }
        loop {
            let retry = self
                .retry
                .get_or_insert_with(|| Box::pin(tokio::time::sleep(RETRY)));
            ready!(retry.as_mut().poll(context));
            self.retry = None;
            let socket = match &mut self.socket {
                Some(socket) => socket,
                empty => empty.insert(same_socket(&self.stream)?),
            };
            match write(socket) {
                Err(error) if is_not_now(&error) => {}
                tried => return Poll::Ready(tried),
            }
        }
    }
}

/// Whether `error` says that the socket takes nothing now.
fn is_not_now(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

/// One more handle of the socket of `stream`, which never waits either.
#[cfg(unix)]
fn same_socket(stream: &TcpStream) -> io::Result<std::net::TcpStream> {
    use std::os::fd::AsFd;

    stream.as_fd().try_clone_to_owned().map(Into::into)
}

/// One more handle of the socket of `stream`, which never waits either.
#[cfg(windows)]
fn same_socket(stream: &TcpStream) -> io::Result<std::net::TcpStream> {
    use std::os::windows::io::AsSocket;

    stream.as_socket().try_clone_to_owned().map(Into::into)
}

impl AsyncRead for ClientStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for ClientStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(context, bytes);
        self.go_on(context, written, |socket| socket.write(bytes))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        slices: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write_vectored(context, slices);
        self.go_on(context, written, |socket| socket.write_vectored(slices))
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use tokio::io::AsyncWriteExt;
    use tokio::net::{TcpListener, TcpSocket};

    use super::*;

    /// The most a test waits for what must happen.
    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn lim_7_3_a_client_that_reads_little_by_little_is_seen_to_read() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            // A small window, as that of a client far away, makes it tell soon what it read.
            let client = TcpSocket::new_v4().unwrap();
            client.set_recv_buffer_size(4096).unwrap();
            let connecting = client.connect(listener.local_addr().unwrap());
            let (client, accepted) = tokio::join!(connecting, listener.accept());
            let mut stream = ClientStream::new(accepted.unwrap().0);
            let chunk = vec![7_u8; 1 << 20];
            let full = async { while stream.write(&chunk).await.is_ok() {} };
            assert!(tokio::time::timeout(RETRY / 2, full).await.is_err());
            // Much less than what makes the system tell that the socket takes data again.
            let mut client = client.unwrap().into_std().unwrap();
            let mut read = vec![0_u8; 16 * 1024];
            client.set_nonblocking(false).unwrap();
            client.read_exact(&mut read).unwrap();
            let written = tokio::time::timeout(LONG, stream.write(&chunk)).await;
            assert!(matches!(written, Ok(Ok(1..))), "{written:?}");
        });
    }
}
