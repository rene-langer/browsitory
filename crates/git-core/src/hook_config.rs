//! Hooks defined in git config (#1402), read as git's `hook.c` (2.54 and later) reads them:
//! `hook.<name>.command` runs on every `hook.<name>.event`, in the order the events were last
//! read (an empty event clears the hook's events), unless `hook.<name>.enabled` or
//! `hook.<event>.enabled` is false. The hooks-folder hook runs after them (`hooks::run_hook`).

use std::collections::{HashMap, HashSet};

use git2::Repository;

/// git's hook events (`githooks(5)`): a configured hook may not be named after one.
const KNOWN_EVENTS: [&str; 28] = [
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

/// A hook from git config: its name and its command (a shell one-liner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfiguredHook {
    pub name: String,
    pub command: String,
}

/// The configured hooks `event` runs, in git's order. `Err` holds the message git stops every
/// hook with: a `hook.*` setting without a value, a hook named after an event, or an event
/// set for a hook (enabled, for any event) without a command.
pub(crate) fn configured_hooks(
    repo: &Repository,
    event: &str,
) -> Result<Vec<ConfiguredHook>, String> {
    let config =
        crate::remote_url_includes::config(repo).map_err(|error| error.message().to_string())?;
    let mut entries = config
        .entries(Some(r"^hook\."))
        .map_err(|error| error.message().to_string())?;
    // Each event's hook names, in the order their events were last read.
    let mut events: Vec<(String, Vec<String>)> = Vec::new();
    let mut commands: HashMap<String, String> = HashMap::new();
    let mut disabled: HashSet<String> = HashSet::new();
    while let Some(entry) = entries.next() {
        let entry = entry.map_err(|error| error.message().to_string())?;
        let Ok(key) = entry.name() else { continue };
        let Some((name, variable)) = key
            .strip_prefix("hook.")
            .and_then(|rest| rest.rsplit_once('.'))
        else {
            continue;
        };
        if !entry.has_value() {
            return Err(format!("missing value for '{key}'"));
        }
        let value = String::from_utf8_lossy(entry.value_bytes()).into_owned();
        match variable {
            "event" if value.is_empty() => {
                for (_, names) in &mut events {
                    names.retain(|listed| listed != name);
                }
            }
            "event" => {
                if KNOWN_EVENTS.contains(&name) {
                    return Err(format!(
                        "hook friendly-name '{name}' collides with a known event name; please \
                         choose a different friendly-name"
                    ));
                }
                let position = match events.iter().position(|(listed, _)| *listed == value) {
                    Some(position) => position,
                    None => {
                        events.push((value, Vec::new()));
                        events.len() - 1
                    }
                };
                let names = &mut events[position].1;
                names.retain(|listed| listed != name);
                names.push(name.to_string());
            }
            "command" => {
                commands.insert(name.to_string(), value);
            }
            "enabled" => match parse_maybe_bool(&value) {
                Some(false) => {
                    disabled.insert(name.to_string());
                }
                Some(true) => {
                    disabled.remove(name);
                }
                None => {}
            },
            _ => {}
        }
    }
    for (_, names) in &events {
        if let Some(name) = names
            .iter()
            .find(|name| !commands.contains_key(*name) && !disabled.contains(*name))
        {
            return Err(format!(
                "'hook.{name}.command' must be configured or 'hook.{name}.event' must be \
                 removed; aborting."
            ));
        }
    }
    if disabled.contains(event) {
        return Ok(Vec::new());
    }
    let names = events
        .into_iter()
        .find(|(listed, _)| listed == event)
        .map(|(_, names)| names)
        .unwrap_or_default();
    Ok(names
        .into_iter()
        .filter(|name| !disabled.contains(name))
        .filter_map(|name| {
            let command = commands.get(&name)?.clone();
            Some(ConfiguredHook { name, command })
        })
        .collect())
}

/// git's `git_parse_maybe_bool_text`: `None` for a value that is no boolean.
fn parse_maybe_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" | "" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_booleans_as_git_does() {
        for value in ["true", "YES", "On", "1"] {
            assert_eq!(parse_maybe_bool(value), Some(true), "{value}");
        }
        for value in ["false", "No", "OFF", "0", ""] {
            assert_eq!(parse_maybe_bool(value), Some(false), "{value}");
        }
        for value in ["maybe", "2", "-1"] {
            assert_eq!(parse_maybe_bool(value), None, "{value}");
        }
    }
}
