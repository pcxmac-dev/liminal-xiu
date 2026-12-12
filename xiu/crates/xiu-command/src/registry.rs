use std::collections::{BTreeMap, btree_map::Entry};

use crate::{Command, Help, Rating};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    InvalidName,
    DuplicateName,
}

/// All command paths known to this window, ordered word by word for `help`.
#[derive(Default)]
pub struct Registry {
    commands: BTreeMap<&'static [&'static str], Box<dyn Command>>,
}

impl Registry {
    pub fn register(&mut self, command: impl Command + 'static) -> Result<(), RegisterError> {
        let path = command.name();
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
                entry.insert(Box::new(command));
                Ok(())
            }
        }
    }

    /// Resolve the longest registered prefix. Return the command and its remaining arguments.
    pub fn lookup<'a>(&self, args: &'a [String]) -> Option<(&dyn Command, &'a [String])> {
        let (path, command) = self
            .commands
            .iter()
            .filter(|(path, _)| args.get(..path.len()).is_some_and(|words| words == **path))
            .max_by_key(|(path, _)| path.len())?;
        Some((command.as_ref(), &args[path.len()..]))
    }

    pub fn help(&self) -> impl Iterator<Item = Help> + '_ {
        self.commands.iter().map(|(&name, command)| Help {
            name,
            help: command.help(),
            usage: command.usage(),
            rating: command.rating(),
        })
    }
}

/// Facts supplied by the host after authenticating the connection. The admin bit describes
/// the signed-in Xiu session (D23), independently of the OS caller's integrity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caller {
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
