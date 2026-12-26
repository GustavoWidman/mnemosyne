use std::fmt;

/// Who wrote something: the node or token the server let in, and what the agent says it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Origin {
    /// The tailnet node or the token, as the server's gate names it.
    pub node: String,
    /// The program, such as `claude-code` or `codex`.
    pub agent: String,
    /// The repository the agent works in, by its directory's name.
    pub project: String,
    /// One conversation. Two agents on one node in one project differ only here.
    pub session: String,
}

impl Origin {
    /// Whether both are the same conversation. One that names no session is nobody's.
    pub fn is(&self, other: &Self) -> bool {
        !self.session.is_empty() && self.session == other.session
    }
}

/// `claude-code on altar in mnemosyne`, without what is unknown.
impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.agent.is_empty() {
            f.write_str(&self.node)?;
        } else {
            write!(f, "{} on {}", self.agent, self.node)?;
        }
        if !self.project.is_empty() {
            write!(f, " in {}", self.project)?;
        }
        Ok(())
    }
}
