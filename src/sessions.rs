//! What the running Claude Code agents are doing: their names, their helpers and the work they hand
//! to each other. Follows Claude Code's own files and only ever opens them for reading:
//!
//!   sessions/<pid>.json                                          the session a running agent has open
//!   projects/<project>/<session>.jsonl                           its transcript
//!   projects/<project>/<session>/subagents/agent-<id>.jsonl      a helper it started
//!   projects/<project>/<session>/subagents/agent-<id>.meta.json  the helper's task and whether it finished
//!   projects/<project>/<session>/subagents/workflows/*/…         helpers of a workflow
//!
//! The key files next to them are never opened.

use crate::desktop::{folder_from, home};
use crate::plan::{self, Plan};
use crate::words::{self, short, Step};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MIN: i64 = 60_000;
const RECENT: i64 = 90 * MIN; // helpers and hand-offs older than this are not shown
const DONE: i64 = 30 * MIN; // finished helpers stay this long
const IDLE: i64 = 180 * MIN; // a session left alone this long no longer asks for attention
const FIRST_TAIL: u64 = 512 << 10; // read this much of a transcript the first time
const MAX_TAIL: u64 = 4 << 20; // look back at most this far
const ENOUGH_LINES: usize = 150;
const MAX_NEW: u64 = 6 << 20; // a longer backlog is skipped, not read
const BIG_LINE: usize = 48 << 10; // tool results above this are searched, not decoded
const MAX_LINE: usize = 24 << 20;
const LIST_OLD: i64 = 20 * MIN; // a list that is not touched this long after a new request belongs to an older one
const LIST_BLOCK: u64 = 4 << 20; // steps back in search of a checklist
const LIST_BACK: u64 = 48 << 20; // and how far

/// An open session, from sessions/<pid>.json.
#[derive(Clone, Default)]
struct Session {
    pids: Vec<u32>,
    name: String,
    status: String,
    updated: i64,
    status_at: i64,
    prompted: i64,
    started: i64,
    app: String,
    cwd: String,
    host: String,
}

#[derive(Clone, Default)]
struct Hand {
    id: String,
    ts: i64,
    kind: &'static str, // task, message, report or stop
    from: String,
    to: String,
    to_ref: String,
    to_name: String,
    text: String,
    failed: bool,
}

struct Pending {
    id: String,
    tool: String,
    ts: i64,
    step: Step,
    hand: Option<Hand>,
    sent: bool,
}

/// A main agent (key: session id) or a helper (key: session id/agent id).
#[derive(Default)]
struct Agent {
    key: String,
    sid: String,
    aid: String,
    lead: bool,
    workflow: bool,
    file: Option<PathBuf>,
    read: bool,
    pos: u64,
    rest: Vec<u8>,
    name: String,
    kind: String,
    parent: String,
    title: String,
    custom_title: String,
    app: String,
    started: i64,
    last: i64,
    asked: i64,
    pending: Vec<Pending>,
    replied: bool,
    last_file: String,
    ended: bool,
    stopped: bool,
    finished: bool,
    finished_at: i64,
    handed: bool,
    meta_time: i64,
    plan: Plan,
    recall: bool, // the checklist may have begun before the part that was read
}

/// A workflow, from its own notes. Its helpers are not marked as finished: the last thing they write is the
/// step that hands in their result, which looks like a step that is still to be followed by another.
#[derive(Default)]
struct Run {
    size: u64,
    done: HashSet<String>,
    ended: i64,
}

impl Run {
    /// `folder` is <session>/subagents/workflows/<run>. At the end, <session>/workflows/<run>.json is written too.
    fn read(&mut self, folder: &Path) {
        let end = folder.ancestors().nth(3).zip(folder.file_name()).map(|(session, run)| session.join("workflows").join(run).with_extension("json"));
        self.ended = end.and_then(|f| fs::metadata(f).ok()).map_or(0, |m| modified(&m));
        let Ok(mut file) = File::open(folder.join("journal.jsonl")) else { return };
        let size = file.metadata().map_or(0, |m| m.len());
        if size < self.size {
            *self = Run { ended: self.ended, ..Run::default() };
        }
        let mut new = Vec::new();
        if size == self.size || file.seek(SeekFrom::Start(self.size)).is_err() || file.read_to_end(&mut new).is_err() {
            return;
        }
        // The last line may be half written. It is read again next time.
        let whole = new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.size += whole as u64;
        for line in new[..whole].split(|b| *b == b'\n').filter(|l| find(l, b"\"result\"").is_some()) {
            let o: Value = serde_json::from_slice(line).unwrap_or_default();
            if let Some(aid) = o["agentId"].as_str().filter(|_| o["type"] == "result") {
                self.done.insert(aid.to_string());
            }
        }
    }
}

#[derive(Default)]
pub struct Team {
    home: PathBuf,
    pids: Vec<u32>,
    sessions: HashMap<String, Session>,
    agents: HashMap<String, Agent>,
    runs: HashMap<PathBuf, Run>,
    hands: Vec<Hand>,
    seen_hands: HashSet<String>,
    files: HashMap<String, (Option<PathBuf>, Instant)>,
    searched: Option<Instant>,
}

impl Team {
    pub fn new() -> Self {
        let home = folder_from("CLAUDE_CONFIG_DIR").or_else(|| home().map(|h| h.join(".claude")));
        Team { home: home.unwrap_or_default(), ..Team::default() }
    }

    /// Claude Code has been used on this PC.
    pub fn installed(&self) -> bool {
        self.home.join("projects").is_dir()
    }

    /// The running Claude processes, as the system monitor sees them.
    pub fn follow(&mut self, pids: Vec<u32>) {
        self.pids = pids;
    }

    pub fn read(&mut self) -> Value {
        self.read_at(now_ms())
    }

    fn read_at(&mut self, now: i64) -> Value {
        self.read_sessions();
        // New helpers are looked for every few seconds, known ones each time.
        if self.searched.is_none_or(|t| t.elapsed() > Duration::from_millis(2500)) {
            self.searched = Some(Instant::now());
            self.find_files(now);
        }
        let busy: HashSet<PathBuf> = self.agents.values().filter(|a| a.workflow && !a.finished).filter_map(|a| Some(a.file.as_ref()?.parent()?.to_path_buf())).collect();
        self.runs.retain(|folder, _| busy.contains(folder));
        for folder in busy {
            self.runs.entry(folder.clone()).or_default().read(&folder);
        }
        let mut news: Vec<Hand> = Vec::new();
        for agent in self.agents.values_mut() {
            let mut finished = !agent.lead && agent.read_meta(now);
            agent.read_new(now, &mut news);
            if let Some(run) = agent.file.as_ref().and_then(|f| self.runs.get(f.parent()?)).filter(|_| agent.workflow && agent.read && !agent.finished) {
                if run.done.contains(&agent.aid) {
                    (agent.finished, agent.finished_at, finished) = (true, agent.last, true);
                } else if run.ended > 0 && run.ended + 5000 >= agent.last {
                    agent.stopped = true;
                }
            }
            agent.hurry(now, &mut news);
            if finished && !agent.handed && !agent.stopped && now - agent.finished_at < RECENT {
                // Helpers that end without handing in a report still give their result back.
                agent.handed = true;
                news.push(Hand {
                    id: format!("end:{}:{}", agent.key, agent.finished_at),
                    ts: agent.finished_at,
                    kind: "report",
                    from: agent.key.clone(),
                    to: agent.parent.clone(),
                    text: "Result is in".into(),
                    ..Hand::default()
                });
            }
        }
        // Looking far back takes a moment, so the rest waits for the next round.
        let begun = Instant::now();
        while let Some(agent) = self.agents.values_mut().filter(|a| a.recall).max_by_key(|a| (a.lead, a.last)) {
            agent.look_back();
            if begun.elapsed() > Duration::from_millis(80) {
                break;
            }
        }
        news.sort_by_key(|h| h.ts);
        for hand in news {
            self.add_hand(hand, now);
        }
        self.show(now)
    }

    fn read_sessions(&mut self) {
        let mut open: HashMap<String, Session> = HashMap::new();
        for pid in &self.pids {
            let Ok(text) = fs::read(self.home.join("sessions").join(format!("{pid}.json"))) else { continue };
            let Ok(o) = serde_json::from_slice::<Value>(&text) else { continue };
            let Some(sid) = o["sessionId"].as_str().filter(|s| is_id(s)) else { continue };
            let word = |key: &str| o[key].as_str().unwrap_or("");
            let time = |key: &str| o[key].as_f64().unwrap_or(0.0) as i64;
            let entry = open.entry(sid.to_string()).or_default();
            let mut pids = std::mem::take(&mut entry.pids);
            pids.push(*pid);
            if pids.len() > 1 && entry.updated > time("updatedAt") {
                entry.pids = pids;
                continue;
            }
            *entry = Session {
                pids,
                name: short(word("name"), 70),
                status: word("status").to_ascii_lowercase(),
                updated: time("updatedAt"),
                status_at: time("statusUpdatedAt"),
                prompted: time("promptedAt"),
                started: time("startedAt"),
                app: app_name(word("entrypoint")),
                cwd: word("cwd").to_string(),
                host: word("hostSessionId").to_string(),
            };
        }
        self.agents.retain(|_, a| open.contains_key(&a.sid));
        self.files.retain(|sid, _| open.contains_key(sid));
        for (sid, session) in &open {
            self.agents.entry(sid.clone()).or_insert_with(|| Agent { key: sid.clone(), sid: sid.clone(), lead: true, started: session.started, ..Agent::default() });
        }
        self.sessions = open;
    }

    fn find_files(&mut self, now: i64) {
        let projects = self.home.join("projects");
        for (sid, session) in &self.sessions {
            let known = self.files.get(sid).filter(|(file, at)| file.is_some() || at.elapsed() < Duration::from_secs(30));
            let file = match known {
                Some((file, _)) => file.clone(),
                None => {
                    let file = find_transcript(&projects, sid, &session.cwd);
                    self.files.insert(sid.clone(), (file.clone(), Instant::now()));
                    file
                }
            };
            let Some(file) = file else { continue };
            let helpers = file.with_extension("").join("subagents");
            if let Some(lead) = self.agents.get_mut(sid) {
                lead.file = Some(file);
            }
            let mut folders = vec![(helpers.clone(), false)];
            if let Ok(list) = fs::read_dir(helpers.join("workflows")) {
                folders.extend(list.flatten().map(|e| (e.path(), true)));
            }
            for (folder, workflow) in folders {
                let Ok(list) = fs::read_dir(folder) else { continue };
                for entry in list.flatten() {
                    let name = entry.file_name();
                    let Some(aid) = name.to_str().and_then(|n| n.strip_prefix("agent-")).and_then(|n| n.strip_suffix(".jsonl")) else { continue };
                    let key = format!("{sid}/{aid}");
                    // A session can have thousands of old helpers. Only recent ones matter.
                    if self.agents.contains_key(&key) || entry.metadata().map_or(true, |m| now - modified(&m) > RECENT) {
                        continue;
                    }
                    let helper = Agent {
                        key: key.clone(),
                        sid: sid.clone(),
                        aid: aid.to_string(),
                        workflow,
                        file: Some(entry.path()),
                        parent: sid.clone(),
                        ..Agent::default()
                    };
                    self.agents.insert(key, helper);
                }
            }
        }
        self.agents.retain(|_, a| a.lead || !a.read || now - a.last.max(a.finished_at) < 4 * 60 * MIN);
    }

    fn add_hand(&mut self, mut hand: Hand, now: i64) {
        // Already shown, and now known to have failed.
        if self.seen_hands.contains(&hand.id) {
            if hand.failed {
                if let Some(shown) = self.hands.iter_mut().find(|h| h.id == hand.id) {
                    shown.failed = true;
                }
            }
            return;
        }
        if now - hand.ts > RECENT || (hand.kind == "stop" && !is_agent_id(&hand.to_ref)) {
            return; // stopping a background command is not a hand-off
        }
        if self.seen_hands.len() > 5000 {
            self.seen_hands = self.hands.iter().map(|h| h.id.clone()).collect();
        }
        self.seen_hands.insert(hand.id.clone());
        self.address(&mut hand);
        let at = self.hands.partition_point(|h| h.ts <= hand.ts);
        self.hands.insert(at, hand);
        if self.hands.len() > 300 {
            self.hands.remove(0);
        }
    }

    /// Fills in who a hand-off is for: "main", an agent id, a session id or a name.
    fn address(&self, hand: &mut Hand) {
        if !hand.to.is_empty() || hand.to_ref.is_empty() {
            return;
        }
        let sid = hand.from.split('/').next().unwrap_or("");
        let near = format!("{sid}/{}", hand.to_ref);
        let wanted = hand.to_ref.to_lowercase();
        hand.to = if hand.to_ref == "main" {
            sid.to_string()
        } else if self.agents.contains_key(&near) {
            near
        } else if self.agents.contains_key(&hand.to_ref) {
            hand.to_ref.clone()
        } else if let Some(a) = self.agents.values().find(|a| a.aid == hand.to_ref) {
            a.key.clone()
        } else if let Some((sid, _)) = self.sessions.iter().find(|(_, s)| s.host == hand.to_ref) {
            sid.clone()
        } else if let Some(a) = self.agents.values().find(|a| wanted.len() > 2 && self.name_of(a).to_lowercase() == wanted) {
            a.key.clone()
        } else {
            String::new()
        };
        if hand.to.is_empty() && hand.to_name.is_empty() {
            let id = hand.to_ref.len() >= 16 && hand.to_ref.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            hand.to_name = if id { "another agent".into() } else { short(&hand.to_ref, 40) };
        }
    }

    fn name_of(&self, a: &Agent) -> String {
        if !a.lead {
            return if !a.name.is_empty() { a.name.clone() } else if a.workflow { "Workflow helper".into() } else { "Helper".into() };
        }
        let session = self.sessions.get(&a.sid).map_or("", |s| s.name.as_str());
        let name = [session, a.custom_title.as_str(), a.title.as_str()].into_iter().find(|n| !n.is_empty()).unwrap_or("Untitled session");
        // A copy of a copy is still a copy.
        match name.split_once(" (fork)") {
            Some((start, rest)) if rest.trim_matches([' ', '(', ')', 'f', 'o', 'r', 'k', '…']).is_empty() => format!("{start} (fork)"),
            _ => name.to_string(),
        }
    }

    // ---- what to show ------------------------------------------------------------------------

    fn show(&mut self, now: i64) -> Value {
        let mut hands = std::mem::take(&mut self.hands);
        hands.retain(|h| now - h.ts < RECENT);
        for hand in &mut hands {
            self.address(hand);
        }
        self.hands = hands;

        let mut busy: HashMap<&str, usize> = HashMap::new();
        let mut shown: Vec<&Agent> = Vec::new();
        for a in self.agents.values().filter(|a| !a.lead && a.read) {
            let done = self.state(a, now, 0).0.k == "done";
            if now - a.last.max(a.finished_at) > if done { DONE } else { RECENT } {
                continue;
            }
            shown.push(a);
            if !done {
                *busy.entry(a.parent.as_str()).or_default() += 1;
            }
        }
        let visible: HashSet<&str> = shown.iter().map(|a| a.key.as_str()).chain(self.sessions.keys().map(String::as_str)).collect();
        shown.extend(self.agents.values().filter(|a| a.lead));
        shown.sort_by(|a, b| (a.started, &a.key).cmp(&(b.started, &b.key)));

        let agents: Vec<Value> = shown
            .iter()
            .map(|a| {
                let (step, since, why) = self.state(a, now, busy.get(a.key.as_str()).copied().unwrap_or(0));
                let session = &self.sessions[&a.sid];
                let boss = if a.lead { "" } else if visible.contains(a.parent.as_str()) { &a.parent } else { &a.sid };
                let kind = if a.kind == "general-purpose" { "" } else { &a.kind };
                let mut view = json!({
                    "id": a.key, "sid": a.sid, "lead": a.lead, "name": self.name_of(a), "type": kind, "boss": boss,
                    "k": step.k, "w": step.w, "file": step.file, "dir": step.dir, "last_file": a.last_file, "why": why,
                    "since": since, "last": a.last, "start": if a.lead && session.started > 0 { session.started } else { a.started },
                    "asked": if a.lead { session.prompted.max(a.asked) } else { 0 },
                    "app": if session.app.is_empty() { &a.app } else { &session.app }, "plan": self.plan_of(a, session, now),
                });
                if a.lead {
                    view["pids"] = json!(session.pids);
                    view["cwd"] = json!(session.cwd);
                }
                view
            })
            .collect();
        let name = |key: &str| self.agents.get(key).map(|a| self.name_of(a));
        let hands: Vec<Value> = self
            .hands
            .iter()
            .rev()
            .take(60)
            .rev()
            .map(|h| {
                let to_name = name(&h.to).unwrap_or_else(|| if h.to_name.is_empty() { "Session".into() } else { h.to_name.clone() });
                json!({ "id": h.id, "ts": h.ts, "type": h.kind, "from": h.from, "to": h.to, "from_name": name(&h.from).unwrap_or("Session".into()), "to_name": to_name, "text": h.text, "failed": h.failed })
            })
            .collect();
        json!({ "now": now, "agents": agents, "hands": hands })
    }

    /// The checklist of an agent: its own, or else the helpers it gave the work to.
    fn plan_of(&self, a: &Agent, session: &Session, now: i64) -> Value {
        let asked = if a.lead { session.prompted.max(a.asked) } else { a.asked };
        let old = asked > a.plan.at && now - asked > LIST_OLD;
        let own = if old { Value::Null } else { a.plan.show() };
        if !own.is_null() && !a.plan.finished() {
            return own;
        }
        // Helpers that worked at about the same time, from the newest back.
        let mut all: Vec<(&Agent, bool, i64)> = self
            .agents
            .values()
            .filter(|h| !h.lead && h.read && h.sid == a.sid && h.parent == a.key && !h.stopped)
            .map(|h| (h, self.state(h, now, 0).0.k == "done"))
            .filter(|(h, done)| *done || now - h.last < RECENT)
            .map(|(h, done)| (h, done, if done { h.finished_at.max(h.last) } else { now }))
            .collect();
        all.sort_by_key(|(h, ..)| std::cmp::Reverse(h.started));
        let mut from = i64::MAX;
        all.retain(|(h, _, end)| {
            let near = from == i64::MAX || end + 10 * MIN >= from;
            if near {
                from = from.min(h.started);
            }
            near
        });
        if all.len() < 2 || all.iter().all(|(_, done, _)| *done) {
            return own;
        }
        plan::of_helpers(all.iter().rev().map(|(h, done, _)| (self.name_of(h), *done)).collect())
    }

    /// What an agent is doing, since when, and why it may be stuck.
    fn state(&self, a: &Agent, now: i64, helpers: usize) -> (Step, i64, &'static str) {
        let say = |k: &'static str, w: &str| Step { k, w: w.into(), ..Step::default() };
        let waiting = || say("wait", &if helpers == 1 { "Waiting for its helper".to_string() } else { format!("Waiting for its {helpers} helpers") });
        let session = &self.sessions[&a.sid];
        let quiet = now - a.last;
        if !a.lead && a.finished {
            return (say("done", if a.stopped { "Stopped" } else { "Finished" }), a.finished_at, "");
        }
        if !a.lead && a.stopped {
            return (say("done", "Stopped"), a.last, "");
        }
        // Helpers live in the program of their session. Was that started again since, then they are gone, however they ended.
        if !a.lead && a.last > 0 && a.last < session.started {
            return (say("done", "Closed"), a.last, "");
        }
        if a.lead {
            if ["wait", "input", "permission", "approv"].iter().any(|w| session.status.contains(w)) {
                return (say("you", "Waiting for you"), session.status_at, "");
            }
            let idle = session.status == "idle" && session.status_at >= a.last - 5000;
            if idle || a.stopped || (a.ended && quiet > 8000) {
                let since = a.last.max(session.status_at);
                if helpers > 0 {
                    return (waiting(), since, "");
                }
                let left = now - since.max(session.prompted) > IDLE;
                return (if left { say("idle", "Idle") } else { say("you", "Waiting for you") }, since, "");
            }
        }
        // A message on its way says less than the step next to it.
        let open = a.pending.iter().rev().find(|p| p.step.k != "hand").or(a.pending.last());
        if let Some(p) = open {
            let limit = match p.tool.as_str() {
                _ if p.step.k == "you" || p.step.k == "wait" => i64::MAX,
                "Bash" | "PowerShell" => 11 * MIN,
                _ => 6 * MIN,
            };
            if quiet > limit {
                return (Step { k: "stuck", w: "May be stuck".into(), ..p.step.clone() }, p.ts, "This step has given no answer since then. It may be slow, stuck, or waiting for your permission.");
            }
            return (p.step.clone(), p.ts, "");
        }
        if a.ended {
            if helpers > 0 {
                return (waiting(), a.last, "");
            }
            // Finished helpers are marked as such, so without the mark this one can still wake up.
            return (say("wait", "Waiting for a job or a message"), a.last, "");
        }
        if a.last > 0 && quiet > 6 * MIN {
            return (say("stuck", "May be stuck"), a.last, "Nothing has been written since then. Long thinking looks the same from outside.");
        }
        (say("think", if a.replied { "Thinking" } else { "Thinking about the next step" }), a.last.max(session.status_at.min(now)), "")
    }
}

impl Agent {
    /// True when the helper has just finished.
    fn read_meta(&mut self, now: i64) -> bool {
        let Some(file) = &self.file else { return false };
        let file = file.with_extension("meta.json");
        let Ok(time) = fs::metadata(&file).map(|m| modified(&m)) else { return false };
        if time == self.meta_time {
            return false;
        }
        let Some(o) = fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return false };
        self.meta_time = time;
        self.name = short(o["description"].as_str().unwrap_or(""), 70);
        self.kind = if o["isFork"] == true { "copy of its boss".into() } else { short(o["agentType"].as_str().unwrap_or(""), 40) };
        if let Some(parent) = o["parentAgentId"].as_str() {
            self.parent = format!("{}/{parent}", self.sid);
        }
        let before = self.finished;
        self.finished = o["finished"] == true;
        if self.finished && !before {
            self.finished_at = time.min(now);
        }
        if !self.finished && before {
            self.handed = false; // woken up again
        }
        self.finished && !before
    }

    fn read_new(&mut self, now: i64, news: &mut Vec<Hand>) {
        let Some(mut file) = self.file.as_ref().and_then(|f| File::open(f).ok()) else { return };
        let Ok(meta) = file.metadata() else { return };
        let size = meta.len();
        let from = self.pos + self.rest.len() as u64;
        let first = !self.read;
        if first || size < from || size - from > MAX_NEW {
            self.pending.clear();
            self.rest.clear();
            self.read_tail(&mut file, size, news);
        } else if size > from {
            let mut new = Vec::new();
            if file.seek(SeekFrom::Start(from)).is_ok() && file.take(size - from).read_to_end(&mut new).is_ok() {
                self.feed(&new, news);
            }
        }
        if first {
            self.read = true;
            self.begin(modified(&meta));
            if !self.lead && now - self.last < RECENT {
                let name = if self.name.is_empty() { "New task".to_string() } else { self.name.clone() };
                news.push(Hand { id: format!("task:{}", self.key), ts: self.started, kind: "task", from: self.parent.clone(), to: self.key.clone(), text: name, ..Hand::default() });
            }
        }
    }

    /// When an agent really began: the first date in its file.
    fn begin(&mut self, fallback: i64) {
        let mut start = Vec::new();
        if let Some(file) = self.file.as_ref().and_then(|f| File::open(f).ok()) {
            let _ = file.take(16 << 10).read_to_end(&mut start);
        }
        let at = find(&start, b"\"timestamp\":\"").map_or(0, |i| time_at(&start, i));
        self.started = if at > 0 { at } else if self.started > 0 { self.started } else { fallback };
    }

    /// First sight of a file: only its end. Further back when that holds few lines, because one
    /// picture can fill a whole megabyte.
    fn read_tail(&mut self, file: &mut File, size: u64, news: &mut Vec<Hand>) {
        let mut want = FIRST_TAIL;
        loop {
            let len = size.min(want);
            let mut end = Vec::with_capacity(len as usize);
            if file.seek(SeekFrom::Start(size - len)).is_err() || file.take(len).read_to_end(&mut end).is_err() {
                return;
            }
            let whole = len == size;
            let start = if whole { 0 } else { end.iter().position(|b| *b == b'\n').map_or(end.len(), |i| i + 1) };
            if !whole && want < MAX_TAIL && end.iter().filter(|b| **b == b'\n').count() < ENOUGH_LINES {
                want *= 2;
                continue;
            }
            self.pos = size - len + start as u64;
            self.last = 0;
            self.plan = Plan::default();
            self.feed(&end[start..], news);
            self.recall = !whole && !self.plan.whole;
            return;
        }
    }

    /// Finds a checklist that began before the end that was read. Goes back block by block to the
    /// last complete list, then follows what happened to it since.
    fn look_back(&mut self) {
        self.recall = false;
        let Some(mut file) = self.file.as_ref().and_then(|f| File::open(f).ok()) else { return };
        let (mut to, far) = (self.pos, self.pos.saturating_sub(LIST_BACK));
        let (mut found, mut half): (Vec<Value>, Vec<u8>) = (Vec::new(), Vec::new());
        'back: while to > far {
            let from = to.saturating_sub(LIST_BLOCK).max(far);
            let mut block = Vec::with_capacity((to - from) as usize + half.len());
            if file.seek(SeekFrom::Start(from)).is_err() || (&mut file).take(to - from).read_to_end(&mut block).is_err() {
                return;
            }
            block.append(&mut half);
            // The first line may have begun in the block before this one.
            let start = if from == 0 { 0 } else { block.iter().position(|b| *b == b'\n').map_or(block.len(), |i| i + 1) };
            for line in block[start..].rsplit(|b| *b == b'\n').filter(|l| l.len() < BIG_LINE && tells_plan(l)) {
                let Ok(o) = serde_json::from_slice::<Value>(line) else { continue };
                // The app also writes copies of what it sent, under other types.
                if (o["type"] != "assistant" && o["type"] != "user") || (self.lead && o["isSidechain"] == true) {
                    continue;
                }
                let begins = parts(&o).iter().any(|p| p["type"] == "tool_use" && plan::is_plan(p["name"].as_str().unwrap_or("")) && (p["input"]["items"].is_array() || p["input"]["todos"].is_array()));
                found.push(o);
                if begins {
                    break 'back;
                }
            }
            half = block[..start].to_vec();
            to = from;
        }
        let mut list = Plan::default();
        for o in found.iter().rev() {
            let ts = o["timestamp"].as_str().map_or(0, parse_time);
            for p in parts(o) {
                if p["type"] == "tool_use" {
                    list.take(p["name"].as_str().unwrap_or(""), &p["input"], ts);
                } else if p["type"] == "tool_result" {
                    list.created(answer(p), ts);
                }
            }
        }
        if self.asked > list.at {
            list.asked();
        }
        self.plan = list;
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
        // Bookkeeping: only titles matter.
        if let Some(rest) = line.strip_prefix(b"{\"type\":\"") {
            let kind = &rest[..rest.iter().position(|b| *b == b'"').unwrap_or(0)];
            if self.lead && (kind == b"custom-title" || kind == b"ai-title") && line.len() < 4000 {
                let o: Value = serde_json::from_slice(line).unwrap_or_default();
                if let Some(title) = o["customTitle"].as_str() {
                    self.custom_title = short(title, 70);
                } else if let Some(title) = o["aiTitle"].as_str() {
                    self.title = short(title, 70);
                }
                return;
            }
            if kind != b"user" && kind != b"assistant" {
                return;
            }
        }
        if line.len() > BIG_LINE && find(line, b"\"tool_result\"").is_some() && find(line, b"\"type\":\"assistant\"").is_none() {
            let ts = rfind(line, b"\"timestamp\":\"").map_or(0, |i| time_at(line, i));
            if ts == 0 {
                return;
            }
            const ID: &[u8] = b"\"tool_use_id\":\"";
            let mut at = 0;
            while let Some(i) = find(&line[at..], ID) {
                at += i + ID.len();
                let id: String = line[at..].iter().take(80).take_while(|b| **b != b'"').map(|b| *b as char).collect();
                self.result(&id, false, news);
            }
            self.seen(ts);
            (self.replied, self.ended) = (false, false);
            return;
        }
        let Ok(o) = serde_json::from_slice::<Value>(line) else { return };
        let user = o["type"] == "user";
        if (!user && o["type"] != "assistant") || !o["message"].is_object() || (self.lead && o["isSidechain"] == true) {
            return;
        }
        let ts = o["timestamp"].as_str().map_or(0, parse_time);
        if ts == 0 {
            return;
        }
        if let Some(from) = o["entrypoint"].as_str() {
            self.app = app_name(from);
        }
        self.seen(ts);
        let none = Vec::new();
        let parts = o["message"]["content"].as_array().unwrap_or(&none);
        (self.stopped, self.ended, self.replied) = (false, false, !user);
        if user {
            if o["interruptedBySystem"] == true || parts.iter().any(|p| p["text"].as_str().is_some_and(|t| t.starts_with("[Request interrupted by user"))) {
                self.stopped = true;
                self.ended = true;
                self.pending.clear();
                return;
            }
            let mut result = false;
            for p in parts.iter().filter(|p| p["type"] == "tool_result") {
                result = true;
                let id = p["tool_use_id"].as_str().unwrap_or("");
                if self.pending.iter().any(|x| x.id == id && x.tool == "TaskCreate") {
                    self.plan.created(answer(p), ts);
                }
                self.result(p["tool_use_id"].as_str().unwrap_or(""), failed(p), news);
            }
            if self.lead && !result && o["isMeta"] != true {
                self.asked = ts;
                self.plan.asked();
            }
            return;
        }
        for p in parts.iter().filter(|p| p["type"] == "tool_use") {
            let (Some(id), Some(tool)) = (p["id"].as_str(), p["name"].as_str()) else { continue };
            let step = words::step(tool, &p["input"]);
            if !step.file.is_empty() {
                self.last_file = step.file.clone();
            }
            self.plan.take(tool, &p["input"], ts);
            let hand = self.draft(id, tool, &p["input"], ts);
            self.pending.retain(|x| x.id != id);
            self.pending.push(Pending { id: id.into(), tool: tool.into(), ts, step, hand, sent: false });
        }
        self.ended = o["message"]["stop_reason"] == "end_turn" && self.pending.is_empty();
        // A helper that got an error for an answer has ended. Does it go on after all, then the next line says so.
        self.stopped = !self.lead && o["isApiErrorMessage"] == true;
    }

    fn seen(&mut self, ts: i64) {
        self.last = self.last.max(ts.min(now_ms() + 5000));
    }

    /// The hand-off a tool call makes, if any.
    fn draft(&self, id: &str, tool: &str, input: &Value, ts: i64) -> Option<Hand> {
        let hand = Hand { id: id.into(), ts, from: self.key.clone(), ..Hand::default() };
        let get = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str()).unwrap_or("").to_string();
        match tool {
            "SubagentHandback" => Some(Hand { kind: "report", to: self.parent.clone(), text: "Report handed in".into(), ..hand }),
            "TaskStop" => Some(Hand { kind: "stop", to_ref: get(&["task_id"]), text: "Asked to stop".into(), ..hand }),
            _ if tool == "SendMessage" || (tool.starts_with("mcp__ccd_session") && tool.ends_with("__send_message")) => {
                let summary = short(&get(&["summary"]), 110);
                Some(Hand { kind: "message", to_ref: get(&["to", "recipient", "session_id"]), text: if summary.is_empty() { "A message".into() } else { summary }, ..hand })
            }
            _ => None,
        }
    }

    fn result(&mut self, id: &str, bad: bool, news: &mut Vec<Hand>) {
        let Some(i) = self.pending.iter().position(|p| p.id == id) else { return };
        let done = self.pending.remove(i);
        if let Some(mut hand) = done.hand.filter(|_| !done.sent || bad) {
            hand.failed = bad;
            self.handed |= hand.kind == "report" && !bad;
            news.push(hand);
        }
    }

    /// When an agent starts several steps at once, their results are all written at the end. A
    /// message is on its way long before that, so wait only a moment for its result.
    fn hurry(&mut self, now: i64, news: &mut Vec<Hand>) {
        for p in self.pending.iter_mut().filter(|p| !p.sent && now - p.ts > 3000) {
            if let Some(hand) = &p.hand {
                p.sent = true;
                self.handed |= hand.kind == "report";
                news.push(hand.clone());
            }
        }
    }
}

// ---- small helpers ---------------------------------------------------------------------------

fn find_transcript(projects: &Path, sid: &str, cwd: &str) -> Option<PathBuf> {
    let name = format!("{sid}.jsonl");
    let folder: String = cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let usual = projects.join(folder).join(&name);
    if usual.is_file() {
        return Some(usual);
    }
    // The session has moved to another folder since it started.
    fs::read_dir(projects).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.is_file())
}

/// The words of a tool's answer.
fn answer(result: &Value) -> &str {
    result["content"].as_str().or_else(|| result["content"][0]["text"].as_str()).unwrap_or("")
}
fn parts(line: &Value) -> &[Value] {
    line["message"]["content"].as_array().map_or(&[], Vec::as_slice)
}
/// Could this line change a checklist? A quick look before the slow decoding.
fn tells_plan(line: &[u8]) -> bool {
    if find(line, b"\"tool_use\"").is_some() {
        return [&b"__update_plan\""[..], b"__wrap_up\"", b"\"TodoWrite\"", b"\"TaskUpdate\""].iter().any(|w| find(line, w).is_some());
    }
    line.len() < 8000 && find(line, b"\"Task #").is_some()
}

fn failed(result: &Value) -> bool {
    result["is_error"] == true || answer(result).trim_start().starts_with("{\"success\":false")
}

fn app_name(entrypoint: &str) -> String {
    match entrypoint {
        "claude-vscode" => "VS Code".into(),
        "claude-desktop" => "Desktop app".into(),
        "cli" => "Terminal".into(),
        e if e.starts_with("sdk") => "SDK".into(),
        e => short(e, 24),
    }
}

fn is_id(s: &str) -> bool {
    s.len() >= 8 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}
fn is_agent_id(s: &str) -> bool {
    s.len() == 17 && s.starts_with('a') && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).position(|w| w == what)
}
fn rfind(data: &[u8], what: &[u8]) -> Option<usize> {
    data.windows(what.len()).rposition(|w| w == what)
}
/// The time in `"timestamp":"…"`, which starts at `i`.
fn time_at(data: &[u8], i: usize) -> i64 {
    data.get(i + 13..i + 37).and_then(|t| std::str::from_utf8(t).ok()).map_or(0, parse_time)
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
pub fn modified(meta: &fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// "2026-12-26T10:11:12.345Z" in milliseconds, or 0.
pub fn parse_time(s: &str) -> i64 {
    let part = |from: usize, to: usize| s.get(from..to).and_then(|p| p.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d), Some(h), Some(min), Some(sec)) = (part(0, 4), part(5, 7), part(8, 10), part(11, 13), part(14, 16), part(17, 19)) else { return 0 };
    if !s.ends_with('Z') || !(1..=12).contains(&m) {
        return 0;
    }
    // Days since 1970, counting years from March so that leap days come last.
    let y = if m <= 2 { y - 1 } else { y };
    let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + day_of_year - 719_468;
    (days * 86400 + h * 3600 + min * 60 + sec) * 1000 + part(20, 23).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "11111111-2222-3333-4444-555555555555";
    const AID: &str = "a0123456789abcdef";

    fn iso(ms: i64) -> String {
        // Only used for times on one day, so counting from a fixed midnight is enough.
        let s = (ms - parse_time("2026-12-26T00:00:00.000Z")) / 1000;
        format!("2026-12-26T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, ms % 1000)
    }
    fn view<'a>(team: &'a Value, id: &str) -> &'a Value {
        team["agents"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap_or(&Value::Null)
    }
    fn append(file: &Path, line: &str) {
        use std::io::Write;
        fs::OpenOptions::new().append(true).create(true).open(file).unwrap().write_all(line.as_bytes()).unwrap();
    }

    #[test]
    fn reads_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00.000Z"), 0);
        assert_eq!(parse_time("2024-02-29T12:00:00.500Z"), 1_709_208_000_500);
        assert_eq!(parse_time("2026-12-26T10:11:12.345Z"), 1_798_279_872_345);
        assert_eq!(parse_time("not a time at all, no"), 0);
    }

    #[test]
    fn counts_helpers_when_there_is_no_list() {
        let now = parse_time("2026-12-26T12:00:00.000Z");
        let mut team = Team::default();
        team.sessions.insert(SID.into(), Session { status: "busy".into(), ..Session::default() });
        team.agents.insert(SID.into(), Agent { key: SID.into(), sid: SID.into(), lead: true, read: true, last: now, ..Agent::default() });
        let mut help = |name: &str, began: i64, ended: Option<i64>| {
            let end = ended.map(|m| now - m * MIN);
            let a = Agent { key: format!("{SID}/{name}"), sid: SID.into(), parent: SID.into(), name: name.into(), read: true, started: now - began * MIN, last: end.unwrap_or(now), finished: end.is_some(), finished_at: end.unwrap_or(0), ..Agent::default() };
            team.agents.insert(a.key.clone(), a);
        };
        help("Yesterday's job", 200, Some(180));
        help("Menu", 40, Some(20));
        help("Drawer", 25, None);
        help("Badges", 5, None);
        let plan = view(&team.show(now), SID)["plan"].clone();
        assert_eq!((plan["unit"].as_str(), plan["done"].as_i64(), plan["total"].as_i64(), plan["items"][0]["text"].as_str()), (Some("helpers"), Some(1), Some(3), Some("Menu")));
        // Its own list says more. One from before the last request is not shown.
        let lead = team.agents.get_mut(SID).unwrap();
        lead.plan.take("TodoWrite", &json!({ "todos": [{ "content": "Look", "status": "in_progress" }] }), now - 50 * MIN);
        assert_eq!(view(&team.show(now), SID)["plan"]["unit"], "steps");
        team.agents.get_mut(SID).unwrap().asked = now - 30 * MIN;
        assert_eq!(view(&team.show(now), SID)["plan"]["unit"], "helpers");
    }

    #[test]
    fn finds_a_checklist_that_began_long_ago() {
        let file = std::env::temp_dir().join(format!("squadron-list-{}.jsonl", std::process::id()));
        let ts = "2026-12-26T12:00:00.000Z";
        let line = |kind: &str, content: Value| json!({ "type": kind, "timestamp": ts, "message": { "content": content } }).to_string() + "\n";
        let call = |id: &str, name: &str, input: Value| line("assistant", json!([{ "type": "tool_use", "id": id, "name": name, "input": input }]));
        let list = "mcp__ccd_turn__update_plan";
        let step = |t: &str| json!({ "content": t, "status": "pending" });
        // An old list, the one that counts, and then more talk than is read at first.
        let talk = line("assistant", json!([{ "type": "text", "text": "word ".repeat(1500) }])).repeat(900);
        let text = [call("a", list, json!({ "items": [step("Old")] })), call("b", list, json!({ "items": [step("One"), step("Two"), step("Three")] })), call("c", list, json!({ "advance": true })), call("c", list, json!({ "advance": true })).replace("\"assistant\"", "\"api-request-blob\""), talk, call("d", list, json!({ "advance": true })), line("user", json!("one more thing"))].concat();
        assert!(text.len() as u64 > LIST_BLOCK);
        fs::write(&file, &text).unwrap();
        let mut agent = Agent { lead: true, file: Some(file.clone()), ..Agent::default() };
        let mut news = Vec::new();
        agent.read_new(parse_time(ts), &mut news);
        assert!(agent.recall);
        agent.look_back();
        let seen = agent.plan.show();
        assert_eq!((seen["total"].as_i64(), seen["done"].as_i64(), seen["items"][1]["s"].as_str()), (Some(3), Some(1), Some("now")));
        // Tasks that are made one at a time get their number from the answer.
        append(&file, &(call("e", "TaskCreate", json!({ "subject": "Ship" })) + &line("user", json!([{ "type": "tool_result", "tool_use_id": "e", "content": "Task #1 created successfully: Ship" }])) + &call("f", "TaskUpdate", json!({ "taskId": "1", "status": "in_progress" }))));
        agent.read_new(parse_time(ts), &mut news);
        let seen = agent.plan.show();
        assert_eq!((seen["total"].as_i64(), seen["items"][0]["text"].as_str(), seen["items"][0]["s"].as_str()), (Some(1), Some("Ship"), Some("now")));
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn helpers_that_are_gone_are_not_stuck() {
        let home = std::env::temp_dir().join(format!("squadron-runs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let own = home.join("projects").join("C--dev-app").join(SID);
        let (helpers, run) = (own.join("subagents"), own.join("subagents").join("workflows").join("wf_1"));
        for folder in [&run, &own.join("workflows"), &home.join("sessions")] {
            fs::create_dir_all(folder).unwrap();
        }
        let now = parse_time("2026-12-26T12:00:00.000Z");
        let session = |started: i64| {
            let o = json!({ "pid": 7, "sessionId": SID, "cwd": r"C:\dev\app", "name": "Boss", "status": "busy", "statusUpdatedAt": now, "updatedAt": now, "startedAt": started });
            fs::write(home.join("sessions").join("7.json"), o.to_string()).unwrap();
        };
        session(now - 80 * MIN);
        let line = |kind: &str, ts: i64, content: Value| json!({ "type": kind, "timestamp": iso(ts), "message": { "content": content } }).to_string() + "\n";
        append(&own.with_extension("jsonl"), &line("user", now - 70 * MIN, json!("go")));
        // Three in a workflow and one outside it, all quiet for twenty minutes after a step that was answered
        let quiet = now - 20 * MIN;
        for (folder, name) in [(&run, "a1"), (&run, "a2"), (&run, "a3"), (&helpers, "b1")] {
            let file = folder.join(format!("agent-{name}.jsonl"));
            append(&file, &line("assistant", quiet - 1000, json!([{ "type": "tool_use", "id": "t", "name": "StructuredOutput", "input": {} }])));
            append(&file, &line("user", quiet, json!([{ "type": "tool_result", "tool_use_id": "t", "content": "ok" }])));
        }
        let mut team = Team { home: home.clone(), ..Team::default() };
        team.follow(vec![7]);
        let kinds = |team: &mut Team| {
            let seen = team.read_at(now);
            ["a1", "a2", "a3", "b1"].map(|n| seen["agents"].as_array().unwrap().iter().find(|a| a["id"] == format!("{SID}/{n}")).map_or("-".to_string(), |a| format!("{} {}", a["k"].as_str().unwrap(), a["w"].as_str().unwrap())))
        };
        assert_eq!(kinds(&mut team), ["stuck May be stuck"; 4]);
        // One hands in its result. A half-written line counts once it is whole.
        let journal = run.join("journal.jsonl");
        append(&journal, "{\"type\":\"started\",\"agentId\":\"a2\"}\n{\"type\":\"result\",\"agentId\":\"a1\",\"result\":{}}\n{\"type\":\"result\",\"agen");
        assert_eq!(kinds(&mut team), ["done Finished", "stuck May be stuck", "stuck May be stuck", "stuck May be stuck"]);
        append(&journal, "tId\":\"a2\",\"result\":{}}\n");
        assert_eq!(kinds(&mut team)[1], "done Finished");
        // The workflow is over, so the third one is as well
        fs::write(own.join("workflows").join("wf_1.json"), "{}").unwrap();
        assert_eq!(kinds(&mut team), ["done Finished", "done Finished", "done Stopped", "stuck May be stuck"]);
        // The program was started again since: whatever was still open in it is gone
        session(now - 10 * MIN);
        assert_eq!(kinds(&mut team)[3], "done Closed");
        fs::remove_dir_all(&home).unwrap();
    }
    #[test]
    fn follows_a_session_and_its_helper() {
        let home = std::env::temp_dir().join(format!("squadron-team-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let project = home.join("projects").join("C--dev-app");
        let helpers = project.join(SID).join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        fs::create_dir_all(home.join("sessions")).unwrap();
        let now = parse_time("2026-12-26T12:00:00.000Z");
        let session = |status: &str, at: i64| {
            let o = json!({ "pid": 7, "sessionId": SID, "cwd": r"C:\dev\app", "name": "Fix login", "status": status, "statusUpdatedAt": at, "updatedAt": at, "entrypoint": "cli", "startedAt": now - 60_000 });
            fs::write(home.join("sessions").join("7.json"), o.to_string()).unwrap();
        };
        let lead = project.join(format!("{SID}.jsonl"));
        let line = |kind: &str, ts: i64, content: Value, stop: &str| {
            json!({ "parentUuid": null, "type": kind, "timestamp": iso(ts), "message": { "content": content, "stop_reason": stop } }).to_string() + "\n"
        };
        session("busy", now);
        append(&lead, &line("user", now - 5000, json!("please, password=zebra"), ""));
        append(&lead, &line("assistant", now - 4000, json!([{ "type": "tool_use", "id": "t1", "name": "Edit", "input": { "file_path": r"C:\dev\app\src\login.ts", "new_string": "zebra" } }]), "tool_use"));

        let mut team = Team { home: home.clone(), ..Team::default() };
        team.follow(vec![7, 8]);
        let seen = team.read_at(now);
        let v = view(&seen, SID);
        assert_eq!((v["name"].as_str(), v["k"].as_str(), v["file"].as_str(), v["app"].as_str()), (Some("Fix login"), Some("edit"), Some("login.ts"), Some("Terminal")));
        assert_eq!(v["pids"], json!([7]));
        assert!(!seen.to_string().contains("zebra"));

        // A half-written line waits for its other half.
        let rest = line("user", now - 3000, json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "ok" }]), "");
        append(&lead, &rest[..40]);
        assert_eq!(view(&team.read_at(now), SID)["k"], "edit");
        append(&lead, &rest[40..]);
        assert_eq!(view(&team.read_at(now), SID)["k"], "think");

        // A helper starts, and its session waits for it.
        let helper = helpers.join(format!("agent-{AID}.jsonl"));
        let card = helpers.join(format!("agent-{AID}.meta.json"));
        fs::write(&card, json!({ "agentType": "Explore", "description": "Look around", "toolUseId": "t2" }).to_string()).unwrap();
        append(&helper, &line("assistant", now - 2000, json!([{ "type": "tool_use", "id": "h1", "name": "Bash", "input": { "command": "npm test" } }]), "tool_use"));
        append(&lead, &line("assistant", now - 2000, json!([{ "type": "text", "text": "ok" }]), "end_turn"));
        session("idle", now);
        team.searched = None;
        let seen = team.read_at(now);
        let id = format!("{SID}/{AID}");
        assert_eq!((view(&seen, &id)["name"].as_str(), view(&seen, &id)["k"].as_str(), view(&seen, &id)["boss"].as_str()), (Some("Look around"), Some("test"), Some(SID)));
        assert_eq!(view(&seen, SID)["w"], "Waiting for its helper");
        assert_eq!((seen["hands"][0]["type"].as_str(), seen["hands"][0]["to_name"].as_str()), (Some("task"), Some("Look around")));

        // The helper sends a message that fails, then finishes.
        append(&helper, &line("assistant", now - 1500, json!([{ "type": "tool_use", "id": "h2", "name": "SendMessage", "input": { "to": "main", "summary": "Halfway", "message": "zebra" } }]), "tool_use"));
        append(&helper, &line("user", now - 1400, json!([{ "type": "tool_result", "tool_use_id": "h2", "is_error": true, "content": "no" }]), ""));
        let seen = team.read_at(now);
        assert_eq!((seen["hands"][1]["text"].as_str(), seen["hands"][1]["to"].as_str(), seen["hands"][1]["failed"].as_bool()), (Some("Halfway"), Some(SID), Some(true)));
        std::thread::sleep(Duration::from_millis(30));
        fs::write(&card, json!({ "agentType": "Explore", "description": "Look around", "finished": true }).to_string()).unwrap();
        // The card's date is the real one, so look from there.
        let real = modified(&fs::metadata(&card).unwrap());
        let seen = team.read_at(real);
        assert_eq!(team.agents[&id].finished, true);
        assert!(seen["hands"].as_array().unwrap().iter().any(|h| h["type"] == "report" && h["text"] == "Result is in"));

        // Left alone for hours: no longer asks for attention.
        team.agents.remove(&id);
        assert_eq!(view(&team.read_at(now + 60_000), SID)["k"], "you");
        assert_eq!(view(&team.read_at(now + 4 * 60 * MIN), SID)["k"], "idle");
        // Closed: gone.
        team.follow(vec![]);
        assert_eq!(team.read_at(now)["agents"], json!([]));
        fs::remove_dir_all(&home).unwrap();
    }
}
