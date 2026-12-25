//! A Unity project the person has open in its editor. Unity refuses to open a project twice, so
//! our own build can't run then; the open editor compiles it instead, through the MCP server the
//! project names in its `.mcp.json`. A builder is given the same server, to play what it builds.
//!
//! ponytail: knows one server's tools (KitWright's). Another Unity server is one more set of names.

use product_craft_engine::workspace::{ActionKind, Approval, Manifest, absolute};
use product_craft_engines::mcp_client::{McpClient, Server, ServerUrl, content_text};
use product_craft_evidence::{ErrorCode, ToolError};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Error, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::kinds::CheckStop;

/// What Unity prints when it won't open a project because an editor has it open.
pub(super) const OPEN_ELSEWHERE: &str = "another Unity instance is running with this project open";

/// Tools that run any code they're given, past every approval rule: never approved for a builder.
const RUNS_ANY_CODE: [&str; 3] = ["execute_code", "execute_code_file", "batch_execute"];

/// What a tester does in the editor: play what was built, look at it and click in it. Nothing that
/// changes the project, reads its files or runs code.
/// ponytail: no keyboard, as KitWright has no tool for one: a case that needs keys isn't measured.
const TESTER_TOOLS: [&str; 12] = [
    "enter_play_mode",
    "exit_play_mode",
    "get_editor_state",
    "capture_game_view",
    "simulate_mouse_click",
    "raycast_at_point",
    "get_console_logs",
    "clear_console",
    "get_hierarchy",
    "find_game_objects",
    "get_game_object_info",
    "get_component_properties",
];

/// The editor that has a project open.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct OpenEditor {
    /// The server's name in `.mcp.json`.
    pub name: String,
    pub url: String,
}

/// Every server `app`'s `.mcp.json` names, with its address when it has one.
pub(super) fn named(app: &Path) -> Vec<(String, Option<String>)> {
    let doc: Value = std::fs::read(app.join(".mcp.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let named = doc.get("mcpServers").and_then(Value::as_object).into_iter().flatten();
    named.map(|(name, s)| (name.clone(), s.get("url").and_then(Value::as_str).map(str::to_string))).collect()
}

/// The host and port of a server's address, without the rest: that can hold its key.
pub(super) fn address(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let port = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
    (!host.is_empty()).then(|| if host.ends_with(']') || !host.contains(':') { format!("{host}:{port}") } else { host.to_string() })
}

/// The servers on this computer that `app`'s `.mcp.json` names by address. Never one that is a
/// command: that would start a program because a project's file says so.
pub(super) fn servers(app: &Path) -> Vec<OpenEditor> {
    let plain = |n: &str| !n.is_empty() && n != crate::cli_agents::MCP_NAME && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    named(app)
        .into_iter()
        .filter_map(|(name, url)| Some(OpenEditor { name, url: url? }))
        .filter(|s| plain(&s.name) && crate::http::is_this_computer(&s.url))
        .collect()
}

/// The editor that has `app` open and answers, with a connection to it.
fn connect(app: &Path) -> Option<(OpenEditor, McpClient)> {
    let same = |p: &str| match (std::fs::canonicalize(p), std::fs::canonicalize(absolute(app))) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    servers(app).into_iter().find_map(|s| {
        let server = Server::Url(ServerUrl { url: s.url.clone(), headers: Default::default() });
        let mut client = McpClient::connect(&s.name, &server, Duration::from_secs(5)).ok()?;
        let (_, state) = say(&mut client, "get_editor_state", json!({}), Duration::from_secs(20), &|| false).ok()?;
        state.pointer("/data/projectPath").and_then(Value::as_str).is_some_and(same).then_some((s, client))
    })
}

/// The editor that has `app` open and answers, if there is one.
pub(super) fn find(app: &Path) -> Option<OpenEditor> {
    connect(app).map(|(editor, _)| editor)
}

/// Call one of the editor's tools: whether it worked, and its whole answer.
fn say(client: &mut McpClient, tool: &str, args: Value, wait: Duration, stop: &dyn Fn() -> bool) -> Result<(bool, Value), ToolError> {
    // A refusal comes as an answer or as a failed call, with the same JSON in it.
    let text = match client.call_tool(tool, args, wait, stop) {
        Ok(r) => content_text(&r),
        Err(e) if e.code == ErrorCode::ProgramFailed && e.message.contains('{') => e.message[e.message.find('{').unwrap_or(0)..].to_string(),
        Err(e) => return Err(e),
    };
    let answer = serde_json::from_str(&text).unwrap_or_else(|_| json!({"success": false, "error": text}));
    Ok((answer.get("success").and_then(Value::as_bool) == Some(true), answer))
}

/// The person has the project open, so nothing here can build it.
pub(super) fn in_the_way() -> ToolError {
    ToolError::new(ErrorCode::EngineMissing, "The project is open in Unity, and Unity can't build a project that is already open.")
        .with_remediation("Save it and close it in Unity, then try again. A project of your own can also stay open: run a Unity MCP server (KitWright) in it that its .mcp.json names, and Product Craft compiles it there.")
        .with_details(json!({"reason": "project_open"}))
}

/// Compile `app` in the editor that has it open. With no way to reach that editor it's an error
/// the person can fix, never the builder's failed build.
pub(super) fn compile(app: &Path, stop: &CheckStop) -> Result<(bool, String), ToolError> {
    let Some((_, mut client)) = connect(app) else { return Err(in_the_way()) };
    let paused = || stop.paused();
    let failed = |answer: &Value| Ok((false, format!("Build failed in the open Unity editor: {}", explain(answer))));
    match say(&mut client, "request_recompile", json!({}), Duration::from_secs(150), &paused) {
        Ok((false, answer)) => return failed(&answer),
        Err(e) if e.code == ErrorCode::Cancelled => return Err(e),
        // Cut off by the reload it asked for: the wait says how it went, or that it's out of date.
        _ => {}
    }
    let until = Instant::now() + stop.time_left().unwrap_or(Duration::MAX).min(Duration::from_secs(15 * 60));
    loop {
        stop.check()?;
        // Unity reloads its code after a compile, which can cut this call off: ask again.
        let last = say(&mut client, "wait_for_compilation", json!({"force_refresh": false, "timeout_seconds": 120}), Duration::from_secs(150), &paused);
        match last {
            Ok((true, _)) => return Ok((true, "The project's scripts compiled in the open Unity editor.".into())),
            Ok((false, answer)) if !answer.to_string().contains("COMPILATION_TIMEOUT") || Instant::now() >= until => return failed(&answer),
            Err(e) if Instant::now() >= until || e.code == ErrorCode::Cancelled => return Err(e),
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// An editor's refusal in its own words, without the JSON where it has a plain list of errors.
fn explain(answer: &Value) -> String {
    let issues = ["/data/issues", "/error/issues", "/issues"].iter().find_map(|p| answer.pointer(p).and_then(Value::as_str));
    issues.map_or_else(|| answer.to_string(), str::to_string).chars().take(4000).collect()
}

/// Whether a builder may use the editor without a card for each step: commands are allowed as they
/// are, and nobody refused tools without a rule.
pub(super) fn may_use_freely(m: &Manifest, auto_mode: bool) -> bool {
    m.approval(ActionKind::Commands, auto_mode) == Approval::Allow && m.approvals.get(&ActionKind::OtherTools).is_none_or(|a| *a == Approval::Allow)
}

/// The arguments that give a coding agent the editor's server. Not `freely`: Claude Code asks our
/// approval tool about each call, and Codex, which can't ask, only looks.
/// ponytail: Codex and Claude Code; another agent builds without it, and its brief doesn't name it.
pub(super) fn agent_args(agent: &str, editor: &OpenEditor, freely: bool) -> Vec<String> {
    let OpenEditor { name, url } = editor;
    let mut args = Vec::new();
    match agent {
        "codex" => {
            let mut set = |key: &str, value: Value| args.extend(["-c".to_string(), format!("mcp_servers.{name}.{key}={value}")]);
            set("url", json!(url));
            set("disabled_tools", json!(RUNS_ANY_CODE));
            if freely {
                set("default_tools_approval_mode", json!("approve"));
            }
        }
        "claude-code" => {
            args.extend(["--mcp-config".into(), json!({"mcpServers": {name: {"type": "http", "url": url}}}).to_string()]);
            args.push("--disallowedTools".into());
            args.extend(RUNS_ANY_CODE.iter().map(|t| format!("mcp__{name}__{t}")));
            if freely {
                args.extend(["--allowedTools".into(), format!("mcp__{name}__*")]);
            }
        }
        _ => {}
    }
    args
}

/// The editor that has `app` open, with the arguments that give it to a tester (Claude Code) held
/// to [`TESTER_TOOLS`]. None with no such editor, or when it doesn't say what tools it has.
pub(super) fn for_tester(app: &Path) -> Option<(OpenEditor, Vec<String>)> {
    let (editor, mut client) = connect(app)?;
    let has: Vec<String> = client.list_tools(Duration::from_secs(20)).ok()?.into_iter().map(|t| t.name).collect();
    let args = tester_args(&editor, &has);
    Some((editor, args))
}

/// A tester's arguments for an editor that `has` these tools: [`TESTER_TOOLS`] are allowed, and
/// every other one is refused by name, so that no setting of the person's own Claude Code opens it.
/// ponytail: a tool the editor gains after this (a wider KitWright profile) is only not allowed;
/// refuse the whole server but these once Claude Code can say that.
fn tester_args(editor: &OpenEditor, has: &[String]) -> Vec<String> {
    let OpenEditor { name, url } = editor;
    let full = |t: &str| format!("mcp__{name}__{t}");
    let mut args = vec!["--mcp-config".to_string(), json!({"mcpServers": {name: {"type": "http", "url": url}}}).to_string(), "--allowedTools".to_string()];
    args.extend(TESTER_TOOLS.iter().map(|t| full(t)));
    args.push("--disallowedTools".into());
    let others = has.iter().map(String::as_str).filter(|t| !TESTER_TOOLS.contains(t));
    args.extend(RUNS_ANY_CODE.iter().copied().chain(others).map(full));
    args
}

/// What a tester is told about the open editor: `shots` is where its pictures go.
pub(super) fn tester_note(editor: &OpenEditor, shots: &Path) -> String {
    format!(
        "The person has this project open in the Unity editor, and that is where you test it: there is no built game to start, so project_play isn't for the game. \
         Use the {name} tools (load them with ToolSearch). enter_play_mode starts the game: ask get_editor_state until it is playing. \
         capture_game_view shows it; with save_to_file true and output_path {shots} the picture is kept, and that is your evidence. \
         get_hierarchy, find_game_objects, get_game_object_info and get_component_properties say what is on screen, where, and with what words and numbers; raycast_at_point says what a click would hit. \
         simulate_mouse_click clicks, with 0,0 at the bottom left of the game's picture. clear_console, then get_console_logs with log_type error, shows what went wrong. \
         There is no keyboard, and you can't set the game's state: a case that needs keys, a phone, a server that isn't running or a state you can't reach by clicking is unmeasured, with that reason. \
         Call exit_play_mode before you end: scripts can't compile while it plays. Never close the editor.",
        name = editor.name,
        shots = shots.join("<case id>-<n>.png").display()
    )
}

/// Stands between Codex and the editor's server for as long as it's kept. KitWright answers a
/// notification with a body, where MCP says 202 and nothing else, and Codex then goes on without
/// that server: a builder had none of the editor's tools.
pub(super) struct Relay {
    /// The same server, at the relay's address.
    pub editor: OpenEditor,
    port: u16,
    stopped: Arc<AtomicBool>,
}

impl Relay {
    /// None for an address it can't stand in for (https), or with no free port.
    pub fn start(editor: &OpenEditor) -> Option<Relay> {
        let rest = editor.url.strip_prefix("http://")?;
        let path = rest.split_once('/').map_or("", |(_, p)| p);
        let to = address(&editor.url)?;
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        std::thread::spawn(move || {
            for from in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let (Ok(from), to) = (from, to.clone()) else { continue };
                // A call that fails closes the connection, which is how Codex learns of it.
                std::thread::spawn(move || pass_on(from, &to));
            }
        });
        Some(Relay { editor: OpenEditor { name: editor.name.clone(), url: format!("http://127.0.0.1:{port}/{path}") }, port, stopped })
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wakes the listener, so it sees that.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

/// Hand one HTTP request to the server at `to` and its answer back, one request a connection.
fn pass_on(mut from: TcpStream, to: &str) -> std::io::Result<()> {
    const HEAD: u64 = 64 * 1024;
    const BODY: u64 = 16 * 1024 * 1024;
    from.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(from.try_clone()?);
    let (mut head, mut length) = (String::new(), 0);
    let mut lines = reader.by_ref().take(HEAD);
    loop {
        let mut line = String::new();
        if lines.read_line(&mut line)? == 0 {
            return Err(Error::other("the request was cut off"));
        }
        let lower = line.to_ascii_lowercase();
        if let Some(n) = lower.strip_prefix("content-length:") {
            length = n.trim().parse().ok().filter(|n| *n <= BODY).ok_or_else(|| Error::other("the request is too long"))?;
        }
        if line.trim().is_empty() {
            break;
        }
        if !lower.starts_with("connection:") {
            head.push_str(&line);
        }
    }
    let mut body = Vec::new();
    reader.take(length).read_to_end(&mut body)?;
    let mut server = TcpStream::connect(to)?;
    write!(server, "{head}Connection: close\r\n\r\n")?;
    server.write_all(&body)?;
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    if asked.get("method").is_some() && asked.get("id").is_none() {
        let mut answer = Vec::new();
        server.take(BODY).read_to_end(&mut answer)?;
        let accepted = answer.starts_with(b"HTTP/1.1 2");
        return from.write_all(if accepted { b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" } else { &answer });
    }
    std::io::copy(&mut server, &mut from).map(|_| ())
}

/// What the builder is told about the open editor.
pub(super) fn note(editor: &OpenEditor) -> String {
    format!(
        "The person has this project open in the Unity editor, and you can use that editor through the {name} tools. Never close it, end its process or start a second Unity on this project: they may have unsaved work. \
         After you change files, call request_recompile, then wait_for_compilation with force_refresh false, and fix every error. \
         Then play what you built: enter_play_mode, get_editor_state until it is playing, capture_game_view to see it, simulate_mouse_click to use it, get_console_logs for errors, and exit_play_mode when you're done (scripts can't compile while it plays). \
         Do this for every acceptance case you can reach before you call it unverified, and say in your summary what you saw. \
         When the original is an Android game that is open in an emulator, look at how it really behaves too: adb_open_apps_find finds it, adb_screenshot_take shows it, and adb_screen_use taps in it once the person allows that. \
         When your own shell refuses a command, run it with Product Craft's build_command_run.",
        name = editor.name
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An HTTP request's first line and body.
    fn read_request(reader: &mut BufReader<TcpStream>) -> (String, Vec<u8>) {
        let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
        while reader.read_line(&mut line).unwrap_or(0) > 2 {
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if first.is_empty() {
                first = line.trim().to_string();
            }
            line.clear();
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        (first, body)
    }

    /// Only a server on this computer, named by address, is ever contacted or handed on.
    #[test]
    fn only_local_servers_named_by_address_count() {
        let d = tempfile::tempdir().unwrap();
        assert!(servers(d.path()).is_empty(), "no .mcp.json");
        let doc = json!({"mcpServers": {
            "unity": {"type": "http", "url": "http://127.0.0.1:9/p/"},
            "far": {"url": "https://example.com/mcp"},
            "spoof": {"url": "http://127.0.0.1.example.com/mcp"},
            "program": {"command": "calc.exe"},
            "product-craft": {"url": "http://127.0.0.1:9/ours"},
            "a.b=1": {"url": "http://127.0.0.1:9/name"},
        }});
        std::fs::write(d.path().join(".mcp.json"), doc.to_string()).unwrap();
        assert_eq!(servers(d.path()).into_iter().map(|s| s.name).collect::<Vec<_>>(), ["unity"]);
        // It doesn't answer, so the person is told what to do and no builder turn is spent on it.
        let err = compile(d.path(), &CheckStop::default()).unwrap_err();
        assert!(super::super::check::is_unavailable_tool_error(&err) && err.remediation.is_some(), "{err:?}");
    }

    #[test]
    fn a_builder_gets_the_editor_but_never_its_run_any_code_tools() {
        let e = OpenEditor { name: "kitwright".into(), url: "http://127.0.0.1:9/p/".into() };
        for agent in ["codex", "claude-code"] {
            let (free, asked) = (agent_args(agent, &e, true).join(" "), agent_args(agent, &e, false).join(" "));
            assert!(free.contains(&e.url) && asked.contains(&e.url), "{agent}");
            assert!(RUNS_ANY_CODE.iter().all(|t| free.contains(t)), "{agent}: {free}");
            assert!(free.len() > asked.len(), "{agent}: only a free one is approved: {asked}");
        }
        let d = tempfile::tempdir().unwrap();
        let mut m =
            product_craft_engine::workspace::Workspace::create(d.path(), "x", "A game", product_craft_engine::workspace::TargetRef::None).unwrap().manifest;
        assert!(may_use_freely(&m, true) && !may_use_freely(&m, false));
        m.approvals.insert(ActionKind::OtherTools, Approval::Refuse);
        assert!(!may_use_freely(&m, true), "the person's own refusal holds");
    }

    /// Whatever the editor offers, a tester is allowed only what plays and looks.
    #[test]
    fn a_tester_plays_and_looks_and_every_other_tool_is_refused() {
        let e = OpenEditor { name: "kitwright".into(), url: "http://127.0.0.1:9/p/".into() };
        let has: Vec<String> = ["enter_play_mode", "capture_game_view", "set_transform", "read_file", "execute_menu_item", "set_tool_profile", "execute_code"]
            .map(String::from)
            .to_vec();
        let args = tester_args(&e, &has);
        let refused_from = args.iter().position(|a| a == "--disallowedTools").unwrap();
        let (allowed, refused) = args.split_at(refused_from);
        for tool in &has {
            let full = format!("mcp__kitwright__{tool}");
            let (plays, is_allowed, is_refused) = (TESTER_TOOLS.contains(&tool.as_str()), allowed.contains(&full), refused.contains(&full));
            assert!(is_allowed == plays && is_refused != plays, "{tool}: allowed {is_allowed}, refused {is_refused}");
        }
        assert!(RUNS_ANY_CODE.iter().all(|t| refused.contains(&format!("mcp__kitwright__{t}"))), "refused even when the editor doesn't list them");
    }

    /// Codex drops a server that answers a notification with a body; everything else is passed on.
    #[test]
    fn the_relay_accepts_notifications_and_passes_the_rest_on() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/p/key/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (first, _) = read_request(&mut reader);
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{first}", first.len());
            }
        });
        let relay = Relay::start(&OpenEditor { name: "unity".into(), url: url.clone() }).unwrap();
        let ask = |body: &str| {
            let (host, path) = relay.editor.url.strip_prefix("http://").unwrap().split_once('/').unwrap();
            let mut s = TcpStream::connect(host).unwrap();
            write!(s, "POST /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut answer = String::new();
            s.read_to_string(&mut answer).unwrap();
            answer
        };
        let told = ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
        assert!(told.starts_with("HTTP/1.1 202") && told.ends_with("\r\n\r\n"), "{told}");
        let asked = ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        assert!(asked.starts_with("HTTP/1.1 200") && asked.ends_with("POST /p/key/ HTTP/1.1"), "{asked}");
    }

    /// The editor's own compile errors reach the builder, even when its reload cuts the first call
    /// off; and a server with another project open isn't this project's.
    #[test]
    fn the_open_editors_errors_are_the_builds() {
        let d = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let doc = json!({"mcpServers": {"unity": {"url": format!("http://{}/mcp", listener.local_addr().unwrap())}}});
        std::fs::write(d.path().join(".mcp.json"), doc.to_string()).unwrap();
        let open = d.path().to_path_buf();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut reader = BufReader::new(stream.unwrap());
                let (_, body) = read_request(&mut reader);
                let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
                let answer = match asked.pointer("/params/name").and_then(Value::as_str) {
                    Some("get_editor_state") => json!({"success": true, "data": {"projectPath": open}}),
                    Some("request_recompile") => continue,
                    Some(_) => json!({"success": false, "code": "COMPILATION_FAILED", "data": {"issues": "Assets/A.cs(3,1): error CS1002: ; expected"}}),
                    None => json!({}),
                };
                let result = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {"name": "x", "version": "1"},
                    "content": [{"type": "text", "text": answer.to_string()}]});
                let body = json!({"jsonrpc": "2.0", "id": asked["id"], "result": result}).to_string();
                let _ = write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let (ok, note) = compile(d.path(), &CheckStop::default()).unwrap();
        assert!(!ok && note.ends_with("error CS1002: ; expected"), "{note}");
        let other = tempfile::tempdir().unwrap();
        std::fs::copy(d.path().join(".mcp.json"), other.path().join(".mcp.json")).unwrap();
        assert!(find(other.path()).is_none(), "that editor has another project open");
    }

    /// The whole check against a real editor.
    #[test]
    #[ignore = "requires a Unity project open in its editor with KitWright's server; set OPEN_UNITY_PROJECT to its folder"]
    fn compiles_in_the_open_editor() {
        let app = std::env::var("OPEN_UNITY_PROJECT").unwrap();
        let unity = std::env::var("UNITY_EDITOR").unwrap();
        let (ok, note) =
            super::super::check::own_build_check(Path::new(&app), "the project folder", "Unity", None, Some(Path::new(&unity)), &CheckStop::default(), &[])
                .unwrap()
                .unwrap();
        assert!(ok && note.contains("open Unity editor"), "{note}");
    }
}
