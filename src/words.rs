//! Turns an agent's tool call into a few plain words, and keeps anything private out of them.
//! Nothing here ever returns file contents, command text, command output or a full message.

use serde_json::Value;

const HIDDEN: &str = "•••";

/// One thing an agent is doing: the kind of work, words for it, and at most a file and its folder.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Step {
    pub k: &'static str,
    pub w: String,
    pub file: String,
    pub dir: String,
}

fn say(k: &'static str, w: impl Into<String>) -> Step {
    Step { k, w: w.into(), ..Step::default() }
}
fn on(k: &'static str, w: &str, path: &str) -> Step {
    Step { k, w: w.into(), file: file_name(path), dir: folder(path) }
}

// ---- masking ---------------------------------------------------------------------------------

fn mixed(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Known key shapes, such as `sk-…`, `ghp_…` and `eyJ…`.
fn looks_like_key(s: &str) -> bool {
    const STARTS: [&str; 24] = [
        "sk", "pk", "rk", "whsec", "ghp", "gho", "ghu", "ghs", "ghr", "github_pat", "glpat", "xoxa", "xoxb", "xoxp", "xoxs", "npm", "hf", "shpat",
        "dop_v1", "SG", "AIza", "ya29", "AKIA", "ASIA",
    ];
    if s.starts_with("eyJ") && s.len() >= 11 {
        return true;
    }
    STARTS.iter().any(|p| {
        s.strip_prefix(p).is_some_and(|rest| {
            // "npmpackagename" is a word; "npm_a8Fk2…" is a key.
            let joined = rest.starts_with(['-', '_', '.']);
            let long = rest.trim_start_matches(['-', '_', '.']).len() >= 10;
            long && (joined || mixed(rest))
        })
    })
}

const SECRET_WORDS: [&str; 20] = [
    "password", "passphrase", "passcode", "passwd", "pass", "pwd", "secret", "token", "api-key", "api_key", "apikey", "access-key", "access_key",
    "private-key", "private_key", "credential", "cookie", "pin", "otp", "session_id",
];

/// Where a secret's value starts in "password=abc", or None. `Some(len)` means it follows later.
fn after_secret_word(word: &str) -> Option<usize> {
    let lower = word.to_ascii_lowercase();
    for name in SECRET_WORDS {
        for (at, _) in lower.match_indices(name) {
            if lower[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
                continue;
            }
            let rest = &lower[at + name.len()..];
            let trimmed = rest.strip_prefix('s').unwrap_or(rest).trim_start_matches(['"', '\'']);
            if trimmed.is_empty() {
                return Some(word.len());
            }
            if trimmed.starts_with(['=', ':']) {
                return Some(lower.len() - trimmed.len() + 1);
            }
        }
    }
    None
}

fn mask_words(s: &str) -> String {
    #[derive(PartialEq)]
    enum Next {
        Plain,
        Hide,        // the value of a secret comes next
        AfterSecret, // a secret's name was just said: "password", then "=", ":" or "is"
        IfDigit,     // "password is …"
        Header,      // "Bearer …"
    }
    let mut next = Next::Plain;
    let mut out: Vec<String> = Vec::new();
    for word in s.split(' ') {
        if word.contains("-----BEGIN") {
            out.push(HIDDEN.into());
            break;
        }
        let lower = word.to_ascii_lowercase();
        let hide = match next {
            Next::Hide => true,
            Next::IfDigit => word.bytes().any(|b| b.is_ascii_digit()),
            Next::Header => word.len() >= 16 || (word.len() >= 6 && mixed(word)),
            _ => false,
        };
        if next == Next::AfterSecret {
            if matches!(word, "=" | ":" | "=>") {
                next = Next::Hide;
                out.push(word.into());
                continue;
            }
            if lower == "is" {
                next = Next::IfDigit;
                out.push(word.into());
                continue;
            }
            if let Some(value) = word.strip_prefix(['=', ':']) {
                out.push(format!("{}{HIDDEN}", &word[..word.len() - value.len()]));
                next = Next::Plain;
                continue;
            }
        }
        next = Next::Plain;
        if hide {
            out.push(HIDDEN.into());
            continue;
        }
        if matches!(lower.trim_end_matches(':'), "bearer" | "basic" | "authorization") {
            next = Next::Header;
            out.push(word.into());
            continue;
        }
        // An address with a name in it, or an email address.
        if word.find('@').is_some_and(|at| at > 0 && (word.contains("://") || word[at..].contains('.'))) {
            out.push(HIDDEN.into());
            continue;
        }
        // "api key", in two words
        if lower.starts_with("key") && out.last().is_some_and(|w| matches!(w.to_ascii_lowercase().as_str(), "api" | "access" | "private")) {
            next = if word.ends_with([':', '=']) { Next::Hide } else { Next::AfterSecret };
            out.push(word.split_inclusive([':', '=']).next().unwrap_or(word).to_string() + if word.trim_end_matches([':', '=']).contains([':', '=']) { HIDDEN } else { "" });
            continue;
        }
        if let Some(at) = after_secret_word(word) {
            let ended = word[at..].trim_matches(['"', '\'']).is_empty();
            let named = !word.ends_with(['=', ':']) && at == word.len();
            next = if named { Next::AfterSecret } else if ended { Next::Hide } else { Next::Plain };
            out.push(if ended { word.into() } else { format!("{}{HIDDEN}", &word[..at]) });
            continue;
        }
        out.push(word.into());
    }
    out.join(" ")
}

/// Replaces every run of `part` characters for which `is_secret` holds.
fn mask_runs(s: &str, part: impl Fn(char) -> bool, is_secret: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start = 0;
    let flush = |out: &mut String, run: &str| out.push_str(if is_secret(run) { HIDDEN } else { run });
    for (i, c) in s.char_indices() {
        if !part(c) {
            flush(&mut out, &s[start..i]);
            out.push(c);
            start = i + c.len_utf8();
        }
    }
    flush(&mut out, &s[start..]);
    out
}

/// "fix-login-page-2" is a name, not a key: short parts, starting with a word.
fn is_name(s: &str) -> bool {
    let mut parts = s.split(['-', '_', '/']);
    let first = parts.next().unwrap_or("");
    let rest: Vec<&str> = parts.collect();
    !first.is_empty()
        && first.bytes().all(|b| b.is_ascii_alphabetic())
        && !rest.is_empty()
        && rest.iter().all(|p| (1..=14).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub fn mask(s: &str) -> String {
    let s = mask_words(s);
    let s = mask_runs(&s, |c| c.is_ascii_alphanumeric() || "_-.".contains(c), looks_like_key);
    // Card, phone and account numbers, also when written in groups.
    let s = mask_runs(&s, |c| c.is_ascii_digit() || c == '-', |run| run.bytes().filter(u8::is_ascii_digit).count() >= 12);
    let s = mask_number_groups(&s);
    // Any long run that mixes letters and digits looks like a key, an id or a hash.
    mask_runs(
        &s,
        |c| c.is_ascii_alphanumeric() || "_+/=-".contains(c),
        |run| run.len() >= 16 && (run.split(['-', '_', '/']).any(|p| p.len() >= 16 && mixed(p)) || (run.len() >= 24 && mixed(run) && !is_name(run))),
    )
}

/// "4111 1111 1111 1111"
fn mask_number_groups(s: &str) -> String {
    let words: Vec<&str> = s.split(' ').collect();
    let number = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let (mut out, mut i) = (Vec::new(), 0);
    while i < words.len() {
        let end = i + words[i..].iter().take_while(|w| number(w)).count();
        if words[i..end].iter().map(|w| w.len()).sum::<usize>() >= 12 {
            out.push(HIDDEN);
            i = end;
        } else {
            out.push(words[i]);
            i += 1;
        }
    }
    out.join(" ")
}

/// One clean line of at most `max` characters. Masks first, then shortens: a secret cut in half
/// would no longer look like one.
pub fn short(s: &str, max: usize) -> String {
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let clean: String = s.chars().take(2000).map(|c| if odd(c) { ' ' } else { c }).collect();
    let clean = mask(&clean.split_whitespace().collect::<Vec<_>>().join(" "));
    if clean.chars().count() <= max {
        return clean;
    }
    let cut: String = clean.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

pub fn file_name(path: &str) -> String {
    short(path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(""), 48)
}

/// The two folders around a file, enough to recognise it.
pub fn folder(path: &str) -> String {
    let parts: Vec<&str> =
        path.trim_end_matches(['/', '\\']).split(['/', '\\']).filter(|p| !p.trim_matches('.').is_empty() && !p.contains(['$', '*'])).collect();
    if parts.len() > 2 { short(&parts[parts.len() - 3..parts.len() - 1].join("/"), 48) } else { String::new() }
}

// ---- commands --------------------------------------------------------------------------------

const FILE_TYPES: &str = " js jsx ts tsx mjs cjs vue svelte php py rb go rs java cs cpp c h dart swift kt sql sh ps1 bat css scss sass less htm html json yml yaml toml md txt csv xml svg png jpg jpeg webp avif glb gltf obj pdf doc docx xls xlsx log jsonl ";

fn file_in(command: &str) -> &str {
    command
        .split(|c: char| c.is_whitespace() || "\"'=()|&<>;,`".contains(c))
        .map(|w| w.trim_end_matches(':'))
        .find(|w| {
            let Some((stem, ext)) = w.rsplit_once('.') else { return false };
            !w.contains("://")
                && w.chars().all(|c| c.is_ascii_alphanumeric() || "_@.-/\\:".contains(c))
                && stem.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && !ext.is_empty()
                && FILE_TYPES.contains(&format!(" {} ", ext.to_ascii_lowercase()))
        })
        .unwrap_or("")
}

/// The first real program, past "cd x &&", variable settings and wrappers.
fn program(command: &str) -> String {
    let mut rest = command.trim_start();
    loop {
        let word = rest.split(char::is_whitespace).next().unwrap_or("");
        if matches!(word, "cd" | "pushd" | "export" | "set") {
            let Some(end) = rest.find(['\n', ';', '&', '|']) else { return word.into() };
            rest = rest[end..].trim_start_matches(|c: char| c.is_whitespace() || "&;".contains(c));
            continue;
        }
        if let Some((name, value)) = word.split_once('=') {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                let start = name.len() + 1;
                let end = match value.chars().next() {
                    Some(q @ ('"' | '\'')) => rest[start + 1..].find(q).map_or(rest.len(), |i| start + i + 2),
                    _ => word.len(),
                };
                rest = rest[end..].trim_start_matches(|c: char| c.is_whitespace() || "&;".contains(c));
                continue;
            }
        }
        if matches!(word, "sudo" | "npx" | "time" | "env") {
            rest = rest[word.len()..].trim_start();
            continue;
        }
        if word == "timeout" {
            rest = rest[word.len()..].trim_start();
            rest = rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..].trim_start();
            continue;
        }
        break;
    }
    let rest = rest.trim_start_matches(['"', '\'']);
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "_.-/\\:".contains(c))).unwrap_or(rest.len());
    let name = rest[..end].rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn command(input: &str) -> Step {
    let c: String = input.chars().take(4000).collect();
    let lower = c.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).filter(|w| !w.is_empty()).collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(w));
    // "npm run build", "cargo test"
    let runs = |programs: &[&str], actions: &[&str]| {
        words.iter().enumerate().any(|(i, w)| {
            programs.contains(w) && {
                let next = words.get(i + 1).copied().unwrap_or("");
                actions.contains(&next) || (next == "run" && words.get(i + 2).is_some_and(|a| actions.contains(a)))
            }
        })
    };
    let file = file_in(&c);
    let prog = program(&c);
    if any(&["pytest", "phpunit", "pest", "jest", "vitest", "mocha", "rspec", "playwright", "cypress", "ctest"])
        || runs(&["npm", "pnpm", "yarn", "bun", "go", "cargo", "dotnet", "flutter", "artisan", "composer"], &["test"])
        || lower.contains("node --test")
    {
        return on("test", "Running tests", file);
    }
    if any(&["puppeteer", "chrome", "chromium", "lighthouse"]) {
        return on("test", "Checking in a test browser", file);
    }
    if c.contains("<<") && (c.contains("cat >") || c.contains("cat>")) {
        return on("edit", "Writing a file", file);
    }
    match prog.as_str() {
        "sleep" | "until" | "while" | "wait" | "start-sleep" => return say("wait", "Waiting for something to finish"),
        "sed" if c.contains(" -i") => return on("edit", "Editing", file),
        "cat" | "head" | "tail" | "less" | "sed" | "awk" | "jq" | "get-content" => return on("read", "Reading", file),
        "ls" | "find" | "grep" | "rg" | "fd" | "tree" | "du" | "df" | "wc" | "stat" | "dir" | "get-childitem" | "select-string" | "diff" => {
            return on("read", "Searching files", file)
        }
        "git" => return say("run", "Working with git"),
        "gh" => return say("run", "Working with GitHub"),
        _ => {}
    }
    if any(&["vite", "webpack", "tsc", "esbuild", "rollup", "msbuild", "gradle"]) || prog == "make" || runs(&["npm", "pnpm", "yarn", "bun", "cargo", "dotnet"], &["build"]) {
        return on("run", "Building the project", file);
    }
    if runs(&["npm", "pnpm", "yarn", "bun", "pip", "pip3", "composer", "cargo"], &["install", "ci", "add", "i"]) {
        return say("run", "Installing packages");
    }
    match prog.as_str() {
        "curl" | "wget" | "invoke-webrequest" => say("web", "Fetching from the network"),
        "python" | "python3" | "py" => on("run", "Running Python", file),
        "node" | "deno" | "bun" => on("run", "Running Node", file),
        "php" => on("run", "Running PHP", file),
        "ssh" | "scp" | "rsync" => say("run", "Working on a server"),
        "psql" | "mysql" | "sqlite3" => say("run", "Asking the database"),
        "docker" | "docker-compose" | "kubectl" => say("run", "Working with containers"),
        _ => on("run", "Running a command", file),
    }
}

// ---- tools -----------------------------------------------------------------------------------

pub fn step(name: &str, input: &Value) -> Step {
    let get = |key: &str| input[key].as_str().unwrap_or("");
    let path = if get("file_path").is_empty() { get("notebook_path") } else { get("file_path") };
    match name {
        "Read" | "NotebookRead" => {
            let picture = [".png", ".jpg", ".jpeg", ".webp", ".avif", ".gif", ".svg"].iter().any(|e| path.to_ascii_lowercase().ends_with(e));
            on("read", if picture { "Looking at a picture" } else { "Reading" }, path)
        }
        "Edit" | "MultiEdit" | "NotebookEdit" => on("edit", "Editing", path),
        "Write" => on("edit", "Writing", path),
        "Grep" | "Glob" | "LS" => on("read", "Searching files", get("path")),
        "ToolSearch" | "ListSkills" | "SearchSkills" => say("think", "Picking the right tool"),
        "Skill" => say("read", "Reading a how-to guide"),
        "Bash" | "PowerShell" => command(get("command")),
        "Monitor" => say("wait", "Setting up a watch"),
        "TaskOutput" | "BashOutput" | "AgentOutputTool" => say("wait", "Waiting for a job"),
        "WebSearch" => say("web", "Searching the web"),
        "WebFetch" => say("web", "Reading a web page"),
        "Agent" | "Task" => say("wait", "Waiting for a helper"),
        "Workflow" => say("wait", "Running a workflow of helpers"),
        "SendMessage" => say("hand", "Writing a message"),
        "SubagentHandback" => say("hand", "Handing in the report"),
        "TaskStop" | "KillShell" => say("hand", "Stopping a job"),
        "AskUserQuestion" => say("you", "Has a question for you"),
        "ExitPlanMode" => say("you", "Has a plan for you to approve"),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet" | "EnterPlanMode" => say("think", "Planning the steps"),
        _ => name.strip_prefix("mcp__").and_then(|n| n.split_once("__")).map_or_else(|| say("run", "Using a tool"), |(server, tool)| service(server, tool)),
    }
}

/// The same for ChatGPT, which writes small scripts that call its tools.
pub fn chatgpt(namespace: &str, name: &str, script: &str) -> Step {
    match name {
        "exec" => return in_script(script),
        "apply_patch" => return patch(script),
        "spawn_agent" => return say("hand", "Starting a helper"),
        "send_message" | "followup_task" => return say("hand", "Writing to another agent"),
        "wait_agent" => return say("wait", "Waiting for another agent"),
        "list_agents" => return say("think", "Checking on the other agents"),
        "wait" | "sleep" => return say("wait", "Waiting for something to finish"),
        "update_plan" => return say("think", "Planning the steps"),
        _ if name.starts_with("request_user_input") => return say("you", "Has a question for you"),
        _ => {}
    }
    match namespace.strip_prefix("mcp__") {
        Some(server) if server.contains("cua") => say("test", "Using an app on the screen"),
        Some(server) => service(server.trim_end_matches('_'), name),
        None => say("run", "Using a tool"),
    }
}

fn in_script(script: &str) -> Step {
    let Some((_, rest)) = script.split_once("tools.") else { return say("run", "Running a script") };
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
    let (tool, rest) = rest.split_at(end);
    match tool {
        "exec_command" => command(&text_after(rest, "cmd")),
        "apply_patch" => patch(script),
        "write_stdin" => say("wait", "Waiting for a command"),
        "web__run" => say("web", "Searching the web"),
        "view_image" => on("read", "Looking at a picture", &text_after(rest, "path")),
        t if t.starts_with("image_gen") => say("edit", "Making a picture"),
        t => t.strip_prefix("mcp__").and_then(|n| n.split_once("__")).map_or_else(|| say("run", "Using a tool"), |(server, tool)| service(server, tool)),
    }
}

/// The text given as `key: "…"` in a script.
fn text_after(script: &str, key: &str) -> String {
    let Some(rest) = script.split_once(key).map(|(_, r)| r.trim_start_matches(['"', '\'', ' ']).trim_start_matches(':').trim_start()) else { return String::new() };
    let mut letters = rest.chars();
    let Some(quote) = letters.next().filter(|c| "\"'`".contains(*c)) else { return String::new() };
    let mut out = String::new();
    while let Some(c) = letters.next().filter(|c| *c != quote) {
        match c {
            '\\' => match letters.next() {
                Some('n') => out.push('\n'),
                Some(next) => out.push(next),
                None => break,
            },
            _ => out.push(c),
        }
        if out.len() > 4000 {
            break;
        }
    }
    out
}

fn patch(text: &str) -> Step {
    for (mark, words) in [("*** Update File: ", "Editing"), ("*** Add File: ", "Writing"), ("*** Delete File: ", "Removing")] {
        if let Some((_, rest)) = text.split_once(mark) {
            let path = rest.split(['\n', '\r', '`', '"']).next().unwrap_or("");
            return on("edit", words, path.split("\\n").next().unwrap_or(path).trim());
        }
    }
    say("edit", "Editing")
}

fn service(server: &str, tool: &str) -> Step {
    let lower = server.to_ascii_lowercase();
    if lower.contains("computer-use") {
        return say("test", "Using an app on the screen");
    }
    if ["browser", "chrome", "playwright", "puppeteer"].iter().any(|b| lower.contains(b)) {
        return say("test", "Checking in a browser");
    }
    if lower.starts_with("ccd_turn") {
        return say("think", "Planning the steps");
    }
    if lower.starts_with("ccd_session") && tool.ends_with("send_message") {
        return say("hand", "Writing to another chat");
    }
    let id = server.len() >= 30 && server.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
    let plain = server.strip_prefix("claude_ai_").unwrap_or(server).replace(['_', '-'], " ");
    let who = if id { "a connected service".to_string() } else { short(&plain, 28) };
    let looks = ["get", "list", "read", "search", "find", "query", "fetch", "locate", "scan", "audit"];
    if tool.to_ascii_lowercase().split('_').any(|part| looks.iter().any(|l| part.starts_with(l))) {
        say("web", format!("Looking something up in {who}"))
    } else {
        say("run", format!("Working in {who}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hides_secrets() {
        for (text, secret) in [
            ("use sk-ant-api03-abcDEF123456 now", "abcDEF"),
            ("ghp_abcdefghij0123456789", "abcdefghij"),
            ("password=hunter2", "hunter2"),
            ("the password is hunter2 ok", "hunter2"),
            ("DB_PASSWORD: hunter2", "hunter2"),
            ("api key = zebra", "zebra"),
            ("API key: zebra", "zebra"),
            ("api key=zebra", "zebra"),
            ("\"token\":\"zebra\"", "zebra"),
            ("Authorization: Bearer abc123def", "abc123def"),
            ("postgres://bob:zebra@host/db", "zebra"),
            ("mail bob@example.com", "bob@"),
            ("card 4111 1111 1111 1111", "1111"),
            ("card 4111-1111-1111-1111", "1111"),
            ("key 9f86d081884c7d659a2feaa0c55ad015", "9f86d081"),
            ("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIx", "hbGci"),
            ("-----BEGIN PRIVATE KEY----- zebra", "zebra"),
        ] {
            let masked = mask(text);
            assert!(!masked.contains(secret) && masked.contains(HIDDEN), "{text} -> {masked}");
        }
    }

    #[test]
    fn keeps_plain_words() {
        for text in ["Fix the login page", "Passing tests for spinning rings", "client-portal-redesign-2026-pages", "Basic layout", "npm packaging", "Token refresh", "Add €5 – café"] {
            assert_eq!(mask(text), text);
        }
        assert_eq!(short("  a\n\n b\u{200b}c ", 90), "a b c");
        assert_eq!(short("éééééééééé", 5), "éééé…");
    }

    #[test]
    fn describes_commands() {
        let bash = |c: &str| step("Bash", &json!({ "command": c }));
        assert_eq!(bash("cd /x && npm run test -- a.test.ts").w, "Running tests");
        assert_eq!(bash("FOO='a b' BAR=1 python3 tools/make.py").w, "Running Python");
        assert_eq!(bash("cat \"C:/dev/app/src/page.html\" | head"), Step { k: "read", w: "Reading".into(), file: "page.html".into(), dir: "app/src".into() });
        assert_eq!(bash("cat > a.txt <<'E'\nsecret\nE").w, "Writing a file");
        assert_eq!(bash("timeout 60 git status").w, "Working with git");
        assert_eq!(bash("cargo build --release").w, "Building the project");
        assert_eq!(bash("curl https://x.com/app.js"), say("web", "Fetching from the network"));
        assert_eq!(bash("cd /x").w, "Running a command");
        assert_eq!(bash("").w, "Running a command");
        assert_eq!(bash("A=\"unclosed").w, "Running a command");
    }

    #[test]
    fn describes_tools() {
        assert_eq!(step("Edit", &json!({ "file_path": r"C:\dev\app\src\main.rs" })), Step { k: "edit", w: "Editing".into(), file: "main.rs".into(), dir: "app/src".into() });
        assert_eq!(step("mcp__claude_ai_Slack__slack_search_public", &Value::Null).w, "Looking something up in Slack");
        assert_eq!(step("mcp__e86b5c06-9a53-440e-87d7-6bc2b8adf649__update_post", &Value::Null).w, "Working in a connected service");
        assert_eq!(step("mcp__Claude_Browser__navigate", &Value::Null).k, "test");
        assert_eq!(step("AskUserQuestion", &Value::Null).k, "you");
        assert_eq!(step("Anything", &Value::Null).w, "Using a tool");
    }
}
