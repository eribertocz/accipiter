//! The lane of the requests of an issuer (LIM-2.2).

use accipiter_ports::{Lane, UserType};

use super::IssuerSettings;

/// The lane of the requests of an external issuer (LIM-2.1).
const EXTERNAL: &str = "external";

/// The lane of the machines and the assistants of a person (LIM-2.1).
const AGENTS: &str = "agents";

impl IssuerSettings {
    /// The lane of a request of this issuer (LIM-2.2): `external` for any request of an external
    /// issuer; else `agents` for a machine and for a client of `agent_clients`; else the one the
    /// issuer declares. `client` is the `client_id` of the token.
    pub(crate) fn lane_of(&self, user_type: UserType, client: Option<&str>) -> Lane {
        if self.user_type == UserType::External {
            return Lane::new(EXTERNAL.to_owned());
        }
        let assistant = client.is_some_and(|client| self.agent_clients.contains(client));
        if user_type == UserType::Machine || assistant {
            return Lane::new(AGENTS.to_owned());
        }
        self.lane.clone()
    }

    /// Whether some request of this issuer goes to `lane` (LIM-2.2, LIM-2.5a).
    #[must_use]
    pub fn uses_lane(&self, lane: &Lane) -> bool {
        let clients = self.machine_clients.iter().chain(&self.agent_clients);
        let mut of_clients = clients.map(|client| {
            let machine = self.machine_clients.contains(client);
            let user_type = if machine {
                UserType::Machine
            } else {
                self.user_type
            };
            self.lane_of(user_type, Some(client))
        });
        self.lane_of(self.user_type, None) == *lane || of_clients.any(|used| used == *lane)
    }
}
