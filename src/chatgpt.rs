//! What ChatGPT's coding agents (Codex) are doing, in its desktop app, in VS Code and in a terminal.
//! Follows the files they write themselves and only ever opens them for reading:
//!
//!   sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl   a chat, or a helper it started
//!   thread-writer-locks/<id>.lock                             the chats that may still be written to
//!   session_index.jsonl                                       the names of the chats
//!
//! Sign-in files, settings and databases next to them are never opened.

use crate::desktop::{folder_from, home};
use crate::plan::Plan;
use crate::sessions::{find, modified, now_ms, parse_time};
use crate::words::{self, short, Step};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MIN: i64 = 60_000;
const RECENT: i64 = 90 * MIN; // chats and hand-offs older than this are not shown
const DONE: i64 = 30 * MIN; // finished helpers stay this long
const KEEP: i64 = 4 * 60 * MIN; // files quiet for longer are only looked at now and then
const SLOW: i64 = 11 * MIN;
const FIRST_TAIL: u64 = 512 << 10;
const MAX_TAIL: u64 = 4 << 20;
const MAX_NEW: u64 = 6 << 20;
const BIG_LINE: usize = 48 << 10;
const MAX_LINE: usize = 24 << 20;

struct Hand {
    id: String,
    ts: i64,
    kind: &'static str, // task, message or report
    from: String,
    to: String,
    text: &'static str,
}

/// A chat, or a helper that a chat started.
#[derive(Default)]
struct Chat {
    id: String,
    root: String,
    parent: String, // empty for a chat
    path: String,   // "/root", "/root/tests"
    nick: String,
    app: String,
    cwd: String,
    file: PathBuf,
    first: i64, // a helper's file starts with a copy of its chat, up to this line
    pos: u64,
    rest: Vec<u8>,
    read: bool,
    pending: Vec<(String, Step)>,
    step: Step,
    started: i64,
    last: i64,
    asked: i64,
    since: i64,
    ended: bool,
    stopped: bool,
    question: bool,
    last_file: String,
    plan: Plan,
}

#[derive(Default)]
pub struct Chats {
    home: PathBuf,
    /// When the oldest running ChatGPT program started. None: it is not running.
    open_since: Option<i64>,
    /// None: known, but not an agent to show.
    chats: HashMap<String, Option<Chat>>,
    names: HashMap<String, String>,
    names_time: i64,
    locks: HashSet<String>,
    looked: Option<Instant>,
    walked: Option<Instant>,
    hands: Vec<Hand>,
}

impl Chats {
    pub fn new() -> Self {
        let home = folder_from("CODEX_HOME").or_else(|| home().map(|h| h.join(".codex")));
        Chats { home: home.unwrap_or_default(), ..Chats::default() }
    }

    /// ChatGPT's agents have been used on this PC.
    pub fn installed(&self) -> bool {
        self.home.join("sessions").is_dir()
    }

    pub fn follow(&mut self, open_since: Option<i64>) {
        self.open_since = open_since;
    }

    /// The agents, in the same shape as those from hook.rs, and what they handed to each other.
    pub fn read(&mut self) -> (Vec<Value>, Vec<Value>) {
        self.read_at(now_ms())
    }

    fn read_at(&mut self, now: i64) -> (Vec<Value>, Vec<Value>) {
        if self.open_since.is_none() {
            return (Vec::new(), Vec::new());
        }
        let look = self.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(2500));
        if look {
            self.looked = Some(Instant::now());
            self.find_files(now);
            self.read_names();
        }
        let mut calls = Vec::new();
        for chat in self.chats.values_mut().flatten() {
            if !chat.read || look || now - chat.last < KEEP {
                chat.read_new(&mut calls);
            }
        }
        for mut hand in calls {
            if now - hand.ts > RECENT || self.hands.iter().any(|h| h.id == hand.id) {
                continue;
            }
            if hand.kind != "report" && !hand.id.starts_with("task:") {
                hand.to = self.address(&hand.from, &hand.to);
            }
            self.hands.push(hand);
        }
        self.hands.retain(|h| now - h.ts < RECENT);
        self.hands.sort_by_key(|h| h.ts);
        self.show(now)
    }

    /// The dates Windows lists for these files stay old while they are being written, so the lock
    /// files say which older chats to look at.
    fn find_files(&mut self, now: i64) {
        let list = fs::read_dir(self.home.join("thread-writer-locks")).into_iter().flatten().flatten();
        let locks: HashSet<String> = list.filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".lock")?.to_string())).filter(|id| id.len() == 36).collect();
        let new = locks.iter().any(|id| !self.locks.contains(id));
        self.locks = locks;
        if !new && self.walked.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.walked = Some(Instant::now());
        let inside = |p: PathBuf| fs::read_dir(p).into_iter().flatten().flatten();
        let mut here = HashSet::new();
        for file in inside(self.home.join("sessions")).flat_map(|y| inside(y.path())).flat_map(|m| inside(m.path())).flat_map(|d| inside(d.path())) {
            let name = file.file_name();
            let Some(stem) = name.to_str().and_then(|n| n.strip_suffix(".jsonl")) else { continue };
            let Some(id) = stem.len().checked_sub(36).and_then(|at| stem.get(at..)) else { continue };
            if !self.locks.contains(id) && file.metadata().map_or(true, |m| now - modified(&m) > KEEP) {
                continue;
            }
            here.insert(id.to_string());
            if !self.chats.contains_key(id) {
                match begin(&file.path()) {
                    Some(chat) => self.chats.insert(id.to_string(), chat),
                    None => continue, // not written yet
                };
            }
        }
        self.chats.retain(|id, _| here.contains(id));
    }

    fn read_names(&mut self) {
        let file = self.home.join("session_index.jsonl");
        let Ok(time) = fs::metadata(&file).map(|m| modified(&m)) else { return };
        if time == self.names_time {
            return;
        }
        let Ok(text) = fs::read_to_string(&file) else { return };
        self.names_time = time;
        self.names.clear();
        for o in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
            if let (Some(id), Some(name)) = (o["id"].as_str(), o["thread_name"].as_str()) {
                if self.chats.get(id).is_some_and(Option::is_some) {
                    self.names.insert(id.into(), short(name, 70));
                }
            }
        }
    }

    /// Who "tests" or "/root/tests" is, seen from the agent that writes to it.
    fn address(&self, from: &str, target: &str) -> String {
        let Some(Some(sender)) = self.chats.get(from) else { return String::new() };
        let whole = if target.starts_with('/') { target.to_string() } else { format!("{}/{target}", sender.path) };
        let end = format!("/{}", target.trim_start_matches('/'));
        let near = || self.chats.values().flatten().filter(|c| c.root == sender.root);
        let newest = |list: Vec<&Chat>| list.into_iter().max_by_key(|c| c.started).map(|c| c.id.clone());
        newest(near().filter(|c| c.path == whole).collect()).or_else(|| newest(near().filter(|c| c.path.ends_with(&end)).collect())).unwrap_or_default()
    }

    fn name_of(&self, chat: &Chat) -> String {
        if chat.parent.is_empty() {
            return self.names.get(&chat.id).cloned().unwrap_or_else(|| "New chat".into());
        }
        let task = chat.path.rsplit('/').next().unwrap_or("").replace(['_', '-'], " ");
        let mut letters = task.chars();
        match letters.next() {
            Some(c) => short(&(c.to_uppercase().to_string() + letters.as_str()), 70),
            None if !chat.nick.is_empty() => chat.nick.clone(),
            None => "Helper".into(),
        }
    }

    fn show(&self, now: i64) -> (Vec<Value>, Vec<Value>) {
        let mut busy: HashMap<&str, usize> = HashMap::new();
        let mut shown: Vec<&Chat> = Vec::new();
        for c in self.chats.values().flatten().filter(|c| c.read && c.last > 0 && !c.parent.is_empty()) {
            let over = self.over(c);
            if now - c.last <= if over { DONE } else { RECENT } {
                shown.push(c);
                if !over {
                    *busy.entry(&c.parent).or_default() += 1;
                }
            }
        }
        let with_helpers: HashSet<&str> = shown.iter().filter(|c| !self.over(c)).map(|c| c.root.as_str()).collect();
        let leads = self.chats.values().flatten().filter(|c| c.read && c.last > 0 && c.parent.is_empty());
        shown.extend(leads.filter(|c| now - c.last <= RECENT || with_helpers.contains(c.id.as_str())));
        shown.sort_by(|a, b| (a.started, &a.id).cmp(&(b.started, &b.id)));

        let visible: HashSet<&str> = shown.iter().map(|c| c.id.as_str()).collect();
        let key = |id: &str| if id.is_empty() { String::new() } else { format!("x:{id}") };
        let agents = shown
            .iter()
            .filter(|c| visible.contains(c.root.as_str()))
            .map(|c| {
                let (step, since, why) = self.state(c, now, busy.get(c.id.as_str()).copied().unwrap_or(0));
                let boss = if c.parent.is_empty() || visible.contains(c.parent.as_str()) { &c.parent } else { &c.root };
                json!({
                    "id": key(&c.id), "sid": key(&c.root), "lead": c.parent.is_empty(), "boss": key(boss), "name": self.name_of(c), "type": c.nick, "agent": "ChatGPT",
                    "folder": c.cwd, "k": step.k, "w": step.w, "file": step.file, "dir": step.dir, "last_file": c.last_file, "why": why,
                    "since": since, "last": c.last, "start": c.started, "asked": if c.parent.is_empty() { c.asked } else { 0 }, "app": c.app, "plan": c.plan.show(),
                })
            })
            .collect();
        let name = |id: &str| self.chats.get(id).and_then(Option::as_ref).map_or_else(|| "another agent".into(), |c| self.name_of(c));
        let hands = self
            .hands
            .iter()
            .map(|h| {
                let text = if h.id.starts_with("task:") { name(&h.to) } else { h.text.into() };
                json!({ "id": h.id, "ts": h.ts, "type": h.kind, "from": key(&h.from), "to": key(&h.to), "from_name": name(&h.from), "to_name": name(&h.to), "text": text, "failed": false })
            })
            .collect();
        (agents, hands)
    }

    /// The turn has ended, or the program was closed in the middle of it.
    fn over(&self, c: &Chat) -> bool {
        c.ended || self.open_since.is_some_and(|open| c.last < open)
    }

    /// What an agent is doing, since when, and why it may be stuck.
    fn state(&self, c: &Chat, now: i64, helpers: usize) -> (Step, i64, &'static str) {
        let say = |k: &'static str, w: &str| Step { k, w: w.into(), ..Step::default() };
        if self.over(c) {
            if helpers > 0 {
                return (say("wait", &if helpers == 1 { "Waiting for its helper".to_string() } else { format!("Waiting for its {helpers} helpers") }), c.last, "");
            }
            if !c.parent.is_empty() {
                return (say("done", if c.stopped || !c.ended { "Stopped" } else { "Finished" }), c.last, "");
            }
            return (say("you", if c.question { "Has a question for you" } else { "Waiting for you" }), c.last, "");
        }
        if now - c.last > SLOW && helpers == 0 {
            let step = c.pending.last().map(|p| p.1.clone()).unwrap_or_default();
            return (Step { k: "stuck", w: "May be stuck".into(), ..step }, c.last, "Nothing has been written since then. It may be slow, stuck, or waiting for your permission.");
        }
        match c.pending.last() {
            Some((_, step)) => (step.clone(), c.since, ""),
            None => (say("think", "Thinking"), c.last, ""),
        }
    }
}

/// Reads who a file belongs to. Some(None): not an agent to show, such as an automatic safety review.
fn begin(path: &Path) -> Option<Option<Chat>> {
    let mut start = Vec::new();
    File::open(path).ok()?.take(1 << 20).read_to_end(&mut start).ok()?;
    let line = &start[..start.iter().position(|b| *b == b'\n')?];
    let Ok(o) = serde_json::from_slice::<Value>(line) else { return Some(None) };
    let meta = &o["payload"];
    let word = |key: &str| meta[key].as_str().unwrap_or("").to_string();
    let spawn = &meta["source"]["subagent"]["thread_spawn"];
    if o["type"] != "session_meta" || word("id").is_empty() || (meta["source"]["subagent"] != Value::Null && !spawn.is_object()) {
        return Some(None);
    }
    let helper = spawn.is_object();
    let parent = if helper { spawn["parent_thread_id"].as_str().unwrap_or("").to_string() } else { String::new() };
    if helper && parent.is_empty() {
        return Some(None);
    }
    let root = if helper { Some(word("session_id")).filter(|s| !s.is_empty()).unwrap_or_else(|| parent.clone()) } else { word("id") };
    // Chats outside a project get a folder of their own in Documents. Its name says nothing.
    let cwd = word("cwd");
    let own = cwd.replace('\\', "/").to_ascii_lowercase().contains("/documents/codex/");
    Some(Some(Chat {
        id: word("id"),
        root,
        parent,
        path: if helper { spawn["agent_path"].as_str().unwrap_or("").to_string() } else { "/root".into() },
        nick: short(spawn["agent_nickname"].as_str().unwrap_or(""), 40),
        app: match word("originator").to_ascii_lowercase() {
            o if o.contains("desktop") => "ChatGPT desktop app".into(),
            o if o.contains("vscode") => "ChatGPT in VS Code".into(),
            _ => "ChatGPT in a terminal".into(),
        },
        cwd: if own { String::new() } else { cwd },
        file: path.into(),
        first: if helper { meta["subagent_history_start_ordinal"].as_i64().unwrap_or(0) } else { 0 },
        started: parse_time(&word("timestamp")),
        ..Chat::default()
    }))
}

impl Chat {
    fn read_new(&mut self, news: &mut Vec<Hand>) {
        let Ok(mut file) = File::open(&self.file) else { return };
        // The length of an open file is right, also when the folder still lists an old one.
        let Ok(size) = file.seek(SeekFrom::End(0)) else { return };
        let from = self.pos + self.rest.len() as u64;
        if !self.read || size < from || size - from > MAX_NEW {
            self.pending.clear();
            self.rest.clear();
            self.read_tail(&mut file, size, news);
        } else if size > from {
            let mut new = Vec::new();
            if file.seek(SeekFrom::Start(from)).is_ok() && file.take(size - from).read_to_end(&mut new).is_ok() {
                self.feed(&new, news);
            }
        }
        if !self.read {
            self.read = true;
            if !self.parent.is_empty() {
                news.push(Hand { id: format!("task:{}", self.id), ts: self.started, kind: "task", from: self.parent.clone(), to: self.id.clone(), text: "" });
            }
        }
    }

    /// First sight of a file: only its end, further back when that says nothing about the last turn.
    fn read_tail(&mut self, file: &mut File, size: u64, news: &mut Vec<Hand>) {
        let mut want = FIRST_TAIL;
        loop {
            let len = size.min(want);
            let mut end = Vec::with_capacity(len as usize);
            if file.seek(SeekFrom::Start(size - len)).is_err() || file.take(len).read_to_end(&mut end).is_err() {
                return;
            }
            let start = if len == size { 0 } else { end.iter().position(|b| *b == b'\n').map_or(end.len(), |i| i + 1) };
            if len < size && want < MAX_TAIL && find(&end[start..], b"\"payload\":{\"type\":\"task_").is_none() {
                want *= 2;
                continue;
            }
            self.pos = size - len + start as u64;
            self.feed(&end[start..], news);
            return;
        }
    }

    /// Cuts bytes into lines. A half-written last line waits in `rest` for its other half.
    fn feed(&mut self, new: &[u8], news: &mut Vec<Hand>) {
        let mut data = std::mem::take(&mut self.rest);
        data.extend_from_slice(new);
        let mut start = 0;
        while let Some(i) = data[start..].iter().position(|b| *b == b'\n') {
            self.line(&data[start..start + i], news);
            start += i + 1;
        }
        self.pos += start as u64;
        self.rest = data.split_off(start);
        if self.rest.len() > MAX_LINE {
            self.pos += self.rest.len() as u64;
            self.rest.clear();
        }
    }

    fn line(&mut self, line: &[u8], news: &mut Vec<Hand>) {
        // {"timestamp":"…","ordinal":1,"type":"response_item","payload":{"type":"function_call",…
        let head = &line[..line.len().min(700)];
        let text = |key: &[u8]| {
            let at = find(head, key)? + key.len();
            std::str::from_utf8(&head[at..at + head[at..].iter().position(|b| *b == b'"')?]).ok()
        };
        let Some(kind) = text(b"\"payload\":{\"type\":\"") else { return };
        if !matches!(kind, "task_started" | "task_complete" | "turn_aborted" | "function_call" | "custom_tool_call" | "function_call_output" | "custom_tool_call_output" | "reasoning" | "message" | "agent_message" | "item_completed") {
            return;
        }
        let ordinal = find(head, b"\"ordinal\":").map_or(i64::MAX, |i| head[i + 10..].iter().take_while(|b| b.is_ascii_digit()).fold(0, |n, b| n * 10 + i64::from(b - b'0')));
        let ts = text(b"\"timestamp\":\"").map_or(0, parse_time);
        if ts == 0 || ordinal < self.first {
            return;
        }
        self.last = self.last.max(ts);
        match kind {
            "task_started" => {
                self.pending.clear();
                self.plan.asked();
                (self.ended, self.stopped, self.question, self.asked) = (false, false, false, ts);
            }
            "task_complete" | "turn_aborted" => {
                self.pending.clear();
                (self.ended, self.stopped) = (true, kind == "turn_aborted");
                if !self.parent.is_empty() && !self.stopped {
                    news.push(Hand { id: format!("end:{}:{ts}", self.id), ts, kind: "report", from: self.id.clone(), to: self.parent.clone(), text: "Result is in" });
                }
            }
            "function_call_output" | "custom_tool_call_output" => {
                if let Some(id) = text(b"\"call_id\":\"") {
                    self.pending.retain(|p| p.0 != id);
                }
            }
            "function_call" | "custom_tool_call" => {
                let Ok(o) = serde_json::from_slice::<Value>(line) else { return };
                self.call(&o["payload"], ts, news);
            }
            "item_completed" if line.len() < BIG_LINE => {
                let Ok(o) = serde_json::from_slice::<Value>(line) else { return };
                if let Some(path) = o["payload"]["item"]["changes"].as_object().and_then(|c| c.keys().next()) {
                    self.last_file = words::file_name(path);
                }
            }
            _ => {}
        }
    }

    fn call(&mut self, p: &Value, ts: i64, news: &mut Vec<Hand>) {
        let (Some(id), Some(name)) = (p["call_id"].as_str(), p["name"].as_str()) else { return };
        let input: Value = p["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or_default();
        let step = match name {
            // Waiting for a command that is still going says less than the command itself.
            "wait" if !self.step.k.is_empty() => self.step.clone(),
            _ => words::chatgpt(p["namespace"].as_str().unwrap_or(""), name, p["input"].as_str().unwrap_or("")),
        };
        if name == "exec" {
            self.step = step.clone();
        }
        if !step.file.is_empty() {
            self.last_file = step.file.clone();
        }
        self.question |= name.starts_with("request_user_input");
        self.plan.take(name, &input, ts);
        if let (Some(target), true) = (input["target"].as_str(), matches!(name, "send_message" | "followup_task")) {
            let (kind, text) = if name == "send_message" { ("message", "A message") } else { ("task", "Follow-up work") };
            news.push(Hand { id: id.into(), ts, kind, from: self.id.clone(), to: target.into(), text });
        }
        self.pending.retain(|x| x.0 != id);
        self.pending.push((id.into(), step));
        self.since = ts;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const LEAD: &str = "01a2b4ee-80c6-7211-9c9b-72292016a053";
    const HELPER: &str = "01a2b4fd-1125-7c31-946d-7ffe7ee572e5";
    const REVIEW: &str = "01a2b4ff-a283-7ec3-85c5-7584f7656a20";

    #[test]
    fn follows_a_chat_and_its_helper() {
        let home = std::env::temp_dir().join(format!("squadron-chatgpt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let day = home.join("sessions/2026/12/26");
        fs::create_dir_all(&day).unwrap();
        fs::create_dir_all(home.join("thread-writer-locks")).unwrap();
        let now = parse_time("2026-12-26T12:00:00.000Z");
        let add = |id: &str, n: i64, at: &str, kind: &str, payload: Value| {
            // The order of the parts matters, and json! sorts them.
            let part = payload.to_string();
            let part = match payload["type"].as_str() {
                Some(t) => format!("{{\"type\":\"{t}\",{}", part[1..].replace(&format!("\"type\":\"{t}\""), "\"_\":0")),
                None => part,
            };
            let mut file = fs::OpenOptions::new().append(true).create(true).open(day.join(format!("rollout-2026-12-26T11-00-00-{id}.jsonl"))).unwrap();
            writeln!(file, "{{\"timestamp\":\"2026-12-26T{at}.000Z\",\"ordinal\":{n},\"type\":\"{kind}\",\"payload\":{part}}}").unwrap();
            fs::write(home.join("thread-writer-locks").join(format!("{id}.lock")), "").unwrap();
        };
        let exec = |id: &str, input: &str| json!({ "type": "custom_tool_call", "call_id": id, "name": "exec", "input": input });
        add(LEAD, 0, "11:50:00", "session_meta", json!({ "id": LEAD, "session_id": LEAD, "timestamp": "2026-12-26T11:50:00.000Z", "cwd": r"C:\dev\shop", "originator": "Codex Desktop", "source": "vscode" }));
        add(LEAD, 1, "11:50:01", "event_msg", json!({ "type": "task_started" }));
        add(LEAD, 2, "11:59:00", "response_item", exec("c1", r#"const r = await tools.exec_command({cmd:"npm test -- --token=zebra"}); text(r)"#));
        fs::write(home.join("session_index.jsonl"), json!({ "id": LEAD, "thread_name": "Fix the shop" }).to_string()).unwrap();

        let mut chats = Chats { home: home.clone(), ..Chats::default() };
        assert!(chats.read_at(now).0.is_empty(), "nothing shows while ChatGPT is closed");
        chats.follow(Some(now - 60 * MIN));
        let seen = |chats: &mut Chats, at: i64| {
            chats.looked = None;
            chats.walked = None;
            chats.read_at(at)
        };
        let (agents, _) = seen(&mut chats, now);
        assert_eq!((agents.len(), agents[0]["name"].as_str(), agents[0]["k"].as_str(), agents[0]["folder"].as_str()), (1, Some("Fix the shop"), Some("test"), Some(r"C:\dev\shop")));
        assert!(!json!(agents).to_string().contains("zebra"));

        // A helper: the copy of its chat at the start of its file is not its own work.
        let spawn = |path: &str| json!({ "subagent": { "thread_spawn": { "parent_thread_id": LEAD, "agent_path": path, "agent_nickname": "Popper" } } });
        add(HELPER, 0, "11:59:10", "session_meta", json!({ "id": HELPER, "session_id": LEAD, "timestamp": "2026-12-26T11:59:10.000Z", "cwd": r"C:\dev\shop", "originator": "Codex Desktop", "source": spawn("/root/check_cart"), "subagent_history_start_ordinal": 2 }));
        add(HELPER, 1, "11:59:10", "response_item", exec("c1", "copied"));
        add(HELPER, 2, "11:59:11", "event_msg", json!({ "type": "task_started" }));
        add(HELPER, 3, "11:59:12", "response_item", exec("h1", "await tools.apply_patch(`*** Begin Patch\n*** Update File: src/cart.ts\n`)"));
        // An automatic safety review is not an agent.
        add(REVIEW, 0, "11:59:12", "session_meta", json!({ "id": REVIEW, "session_id": LEAD, "timestamp": "2026-12-26T11:59:12.000Z", "cwd": "", "source": { "subagent": { "other": "guardian" } } }));
        add(REVIEW, 1, "11:59:12", "event_msg", json!({ "type": "task_started" }));
        add(LEAD, 3, "11:59:20", "response_item", json!({ "type": "custom_tool_call_output", "call_id": "c1", "output": [] }));
        add(LEAD, 4, "11:59:30", "response_item", json!({ "type": "function_call", "call_id": "c2", "name": "send_message", "namespace": "collaboration", "arguments": "{\"target\":\"check_cart\",\"message\":\"zebra\"}" }));
        add(LEAD, 5, "11:59:31", "event_msg", json!({ "type": "task_complete" }));
        let (agents, hands) = seen(&mut chats, now);
        assert_eq!(agents.len(), 2);
        assert_eq!(agents[0]["w"], "Waiting for its helper");
        assert_eq!((agents[1]["name"].as_str(), agents[1]["k"].as_str(), agents[1]["file"].as_str(), agents[1]["boss"].as_str()), (Some("Check cart"), Some("edit"), Some("cart.ts"), agents[0]["id"].as_str()));
        assert_eq!(hands.iter().map(|h| (h["type"].as_str().unwrap(), h["to_name"].as_str().unwrap())).collect::<Vec<_>>(), [("task", "Check cart"), ("message", "Check cart")]);
        assert!(!json!(hands).to_string().contains("zebra"));

        // The helper finishes, and the chat waits for the person.
        add(HELPER, 4, "11:59:40", "event_msg", json!({ "type": "task_complete" }));
        let (agents, hands) = seen(&mut chats, now);
        assert_eq!((agents[0]["k"].as_str(), agents[1]["k"].as_str(), hands[2]["type"].as_str()), (Some("you"), Some("done"), Some("report")));
        // Work that was cut off when ChatGPT closed is not still going.
        add(LEAD, 6, "11:59:50", "event_msg", json!({ "type": "task_started" }));
        assert_eq!(seen(&mut chats, now).0[0]["k"], "think");
        assert_eq!(seen(&mut chats, now + 20 * MIN).0[0]["k"], "stuck");
        chats.follow(Some(now));
        assert_eq!(seen(&mut chats, now).0[0]["k"], "you");
        assert!(seen(&mut chats, now + 2 * RECENT).0.is_empty());
        fs::remove_dir_all(&home).unwrap();
    }
}
