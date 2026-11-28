//! Enumerations that more than one contract uses with the same values.

use serde::{Deserialize, Serialize};

/// A door: `api`, `mcp` or `sql`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Door {
    /// `api`.
    Api,
    /// `mcp`.
    Mcp,
    /// `sql`.
    Sql,
}

/// A lane (LIM-11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    /// `emergency`.
    Emergency,
    /// `screen`.
    Screen,
    /// `external`.
    External,
    /// `agents`.
    Agents,
    /// `background`.
    Background,
    /// `warm`.
    Warm,
}

/// A result format: `arrow` or `json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultFormat {
    /// `arrow`.
    Arrow,
    /// `json`.
    Json,
}
