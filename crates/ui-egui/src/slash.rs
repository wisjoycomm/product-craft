//! Slash commands in a project's prompt box: `/btw where are the files?`. A new command is a
//! [`Command`] and a row in [`COMMANDS`].

use crate::i18n::tr;
use product_craft_ai::rebuild::extras::Extras;

/// What a command does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Ask about the build without building (see `just_ask`).
    Btw,
    /// Choose what one kind of the builder's actions gets in this project (see `approvals`).
    Approvals,
}

/// Every command, by the name typed after the slash, and what it does.
const COMMANDS: &[(&str, Command, &str)] =
    &[("btw", Command::Btw, "Ask about the build. Nothing changes."), ("approvals", Command::Approvals, "Choose what the builder may do without asking you.")];

/// Something that can be typed after the slash: a command, or a skill or MCP server the builder
/// is asked to use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub what: String,
}

/// The commands, then the project's skills and the MCP servers its builder can get.
pub fn choices(extras: Option<&Extras>) -> Vec<Choice> {
    let mut all: Vec<Choice> = COMMANDS.iter().map(|(n, _, what)| Choice { name: n.to_string(), what: tr(what) }).collect();
    let skills = extras.into_iter().flat_map(|e| &e.skills).map(|s| Choice { name: s.name.clone(), what: s.description.clone() });
    let servers = extras.into_iter().flat_map(|e| &e.servers).filter(|s| !s.given_to.is_empty());
    for c in skills.chain(servers.map(|s| Choice { name: s.name.clone(), what: tr("MCP server") })) {
        if !known(&c.name, &all) {
            all.push(c);
        }
    }
    all
}

pub fn known(name: &str, choices: &[Choice]) -> bool {
    choices.iter().any(|c| c.name.eq_ignore_ascii_case(name))
}

/// The name being typed when `text` is only a slash and the start of one ("" right after the slash).
pub fn typing(text: &str) -> Option<&str> {
    text.trim_start().strip_prefix('/').filter(|n| n.chars().all(is_name_char))
}

/// The choices for the name being typed: those that start with it, then those with it further in.
pub fn matching<'a>(text: &str, choices: &'a [Choice]) -> Vec<&'a Choice> {
    let Some(typed) = typing(text).map(str::to_ascii_lowercase) else { return Vec::new() };
    let at = |c: &Choice| c.name.to_ascii_lowercase().find(&typed);
    let (first, rest): (Vec<_>, Vec<_>) = choices.iter().filter(|c| at(c).is_some()).partition(|c| at(c) == Some(0));
    first.into_iter().chain(rest).collect()
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

/// How a message reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typed<'a> {
    /// Not a command: it goes as written.
    Message,
    /// A command, and what follows it.
    Command(Command, &'a str),
    /// Shaped like a command, but there's none of that name. It's stopped rather than sent, so a
    /// typo doesn't start a build.
    Unknown(&'a str),
}

pub fn read(text: &str) -> Typed<'_> {
    let Some(rest) = text.trim().strip_prefix('/') else { return Typed::Message };
    let (name, what) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    // A path ("/usr/bin is missing") isn't a command.
    if name.is_empty() || !name.chars().all(is_name_char) {
        return Typed::Message;
    }
    match COMMANDS.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)) {
        Some((_, command, _)) => Typed::Command(*command, what.trim()),
        None => Typed::Unknown(name),
    }
}

/// The commands, to say what can be typed: "/btw, /approvals".
pub fn names() -> String {
    COMMANDS.iter().map(|(n, ..)| format!("/{n}")).collect::<Vec<_>>().join(", ")
}

/// Complete a partial name (without the leading slash) when there's exactly one match.
pub fn complete<'a>(name: &str, choices: &'a [Choice]) -> Option<&'a str> {
    let mut matches = choices.iter().map(|c| c.name.as_str()).filter(|n| !name.is_empty() && n.starts_with(name));
    matches.next().filter(|_| matches.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_a_known_name_after_a_slash() {
        assert_eq!(read("/btw where are the files"), Typed::Command(Command::Btw, "where are the files"));
        assert_eq!(read("  /BTW\n where?  "), Typed::Command(Command::Btw, "where?"));
        assert_eq!(read("/btw"), Typed::Command(Command::Btw, ""));
        assert_eq!(read("/bwt where are the files"), Typed::Unknown("bwt"));
    }

    #[test]
    fn a_path_or_a_slash_in_a_sentence_is_a_message() {
        for text in ["make it blue", "use a/b testing", "/usr/bin is missing", "/", "/ a space", "/src/main.rs crashes"] {
            assert_eq!(read(text), Typed::Message, "{text}");
        }
    }

    #[test]
    fn a_partial_name_completes_only_when_one_command_matches() {
        let all = choices(None);
        assert_eq!(complete("b", &all), Some("btw"));
        assert_eq!(complete("ap", &all), Some("approvals"));
        assert_eq!(complete("", &all), None);
        assert_eq!(complete("x", &all), None);
    }

    #[test]
    fn a_slash_offers_everything_and_typing_narrows_it() {
        let choice = |name: &str| Choice { name: name.into(), what: String::new() };
        let all = [choice("btw"), choice("unity-mcp-workflow"), choice("mcp_tools")];
        let names = |text: &str| matching(text, &all).iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("/").len(), all.len());
        assert_eq!(names("/MCP"), ["mcp_tools", "unity-mcp-workflow"], "a name that starts with it comes first");
        for text in ["", "mcp", "/btw where", "/usr/mcp"] {
            assert!(names(text).is_empty(), "{text}");
        }
    }
}
