//! What an issuer has at each door: the audience of its tokens and the lane of its requests
//! (MCP-1.4, MCP-2.4b).

use accipiter_contracts::common::Door;

use super::IssuerSettings;

/// The audience a token of an issuer must carry, by door.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Audience {
    /// Whether it is `expected_audience`, which every door keeps (IDN-2.2, MCP-2.4b).
    declared: bool,
    /// At every door but the MCP one.
    api: String,
    /// At the MCP door, once it is turned on.
    mcp: Option<String>,
}

impl Audience {
    /// `expected`, the `expected_audience` of the issuer, or `resource`, with the MCP door turned
    /// off.
    pub(crate) fn new(expected: Option<String>, resource: &str) -> Self {
        Self {
            declared: expected.is_some(),
            api: expected.unwrap_or_else(|| resource.to_owned()),
            mcp: None,
        }
    }
}

impl IssuerSettings {
    /// The audience a token of this issuer must carry at every door but the MCP one (IDN-3.7).
    #[must_use]
    pub fn audience(&self) -> &str {
        &self.audience.api
    }

    /// Lets the tokens of this issuer into the MCP door, whose resource identifier is
    /// `resource`: an issuer with `expected_audience` keeps it at every door (MCP-2.4b).
    pub(crate) fn admit_at_mcp(&mut self, resource: &str) {
        let audience = &mut self.audience;
        audience.mcp = Some(if audience.declared {
            audience.api.clone()
        } else {
            resource.to_owned()
        });
    }

    /// The audience a token of this issuer must carry at `door` (IDN-3.7, MCP-2.4b); `None` when
    /// no token is valid there, because the door is turned off.
    pub(crate) fn audience_at(&self, door: Door) -> Option<&str> {
        match door {
            Door::Mcp => self.audience.mcp.as_deref(),
            Door::Api | Door::Sql => Some(&self.audience.api),
        }
    }

    /// Whether a token of this issuer for one door is not valid at the other, with both turned on
    /// (MCP-2.4b).
    pub(crate) fn distinguishes_doors(&self) -> bool {
        let Audience { api, mcp, .. } = &self.audience;
        mcp.as_ref().is_some_and(|mcp| mcp != api)
    }
}
