//! How much of a plan's usage limit is gone, from what the tools save on this PC themselves:
//!
//!   ~/.claude.json                      Claude Code's own copy of the numbers behind /usage
//!   ~/.codex/sessions/…/rollout-….jsonl  ChatGPT's agents write theirs next to every answer
//!
//! Nothing is asked of Anthropic or OpenAI, so this costs no tokens. ~/.claude.json also holds account details and
//! settings: only the usage part is taken from it, and the rest is dropped as it is read. Neither file is documented,
//! so anything that looks different from what is expected here shows nothing rather than a guess.

use crate::desktop::{folder_from, home};
use crate::sessions::{modified, parse_time};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Claude Code only saves a new number every few minutes, so it should not also wait here.
const CLAUDE_EVERY: Duration = Duration::from_secs(2);
const EVERY: Duration = Duration::from_secs(10);
const WALK: Duration = Duration::from_secs(60);
const NEWEST: usize = 12; // chats of ChatGPT to look in
const TAIL: u64 = 512 << 10;
const MAX_FILE: u64 = 32 << 20;

/// One window of a plan: the last five hours, or the week.
#[derive(Clone, Debug, PartialEq)]
struct Limit {
    tool: &'static str,
    window: String,
    used: f64,
    /// When it starts again, and when the tool saved the number.
    resets: i64,
    saved: i64,
}

#[derive(Default)]
pub struct Limits {
    claude: PathBuf,
    chatgpt: PathBuf,
    looked_claude: Option<Instant>,
    looked: Option<Instant>,
    walked: Option<Instant>,
    claude_time: i64,
    from_claude: Vec<Limit>,
    files: Vec<PathBuf>,
    /// How long each chat was, and the limits that stood last in it.
    seen: HashMap<PathBuf, (u64, Vec<Limit>)>,
}

impl Limits {
    pub fn new() -> Self {
        let claude = folder_from("CLAUDE_CONFIG_DIR").or_else(home).map(|h| h.join(".claude.json"));
        let chatgpt = folder_from("CODEX_HOME").or_else(|| home().map(|h| h.join(".codex"))).map(|h| h.join("sessions"));
        Limits { claude: claude.unwrap_or_default(), chatgpt: chatgpt.unwrap_or_default(), ..Limits::default() }
    }

    /// The limits, in the same shape as those from hook.rs, and the names of those that started again since their last number.
    pub fn read(&mut self, now: i64) -> (Vec<Value>, Vec<String>) {
        if self.looked_claude.is_none_or(|t| t.elapsed() >= CLAUDE_EVERY) {
            self.looked_claude = Some(Instant::now());
            self.read_claude();
        }
        if self.looked.is_none_or(|t| t.elapsed() >= EVERY) {
            self.looked = Some(Instant::now());
            self.read_chatgpt();
        }
        let newest = self.seen.values().map(|(_, l)| l).max_by_key(|l| l.first().map_or(0, |l| l.saved));
        show(self.from_claude.iter().chain(newest.into_iter().flatten()), now)
    }

    fn read_claude(&mut self) {
        let Ok(meta) = fs::metadata(&self.claude) else { return self.from_claude.clear() };
        let time = modified(&meta);
        if time == self.claude_time || meta.len() > MAX_FILE {
            return;
        }
        // Claude may be writing it right now, so it gets a few tries. The last numbers stay until it can be read again.
        let found = (0..4).find_map(|n| {
            std::thread::sleep(Duration::from_millis(n * 25));
            claude(&fs::read(&self.claude).ok()?)
        });
        if let Some(found) = found {
            self.claude_time = time;
            // Every open session writes this file, and some still hold an older number.
            let saved = |l: &[Limit]| l.first().map(|l| l.saved);
            if saved(&found).is_none() || saved(&found) >= saved(&self.from_claude) {
                self.from_claude = found;
            }
        }
    }

    fn read_chatgpt(&mut self) {
        if self.walked.is_none_or(|t| t.elapsed() >= WALK) {
            self.walked = Some(Instant::now());
            let inside = |p: PathBuf| fs::read_dir(p).into_iter().flatten().flatten();
            let days = inside(self.chatgpt.clone()).flat_map(|y| inside(y.path())).flat_map(|m| inside(m.path()));
            let chats = days.flat_map(|d| inside(d.path())).map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl"));
            // Asked file by file: the dates in a folder's own list stay old while a chat is being written.
            let mut all: Vec<(i64, PathBuf)> = chats.filter_map(|p| Some((modified(&fs::metadata(&p).ok()?), p))).collect();
            all.sort_by(|a, b| b.cmp(a));
            self.files = all.into_iter().take(NEWEST).map(|(_, p)| p).collect();
            let files = &self.files;
            self.seen.retain(|p, _| files.contains(p));
        }
        for path in &self.files {
            let Ok(size) = fs::metadata(path).map(|m| m.len()) else { continue };
            let old = self.seen.get(path);
            if old.is_some_and(|(was, _)| *was == size) {
                continue;
            }
            // An answer longer than the part that is read keeps the numbers from before it.
            let kept = old.map(|(_, l)| l.clone()).unwrap_or_default();
            let found = tail(path, size).map(|text| chatgpt(&text)).filter(|l| !l.is_empty()).unwrap_or(kept);
            self.seen.insert(path.clone(), (size, found));
        }
    }
}

fn show<'a>(limits: impl Iterator<Item = &'a Limit>, now: i64) -> (Vec<Value>, Vec<String>) {
    let (mut rows, mut fresh) = (Vec::new(), Vec::new());
    for l in limits {
        let name = format!("{} {}", l.tool, l.window);
        if l.resets <= now {
            fresh.push(name);
        } else {
            rows.push(json!({ "name": name, "tool": l.tool, "window": l.window, "used": l.used, "resets": "", "resets_at": l.resets, "last": l.saved }));
        }
    }
    (rows, fresh)
}

fn tail(path: &Path, size: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut data = Vec::new();
    file.take(TAIL).read_to_end(&mut data).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// The only part of ~/.claude.json that is kept.
#[derive(Deserialize)]
struct Saved {
    #[serde(rename = "cachedUsageUtilization")]
    usage: Option<Value>,
}

/// None: this is not the whole file.
fn claude(text: &[u8]) -> Option<Vec<Limit>> {
    let Some(usage) = serde_json::from_slice::<Saved>(text).ok()?.usage else { return Some(Vec::new()) };
    let saved = usage["fetchedAtMs"].as_i64().unwrap_or(0);
    let one = |window: &str, used: &Value, resets: &Value| {
        // Nothing used yet has no time to start again.
        let resets = parse_time(&resets.as_str()?.replace("+00:00", "Z"));
        let used = used.as_f64().filter(|n| n.is_finite())?;
        (saved > 0 && resets > 0).then(|| Limit { tool: "Claude", window: window.into(), used: used.clamp(0.0, 100.0), resets, saved })
    };
    let all = &usage["utilization"];
    let mut found: Vec<Limit> = [("5 hours", "five_hour"), ("weekly", "seven_day")].iter().filter_map(|(window, key)| one(window, &all[key]["utilization"], &all[key]["resets_at"])).collect();
    // A model with a limit of its own only matters once it is used.
    for l in all["limits"].as_array().into_iter().flatten().filter(|l| l["percent"].as_f64().is_some_and(|p| p > 0.0)) {
        if let Some(model) = l["scope"]["model"]["display_name"].as_str() {
            found.extend(one(&format!("weekly, {}", crate::words::short(model, 20)), &l["percent"], &l["resets_at"]));
        }
    }
    Some(found)
}

/// The last limits in a part of a chat.
fn chatgpt(text: &str) -> Vec<Limit> {
    for line in text.lines().rev().filter(|l| l.contains("\"rate_limits\":{")) {
        let Ok(o) = serde_json::from_str::<Value>(line) else { continue };
        let (saved, all) = (parse_time(o["timestamp"].as_str().unwrap_or("")), &o["payload"]["rate_limits"]);
        // Other ids are for separate features, not for the plan.
        if saved == 0 || all["limit_id"].as_str().is_some_and(|id| id != "codex") {
            continue;
        }
        let one = |l: &Value| {
            let minutes = l["window_minutes"].as_i64()?;
            let window = match minutes {
                10_080 => "weekly".into(),
                m if m % 1440 == 0 => format!("{} days", m / 1440),
                m => format!("{} hours", (m + 30) / 60),
            };
            Some(Limit { tool: "ChatGPT", window, used: l["used_percent"].as_f64()?.clamp(0.0, 100.0), resets: l["resets_at"].as_i64()? * 1000, saved })
        };
        let mut found: Vec<Limit> = [&all["primary"], &all["secondary"]].into_iter().filter_map(one).collect();
        if !found.is_empty() {
            found.sort_by_key(|l| l.window == "weekly");
            return found;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_666_000_000; // December 30, 2026

    #[test]
    fn reads_only_the_usage_of_claude() {
        let file = json!({ "oauthAccount": { "emailAddress": "someone@example.com" }, "cachedUsageUtilization": { "fetchedAtMs": NOW, "accountUuid": "secret-id", "utilization": {
            "five_hour": { "utilization": 0, "resets_at": null }, "seven_day": { "utilization": 40, "resets_at": "2027-01-02T22:00:00+00:00" },
            "limits": [{ "kind": "weekly_scoped", "percent": 7, "resets_at": "2027-01-02T22:00:00+00:00", "scope": { "model": { "display_name": "Fable" } } }, { "kind": "weekly_scoped", "percent": 0, "scope": { "model": { "display_name": "Other" } } }] } } });
        let text = file.to_string();
        let found = claude(text.as_bytes()).unwrap();
        let (rows, fresh) = show(found.iter(), NOW + 1);
        assert_eq!(rows.iter().map(|r| (r["name"].as_str().unwrap(), r["used"].as_f64().unwrap())).collect::<Vec<_>>(), [("Claude weekly", 40.0), ("Claude weekly, Fable", 7.0)]);
        assert_eq!((rows[0]["resets_at"].as_i64(), rows[0]["last"].as_i64(), fresh.len()), (Some(parse_time("2027-01-02T22:00:00Z")), Some(NOW), 0));
        let shown = json!(rows).to_string();
        assert!(!shown.contains("example.com") && !shown.contains("secret-id"));
        // After it starts again the old number says nothing.
        let (rows, fresh) = show(found.iter(), parse_time("2027-01-02T22:00:01Z"));
        assert_eq!((rows.len(), fresh[0].as_str()), (0, "Claude weekly"));
        // Half a file is not an answer, and a file without the numbers is one.
        assert!(claude(&text.as_bytes()[..60]).is_none());
        assert_eq!(claude(b"{\"theme\":\"dark\"}"), Some(Vec::new()));
        assert_eq!(claude(b"{\"cachedUsageUtilization\":{\"utilization\":\"new\"}}"), Some(Vec::new()));
    }

    #[test]
    fn reads_the_last_limits_of_chatgpt() {
        let line = |time: &str, id: &str, used: f64| json!({ "timestamp": time, "type": "event_msg", "payload": { "type": "token_count", "rate_limits": { "limit_id": id,
            "primary": { "used_percent": used, "window_minutes": 10080, "resets_at": 1_799_261_796 }, "secondary": { "used_percent": 3.0, "window_minutes": 300, "resets_at": 1_798_670_000 } } } }).to_string();
        let text = [r#"cut off "rate_limits":{"#.to_string(), line("2026-12-30T10:00:00Z", "codex", 12.0), line("2026-12-30T11:00:00Z", "codex", 15.0), line("2026-12-30T11:00:01Z", "other", 99.0), "{\"timestamp\"".into()].join("\n");
        let found = chatgpt(&text);
        assert_eq!(found.iter().map(|l| (l.window.as_str(), l.used)).collect::<Vec<_>>(), [("5 hours", 3.0), ("weekly", 15.0)]);
        assert_eq!((found[1].resets, found[1].saved), (1_799_261_796_000, parse_time("2026-12-30T11:00:00Z")));
        assert!(chatgpt("{}\nno limits here").is_empty());
    }

    #[test]
    fn follows_the_files_as_they_change() {
        let root = std::env::temp_dir().join(format!("squadron-limits-{}", std::process::id()));
        let day = root.join("sessions/2026/12/30");
        fs::create_dir_all(&day).unwrap();
        let line = |time: &str, used: u32| format!("{{\"timestamp\":\"{time}\",\"payload\":{{\"rate_limits\":{{\"primary\":{{\"used_percent\":{used},\"window_minutes\":10080,\"resets_at\":1799261796}},\"secondary\":null}}}}}}\n");
        fs::write(day.join("rollout-a.jsonl"), line("2026-12-30T10:00:00Z", 12)).unwrap();
        fs::write(day.join("rollout-b.jsonl"), line("2026-12-30T09:00:00Z", 50)).unwrap();
        let mut all = Limits { claude: root.join("none.json"), chatgpt: root.join("sessions"), ..Limits::default() };
        assert_eq!(all.read(NOW).0[0]["used"], 12.0);
        fs::write(day.join("rollout-a.jsonl"), line("2026-12-30T10:00:00Z", 12) + &line("2026-12-30T10:05:00Z", 20)).unwrap();
        all.looked = None;
        assert_eq!(all.read(NOW).0[0]["used"], 20.0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn keeps_the_newest_number_of_claude() {
        let file = std::env::temp_dir().join(format!("squadron-usage-{}.json", std::process::id()));
        let mut limits = Limits { claude: file.clone(), ..Limits::default() };
        let mut used = |saved: i64, used: i64, whole: bool| {
            let text = format!(r#"{{"cachedUsageUtilization":{{"fetchedAtMs":{saved},"utilization":{{"five_hour":{{"utilization":{used},"resets_at":"2026-12-31T04:10:00+00:00"}}}}}}}}"#);
            fs::write(&file, if whole { &text[..] } else { &text[..40] }).unwrap();
            limits.claude_time = 0;
            limits.read_claude();
            limits.from_claude.first().map(|l| l.used)
        };
        assert_eq!(used(NOW, 20, true), Some(20.0));
        assert_eq!(used(NOW - 5, 19, true), Some(20.0), "another session wrote an older one");
        assert_eq!(used(NOW + 5, 30, false), Some(20.0), "half a file");
        assert_eq!(used(NOW + 5, 30, true), Some(30.0));
        let _ = fs::remove_file(&file);
    }
}
