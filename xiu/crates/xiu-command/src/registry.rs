use std::collections::{BTreeMap, btree_map::Entry};

use crate::{Command, Help, Rating};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    InvalidName,
    DuplicateName,
}

/// Only commands with the restricted Context can enter the window registry.
/// Registration takes their metadata directly from the command.
#[derive(Default)]
pub struct Registry(LocalRegistry<Registered>);

struct Registered {
    id: usize,
    command: Box<dyn Command>,
}

/// A host can reuse lookup and help for its local editor actions without exposing
/// those actions (e.g. closing the editor) through the command server's Context.
pub struct LocalRegistry<L> {
    commands: BTreeMap<&'static [&'static str], (Help, L)>,
}

impl<L> Default for LocalRegistry<L> {
    fn default() -> Self {
        Self {
            commands: BTreeMap::new(),
        }
    }
}

impl<L> LocalRegistry<L> {
    pub fn register_handler(&mut self, help: Help, handler: L) -> Result<(), RegisterError> {
        let path = help.name;
        if path.is_empty()
            || path
                .iter()
                .any(|word| word.is_empty() || word.contains(char::is_whitespace))
        {
            return Err(RegisterError::InvalidName);
        }
        match self.commands.entry(path) {
            Entry::Occupied(_) => Err(RegisterError::DuplicateName),
            Entry::Vacant(entry) => {
                entry.insert((help, handler));
                Ok(())
            }
        }
    }

    /// Resolve the longest registered prefix, leaving the rest of the arguments intact.
    pub fn lookup_handler<'a>(&self, args: &'a [String]) -> Option<(&L, &'a [String])> {
        let (path, (_, handler)) = self
            .commands
            .iter()
            .filter(|(path, _)| args.get(..path.len()).is_some_and(|words| words == **path))
            .max_by_key(|(path, _)| path.len())?;
        Some((handler, &args[path.len()..]))
    }

    pub fn help(&self) -> impl Iterator<Item = Help> + '_ {
        self.commands.values().map(|&(help, _)| help)
    }
}

impl Registry {
    pub fn register(&mut self, command: impl Command + 'static) -> Result<(), RegisterError> {
        self.0.register_handler(
            Help {
                name: command.name(),
                help: command.help(),
                usage: command.usage(),
                rating: command.rating(),
            },
            Registered {
                id: self.0.commands.len() + 1,
                command: Box::new(command),
            },
        )
    }

    pub fn lookup<'a>(&self, args: &'a [String]) -> Option<(&dyn Command, &'a [String])> {
        self.0
            .lookup_handler(args)
            .map(|(entry, rest)| (entry.command.as_ref(), rest))
    }

    /// One-based registration order, independent of alphabetical help order.
    /// Keep old IDs stable when a new command sorts before an old one.
    pub fn audit_id(&self, name: &'static [&'static str]) -> usize {
        self.0.commands.get(name).map_or(0, |(_, entry)| entry.id)
    }

    pub fn help(&self) -> impl Iterator<Item = Help> + '_ {
        self.0.help()
    }

    /// Embed the commands in a local registry while preserving their reviewed metadata.
    pub fn into_local<L>(self, wrap: impl Fn(Box<dyn Command>) -> L) -> LocalRegistry<L> {
        LocalRegistry {
            commands: self
                .0
                .commands
                .into_iter()
                .map(|(path, (help, entry))| (path, (help, wrap(entry.command))))
                .collect(),
        }
    }
}

/// Trusted transport evidence, never decoded from a command. Identifiers
/// represent an already verified session, never the capability bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Principal {
    #[default]
    DesktopOwner,
    Liminal {
        user: u64,
        session: u64,
    },
}

/// Facts supplied by the host after authenticating the connection. The admin bit describes
/// the signed-in Xiu session (D23), independently of the OS caller's integrity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
    pub principal: Principal,
    pub account_matches: bool,
    pub same_session: bool,
    pub integrity_at_least_window: bool,
    pub window_session_is_admin: bool,
}

/// Decide admission before dispatching to either the UI thread or a worker.
pub fn check(rating: Rating, caller: Caller) -> bool {
    caller.account_matches
        && caller.integrity_at_least_window
        && match rating {
            Rating::Query => true,
            Rating::Act => caller.same_session,
            Rating::Log => caller.same_session && caller.window_session_is_admin,
        }
}
