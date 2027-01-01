//! How many tokens the agents on this PC used in the last 30 days, and what those would have cost on the API.
//! Claude Code and ChatGPT write these numbers in the files of each chat. Only the numbers, the time and the name of
//! the model are taken, never the text. The first count reads a month of chats slowly in the background. After that
//! only what is new gets read, as tokens.json remembers how far each file was.

use crate::desktop::{folder_from, home};
use crate::sessions::{modified, now_ms, parse_time};
use memchr::{memchr, memmem, memrchr};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{hash_map::Entry, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(60);
const CHUNK: usize = 4 << 20;
const HOUR: i64 = 3_600_000;
const DAYS: i64 = 30;
/// Older numbers are dropped. A copy of a chat can still repeat an answer from some weeks ago.
const KEPT_HOURS: i64 = 62 * 24;
const TOOLS: [&str; 2] = ["Claude", "ChatGPT"];

/// Dollars for a million tokens: new input, input from the cache, output. From platform.claude.com/docs/en/about-claude/pricing
/// and developers.openai.com/api/docs/pricing on December 30, 2026.
const PRICES: &[(&str, f64, f64, f64)] = &[
    ("claude-fable-5-2", 8.0, 0.2, 40.0),
    ("claude-mythos-5-2", 8.0, 0.2, 40.0),
    ("claude-fable-5-1", 10.0, 0.25, 50.0),
    ("claude-mythos-5-1", 10.0, 0.25, 50.0),
    ("claude-fable-5", 10.0, 1.0, 50.0),
    ("claude-mythos-5", 10.0, 1.0, 50.0),
    ("claude-opus-5-6", 4.0, 0.2, 20.0),
    ("claude-opus-5-5", 4.0, 0.2, 20.0),
    ("claude-opus-5", 5.0, 0.5, 25.0),
    ("claude-opus-4-8", 5.0, 0.5, 25.0),
    ("claude-opus-4-7", 5.0, 0.5, 25.0),
    ("claude-opus-4-6", 5.0, 0.5, 25.0),
    ("claude-opus-4-5", 5.0, 0.5, 25.0),
    ("claude-sonnet-5-6", 2.0, 0.1, 10.0),
    ("claude-sonnet-5-5", 2.0, 0.1, 10.0),
    ("claude-sonnet-5", 2.0, 0.2, 10.0),
    ("claude-sonnet-4-6", 3.0, 0.3, 15.0),
    ("claude-sonnet-4-5", 3.0, 0.3, 15.0),
    ("claude-haiku-5-5", 0.1, 0.01, 0.5),
    ("claude-haiku-4-5", 1.0, 0.1, 5.0),
    ("gpt-6.3-astra", 8.0, 0.4, 40.0),
    ("gpt-6.2-astra", 8.0, 0.4, 40.0),
    ("gpt-6-astra", 10.0, 1.0, 50.0),
    ("gpt-6.2-sol", 2.0, 0.1, 10.0),
    ("gpt-6.1-sol", 2.0, 0.1, 10.0),
    ("gpt-6-sol", 2.0, 0.2, 10.0),
    ("gpt-6.1-terra", 1.0, 0.05, 5.0),
    ("gpt-6-luna", 0.1, 0.01, 0.5),
    ("gpt-5.6-sol", 5.0, 0.5, 30.0),
    ("gpt-5.6-terra", 2.0, 0.2, 12.0),
    ("gpt-5.6-luna", 0.2, 0.02, 1.2),
    ("gpt-5.5", 5.0, 0.5, 30.0),
    ("gpt-5.4", 2.5, 0.25, 15.0),
    ("gpt-5.4-mini", 0.75, 0.075, 4.5),
    ("gpt-5.4-nano", 0.2, 0.02, 1.25),
    ("gpt-5.2", 1.75, 0.175, 14.0),
    ("gpt-5.1", 1.25, 0.125, 10.0),
];
/// Marks behind the name of a model: a prompt so long that it costs more, and Claude's fast mode.
const LONG: char = '+';
const FAST: char = '!';

/// New input, written to the cache for 5 minutes and for an hour, read from the cache, output, files read, files changed.
type Sum = [u64; 7];
type Hours = HashMap<(i64, u8, String), Sum>;

fn cost(name: &str, s: &Sum) -> Option<f64> {
    let (long, fast) = (name.contains(LONG), name.contains(FAST));
    let name = name.trim_end_matches([LONG, FAST]);
    // Some names end in a date.
    let known = |p: &str| name.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with("-20"));
    let &(_, mut input, mut cached, mut output) = PRICES.iter().find(|p| known(p.0))?;
    if long {
        let (more_in, more_out) = if name.starts_with("claude") { (5.0, 5.0) } else { (2.0, 1.5) };
        (input, cached, output) = (input * more_in, cached * more_in, output * more_out);
    }
    let sum = s[0] as f64 * input + s[1] as f64 * input * 1.25 + s[2] as f64 * input * 2.0 + s[3] as f64 * cached + s[4] as f64 * output;
    Some(sum * if fast { 2.0 } else { 1.0 } / 1e6)
}

/// What the page asks for.
#[derive(Default)]
pub struct Tokens {
    hours: Hours,
    ready: bool,
    percent: u64,
}

impl Tokens {
    /// `offset` is how many minutes the person's clock is ahead of UTC.
    pub fn show(&self, now: i64, offset: i64) -> Value {
        let day = |hour: i64| (hour * 60 + offset).div_euclid(24 * 60);
        let today = day(now / HOUR);
        let mut days = vec![0.0; DAYS as usize];
        let mut spans = vec![[([0u64; 7], 0.0, 0u64); 2]; 3];
        for ((hour, tool, model), sum) in &self.hours {
            let ago = today - day(*hour);
            if !(0..DAYS).contains(&ago) {
                continue;
            }
            let money = cost(model, sum);
            days[(DAYS - 1 - ago) as usize] += money.unwrap_or(0.0);
            for (span, most) in spans.iter_mut().zip([1, 7, DAYS]) {
                if ago < most {
                    let (all, spent, unknown) = &mut span[*tool as usize];
                    all.iter_mut().zip(sum).for_each(|(a, b)| *a += b);
                    match money {
                        Some(money) => *spent += money,
                        None => *unknown += sum[..5].iter().sum::<u64>(),
                    }
                }
            }
        }
        let spans: Vec<Value> = spans
            .iter()
            .map(|span| {
                let used = span.iter().zip(TOOLS).filter(|(t, _)| t.0.iter().any(|&n| n > 0));
                used.map(|((s, spent, unknown), name)| json!({ "name": name, "input": s[0], "written": s[1] + s[2], "cached": s[3], "output": s[4], "read": s[5], "changed": s[6], "cost": spent, "unknown": unknown })).collect()
            })
            .collect();
        json!({ "ready": self.ready, "percent": self.percent, "spans": spans, "days": days })
    }
}

/// The part of Squadron that counts. It has a thread of its own.
struct Counter<'a> {
    shared: &'a Mutex<Tokens>,
    folder: PathBuf,
    roots: [PathBuf; 2],
    /// Where Squadron Build keeps the Claude accounts that were added there. Each has chats of its own.
    accounts: PathBuf,
    /// How far each file was read, and the model that a ChatGPT chat was using there.
    files: HashMap<u64, (u64, String)>,
    /// Answers that were counted. Chats that are continued or split off repeat the ones before.
    seen: HashSet<u64>,
    fresh: Vec<(i64, u64)>,
    oldest: i64,
    /// Pauses after each piece, where the system does not put this thread behind all others.
    rest: bool,
}

pub fn watch(shared: &'static Mutex<Tokens>, folder: PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        // Everything else on this PC goes first.
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        let at = |name: &str, usual: &str, below: &str| folder_from(name).or_else(|| home().map(|h| h.join(usual))).unwrap_or_default().join(below);
        let roots = [at("CLAUDE_CONFIG_DIR", ".claude", "projects"), at("CODEX_HOME", ".codex", "sessions")];
        let mut counter = Counter::open(shared, folder, roots, now_ms());
        // A test copy never looks into the person's real folders. Its settings folder kept the first name it had.
        counter.accounts = if std::env::var_os("SQUADRON_PORT").is_some() { folder_from("SQUADRON_PARTNER") } else { crate::desktop::settings_of("Hangar") }.map(|f| f.join("accounts")).unwrap_or_default();
        loop {
            counter.round(now_ms());
            std::thread::sleep(EVERY);
        }
    });
}

fn hash(what: &[u8]) -> u64 {
    // FNV-1a, the same on every start.
    what.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

fn list(folder: &Path, deep: u8, since: i64, found: &mut Vec<(PathBuf, u64, i64)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && deep > 0 {
            list(&entry.path(), deep - 1, since, found);
        } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "jsonl") {
            if let Ok(meta) = entry.metadata() {
                if modified(&meta) >= since {
                    // The list of a folder on Windows holds an old size while a program still has the file open.
                    let live = cfg!(windows) && modified(&meta) >= since + (DAYS - 2) * 24 * HOUR;
                    let size = if live { fs::metadata(entry.path()).map_or(meta.len(), |m| m.len()) } else { meta.len() };
                    found.push((entry.path(), size, modified(&meta)));
                }
            }
        }
    }
}

impl<'a> Counter<'a> {
    fn open(shared: &'a Mutex<Tokens>, folder: PathBuf, roots: [PathBuf; 2], now: i64) -> Self {
        let mut c = Counter { shared, folder, roots, accounts: PathBuf::new(), files: HashMap::new(), seen: HashSet::new(), fresh: Vec::new(), oldest: now / HOUR - KEPT_HOURS, rest: !cfg!(windows) };
        let kept: Value = fs::read(c.folder.join("tokens.json")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or(Value::Null);
        let answers = fs::read(c.folder.join("tokens.seen")).unwrap_or_default();
        // The two files belong together. If one is missing or cut off, counting starts again.
        let Some(size) = kept["seen"].as_u64().map(|n| n as usize * 12).filter(|&n| kept["version"] == 1 && n <= answers.len()) else { return c };
        let mut kept_answers = Vec::with_capacity(size);
        for one in answers[..size].chunks_exact(12) {
            let hour = u32::from_le_bytes(one[..4].try_into().unwrap()) as i64;
            if hour >= c.oldest {
                c.seen.insert(u64::from_le_bytes(one[4..].try_into().unwrap()));
                kept_answers.extend_from_slice(one);
            }
        }
        for (name, file) in kept["files"].as_object().into_iter().flatten() {
            if let (Ok(name), Some(at)) = (u64::from_str_radix(name, 16), file[0].as_u64()) {
                c.files.insert(name, (at, file[1].as_str().unwrap_or("").to_string()));
            }
        }
        let mut hours = Hours::new();
        for row in kept["hours"].as_array().into_iter().flatten() {
            if let (Some(hour), Some(tool @ 0..=1), Some(model), Ok(sum)) = (row[0].as_i64(), row[1].as_u64(), row[2].as_str(), Sum::deserialize(&row[3])) {
                if hour >= c.oldest {
                    hours.insert((hour, tool as u8, model.to_string()), sum);
                }
            }
        }
        shared.lock().unwrap().hours = hours;
        if kept_answers.len() != answers.len() {
            let _ = fs::write(c.folder.join("tokens.seen"), &kept_answers);
            c.save();
        }
        c
    }

    fn save(&mut self) {
        if self.fresh.len() > self.seen.len() {
            return;
        }
        let new: Vec<u8> = self.fresh.drain(..).flat_map(|(hour, id)| [&(hour as u32).to_le_bytes()[..], &id.to_le_bytes()[..]].concat()).collect();
        let _ = fs::create_dir_all(&self.folder);
        let file = fs::OpenOptions::new().append(true).create(true).open(self.folder.join("tokens.seen"));
        if file.and_then(|mut f| f.write_all(&new)).is_err() {
            return;
        }
        let files: serde_json::Map<String, Value> = self.files.iter().map(|(name, (at, model))| (format!("{name:x}"), json!([at, model]))).collect();
        let hours: Vec<Value> = self.shared.lock().unwrap().hours.iter().map(|((hour, tool, model), sum)| json!([hour, tool, model, sum])).collect();
        let text = json!({ "version": 1, "seen": self.seen.len(), "files": files, "hours": hours }).to_string();
        let (new, last) = (self.folder.join("tokens.new"), self.folder.join("tokens.json"));
        let _ = fs::write(&new, text).and_then(|_| fs::rename(&new, &last));
    }

    fn round(&mut self, now: i64) {
        let since = now - DAYS * 24 * HOUR;
        self.oldest = now / HOUR - KEPT_HOURS;
        let mut work = Vec::new();
        let mut open = HashSet::new();
        let mut whole = 0;
        let added = fs::read_dir(&self.accounts).into_iter().flatten().flatten().map(|a| (0, a.path().join("projects")));
        for (tool, root) in self.roots.iter().cloned().enumerate().chain(added) {
            let mut found = Vec::new();
            list(&root, 6, since, &mut found);
            for (path, size, changed) in found {
                let name = hash(path.to_string_lossy().as_bytes());
                open.insert(name);
                whole += size;
                let at = self.files.get(&name).map_or(0, |f| f.0);
                if size != at {
                    work.push((tool as u8, path, name, if size < at { 0 } else { at }, size, changed));
                }
            }
        }
        // The newest first, so today is there soon.
        work.sort_by_key(|w| std::cmp::Reverse(w.5));
        let total: u64 = work.iter().map(|w| w.4 - w.3).sum();
        let (mut done, mut saved) = (0, Instant::now());
        for (tool, path, name, at, size, _) in work {
            let model = self.files.get(&name).map(|f| f.1.clone()).unwrap_or_default();
            let before = done;
            let read = self.file(tool, &path, at, size, model, &mut |n| {
                let mut shared = self.shared.lock().unwrap();
                shared.percent = (whole - total + before + n).min(whole) * 100 / whole.max(1);
            });
            done += size - at;
            if let Some(read) = read {
                self.files.insert(name, read);
            }
            // A long first count can go on where it was if Squadron closes.
            if saved.elapsed() > EVERY {
                self.save();
                saved = Instant::now();
            }
        }
        let gone = self.files.len();
        self.files.retain(|name, _| open.contains(name));
        let (oldest, mut shared) = (self.oldest, self.shared.lock().unwrap());
        shared.hours.retain(|(hour, ..), _| *hour >= oldest);
        shared.ready = true;
        drop(shared);
        if total > 0 || gone != self.files.len() {
            self.save();
        }
    }

    /// Reads one file from `at`, whole lines only. Returns how far it came and the last model.
    fn file(&mut self, tool: u8, path: &Path, mut at: u64, size: u64, mut model: String, told: &mut dyn FnMut(u64)) -> Option<(u64, String)> {
        let mut file = File::open(path).ok()?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let start = at;
        let mut own: Vec<u64> = Vec::new();
        let mut data = Vec::new();
        let mut skipping = false;
        while at + (data.len() as u64) < size {
            let began = Instant::now();
            let from = data.len();
            (&mut file).take(CHUNK as u64).read_to_end(&mut data).ok()?;
            if data.len() == from {
                break;
            }
            if let Some(end) = memrchr(b'\n', &data[from..]).map(|i| from + i + 1) {
                let mut rest = &data[..end];
                if std::mem::take(&mut skipping) {
                    rest = &rest[memchr(b'\n', rest).map_or(0, |i| i + 1)..];
                }
                let mut news = Vec::new();
                while let Some(i) = memchr(b'\n', rest) {
                    match tool {
                        0 => self.claude(&rest[..i], &mut own, &mut news),
                        _ => self.chatgpt(&rest[..i], &mut model, &mut news),
                    }
                    rest = &rest[i + 1..];
                }
                let mut shared = self.shared.lock().unwrap();
                for (hour, name, sum) in news {
                    match shared.hours.entry((hour, tool, name)) {
                        Entry::Occupied(mut e) => e.get_mut().iter_mut().zip(sum).for_each(|(a, b)| *a += b),
                        Entry::Vacant(e) => drop(e.insert(sum)),
                    }
                }
                drop(shared);
                data.drain(..end);
                at += end as u64;
            } else if data.len() > 2 * CHUNK {
                // One enormous line is a picture or the like, never an answer.
                skipping = true;
                at += data.len() as u64;
                data.clear();
            }
            told(at - start);
            if self.rest && size - start > CHUNK as u64 {
                std::thread::sleep(began.elapsed());
            }
        }
        Some((at, model))
    }

    /// True the first time.
    fn new_answer(&mut self, hour: i64, id: u64) -> bool {
        let new = self.seen.insert(id);
        if new {
            self.fresh.push((hour, id));
        }
        new
    }

    fn claude(&mut self, line: &[u8], own: &mut Vec<u64>, news: &mut Vec<(i64, String, Sum)>) {
        if memmem::find(line, br#""usage":{"#).is_none() {
            return;
        }
        let Ok(line) = serde_json::from_slice::<ClaudeLine>(line) else { return };
        let (time, answer) = (parse_time(&line.timestamp), line.message);
        let hour = time / HOUR;
        if line.kind != "assistant" || answer.id.is_empty() || answer.model.starts_with('<') || hour < self.oldest {
            return;
        }
        let id = hash(answer.id.as_bytes());
        let mut sum = Sum::default();
        // An answer takes a line for each of its parts, all with the same numbers.
        if !own.contains(&id) {
            if !self.new_answer(hour, id) {
                return;
            }
            if own.len() == 16 {
                own.remove(0);
            }
            own.push(id);
            let u = &answer.usage;
            let hour_long = u.cache_creation.ephemeral_1h_input_tokens.min(u.cache_creation_input_tokens);
            sum[..5].copy_from_slice(&[u.input_tokens, u.cache_creation_input_tokens - hour_long, hour_long, u.cache_read_input_tokens, u.output_tokens]);
        }
        for part in &answer.content {
            match part.name.as_str() {
                "Read" => sum[5] += 1,
                "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => sum[6] += 1,
                _ => {}
            }
        }
        if sum.iter().any(|&n| n > 0) {
            let u = &answer.usage;
            let mut name = answer.model.split('[').next().unwrap_or_default().to_string();
            if name.starts_with("claude-haiku-5-5") && u.input_tokens + u.cache_creation_input_tokens + u.cache_read_input_tokens > 100_000 {
                name.push(LONG);
            }
            if u.speed.as_deref() == Some("fast") {
                name.push(FAST);
            }
            news.push((hour, name, sum));
        }
    }

    fn chatgpt(&mut self, line: &[u8], model: &mut String, news: &mut Vec<(i64, String, Sum)>) {
        let head = &line[..line.len().min(200)];
        if memmem::find(head, br#""turn_context""#).is_some() {
            if let Ok(line) = serde_json::from_slice::<CodexLine>(line) {
                if !line.payload.model.is_empty() {
                    *model = line.payload.model;
                }
            }
            return;
        }
        if memmem::find(head, br#""token_count""#).is_none() {
            return;
        }
        let Ok(line) = serde_json::from_slice::<CodexLine>(line) else { return };
        let (hour, Some(info)) = (parse_time(&line.timestamp) / HOUR, line.payload.info) else { return };
        let (all, last) = (info.total_token_usage, info.last_token_usage);
        // The same number is written more than once, and a chat that is split off repeats the ones before it.
        let id = hash(format!("{} {} {}", all.input_tokens, all.cached_input_tokens, all.output_tokens).as_bytes());
        if hour < self.oldest || last.input_tokens + last.output_tokens == 0 || !self.new_answer(hour, id) {
            return;
        }
        let new = last.input_tokens.saturating_sub(last.cached_input_tokens + last.cache_write_input_tokens);
        let mut name = if model.is_empty() { "unknown".to_string() } else { model.clone() };
        if last.input_tokens > 272_000 {
            name.push(LONG);
        }
        news.push((hour, name, [new, last.cache_write_input_tokens, 0, last.cached_input_tokens, last.output_tokens, 0, 0]));
    }
}

#[derive(Deserialize)]
struct ClaudeLine {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    timestamp: String,
    message: Answer,
}
#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    id: String,
    #[serde(default)]
    model: String,
    usage: Used,
    #[serde(default)]
    content: Vec<Part>,
}
#[derive(Deserialize)]
struct Part {
    #[serde(default)]
    name: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Used {
    input_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_read_input_tokens: u64,
    output_tokens: u64,
    cache_creation: Written,
    speed: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Written {
    ephemeral_1h_input_tokens: u64,
}

#[derive(Deserialize)]
struct CodexLine {
    #[serde(default)]
    timestamp: String,
    payload: Payload,
}
#[derive(Deserialize)]
struct Payload {
    #[serde(default)]
    model: String,
    info: Option<Info>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    total_token_usage: CodexUsed,
    last_token_usage: CodexUsed,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct CodexUsed {
    input_tokens: u64,
    cached_input_tokens: u64,
    cache_write_input_tokens: u64,
    output_tokens: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_666_000_000; // December 30, 2026, 21:26 UTC

    #[test]
    fn knows_the_prices() {
        let million = [1_000_000; 7];
        assert_eq!(cost("claude-opus-5-6", &million), Some(4.0 + 5.0 + 8.0 + 0.2 + 20.0));
        assert_eq!(cost("claude-opus-5-6!", &million), Some(2.0 * 37.2));
        assert_eq!(cost("claude-haiku-4-5-20251001", &[1_000_000, 0, 0, 0, 0, 9, 9]), Some(1.0));
        assert_eq!(cost("gpt-6.3-astra", &[0, 0, 0, 1_000_000, 1_000_000, 0, 0]), Some(40.4));
        assert_eq!(cost("gpt-6.3-astra+", &[0, 0, 0, 1_000_000, 1_000_000, 0, 0]), Some(60.8));
        assert_eq!((cost("codex-auto-review", &million), cost("gpt-5.4-other", &million)), (None, None));
    }

    #[test]
    fn counts_each_answer_once() {
        let root = std::env::temp_dir().join(format!("squadron-tokens-{}", std::process::id()));
        let (claude, codex) = (root.join("projects/one"), root.join("sessions/2026/12/30"));
        fs::create_dir_all(&claude).unwrap();
        fs::create_dir_all(&codex).unwrap();
        let answer = |id: &str, tool: &str| format!(r#"{{"message":{{"id":"{id}","model":"claude-opus-5-6","content":[{{"type":"tool_use","name":"{tool}","input":{{"a":"\"usage\":{{"}}}}],"usage":{{"input_tokens":10,"cache_creation_input_tokens":300,"cache_read_input_tokens":2000,"output_tokens":50,"cache_creation":{{"ephemeral_1h_input_tokens":100}},"speed":"standard"}}}},"type":"assistant","timestamp":"2026-12-30T21:00:00.000Z"}}"#) + "\n";
        let first = answer("msg_1", "Read") + &answer("msg_1", "Edit") + "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n";
        fs::write(claude.join("a.jsonl"), first.clone() + "{\"cut").unwrap();
        // The same chat, continued in another file
        fs::write(claude.join("b.jsonl"), first + &answer("msg_2", "Write")).unwrap();
        let count = |total: u64| format!(r#"{{"timestamp":"2026-12-29T10:00:00.000Z","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{total},"cached_input_tokens":5,"output_tokens":7}},"last_token_usage":{{"input_tokens":100,"cached_input_tokens":60,"output_tokens":7}}}}}}}}"#) + "\n";
        fs::write(codex.join("c.jsonl"), "{\"timestamp\":\"\",\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.3-astra\"}}\n".to_string() + &count(100) + &count(100) + &count(200)).unwrap();

        let look = |t: &Tokens, span: usize, tool: usize| ["input", "written", "cached", "output", "read", "changed"].map(|k| t.show(NOW, 0)["spans"][span][tool][k].as_u64().unwrap_or(0));
        let shared = Mutex::new(Tokens::default());
        let roots = || [root.join("projects"), root.join("sessions")];
        let mut counter = Counter::open(&shared, root.join("kept"), roots(), NOW);
        counter.rest = false;
        // The files were written just now, whenever that is
        counter.round(NOW);
        assert_eq!(look(&shared.lock().unwrap(), 0, 0), [20, 600, 4000, 100, 1, 2]);
        assert_eq!(look(&shared.lock().unwrap(), 1, 1), [80, 0, 120, 14, 0, 0]);
        assert!(shared.lock().unwrap().show(NOW, 0)["spans"][0][1].is_null(), "that was yesterday");

        // After a restart only the new line counts
        let mut file = fs::OpenOptions::new().append(true).open(claude.join("b.jsonl")).unwrap();
        file.write_all(answer("msg_3", "Bash").as_bytes()).unwrap();
        let again = Mutex::new(Tokens::default());
        Counter::open(&again, root.join("kept"), roots(), NOW).round(NOW);
        assert_eq!(look(&again.lock().unwrap(), 0, 0), [30, 900, 6000, 150, 1, 2]);

        // A chat with another Claude account, started in Squadron Build
        let other = root.join("accounts").join("a2").join("projects").join("C--dev-app");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("d.jsonl"), answer("msg_4", "Read")).unwrap();
        let more = Mutex::new(Tokens::default());
        let mut counter = Counter::open(&more, root.join("kept"), roots(), NOW);
        counter.accounts = root.join("accounts");
        counter.round(NOW);
        assert_eq!(look(&more.lock().unwrap(), 0, 0), [40, 1200, 8000, 200, 2, 2]);
        let _ = fs::remove_dir_all(root);
    }
}
