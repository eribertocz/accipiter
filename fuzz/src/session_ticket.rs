//! The parsing of a session ticket (SES-2).

use accipiter_contracts::SessionTicket;
use accipiter_session::TicketRejection;

use crate::helpers::session::{Shared, clock, issuer, pair, replica, subject};
use crate::signing::presented;
use crate::{check_code, runtime};

/// The seed of the key of the replica, which also signs the inputs that ask for it.
const KEY: u8 = 1;

/// What a replica says of `input`, for a request and for the functions that take a ticket that
/// expired a short time ago (SES-5.6); `None` when it can be no ticket.
fn validated(input: &[u8]) -> Option<[Result<(), TicketRejection>; 2]> {
    let sign = |message: &[u8]| pair(KEY).sign(message).as_ref().to_vec();
    let ticket = SessionTicket::try_from(presented(input, sign)?).ok()?;
    Some(runtime().block_on(async {
        let (durable, work) = (Shared::default(), Shared::default());
        let replica = replica(&durable, &work, &clock(), KEY).await;
        let (issuer, owner) = (issuer("corporate"), subject("u-1842"));
        let in_time = replica.validate(&ticket, &issuer, &owner).await;
        let late = replica
            .validate_expired_window(&ticket, &issuer, &owner)
            .await;
        [in_time.map(drop), late.map(drop)]
    }))
}

/// Validates `input` as a session ticket, in both ways a replica does.
pub fn session_ticket(input: &[u8]) {
    for answer in validated(input).into_iter().flatten() {
        if let Err(rejection) = answer {
            check_code(rejection.code().text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tst_2_13_the_run_starts_from_tickets_that_are_accepted() {
        let valid = include_bytes!("../corpus/session_ticket/valid");
        assert_eq!(validated(valid), Some([Ok(()), Ok(())]));
        let expired = include_bytes!("../corpus/session_ticket/expired-in-the-window");
        assert_eq!(
            validated(expired),
            Some([Err(TicketRejection::Expired), Ok(())])
        );
    }
}
