//! The way in for other tools: any AI, script or app on this PC can say what it is doing,
//! and it shows up as an agent. It can also say how much of a usage limit is gone.
//!
//! Reports are only words to show. Nothing in them is ever run or opened.

use crate::plan::Plan;
use crate::words::short;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

const MINUTE: i64 = 60_000;
/// Reports without news for this long are dropped, unless the tool asked for longer.
const USUAL: i64 = 10;
const LONGEST: i64 = 24 * 60;
/// Finished work stays in view for a while.
const DONE: i64 = 5 * MINUTE;
const MOST: usize = 200;

pub const HELP: &str = include_str!("hook.md");

struct Report {
    name: String,
    tool: String,
    project: String,
    parent: String,
    /// The id of its Claude Code or Codex chat, if it is one.
    session: String,
    k: &'static str,
    doing: String,
    why: String,
    plan: Plan,
    start: i64,
    since: i64,
    last: i64,
    until: i64,
}

struct Usage {
    used: f64,
    resets: String,
    last: i64,
    until: i64,
}

#[derive(Default)]
pub struct Reports {
    agents: BTreeMap<String, Report>,
    usage: BTreeMap<String, Usage>,
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The state a tool gives, as one of the kinds the window can draw, and plain words for it.
fn kind(status: &str, activity: &str) -> Option<(&'static str, &'static str)> {
    let status = status.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    Some(match status.as_str() {
        "" | "working" | "running" | "busy" | "active" => match activity {
            "edit" => ("edit", "Editing"),
            "test" => ("test", "Testing"),
            "read" => ("read", "Reading"),
            "web" => ("web", "On the web"),
            "think" => ("think", "Thinking"),
            _ => ("run", "Working"),
        },
        "waiting" => ("wait", "Waiting"),
        "needs_you" | "needs_input" | "blocked" => ("you", "Needs you"),
        "stuck" | "error" | "failed" => ("stuck", "May be stuck"),
        "idle" => ("idle", "Quiet"),
        "done" | "finished" | "stopped" | "complete" | "completed" => ("done", "Done"),
        _ => return None,
    })
}

impl Reports {
    /// Takes one report: an agent, usage limits, or both.
    pub fn take(&mut self, input: &Value, now: i64) -> Result<Value, String> {
        let word = |v: &Value, key: &str, most: usize| short(v[key].as_str().unwrap_or(""), most);
        // Ids and folders are kept letter for letter, because they are compared.
        let exact = |key: &str, most: usize| input[key].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(most).collect::<String>().trim().to_string();
        let minutes = input["minutes"].as_i64().unwrap_or(USUAL).clamp(1, LONGEST);
        let limits = input["limits"].as_array().cloned().unwrap_or_default();
        let id = exact("id", 80);
        if id.is_empty() && limits.is_empty() {
            return Err("Send an id for the agent, or a list of limits. GET /hook explains how.".into());
        }
        self.tidy(now);
        // Everything is checked first, so a report with a mistake changes nothing.
        let mut usage = Vec::new();
        for limit in limits.iter().take(20) {
            let name = word(limit, "name", 40);
            let Some(used) = limit["used"].as_f64().filter(|n| n.is_finite() && !name.is_empty()) else {
                return Err("Each limit needs a name and used, a number from 0 to 100.".into());
            };
            // Usage changes slowly, so it is kept for longer.
            let kept = input["minutes"].as_i64().map_or(6 * 60, |_| minutes);
            usage.push((name, Usage { used: used.clamp(0.0, 100.0), resets: word(limit, "resets", 40), last: now, until: now + kept * MINUTE }));
        }
        if !id.is_empty() {
            let status = input["status"].as_str().unwrap_or("");
            let Some((k, usual)) = kind(status, input["activity"].as_str().unwrap_or("")) else {
                return Err("status can be working, waiting, needs you, stuck, idle or done.".into());
            };
            if !self.agents.contains_key(&id) && self.agents.len() >= MOST {
                return Err(format!("There are already {MOST} reported agents."));
            }
            let old = self.agents.remove(&id);
            // Steps are remembered like the name, until the work is finished and new work begins.
            let mut plan = old.as_ref().filter(|o| o.k != "done" || k == "done").map(|o| o.plan.clone()).unwrap_or_default();
            if let Some(steps) = input["steps"].as_array() {
                plan.set(steps);
            }
            let keep = |key: &str, most: usize, old: Option<String>| Some(word(input, key, most)).filter(|s| !s.is_empty()).or(old).unwrap_or_default();
            let session = Some(exact("session", 80)).filter(|s| !s.is_empty()).or(old.as_ref().map(|o| o.session.clone())).unwrap_or_default();
            let (name, tool, project, parent, was, start, since) = match old {
                Some(o) if o.k != "done" || k == "done" => (Some(o.name), Some(o.tool), Some(o.project), Some(o.parent), Some((o.k, o.doing)), o.start, o.since),
                Some(o) => (Some(o.name), Some(o.tool), Some(o.project), Some(o.parent), None, now, now),
                None => (None, None, None, None, None, now, now),
            };
            let doing = Some(word(input, "doing", 90)).filter(|s| !s.is_empty()).unwrap_or(usual.into());
            let since = if was == Some((k, doing.clone())) { since } else { now };
            let name = Some(keep("name", 70, name)).filter(|s| !s.is_empty()).unwrap_or_else(|| id.clone());
            let report = Report { name, tool: keep("tool", 30, tool), project: Some(exact("project", 260)).filter(|s| !s.is_empty()).or(project).unwrap_or_default(), parent: Some(exact("parent", 80)).filter(|s| !s.is_empty()).or(parent).unwrap_or_default(), session, k, doing, why: word(input, "why", 160), plan, start, since, last: now, until: now + if k == "done" { DONE } else { minutes * MINUTE } };
            self.agents.insert(id, report);
        }
        self.usage.extend(usage);
        while self.usage.len() > 20 {
            self.usage.pop_first();
        }
        Ok(json!({ "ok": true }))
    }

    fn tidy(&mut self, now: i64) {
        self.agents.retain(|_, r| r.until > now);
        self.usage.retain(|_, u| u.until > now);
    }

    /// The agent at the top, following `parent`. A circle or an unknown parent ends the search.
    fn lead<'a>(&'a self, id: &'a str) -> &'a str {
        let mut at = id;
        for _ in 0..8 {
            match self.agents.get(at).map(|r| r.parent.as_str()) {
                Some(p) if p != id && self.agents.contains_key(p) => at = p,
                _ => return at,
            }
        }
        id
    }

    /// The same shape as the agents that sessions.rs finds.
    pub fn show(&mut self, now: i64) -> Vec<Value> {
        self.tidy(now);
        self.agents
            .iter()
            .map(|(id, r)| {
                let top = self.lead(id);
                let lead = top == id;
                let boss = if lead { String::new() } else { format!("r:{}", r.parent) };
                json!({
                    "id": format!("r:{id}"), "sid": format!("r:{top}"), "lead": lead, "boss": boss, "name": r.name, "type": "", "agent": if r.tool.is_empty() { "Other" } else { &r.tool },
                    "folder": r.project, "k": r.k, "w": r.doing, "session": r.session, "hangar": id.strip_prefix("hangar-").and_then(crate::partner::chat), "file": "", "dir": "", "last_file": "", "why": r.why, "since": r.since, "last": r.last, "start": r.start, "asked": 0, "app": r.tool, "plan": r.plan.show(),
                })
            })
            .collect()
    }

    pub fn usage(&mut self, now: i64) -> Vec<Value> {
        self.tidy(now);
        self.usage.iter().map(|(name, u)| json!({ "name": name, "used": u.used, "resets": u.resets, "last": u.last })).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_reported_agent() {
        let mut all = Reports::default();
        all.take(&json!({ "id": "a", "name": "Nightly", "tool": "Gemini", "project": "C:/dev/shop", "status": "working", "doing": "Running tests", "activity": "test" }), 1000).unwrap();
        all.take(&json!({ "id": "b", "parent": "a", "status": "needs you" }), 2000).unwrap();
        // A later report only has to say what changed.
        all.take(&json!({ "id": "a", "doing": "Writing the report" }), 3000).unwrap();
        let seen = all.show(4000);
        assert_eq!((seen[0]["name"].as_str(), seen[0]["agent"].as_str(), seen[0]["w"].as_str(), seen[0]["start"].as_i64(), seen[0]["since"].as_i64()), (Some("Nightly"), Some("Gemini"), Some("Writing the report"), Some(1000), Some(3000)));
        assert_eq!((seen[1]["lead"].as_bool(), seen[1]["sid"].as_str(), seen[1]["boss"].as_str(), seen[1]["k"].as_str()), (Some(false), Some("r:a"), Some("r:a"), Some("you")));
        all.take(&json!({ "id": "a", "steps": [{ "text": "Build", "status": "done" }, { "text": "Upload", "status": "doing" }, "Tell everyone"] }), 3000).unwrap();
        all.take(&json!({ "id": "a", "doing": "Writing the report" }), 3000).unwrap();
        let plan = &all.show(4000)[0]["plan"];
        assert_eq!((plan["percent"].as_i64(), plan["items"][1]["s"].as_str(), plan["items"][2]["text"].as_str()), (Some(33), Some("now"), Some("Tell everyone")));
        // Finished work goes after five minutes, and silence after ten.
        all.take(&json!({ "id": "b", "status": "done" }), 5000).unwrap();
        assert_eq!(all.show(5000 + DONE).len(), 1);
        assert_eq!(all.show(3000 + 10 * MINUTE).len(), 0);
    }

    #[test]
    fn refuses_reports_it_cannot_read() {
        let mut all = Reports::default();
        assert!(all.take(&json!({}), 0).is_err());
        assert!(all.take(&json!({ "id": "a", "status": "dancing" }), 0).is_err());
        assert!(all.take(&json!({ "id": "a", "limits": [{ "name": "Weekly" }] }), 0).is_err());
        assert!(all.show(1).is_empty());
        // Parents in a circle still come out, each on its own or under the other.
        all.take(&json!({ "id": "a", "parent": "b" }), 0).unwrap();
        all.take(&json!({ "id": "b", "parent": "a" }), 0).unwrap();
        assert_eq!(all.show(1).len(), 2);
        for i in 0..MOST + 5 {
            let _ = all.take(&json!({ "id": format!("n{i}") }), 0);
        }
        assert_eq!(all.show(1).len(), MOST);
    }

    #[test]
    fn keeps_usage_limits() {
        let mut all = Reports::default();
        all.take(&json!({ "limits": [{ "name": "Weekly", "used": 140, "resets": "Monday" }] }), 0).unwrap();
        assert_eq!(all.usage(MINUTE)[0]["used"], 100.0);
        assert!(all.usage(7 * 60 * MINUTE).is_empty());
    }
}
