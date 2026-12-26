//! Who may do what, with no IO: the access modes as a table and the one function that reads it.

use std::fmt;

use super::passes::Holder;

/// Who the server lets in, set once with `--access`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Access {
    /// Tailnet nodes only, named by tailscale; credentials count for nothing.
    Tailnet,
    /// Tailnet nodes, and anyone else with a credential.
    TailnetOrPassword,
    /// Anyone with a credential; tailscale is never asked.
    Password,
    /// Anyone reads; writing takes a credential.
    Public,
}

/// One row of the access table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    /// A tailnet node is let in as itself.
    pub tailnet: bool,
    /// A token or a session is let in as itself, and a wrong token is refused.
    pub credentials: bool,
    /// Reads need no one at all.
    pub open_reads: bool,
}

impl Access {
    pub const fn rule(self) -> Rule {
        let (tailnet, credentials, open_reads) = match self {
            Self::Tailnet => (true, false, false),
            Self::TailnetOrPassword => (true, true, false),
            Self::Password => (false, true, false),
            Self::Public => (false, true, true),
        };
        Rule {
            tailnet,
            credentials,
            open_reads,
        }
    }
}

/// Where a request came from, as tailscale names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Peer {
    /// A tailnet address tailscale put a node to. `granted` says whether the tailnet policy gives
    /// it the capability the server asks for, and is true when the server asks for none.
    Tailnet { node: String, granted: bool },
    /// Anywhere else: an address off the tailnet, one tailscale knows no node at, a proxy, or a
    /// tailscale that could not be asked.
    Elsewhere,
}

/// What a request carried to say who it is, as checked against the server's tokens, sessions and
/// passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credential {
    /// A bearer token from the tokens file, by its name there.
    Token(String),
    /// A live session cookie, from signing in with the password.
    Session,
    /// A pass that is good for what the request is about. Only a server that lets its tailnet in
    /// gives them, and there they count whatever `credentials` says.
    Pass(Holder),
    /// A bearer token the server does not know.
    Wrong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Read,
    Write,
}

/// Who a request was let in as. A write records it as its source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Node(String),
    Token(String),
    Session,
    /// A browser with a pass.
    Browser,
    /// An app with a pass, by its name.
    App(String),
    /// Nobody in particular: a read on a public server.
    Anyone,
}

impl fmt::Display for Principal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(name) | Self::Token(name) | Self::App(name) => f.write_str(name),
            Self::Session => f.write_str("session"),
            Self::Browser => f.write_str("browser"),
            Self::Anyone => f.write_str("anyone"),
        }
    }
}

/// Why a request was turned away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Denied {
    /// It needs a credential and brought none.
    NoCredential,
    /// It brought a token the server does not know.
    WrongToken,
    /// A tailnet node the policy does not grant the server's capability.
    NotGranted(String),
    /// Off the tailnet, on a server that answers only its tailnet.
    OffTailnet,
    /// It has a pass that only reads.
    ReadOnly,
    /// A tailnet node that reached the server by a name the server does not go by.
    Misnamed(String),
    /// A tailnet node that reached the server over plain http by a name it has over https alone.
    Plain(String),
}

impl Denied {
    /// 401 when a credential would get the request in, 403 when none would.
    pub fn status(&self) -> u16 {
        match self {
            Self::NoCredential | Self::WrongToken => 401,
            Self::NotGranted(_) | Self::OffTailnet | Self::ReadOnly => 403,
            Self::Misnamed(_) | Self::Plain(_) => 421,
        }
    }
}

impl fmt::Display for Denied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCredential => f.write_str(
                "This memory server needs a token. Set MNEMOSYNE_TOKEN to it, or MNEMOSYNE_TOKEN_FILE \
                 or token_file in ~/.config/mnemosyne/config.toml to a file holding it. The \
                 server's owner makes one with: mnemosyned token <name>",
            ),
            Self::WrongToken => f.write_str(
                "This memory server knows no such token. Check MNEMOSYNE_TOKEN, \
                 MNEMOSYNE_TOKEN_FILE or token_file in ~/.config/mnemosyne/config.toml. The \
                 server's owner makes a new one with: mnemosyned token <name>",
            ),
            Self::NotGranted(node) => write!(
                f,
                "The tailnet policy does not grant {node} this memory server's capability."
            ),
            Self::OffTailnet => f.write_str(
                "This memory server answers only its tailnet. Reach it over tailscale.",
            ),
            Self::ReadOnly => {
                f.write_str("You were let in to read this memory, and not to write to it.")
            }
            Self::Misnamed(host) => write!(
                f,
                "This memory server does not go by the name {host}. Use its tailnet name, or \
                 start mnemosyned with --name {host}."
            ),
            Self::Plain(host) => write!(
                f,
                "This memory server goes by the name {host} over https alone. Use that or its \
                 address, or start mnemosyned with --name {host}."
            ),
        }
    }
}

/// Whether a request from `peer` carrying `credential` may do `op` under `access`, and as whom.
/// A node of the tailnet needs no pass, and one it carries takes nothing from it.
pub fn decide(
    access: Access,
    peer: &Peer,
    credential: Option<&Credential>,
    op: Op,
) -> Result<Principal, Denied> {
    let rule = access.rule();
    if rule.credentials {
        match credential {
            Some(Credential::Token(name)) => return Ok(Principal::Token(name.clone())),
            Some(Credential::Session) => return Ok(Principal::Session),
            Some(Credential::Wrong) => return Err(Denied::WrongToken),
            Some(Credential::Pass(_)) | None => {}
        }
    }
    if rule.tailnet {
        if let Peer::Tailnet {
            node,
            granted: true,
        } = peer
        {
            return Ok(Principal::Node(node.clone()));
        }
        if let Some(Credential::Pass(holder)) = credential {
            return match holder {
                Holder::Browser if op == Op::Read => Ok(Principal::Browser),
                Holder::App { name, writes, .. } if *writes || op == Op::Read => {
                    Ok(Principal::App(name.clone()))
                }
                _ => Err(Denied::ReadOnly),
            };
        }
    }
    if rule.open_reads && op == Op::Read {
        return Ok(Principal::Anyone);
    }
    Err(match (rule.credentials, peer) {
        (true, _) => Denied::NoCredential,
        (false, Peer::Tailnet { node, .. }) => Denied::NotGranted(node.clone()),
        (false, Peer::Elsewhere) => Denied::OffTailnet,
    })
}
