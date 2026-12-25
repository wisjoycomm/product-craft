//! The skills and MCP servers an AI can use in a project, found where Codex and Claude Code keep
//! them, and what a builder is told when a message starts with one's name (`/unity-mcp-workflow …`).
//!
//! ponytail: Codex's and Claude Code's own folders and files; not their plugins, nor a project's
//! `.codex/config.toml`. Claude Code's own MCP servers aren't listed: a builder never gets them.

use serde::Serialize;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::open_editor;

/// The most of a skill's instructions that goes into a message; the rest is read from its file.
const LONGEST_SKILL: usize = 40_000;

/// Instructions an AI follows for one kind of work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Its `SKILL.md`.
    pub path: PathBuf,
    /// It's kept in the project, not in the person's own folders.
    pub in_project: bool,
}

/// A server of tools for AIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Server {
    pub name: String,
    /// The file that names it: the project's `.mcp.json`, or Codex's `config.toml`.
    pub from: &'static str,
    /// Its host and port. Never the whole address: that can hold its key.
    pub address: Option<String>,
    /// Whether something answers at its address on this computer; none for one an AI starts itself.
    pub running: Option<bool>,
    /// The coding agents that are given it when they build here.
    pub given_to: Vec<&'static str>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Extras {
    pub skills: Vec<Skill>,
    pub servers: Vec<Server>,
}

/// What `/name` can name: the slash commands of the app read names the same way.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// The skills and servers for the project whose files are in `app`.
pub fn list(app: &Path) -> Extras {
    let home = dirs::home_dir();
    let codex = crate::cli_agents::adapters::codex_home();
    let config = codex.as_ref().and_then(|h| std::fs::read_to_string(h.join("config.toml")).ok()).unwrap_or_default();
    Extras { skills: skills(app, home.as_deref(), codex.as_deref()), servers: servers(app, &config) }
}

/// Every skill once, the project's own first.
fn skills(app: &Path, home: Option<&Path>, codex: Option<&Path>) -> Vec<Skill> {
    let own = [".claude", ".agents", ".codex"].map(|d| (app.join(d), true));
    let persons = [home.map(|h| h.join(".claude")), home.map(|h| h.join(".agents")), codex.map(Path::to_path_buf)];
    let mut found: Vec<Skill> = Vec::new();
    for (dir, in_project) in own.into_iter().chain(persons.into_iter().flatten().map(|d| (d, false))) {
        let mut here: Vec<Skill> = std::fs::read_dir(dir.join("skills"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| skill(&e.path().join("SKILL.md"), in_project))
            .filter(|s| !found.iter().any(|f| f.name == s.name))
            .collect();
        here.sort_by(|a, b| a.name.cmp(&b.name));
        here.dedup_by(|a, b| a.name == b.name);
        found.extend(here);
    }
    found
}

fn skill(path: &Path, in_project: bool) -> Option<Skill> {
    let text = std::fs::read_to_string(path).ok()?;
    let head = text.trim_start_matches('\u{feff}').strip_prefix("---").and_then(|t| t.split_once("\n---")).map_or("", |(head, _)| head);
    let docs = yaml_rust2::YamlLoader::load_from_str(head).unwrap_or_default();
    let field = |key: &str| docs.first().and_then(|d| d[key].as_str()).map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "));
    let folder = path.parent()?.file_name()?.to_string_lossy().into_owned();
    let name = field("name").filter(|n| plain(n)).or(Some(folder).filter(|n| plain(n)))?;
    Some(Skill { name, description: field("description").unwrap_or_default(), path: path.to_path_buf(), in_project })
}

fn servers(app: &Path, codex_config: &str) -> Vec<Server> {
    let ours = |name: &str| name == crate::cli_agents::MCP_NAME;
    // Only an open Unity editor's server is handed to a builder (`open_editor`).
    let unity = is_unity(app);
    let usable = open_editor::servers(app);
    let mut found: Vec<Server> = open_editor::named(app)
        .into_iter()
        .filter(|(name, _)| !ours(name))
        .map(|(name, url)| {
            let given = unity && usable.iter().any(|u| u.name == name);
            server(name, ".mcp.json", url.as_deref(), if given { &["codex", "claude-code"] } else { &[] })
        })
        .collect();
    let config = codex_config.parse::<toml::Table>().unwrap_or_default();
    for (name, s) in config.get("mcp_servers").and_then(toml::Value::as_table).into_iter().flatten() {
        if !ours(name) && s.get("enabled").and_then(toml::Value::as_bool) != Some(false) && !found.iter().any(|f| f.name == *name && !f.given_to.is_empty()) {
            found.push(server(name.clone(), "config.toml", s.get("url").and_then(toml::Value::as_str), &["codex"]));
        }
    }
    found
}

fn server(name: String, from: &'static str, url: Option<&str>, given_to: &[&'static str]) -> Server {
    let running = url.filter(|u| crate::http::is_this_computer(u)).and_then(open_editor::address).map(|a| answers(&a));
    Server { name, from, address: url.and_then(open_editor::address), running, given_to: given_to.to_vec() }
}

fn answers(address: &str) -> bool {
    address.to_socket_addrs().is_ok_and(|mut all| all.any(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok()))
}

/// What an AI is told besides `message` when it starts with the name of a skill or a server.
/// Its instructions go along, so every AI can follow them, also one that has no skills.
pub(super) fn note(message: &str, app: &Path) -> String {
    let Some(name) = message.trim().strip_prefix('/').and_then(|r| r.split_whitespace().next()).filter(|n| plain(n)) else { return String::new() };
    note_from(name, &list(app))
}

fn note_from(name: &str, extras: &Extras) -> String {
    if let Some(s) = extras.skills.iter().find(|s| s.name.eq_ignore_ascii_case(name))
        && let Ok(text) = std::fs::read_to_string(&s.path)
    {
        let cut: String = text.chars().take(LONGEST_SKILL).collect();
        let rest = if cut.len() < text.len() { " This is only its start: read the rest in the file." } else { "" };
        return format!(
            "\n\nThe person asks you to use the skill {name} for this. Follow its instructions, from {path}; other files it names are beside it.{rest}\n<skill>\n{cut}\n</skill>",
            name = s.name,
            path = s.path.display()
        );
    }
    let Some(s) = extras.servers.iter().find(|s| s.name.eq_ignore_ascii_case(name)) else { return String::new() };
    format!("\n\nThe person asks you to use the MCP server {name} for this: use its tools. If you have none of its tools, say so in your reply.", name = s.name)
}

/// `message` with its [`note`], for a message that is sent on its own.
pub(super) fn with_note(message: String, app: &Path) -> String {
    let note = note(&message, app);
    message + &note
}

/// What to show for a line in which Codex says it goes on without a server.
pub(crate) fn left_out_by_codex(line: &str) -> Option<String> {
    let (_, rest) = line.split_once("MCP server unavailable server_name=\"")?;
    let (name, why) = rest.split_once('"')?;
    let why = why.split_once("reason=\"").and_then(|(_, w)| w.split_once('"')).map_or("", |(w, _)| w);
    let why = if why.is_empty() { String::new() } else { format!(" ({why})") };
    Some(format!("Codex is working without the MCP server {name}{why}."))
}

/// Shown when a builder starts with the open editor's tools.
pub(super) fn given(name: &str) -> String {
    format!("The builder can use the MCP server {name}, in your open Unity editor.")
}

/// Shown when a Unity project names a server for its editor and the builder starts without it.
pub(super) fn not_given(name: &str) -> String {
    format!("The MCP server {name} didn't answer for this project, so the builder works without it. Open the project in Unity to use it.")
}

/// The server a Unity project names for its editor.
pub(super) fn unity_server(app: &Path) -> Option<String> {
    open_editor::servers(app).into_iter().next().filter(|_| is_unity(app)).map(|s| s.name)
}

pub(super) fn is_unity(app: &Path) -> bool {
    app.join("ProjectSettings/ProjectVersion.txt").is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn the_projects_skill_comes_first_and_its_instructions_go_with_the_message() {
        let (app, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(app.path().join(".claude/skills/unity/SKILL.md"), "---\nname: unity\ndescription: >-\n  Works in\n  the editor.\n---\nPress Play.");
        write(home.path().join(".claude/skills/unity/SKILL.md"), "---\nname: unity\n---\nThe person's own.");
        write(home.path().join(".agents/skills/folder-name/SKILL.md"), "---\nname: not: yaml: here\n---\nNo name to read.");
        let skills = skills(app.path(), Some(home.path()), None);
        assert_eq!(skills.iter().map(|s| (s.name.as_str(), s.in_project)).collect::<Vec<_>>(), [("unity", true), ("folder-name", false)]);
        assert_eq!(skills[0].description, "Works in the editor.");
        let extras = Extras { skills, servers: Vec::new() };
        assert!(note_from("Unity", &extras).contains("Press Play."));
        assert_eq!(note_from("unit", &extras), "");
        assert_eq!(note("make it blue", app.path()), "", "a message without a name is left as it is");
    }

    #[test]
    fn a_server_says_who_gets_it_and_never_shows_its_key() {
        let app = tempfile::tempdir().unwrap();
        let live = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = live.local_addr().unwrap().port();
        let doc = serde_json::json!({"mcpServers": {"editor": {"url": format!("http://127.0.0.1:{port}/t/secret/")}, "program": {"command": "x"}}});
        write(app.path().join(".mcp.json"), &doc.to_string());
        let config = "[mcp_servers.rea]\ncommand = 'node'\n[mcp_servers.off]\ncommand = 'x'\nenabled = false\n";
        let given = |list: &[Server]| list.iter().map(|s| (s.name.clone(), s.running, s.given_to.len())).collect::<Vec<_>>();
        let row = |name: &str, running, n| (name.to_string(), running, n);
        assert_eq!(given(&servers(app.path(), config)), [row("editor", Some(true), 0), row("program", None, 0), row("rea", None, 1)], "no Unity project");
        write(app.path().join("ProjectSettings/ProjectVersion.txt"), "");
        let found = servers(app.path(), config);
        assert_eq!(found[0].given_to, ["codex", "claude-code"]);
        assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
        drop(live);
        assert_eq!(servers(app.path(), "")[0].running, Some(false));
    }

    #[test]
    fn a_server_codex_goes_on_without_is_named() {
        let line = r#"2026-12-24T13:12:22Z WARN codex_mcp_startup: MCP server unavailable server_name="kitwright" reason="initialization failed""#;
        assert_eq!(left_out_by_codex(line).unwrap(), "Codex is working without the MCP server kitwright (initialization failed).");
        assert_eq!(left_out_by_codex("WARN something else"), None);
    }
}
