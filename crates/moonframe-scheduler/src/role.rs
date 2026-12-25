//! Grants are stored as text for compatibility with existing scheduler homes.
//! Only the operator uses the admin channel. Both client roles speak MCP.
use rusqlite::{
    ToSql,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Channel {
    // keep-sorted start
    Admin,
    Mcp,
    // keep-sorted end
}

impl Channel {
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "admin" => Some(Self::Admin),
            "mcp" => Some(Self::Mcp),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Role {
    // keep-sorted start
    Admin,
    Agent,
    Receiver,
    // keep-sorted end
}

impl Role {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "admin" => Some(Self::Admin),
            "agent" => Some(Self::Agent),
            "receiver" => Some(Self::Receiver),
            _ => None,
        }
    }

    // Only initialization can issue an operator credential.
    pub(super) fn grant(name: &str) -> Option<Self> {
        match Self::parse(name)? {
            Self::Admin => None,
            role @ (Self::Agent | Self::Receiver) => Some(role),
        }
    }

    pub(super) fn channel(self) -> Channel {
        match self {
            Self::Admin => Channel::Admin,
            Self::Agent | Self::Receiver => Channel::Mcp,
        }
    }

    pub(super) fn permits(self, tool: &str) -> bool {
        match self {
            Self::Admin => false,
            Self::Agent => tool.starts_with("schedule_"),
            Self::Receiver => tool == "schedule_events" || tool.starts_with("receiver_"),
        }
    }
}

impl FromSql for Role {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        Self::parse(value.as_str()?).ok_or(FromSqlError::InvalidType)
    }
}

impl ToSql for Role {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let name = match self {
            Self::Admin => "admin",
            Self::Agent => "agent",
            Self::Receiver => "receiver",
        };
        Ok(name.into())
    }
}
