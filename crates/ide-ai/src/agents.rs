//! The agent registry (PF-015, ADR 0056).
//!
//! An agent is a driver: a loop that asks for model turns and tool calls
//! through the host. Sorite's own loop ([`crate::agent::AgentRun`]) is
//! the built-in entry; an external agent reached through an
//! interoperability adapter registers with [`AgentDriver::External`]. Every
//! driver is held to the same run limits, approvals and audit; the entry
//! itself carries no code and no permissions.

use std::borrow::Cow;

use ide_contracts::wire::Origin;

use crate::agent::AgentLimits;

/// Most agent entries, built-in ones included.
pub const MAX_AGENTS: usize = 32;

/// The id of Sorite's own agent loop.
pub const BUILT_IN_AGENT: &str = "sorite.agent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentDriver {
    /// Sorite's own loop over the agent route's model.
    BuiltIn,
    /// An external agent; the adapter id names the registered adapter.
    External { adapter: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDescriptor {
    pub id: Cow<'static, str>,
    pub title: Cow<'static, str>,
    pub driver: AgentDriver,
    pub origin: Origin,
    /// The default limits a run of this agent starts with; the person may
    /// lower them. An external agent cannot raise them.
    pub limits: AgentLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentRegisterError {
    Duplicate(String),
    Reserved(String),
    Full,
}

impl std::fmt::Display for AgentRegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentRegisterError::Duplicate(id) => write!(f, "agent `{id}` is already registered"),
            AgentRegisterError::Reserved(id) => write!(f, "agent id `{id}` is reserved"),
            AgentRegisterError::Full => write!(f, "more than {MAX_AGENTS} agents"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Agents {
    entries: Vec<AgentDescriptor>,
}

impl Default for Agents {
    fn default() -> Self {
        Self::built_in()
    }
}

impl Agents {
    pub fn built_in() -> Self {
        Self {
            entries: vec![AgentDescriptor {
                id: Cow::Borrowed(BUILT_IN_AGENT),
                title: Cow::Borrowed("Sorite agent"),
                driver: AgentDriver::BuiltIn,
                origin: Origin::BuiltIn,
                limits: AgentLimits::default(),
            }],
        }
    }

    /// Add an entry. Only built-in entries use `sorite.` ids or the
    /// built-in driver; an external entry's limits are capped at the
    /// built-in agent's.
    pub fn register(&mut self, agent: AgentDescriptor) -> Result<(), AgentRegisterError> {
        self.register_within(agent, AgentLimits::default())
    }

    /// [`Self::register`] with another ceiling than the built-in agent's.
    /// The host's own choice, never the agent's: a development session its
    /// operator gave more calls (P4-034B).
    pub fn register_within(
        &mut self,
        mut agent: AgentDescriptor,
        most: AgentLimits,
    ) -> Result<(), AgentRegisterError> {
        if self.get(&agent.id).is_some() {
            return Err(AgentRegisterError::Duplicate(agent.id.into_owned()));
        }
        if agent.origin != Origin::BuiltIn
            && (agent.id.starts_with("sorite.") || agent.driver == AgentDriver::BuiltIn)
        {
            return Err(AgentRegisterError::Reserved(agent.id.into_owned()));
        }
        if self.entries.len() >= MAX_AGENTS {
            return Err(AgentRegisterError::Full);
        }
        if agent.origin != Origin::BuiltIn {
            agent.limits = cap(agent.limits, most);
        }
        self.entries.push(agent);
        Ok(())
    }

    pub fn unregister(&mut self, id: &str) -> Option<AgentDescriptor> {
        let at = self
            .entries
            .iter()
            .position(|a| a.id == id && a.origin != Origin::BuiltIn)?;
        Some(self.entries.remove(at))
    }

    pub fn get(&self, id: &str) -> Option<&AgentDescriptor> {
        self.entries.iter().find(|a| a.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &AgentDescriptor> {
        self.entries.iter()
    }
}

/// The smaller of each bound.
pub fn cap(asked: AgentLimits, most: AgentLimits) -> AgentLimits {
    AgentLimits {
        max_iterations: asked.max_iterations.min(most.max_iterations),
        max_tool_calls: asked.max_tool_calls.min(most.max_tool_calls),
        max_tokens: asked.max_tokens.min(most.max_tokens),
        max_context_bytes: asked.max_context_bytes.min(most.max_context_bytes),
        max_tool_output_bytes: asked.max_tool_output_bytes.min(most.max_tool_output_bytes),
        max_wall: asked.max_wall.min(most.max_wall),
        max_files: asked.max_files.min(most.max_files),
        max_cost_micros: match (asked.max_cost_micros, most.max_cost_micros) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        },
    }
}
