//! The whole handling of an HTTP request by the API door, in process, with the core over the test
//! implementations of its interfaces (API-1, API-2).

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::answers::{Kind, check_answers};
use crate::helpers::door::Mode;
use crate::helpers::door::memory::{Door, paused};

/// Sends `input` to a new door over one connection, as the bytes of its client, and checks every
/// answer. The clock is paused: a time limit of the door passes at once. The door may close the
/// connection without an answer, which API-2.12 lets it do.
pub fn api_request(input: &[u8]) {
    let answers = paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        exchange(door.connect(), input).await
    });
    check_answers(Kind::Api, &answers);
}

/// Everything that a door answers to `input`, sent over `connection`.
pub(crate) async fn exchange(connection: impl AsyncRead + AsyncWrite, input: &[u8]) -> Vec<u8> {
    let mut answers = Vec::new();
    let (mut reading, mut writing) = tokio::io::split(connection);
    let send = async {
        // It fails when the door closes first.
        let _ = writing.write_all(input).await;
        let _ = writing.shutdown().await;
    };
    let _ = tokio::join!(send, reading.read_to_end(&mut answers));
    answers
}
