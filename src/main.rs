#![cfg_attr(windows, windows_subsystem = "windows")]
//! Squadron: a local window onto projects, Docker, agents and PC load.
//! Settings live in one folder, which setup.rs chooses:
//!   groups.json     which folders belong to which group, written by the first-run screen
//!   choices.json    choices made in the window
//!   settings.json   the theme and limits from the Settings screen
//! A folder kept by hand can also hold these two, and then dev.ps1 does the Docker work:
//!   projects.json   Docker projects and limits
//!   dev.ps1         starts, stops and creates projects

mod chatgpt;
mod connect;
mod desktop;
mod docker;
mod hook;
#[cfg(all(any(windows, target_os = "linux"), feature = "share"))]
mod install;
mod limits;
mod partner;
mod plan;
mod projects;
mod room;
mod sensors;
mod sessions;
mod settings;
mod setup;
mod startup;
mod system;
mod tokens;
mod widgets;
#[cfg(windows)]
mod window;
mod words;

use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, Method, Request, Response, Server};

const PORT: u16 = 8199;
const PAGE: &str = include_str!("page.html");
/// The window checks in at least every 30 seconds, so this means it was closed.
const CLOSED_AFTER: Duration = Duration::from_secs(180);
const KEY_LASTS: Duration = Duration::from_secs(600);
/// For anyone who comes without a key. A window that is reloaded still knows the token, and gets a new key with it.
const CLOSED: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><title>Squadron Observe</title>
<style>body{margin:0;min-height:100vh;display:grid;place-content:center;text-align:center;background:#08090b;color:#aab1bb;font:16px/1.6 system-ui,sans-serif}h1{margin:0;color:#fff;font-size:24px}p{margin:8px 24px}</style>
<main hidden><h1>Open Squadron Observe again</h1><p>This window belongs to an earlier start. Open it the way you usually do.</p></main>
<script>(async () => {
  const token = sessionStorage.getItem("squadron"), answer = token && await fetch("/api/key", { headers: { "X-Squadron": token } }).catch(() => null);
  if (answer && answer.ok) return location.replace("/?key=" + (await answer.json()).key);
  sessionStorage.removeItem("squadron"); document.querySelector("main").hidden = false;
})();</script></html>"#;

pub struct App {
    pub workspace: PathBuf,
    token: String,
    /// Unused keys for the window, and when they were made.
    keys: Mutex<Vec<(String, Instant)>>,
    pub last_seen: Mutex<Instant>,
    pub docker: Mutex<docker::Snapshot>,
    pub docker_changed: AtomicBool,
    pub projects: Mutex<Option<(Instant, projects::List)>>,
    system: Mutex<system::Monitor>,
    team: Mutex<sessions::Team>,
    chats: Mutex<chatgpt::Chats>,
    pub sensors: Mutex<Value>,
    pub settings: Mutex<Value>,
    /// What other tools said they are doing.
    reports: Mutex<hook::Reports>,
    limits: Mutex<limits::Limits>,
    tokens: &'static Mutex<tokens::Tokens>,
    /// CPU over the last minute, and the last look at the PC, for tools that ask.
    load: Mutex<VecDeque<(Instant, f64)>>,
    glance: Mutex<Value>,
    room: Mutex<room::Room>,
}

static USED: AtomicU16 = AtomicU16::new(PORT);

fn port() -> u16 {
    USED.load(Ordering::Relaxed)
}

/// While Squadron runs, this file in the settings folder holds its port and token. Whoever can read it may open the window.
pub const RUNNING: &str = "running.txt";

/// Another program may already use the port, so the next few are tried too.
/// SQUADRON_PORT lets a test copy run next to the real one.
/// Err: this person's Squadron is running already, and gave a key to open its window. Or no port is free.
fn listen(workspace: &Path) -> Result<Server, Option<String>> {
    let first = std::env::var("SQUADRON_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(PORT);
    for number in first..first.saturating_add(10) {
        USED.store(number, Ordering::Relaxed);
        match Server::http(("127.0.0.1", number)) {
            Ok(server) => return Ok(server),
            Err(_) => {
                if let Some(key) = key_from(number, workspace) {
                    return Err(Some(key));
                }
            }
        }
    }
    Err(None)
}

/// Asks the Squadron on this port for a key to its window. Someone else's gives none, as its file cannot be read.
fn key_from(number: u16, workspace: &Path) -> Option<String> {
    use std::io::Write;
    let ask = |path: &str, token: &str| -> std::io::Result<String> {
        let wait = Duration::from_secs(2);
        let mut line = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], number).into(), wait)?;
        line.set_read_timeout(Some(wait))?;
        write!(line, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{number}\r\nX-Squadron: {token}\r\n\r\n")?;
        let mut start = vec![];
        let _ = line.take(600).read_to_end(&mut start);
        Ok(String::from_utf8_lossy(&start).into_owned())
    };
    // It answers once it has started, so its file is there by then.
    ask("/hook", "").ok().filter(|answer| answer.contains("Report to Squadron"))?;
    let file = std::fs::read_to_string(workspace.join(RUNNING)).ok()?;
    // The token goes to no other port than the one it is for.
    let (_, token) = file.trim().split_once(' ').filter(|(port, _)| *port == number.to_string())?;
    let answer = ask("/api/key", token).ok()?;
    let answer: Value = serde_json::from_str(answer.split_once("\r\n\r\n")?.1).ok()?;
    answer["key"].as_str().map(String::from)
}

/// Only the person who started Squadron may read this file.
fn leave_token(workspace: &Path, token: &str) {
    use std::io::Write;
    let file = workspace.join(RUNNING);
    let _ = std::fs::create_dir_all(workspace);
    let _ = std::fs::remove_file(&file);
    let Ok(mut out) = desktop::private_file(&file) else { return };
    let _ = write!(out, "{} {token}", port());
}

/// Linux lets everyone see how a program was started, and so the key in the browser's address. There the caller must
/// also be the same person, which only Linux tells.
#[cfg(target_os = "linux")]
fn is_stranger(request: &Request) -> bool {
    let Some(std::net::SocketAddr::V4(from)) = request.remote_addr().copied() else { return true };
    let Ok(me) = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)) else { return true };
    let to = std::net::SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port());
    let owner = ["/proc/net/tcp", "/proc/net/tcp6"].iter().find_map(|list| caller(&std::fs::read_to_string(list).ok()?, from, to));
    // The administrator can read everything anyway.
    owner != Some(me) && owner != Some(0)
}
#[cfg(not(target_os = "linux"))]
fn is_stranger(_: &Request) -> bool {
    false
}

/// Who holds the calling end of an open connection, from Linux's own list. Closed ones have lost their owner.
#[cfg(any(target_os = "linux", test))]
fn caller(list: &str, from: std::net::SocketAddrV4, to: std::net::SocketAddrV4) -> Option<u32> {
    let is = |end: &str, at: std::net::SocketAddrV4| {
        let plain = format!("{:08X}:{:04X}", u32::from_ne_bytes(at.ip().octets()), at.port());
        // Some programs use the newer kind of address, which has the old one at its end.
        end == plain || end.strip_prefix("0000000000000000FFFF0000") == Some(plain.as_str())
    };
    list.lines().map(|line| line.split_whitespace().collect::<Vec<_>>()).find(|w| w.len() > 7 && w[3] == "01" && is(w[1], from) && is(w[2], to))?[7].parse().ok()
}

/// A command that never flashes a console window.
pub fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Set when the other app started this one: the window then opens without coming to the front.
const CALM: &str = "SQUADRON_CALM";

fn main() {
    desktop::tidy_path();
    #[cfg(windows)]
    if let Ok(url) = std::env::var(window::ASKED) {
        return window::run(&url);
    }
    #[cfg(all(any(windows, target_os = "linux"), feature = "share"))]
    if install::run() {
        return;
    }
    #[cfg(unix)]
    if step_aside() {
        return;
    }
    let along = std::env::args().any(|a| a == "--along");
    let workspace = setup::folder();
    let server = match listen(&workspace) {
        Ok(server) => server,
        // Already running: just show the window again. Squadron Build only wants it to run.
        Err(Some(_)) if along => return,
        Err(Some(key)) => return open_window(&key),
        Err(None) => return eprintln!("Squadron Observe found no free port. Set SQUADRON_PORT to one that is free."),
    };
    let app = Arc::new(App {
        settings: Mutex::new(settings::read(&workspace)),
        reports: Mutex::default(),
        limits: Mutex::new(limits::Limits::new()),
        tokens: Box::leak(Box::default()),
        load: Mutex::default(),
        glance: Mutex::default(),
        room: Mutex::new(room::Room::new(&workspace)),
        workspace,
        token: new_token(),
        keys: Mutex::default(),
        last_seen: Mutex::new(Instant::now()),
        docker: Mutex::default(),
        docker_changed: AtomicBool::new(false),
        projects: Mutex::default(),
        system: Mutex::new(system::Monitor::new()),
        team: Mutex::new(sessions::Team::new()),
        chats: Mutex::new(chatgpt::Chats::new()),
        sensors: Mutex::default(),
    });
    leave_token(&app.workspace, &app.token);
    docker::watch(app.clone());
    sensors::watch(app.clone());
    tokens::watch(app.tokens, app.workspace.clone());
    #[cfg(windows)]
    std::thread::spawn(widgets::refresh);
    std::thread::spawn({
        let app = app.clone();
        move || loop {
            std::thread::sleep(Duration::from_secs(10));
            if app.last_seen.lock().unwrap().elapsed() > CLOSED_AFTER {
                std::process::exit(0);
            }
        }
    });
    partner::leave_note();
    #[cfg(windows)]
    startup::refresh();
    if along {
        // The window that the person is in stays in front.
        std::env::set_var(CALM, "1");
    } else if app.settings.lock().unwrap()["together"] == true {
        let _ = partner::open(&["--along"]);
    }
    open_window(&new_key(&app));

    for request in server.incoming_requests() {
        let app = app.clone();
        std::thread::spawn(move || handle(&app, request));
    }
}

/// Squadron runs beside whatever started it, so closing that terminal does not close Squadron.
/// A Mac also needs this: it only shows a running app again when it is clicked, and this one has no window of its own.
#[cfg(unix)]
fn step_aside() -> bool {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    if std::env::var_os("SQUADRON_BESIDE").is_some() {
        return false;
    }
    let Ok(me) = std::env::current_exe() else { return false };
    Command::new(me).env("SQUADRON_BESIDE", "1").process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).spawn().is_ok()
}

fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..2)
        .map(|_| {
            // RandomState is seeded by the operating system.
            let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
            hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
            format!("{:016x}", hasher.finish())
        })
        .collect()
}

/// A key opens the window once, and within ten minutes. Other people on this computer can see it in the list of
/// running programs, but by then it is used.
fn new_key(app: &App) -> String {
    let key = new_token();
    let mut keys = app.keys.lock().unwrap();
    keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
    keys.push((key.clone(), Instant::now()));
    key
}

fn use_key(app: &App, key: &str) -> bool {
    let mut keys = app.keys.lock().unwrap();
    keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
    let found = keys.iter().position(|(k, _)| k == key);
    found.map(|i| keys.remove(i)).is_some()
}

fn open_window(key: &str) {
    if std::env::var_os("SQUADRON_NO_WINDOW").is_some() {
        return;
    }
    let url = format!("http://127.0.0.1:{}/?key={key}", port());
    desktop::show(&url);
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

fn handle(app: &App, mut request: Request) {
    // Only this window may talk to the server: other websites cannot fake the
    // host name or read the token.
    let host_ok = header(&request, "Host") == Some(format!("127.0.0.1:{}", port()).as_str());
    let token_ok = header(&request, "X-Squadron") == Some(app.token.as_str());
    let path = request.url().split('?').next().unwrap_or("").to_string();
    let method = request.method().clone();
    let offset = request.url().split_once("?offset=").and_then(|(_, n)| n.parse::<i64>().ok()).filter(|n| n.abs() <= 14 * 60).unwrap_or(0);

    if !host_ok {
        let _ = request.respond(Response::empty(403));
        return;
    }
    if method == Method::Get && path == "/" {
        // The page holds the token, so only the window that Squadron opened gets it.
        if is_stranger(&request) || !request.url().split_once("?key=").is_some_and(|(_, key)| use_key(app, key)) {
            let html = Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap();
            let _ = request.respond(Response::from_string(CLOSED).with_status_code(403).with_header(html).with_header(Header::from_bytes("Cache-Control", "no-store").unwrap()));
            return;
        }
        let chosen = app.settings.lock().unwrap().to_string();
        // The kinds of project that a dev.ps1 made by hand knows, as <option> lines.
        let areas = std::fs::read_to_string(app.workspace.join("areas.html")).unwrap_or_default();
        let page = PAGE.replace("__SETTINGS__", &chosen).replace("__AREAS__", &areas).replace("__SYSTEM__", desktop::SYSTEM).replace("__TOKEN__", &app.token);
        let response = Response::from_string(page)
            .with_header(Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap())
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
            .with_header(Header::from_bytes("X-Frame-Options", "DENY").unwrap());
        let _ = request.respond(response);
        return;
    }
    if path == "/hook" || path == "/api/hook" {
        return report(app, request, &method, &path);
    }
    if !token_ok {
        let _ = request.respond(Response::empty(403));
        return;
    }

    *app.last_seen.lock().unwrap() = Instant::now();
    let mut body = String::new();
    let _ = request.as_reader().take(64 * 1024).read_to_string(&mut body);
    let input: Value = serde_json::from_str(&body).unwrap_or(Value::Null);

    let result = match (&method, path.as_str()) {
        (Method::Get, "/api/state") => Ok(state(app)),
        (Method::Get, "/api/team") => Ok(team(app)),
        (Method::Get, "/api/tokens") => Ok(app.tokens.lock().unwrap().show(hook::now_ms(), offset)),
        (Method::Get, "/api/key") => Ok(json!({ "key": new_key(app) })),
        (Method::Post, "/api/settings") => settings::save(app, &input),
        (Method::Post, "/api/test") => app.reports.lock().unwrap().take(&json!({ "id": "squadron-test", "name": "Test agent", "tool": "Test", "status": "working", "doing": "Saying hello", "minutes": 1 }), hook::now_ms()),
        (Method::Get, "/api/connect") => Ok(connect::read(port())),
        (Method::Post, "/api/connect") => connect::save(port()),
        (Method::Post, "/api/hangar") => match input["chat"].as_str() {
            Some(id) => partner::chat(id).ok_or("That chat is not in Squadron Build.".to_string()).and_then(|id| partner::open(&["--chat", id])),
            None => partner::open(&[]),
        }
        .map(|_| json!({})),
        (Method::Post, "/api/widgets") => widgets::set(&input),
        (Method::Post, "/api/startup") => startup::change(input["on"] == true),
        (Method::Get, "/api/setup") => setup::read(app),
        (Method::Post, "/api/setup") => setup::save(app, &input),
        (Method::Post, "/api/setup/look") => setup::look(&input),
        (Method::Post, "/api/docker") => run_docker(app, &input),
        (Method::Post, "/api/new") => create(app, &input),
        (Method::Post, "/api/open") => open(app, &input),
        (Method::Post, "/api/group") => projects::set_group(app, &input),
        (Method::Post, "/api/size") => projects::size(app, &input),
        (Method::Post, "/api/trees") => projects::trees(app, &input),
        _ => Err("Unknown request".to_string()),
    };
    let (status, value) = match result {
        Ok(value) => (200, value),
        Err(message) => (400, json!({ "error": message })),
    };
    let response = Response::from_string(value.to_string())
        .with_status_code(status)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap());
    let _ = request.respond(response);
}

/// Other tools on this PC talk here, without the window's token. A web page cannot: browsers mark what a page sends
/// with an Origin or Sec-Fetch-Site header, and pages cannot take those off.
fn report(app: &App, mut request: Request, method: &Method, path: &str) {
    let from_page = header(&request, "Origin").is_some() || header(&request, "Sec-Fetch-Site").is_some_and(|s| s != "none");
    let is_json = header(&request, "Content-Type").is_some_and(|t| t.to_ascii_lowercase().starts_with("application/json"));
    let (status, kind, answer) = if from_page {
        (403, "text/plain; charset=utf-8", "Web pages cannot use this.".to_string())
    } else if path == "/hook" {
        (200, "text/plain; charset=utf-8", hook::HELP.replace("__PORT__", &port().to_string()))
    } else {
        let result = match method {
            Method::Get => Ok(glance(app)),
            Method::Post if !is_json => Err("Send JSON, with the header Content-Type: application/json. GET /hook explains how.".to_string()),
            Method::Post => {
                let mut body = Vec::new();
                let _ = request.as_reader().take(16 * 1024).read_to_end(&mut body);
                serde_json::from_slice(&body).map_err(|e| format!("That is not JSON: {e}")).and_then(|input| app.reports.lock().unwrap().take(&input, hook::now_ms()))
            }
            _ => Err("Use GET or POST.".to_string()),
        };
        match result {
            Ok(value) => (200, "application/json", value.to_string()),
            Err(message) => (400, "application/json", json!({ "error": message }).to_string()),
        }
    };
    let _ = request.respond(Response::from_string(answer).with_status_code(status).with_header(Header::from_bytes("Content-Type", kind).unwrap()));
}

/// The short answer for tools: who is at work, how busy the PC is, and which limits are passed.
fn glance(app: &App) -> Value {
    let team = team(app);
    let agents: Vec<Value> = ["agents", "reported"].iter().flat_map(|list| team[list].as_array().cloned().unwrap_or_default()).filter(|a| a["k"] != "done").map(|a| json!({ "name": a["name"], "doing": a["w"], "state": a["k"], "folder": a.get("cwd").or(a.get("folder")) })).collect();
    let mut answer = app.glance.lock().unwrap().clone();
    if answer.is_null() {
        answer = json!({});
    }
    answer["agents"] = json!(agents);
    answer["limits"] = app.settings.lock().unwrap()["limits"].clone();
    answer
}

fn team(app: &App) -> Value {
    let mut team = app.team.lock().unwrap().read();
    let (mut others, handed) = app.chats.lock().unwrap().read();
    let mut reports = app.reports.lock().unwrap().show(hook::now_ms());
    if let Some(claude) = team["agents"].as_array_mut() {
        reports = partner::join(claude, reports);
    }
    reports = partner::join(&mut others, reports);
    others.extend(reports);
    team["reported"] = json!(others);
    if let Some(hands) = team["hands"].as_array_mut() {
        hands.extend(handed);
        hands.sort_by_key(|h| h["ts"].as_i64());
    }
    team
}

/// Checks the person's limits against what was just measured.
fn check_limits(app: &App, pc: &Value, sensors: &Value, team: &Value, docker: &docker::Snapshot, usage: &[Value]) -> (Vec<Value>, Value) {
    let number = |v: &Value| v.as_f64().unwrap_or(0.0);
    let cpu = {
        let mut load = app.load.lock().unwrap();
        load.push_back((Instant::now(), number(&pc["cpu"])));
        while load.len() > 1 && load.front().is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(60)) {
            load.pop_front();
        }
        load.iter().map(|(_, n)| n).sum::<f64>() / load.len() as f64
    };
    let open = |list: &Value| list.as_array().into_iter().flatten().filter(|a| a["k"] != "done").count();
    let others = pc["agents"].as_array().into_iter().flatten().filter(|a| a["kind"] != "Claude").count();
    let now = settings::Now {
        cpu,
        memory: 100.0 * number(&pc["memory_used"]) / number(&pc["memory_total"]).max(1.0),
        drives: pc["drives"].as_array().into_iter().flatten().map(|d| (d["name"].as_str().unwrap_or("").to_string(), 100.0 * (1.0 - number(&d["free"]) / number(&d["total"]).max(1.0)))).collect(),
        card: sensors["card"]["temp"].as_f64(),
        agents: open(&team["agents"]) + open(&team["reported"]) + others,
        containers: docker.containers.iter().filter(|c| c.running).count(),
        usage: usage.iter().map(|u| (u["name"].as_str().unwrap_or("").to_string(), number(&u["used"]))).collect(),
    };
    let settings = app.settings.lock().unwrap().clone();
    let passed = settings::passed(&settings, &now);
    let room = {
        let mut room = app.room.lock().unwrap();
        room.note(&at_work(pc, team));
        // A limit that is off still leaves the PC a little air.
        let limit = |name: &str, usual: f64| settings["limits"][name].as_f64().filter(|&n| n > 0.0).unwrap_or(usual);
        room.answer(&room::Pc { cpu: now.cpu, cpu_limit: limit("cpu", 95.0), memory: now.memory, memory_limit: limit("memory", 90.0), memory_total_mb: number(&pc["memory_total"]) / 1048576.0 })
    };
    *app.glance.lock().unwrap() = json!({ "pc": { "cpu": now.cpu.round(), "memory": now.memory.round(), "card_temp": now.card, "containers": now.containers, "agents": now.agents }, "room": room["more"], "usage": usage, "passed": passed });
    (passed, room)
}

/// What each agent at work uses, with everything it started. Its helpers run inside it, so they count together.
fn at_work(pc: &Value, team: &Value) -> Vec<(String, f64, f64)> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let busy = |a: &Value| !["done", "you", "idle", "wait", "stuck"].contains(&a["k"].as_str().unwrap_or("done"));
    let use_of = |a: &Value| (a["cpu"].as_f64().unwrap_or(0.0), a["memory_mb"].as_f64().unwrap_or(0.0));
    let (programs, agents) = (list(&pc["agents"]), list(&team["agents"]));
    let mut all = Vec::new();
    for lead in agents.iter().filter(|a| a["lead"] == true) {
        if !agents.iter().any(|a| a["sid"] == lead["sid"] && busy(a)) {
            continue;
        }
        let pids = list(&lead["pids"]);
        let (cpu, mb) = programs.iter().filter(|p| pids.contains(&p["id"])).map(use_of).fold((0.0, 0.0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
        if mb > 0.0 {
            all.push((lead["sid"].to_string(), cpu, mb));
        }
    }
    // The chats of ChatGPT share one program, so each counts for an equal part.
    let chats = list(&team["reported"]).iter().filter(|a| a["lead"] == true && a["agent"] == "ChatGPT" && busy(a)).count();
    let (cpu, mb) = use_of(&pc["chatgpt"]);
    if chats > 0 && mb > 0.0 {
        all.extend((0..chats).map(|i| (format!("chatgpt {i}"), cpu / chats as f64, mb / chats as f64)));
    }
    all
}


fn state(app: &App) -> Value {
    let docker = app.docker.lock().unwrap().clone();
    let list = projects::recent(app);
    let folders: Vec<(String, String)> = list.projects.iter().map(|p| (p.name.clone(), p.path.clone())).collect();
    let mut pc = app.system.lock().unwrap().read(&folders);
    let chatgpt = {
        let mut chats = app.chats.lock().unwrap();
        let programs = pc["agents"].as_array().into_iter().flatten().filter(|a| a["kind"] == "Codex");
        chats.follow(programs.filter_map(|a| a["minutes"].as_f64()).map(|m| hook::now_ms() - ((m + 1.0) * 60_000.0) as i64).min());
        chats.installed()
    };
    // Its chats are shown one by one. The programs behind them would only be there twice.
    if let Some(agents) = pc["agents"].as_array_mut().filter(|_| chatgpt) {
        let theirs: Vec<Value> = agents.iter().filter(|a| a["kind"] == "Codex").cloned().collect();
        agents.retain(|a| a["kind"] != "Codex");
        let sum = |key: &str| theirs.iter().filter_map(|a| a[key].as_f64()).sum::<f64>();
        pc["chatgpt"] = json!({ "cpu": sum("cpu"), "memory_mb": sum("memory_mb") });
    }
    let claude = pc["agents"].as_array().into_iter().flatten().filter(|a| a["kind"] == "Claude");
    let pids = claude.filter_map(|a| a["id"].as_u64()).map(|id| id as u32).collect();
    let claude = {
        let mut team = app.team.lock().unwrap();
        team.follow(pids);
        team.installed()
    };
    let team = team(app);
    let sensors = app.sensors.lock().unwrap().clone();
    let (mut usage, fresh) = app.limits.lock().unwrap().read(hook::now_ms());
    usage.extend(app.reports.lock().unwrap().usage(hook::now_ms()));
    let (passed, room) = check_limits(app, &pc, &sensors, &team, &docker, &usage);
    let settings = app.settings.lock().unwrap().clone();
    json!({ "settings": settings, "hangar": partner::find().is_some(), "widgets": widgets::read(), "startup": startup::on(), "passed": passed, "room": room, "usage": usage, "fresh": fresh, "pc": pc, "sensors": sensors, "team": team, "docker": docker, "groups": list.groups, "projects": list.projects, "problems": list.problems,
        "roots": list.roots, "setup": setup::needed(&app.workspace), "by_hand": setup::by_hand(&app.workspace), "claude": claude || chatgpt })
}

pub fn text<'a>(input: &'a Value, key: &str) -> Result<&'a str, String> {
    input[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("Missing: {key}"))
}

/// With a dev.ps1, Docker actions go through it, so the window and the command line agree.
fn dev(app: &App, args: &[&str]) -> Result<Value, String> {
    let shell = if cfg!(windows) { desktop::windows(desktop::POWERSHELL) } else { "pwsh".into() };
    let output = quiet(shell)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(app.workspace.join("dev.ps1"))
        .args(args)
        .output()
        .map_err(|e| format!("Could not run dev.ps1: {e}"))?;
    let message = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let message = message.trim().to_string();
    if output.status.success() { Ok(json!({ "message": message })) } else { Err(message) }
}

fn run_docker(app: &App, input: &Value) -> Result<Value, String> {
    let action = text(input, "action")?;
    let script = app.workspace.join("dev.ps1").exists();
    if action == "quiet" {
        let result = if script { dev(app, &["quiet"]) } else { docker::act(action, "", "").map(|m| json!({ "message": m })) };
        app.docker_changed.store(true, Ordering::Relaxed);
        return result;
    }
    if !["up", "only", "down"].contains(&action) {
        return Err("Unknown action".into());
    }
    // By folder, because two projects can have the same name.
    let found = projects::find(app, text(input, "path")?)?;
    let name = found.name.as_str();
    let Some(project) = found.docker else {
        return Err(format!("{name} has no Docker setup"));
    };
    let result = if script { dev(app, &[action, name]) } else { docker::act(action, &project, name).map(|m| json!({ "message": m })) };
    app.docker_changed.store(true, Ordering::Relaxed);
    result
}

fn create(app: &App, input: &Value) -> Result<Value, String> {
    let slug = |s: &str| !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !app.workspace.join("dev.ps1").exists() {
        let name = text(input, "name")?;
        if !slug(name) {
            return Err("Use lowercase letters, numbers and hyphens".into());
        }
        let result = projects::create(app, name, input);
        *app.projects.lock().unwrap() = None;
        return result;
    }
    let (name, area, kind) = (text(input, "name")?, text(input, "area")?, text(input, "type")?);
    if !slug(name) || !slug(area) || !slug(kind) {
        return Err("Use lowercase letters, numbers and hyphens".into());
    }
    let mut args = vec!["new", name, "-Type", kind, "-Area", area];
    if area == "clients" {
        let client = text(input, "client").map_err(|_| "Which client is it for?".to_string())?;
        if !slug(client) {
            return Err("Client: use lowercase letters, numbers and hyphens".into());
        }
        args.extend(["-Client", client]);
    }
    let result = dev(app, &args);
    *app.projects.lock().unwrap() = None;
    result
}

fn open(app: &App, input: &Value) -> Result<Value, String> {
    let project = projects::find(app, text(input, "path")?)?;
    desktop::open(Path::new(&project.path), text(input, "with")?)?;
    Ok(json!({ "message": "" }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn knows_who_is_calling() {
        let row = |from: &str, to: &str, state: &str, uid: u32| format!("   1: {from} {to} {state} 00000000:00000000 00:00000000 00000000  {uid}        0 5\n");
        let (from, to) = ("127.0.0.1:50000".parse().unwrap(), "127.0.0.1:8199".parse().unwrap());
        let ours = row("0100007F:C350", "0100007F:2007", "01", 1001);
        assert_eq!(super::caller(&ours, from, to), Some(1001));
        assert_eq!(super::caller(&row("0000000000000000FFFF00000100007F:C350", "0000000000000000FFFF00000100007F:2007", "01", 1001), from, to), Some(1001));
        // Another address with the same port, the answering end, and a closed connection are not the caller.
        for other in [row("0200007F:C350", "0100007F:2007", "01", 1000), row("0100007F:2007", "0100007F:C350", "01", 1000), row("0100007F:C350", "0100007F:2007", "06", 0)] {
            assert_eq!(super::caller(&other, from, to), None);
            assert_eq!(super::caller(&(other + &ours), from, to), Some(1001));
        }
    }
}
