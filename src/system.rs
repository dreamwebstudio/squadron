//! CPU, memory, drives, the busiest programs and running coding agents.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use sysinfo::{Disks, Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const PROCESSES_EVERY: Duration = Duration::from_millis(5500);

pub struct Monitor {
    system: System,
    disks: Disks,
    disks_at: Instant,
    /// The last full answer. Going through every process is most of the work, so it is kept a while.
    kept: Option<(Instant, Value)>,
    /// The programs at the last look, and when they started.
    known: HashMap<Pid, u64>,
    /// The agent that each program says it was started by, and when the program started.
    marks: HashMap<Pid, (u64, Option<Pid>)>,
    /// The work each program had done at the last look, by its number and start, and what the clock said then.
    done: HashMap<(Pid, u64), f64>,
    clock: Option<f64>,
    /// A way to ask each program for its work, kept as long as it runs. Opening hundreds of them every time is slow.
    open: HashMap<(Pid, u64), Open>,
    /// What each program used since the look before, in percent of the whole processor.
    load: HashMap<Pid, f32>,
}

/// Claude Code gives this to everything it starts: its own process id.
const MARK: &str = "CLAUDE_PID=";

impl Monitor {
    pub fn new() -> Self {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(3).build_global();
        Monitor { system: System::new(), disks: Disks::new_with_refreshed_list(), disks_at: Instant::now(), kept: None, known: HashMap::new(), marks: HashMap::new(), done: HashMap::new(), clock: None, open: HashMap::new(), load: HashMap::new() }
    }

    /// For a program that is new, all its work counts: it was not there at the last look. Builds start many short ones.
    fn read_load(&mut self, threads: f32) {
        let running = self.system.processes().values().filter(|p| p.thread_kind().is_none());
        let mut before = std::mem::take(&mut self.open);
        self.open = running.map(|p| (p.pid(), p.start_time())).map(|key| (key, before.remove(&key).unwrap_or_else(|| open(key.0.as_u32())))).collect();
        let done: HashMap<(Pid, u64), f64> = self.open.iter().filter_map(|(key, open)| Some((*key, work_done(key.0.as_u32(), open)?))).collect();
        let clock = clock();
        self.load.clear();
        if let Some(gone) = self.clock.map(|before| clock - before).filter(|&gone| gone > 0.0) {
            for (key, now) in &done {
                let share = 100.0 * (now - self.done.get(key).unwrap_or(&0.0)).max(0.0) / gone;
                self.load.insert(key.0, (share as f32 / threads).min(100.0));
            }
        }
        (self.done, self.clock) = (done, Some(clock));
    }

    fn cpu_of(&self, process: &sysinfo::Process, threads: f32) -> f32 {
        self.load.get(&process.pid()).copied().unwrap_or(process.cpu_usage() / threads)
    }

    /// The process that started this one. A number is used again after a program closes, so the starter has to be older.
    fn parent(&self, pid: Pid) -> Option<Pid> {
        let process = self.system.process(pid)?;
        process.parent().filter(|&p| self.system.process(p).is_some_and(|p| p.start_time() <= process.start_time()))
    }

    /// Reads the mark of programs that are new since the last look. Only that one number is kept.
    fn read_marks(&mut self, found: &HashMap<Pid, (&'static str, String)>) {
        let claude = found.iter().filter(|(_, (kind, _))| *kind == "Claude").filter_map(|(pid, _)| self.system.process(*pid));
        let first = claude.map(|p| p.start_time()).min().unwrap_or(u64::MAX);
        let started: HashMap<Pid, u64> = self.system.processes().values().filter(|p| p.thread_kind().is_none() && p.start_time() >= first).map(|p| (p.pid(), p.start_time())).collect();
        self.marks.retain(|pid, (at, _)| started.get(pid) == Some(at));
        let new: Vec<Pid> = started.keys().filter(|pid| !self.marks.contains_key(pid)).copied().collect();
        if new.is_empty() {
            return;
        }
        let mut look = System::new();
        look.refresh_processes_specifics(ProcessesToUpdate::Some(&new), false, ProcessRefreshKind::nothing().with_environ(UpdateKind::Always));
        for pid in new {
            let mark = look.process(pid).and_then(|p| p.environ().iter().find_map(|e| e.to_str()?.strip_prefix(MARK)?.parse().ok()));
            self.marks.insert(pid, (started[&pid], mark));
        }
    }

    /// The outermost agent that a program belongs to.
    fn owner(&self, pid: Pid, found: &HashMap<Pid, (&'static str, String)>) -> Option<Pid> {
        let (mut owner, mut at) = (None, Some(pid));
        // The limit guards against going round in circles.
        for _ in 0..32 {
            let Some(now) = at else { break };
            if now.as_u32() == std::process::id() {
                return None; // Squadron and its window are nobody's work, also when an agent opened them
            }
            if found.contains_key(&now) {
                owner = Some(now);
            }
            at = self.parent(now);
        }
        // Shells often close before what they started, and then the trail ends early.
        owner.or_else(|| {
            let mark = self.marks.get(&pid)?.1.filter(|m| found.contains_key(m))?;
            let old = self.system.process(mark)?.start_time() <= self.system.process(pid)?.start_time();
            old.then_some(mark)
        })
    }

    /// One entry per agent, including the load of everything it started, such as
    /// builds, tests and helper agents.
    fn agents(&self, found: &HashMap<Pid, (&'static str, String)>, folders: &[(String, String)], threads: f32) -> Vec<Value> {
        let mut work: HashMap<Pid, (f32, u64, f32, String)> = HashMap::new();
        for process in self.system.processes().values().filter(|p| p.thread_kind().is_none()) {
            let Some(owner) = self.owner(process.pid(), found) else { continue };
            let cpu = self.cpu_of(process, threads);
            let entry = work.entry(owner).or_default();
            entry.0 += cpu;
            entry.1 += process.memory();
            if process.pid() != owner && cpu > entry.2 && cpu >= 0.5 {
                entry.2 = cpu;
                entry.3 = program_name(process);
            }
        }
        let mut agents: Vec<Value> = work
            .into_iter()
            .map(|(pid, (cpu, memory, _, running))| {
                let (kind, cwd) = &found[&pid];
                let minutes = self.system.process(pid).map_or(0, |p| p.run_time() / 60);
                json!({
                    "id": pid.as_u32(), "kind": kind, "cwd": cwd, "project": project_for(cwd, folders),
                    "cpu": cpu, "memory_mb": memory as f64 / 1048576.0, "minutes": minutes, "running": running,
                })
            })
            .collect();
        agents.sort_by_key(|a| a["id"].as_u64());
        agents
    }

    /// How busy each thread of the processor is, in whole percent.
    fn cores(&self) -> Value {
        self.system.cpus().iter().map(|c| c.cpu_usage().round() as u32).collect::<Vec<_>>().into()
    }

    pub fn read(&mut self, folders: &[(String, String)]) -> Value {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        let cores = self.cores();
        if let Some((_, kept)) = self.kept.as_mut().filter(|(at, _)| at.elapsed() < PROCESSES_EVERY) {
            let cpu = self.system.global_cpu_usage();
            kept["cpu"] = json!(cpu);
            // The very first reading after a start is often far too high.
            kept["hidden_cpu"] = json!(kept["hidden_cpu"].as_f64().unwrap_or(0.0).min(cpu as f64));
            kept["cores"] = cores;
            kept["memory_used"] = json!(self.system.used_memory());
            return kept.clone();
        }
        if self.disks_at.elapsed() > Duration::from_secs(30) {
            self.disks.refresh(true);
            self.disks_at = Instant::now();
        }
        self.system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cpu().with_memory());
        // What stays the same is only asked of programs that just started. Protected ones never tell, so asking on is a waste.
        let (once, young) = (UpdateKind::OnlyIfNotSet, (crate::sessions::now_ms() / 1000 - 20).max(0) as u64);
        let new: Vec<Pid> = self.system.processes().values().filter(|p| p.start_time() >= young || self.known.get(&p.pid()) != Some(&p.start_time())).map(|p| p.pid()).collect();
        if !new.is_empty() {
            self.system.refresh_processes_specifics(ProcessesToUpdate::Some(&new), false, ProcessRefreshKind::nothing().with_cwd(once).with_cmd(once).with_exe(once));
        }
        self.known = self.system.processes().values().map(|p| (p.pid(), p.start_time())).collect();

        let threads = self.system.cpus().len().max(1) as f32;
        self.read_load(threads);
        let mut programs: HashMap<String, (f32, u64, u32)> = HashMap::new();
        let mut found: HashMap<Pid, (&'static str, String)> = HashMap::new();
        for process in self.system.processes().values() {
            if process.thread_kind().is_some() {
                continue;
            }
            let name = program_name(process);
            let cpu = self.cpu_of(process, threads);
            let entry = programs.entry(name.clone()).or_default();
            entry.0 += cpu;
            entry.1 += process.memory();
            entry.2 += 1;

            let command: Vec<String> = process.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
            let exe = process.exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(kind) = agent_kind(&name, &exe, &command) {
                let cwd = process.cwd().map(Path::to_string_lossy).unwrap_or_default().into_owned();
                // An agent in a temporary folder is a short test that another one started, not a project.
                if !is_temporary(&cwd) {
                    found.insert(process.pid(), (kind, cwd));
                }
            }
        }
        self.read_marks(&found);
        let agents = self.agents(&found, folders, threads);
        let total = self.system.global_cpu_usage();
        let seen: f32 = programs.values().map(|p| p.0).sum();
        let mut top: Vec<Value> = programs
            .into_iter()
            .map(|(name, (cpu, memory, count))| json!({ "name": name, "cpu": cpu, "memory_mb": memory as f64 / 1048576.0, "count": count }))
            .collect();
        let sort = |list: &mut Vec<Value>, key: &str| {
            list.sort_by(|a, b| b[key].as_f64().unwrap_or(0.0).total_cmp(&a[key].as_f64().unwrap_or(0.0)))
        };
        sort(&mut top, "memory_mb");
        let by_memory: Vec<Value> = top.iter().take(8).cloned().collect();
        sort(&mut top, "cpu");
        top.truncate(8);

        let mut drives: Vec<Value> = self
            .disks
            .iter()
            .filter(|d| d.total_space() > 1 << 30 && is_drive(d))
            .map(|d| json!({ "name": drive_name(d.mount_point()), "label": if cfg!(windows) { d.name().to_string_lossy() } else { "".into() }, "free": d.available_space(), "total": d.total_space() }))
            .collect();
        drives.sort_by_key(|d| (d["name"] != "Main drive", d["name"].as_str().unwrap_or("").to_string()));
        // Linux can show one drive in several places.
        drives.dedup_by_key(|d| if cfg!(windows) { d["name"].clone() } else { json!([d["free"], d["total"]]) });

        let answer = json!({
            "cpu": total, "threads": threads as u32, "cores": cores,
            "chip": self.system.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            // Windows hides usage of protected programs, including Docker's virtual machine.
            "hidden_cpu": (total - seen).max(0.0),
            "memory_used": self.system.used_memory(), "memory_total": self.system.total_memory(),
            "drives": drives, "by_cpu": top, "by_memory": by_memory, "agents": agents,
        });
        self.kept = Some((Instant::now(), answer.clone()));
        answer
    }
}

/// The work a program did since it started, in the steps of `clock`. Windows can miss half of a program's time,
/// because it only looks now and then who is running. The cycles are counted all the time.
#[cfg(all(windows, target_arch = "x86_64"))]
fn work_done(_: u32, open: &Open) -> Option<f64> {
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryProcessCycleTime(process: std::os::windows::io::RawHandle, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: the handle is open as long as `open` is there.
    let good = unsafe { QueryProcessCycleTime(open.as_ref()?.as_raw_handle(), &mut cycles) };
    (good != 0).then_some(cycles as f64)
}

/// None: a protected program, which Windows does not let anyone ask.
#[cfg(all(windows, target_arch = "x86_64"))]
type Open = Option<std::os::windows::io::OwnedHandle>;
#[cfg(not(all(windows, target_arch = "x86_64")))]
type Open = ();

#[cfg(all(windows, target_arch = "x86_64"))]
fn open(pid: u32) -> Open {
    use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    }
    const LIMITED_INFORMATION: u32 = 0x1000;
    // SAFETY: the handle is checked, and closed when it is dropped.
    unsafe {
        let process = OpenProcess(LIMITED_INFORMATION, 0, pid);
        (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process))
    }
}
#[cfg(not(all(windows, target_arch = "x86_64")))]
fn open(_: u32) -> Open {}

#[cfg(target_os = "linux")]
fn work_done(pid: u32, _: &Open) -> Option<f64> {
    // The name is in brackets and can hold anything. After it, the 12th and 13th number are the time in hundredths.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut numbers = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
    Some((numbers.next()?.parse::<f64>().ok()? + numbers.next()?.parse::<f64>().ok()?) / 100.0)
}

/// Elsewhere the number of the system is used, which starts at the second look.
#[cfg(not(any(all(windows, target_arch = "x86_64"), target_os = "linux")))]
fn work_done(_: u32, _: &Open) -> Option<f64> {
    None
}

/// What one thread that never rests would have done by now.
fn clock() -> f64 {
    #[cfg(all(windows, target_arch = "x86_64"))]
    // SAFETY: every x86-64 processor has this counter.
    return unsafe { std::arch::x86_64::_rdtsc() } as f64;
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
}

/// Linux and Mac list many more places than there are drives.
pub fn is_drive(disk: &sysinfo::Disk) -> bool {
    let kind = disk.file_system().to_string_lossy().to_ascii_lowercase();
    cfg!(windows) || real_drive(&kind, &disk.mount_point().to_string_lossy())
}

fn real_drive(kind: &str, place: &str) -> bool {
    let kinds = ["ext2", "ext3", "ext4", "btrfs", "xfs", "zfs", "f2fs", "bcachefs", "ntfs", "ntfs3", "fuseblk", "vfat", "exfat", "apfs", "hfs", "hfsplus"];
    // WSL shows the drives of Windows as 9p.
    let from_windows = kind == "9p" && place.strip_prefix("/mnt/").is_some_and(|p| p.len() == 1);
    (kinds.contains(&kind) || from_windows) && !["/boot", "/efi", "/snap/", "/var/", "/usr/", "/etc/", "/nix/", "/System/", "/private/", "/mnt/wsl"].iter().any(|p| place.starts_with(p))
}

fn drive_name(place: &Path) -> String {
    match place.file_name() {
        _ if cfg!(windows) => place.to_string_lossy().into_owned(),
        Some(name) => name.to_string_lossy().into_owned(),
        None => "Main drive".into(),
    }
}

/// Linux cuts the name of a program off after 15 letters.
fn program_name(process: &sysinfo::Process) -> String {
    let name = process.name().to_string_lossy();
    let whole = process.exe().and_then(|e| e.file_name()).map(|n| n.to_string_lossy()).filter(|n| name.len() >= 15 && n.starts_with(name.as_ref()));
    let name = whole.unwrap_or(name);
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn agent_kind(name: &str, exe: &str, command: &[String]) -> Option<&'static str> {
    // Helper processes of desktop apps, and the Claude desktop app itself.
    if command.iter().any(|a| a.starts_with("--type=")) || ["AnthropicClaude", "WindowsApps", "/Claude.app/Contents/MacOS/Claude", "/Codex.app/Contents/MacOS/"].iter().any(|p| exe.contains(p)) {
        return None;
    }
    let name = name.to_ascii_lowercase();
    let script = if name == "node" || name == "bun" { command.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default() } else { String::new() };
    for (kind, program, package) in [
        ("Claude", "claude", "claude-code"),
        ("Codex", "codex", "@openai"),
        ("Gemini", "gemini", "gemini-cli"),
        ("OpenCode", "opencode", "opencode"),
        ("Aider", "aider", "aider"),
    ] {
        if name == program || (!script.is_empty() && script.contains(package)) {
            return Some(kind);
        }
    }
    None
}

/// Is this folder inside a temporary folder of the system?
fn is_temporary(cwd: &str) -> bool {
    let cwd = cwd.replace('\\', "/").to_ascii_lowercase() + "/";
    cwd.contains("/appdata/local/temp/") || cwd.contains("/windows/temp/") || ["/tmp/", "/var/tmp/", "/private/tmp/", "/var/folders/", "/private/var/folders/"].iter().any(|p| cwd.starts_with(p))
}

/// The registered project whose folder most closely contains `cwd`.
fn project_for(cwd: &str, folders: &[(String, String)]) -> Option<String> {
    let clean = crate::projects::key;
    let cwd = clean(cwd);
    folders
        .iter()
        .filter(|(_, path)| {
            let path = clean(path);
            cwd == path || cwd.starts_with(&format!("{path}/"))
        })
        .max_by_key(|(_, path)| path.len())
        .map(|(name, _)| name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(all(windows, target_arch = "x86_64"), target_os = "linux"))]
    fn counts_the_work_of_a_program() {
        let me = std::process::id();
        let (work, start) = (work_done(me, &open(me)).unwrap(), clock());
        let end = Instant::now() + Duration::from_millis(400);
        while Instant::now() < end {
            std::hint::black_box(0);
        }
        // One thread was busy all the time. Other tests run next to it, and a full PC can take some of it away.
        let share = (work_done(me, &open(me)).unwrap() - work) / (clock() - start);
        assert!(share > 0.3 && share < 200.0, "{share}");
    }

    #[test]
    fn finds_agents_and_their_project() {
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(agent_kind("claude", r"C:\Users\q\.local\bin\claude.exe", &args("claude")), Some("Claude"));
        assert_eq!(agent_kind("claude", r"C:\Users\q\AppData\Local\AnthropicClaude\claude.exe", &args("claude")), None);
        assert_eq!(agent_kind("node", "node.exe", &args(r"node C:\x\@anthropic-ai\claude-code\cli.js")), Some("Claude"));
        assert_eq!(agent_kind("node", "node.exe", &args("node server.js")), None);
        assert!(is_temporary(r"C:\Users\q\AppData\Local\Temp\claude\s\1\listtest"));
        assert!(!is_temporary(r"C:\dev\temp\shop") && !is_temporary(r"C:\Users\q\AppData\Local\Templates"));
        assert_eq!(agent_kind("Claude", "/Applications/Claude.app/Contents/MacOS/Claude", &args("Claude")), None);
        assert_eq!(agent_kind("claude", "/Users/q/Library/Application Support/Claude/claude-code/2/claude.app/Contents/MacOS/claude", &args("claude")), Some("Claude"));
        assert!(is_temporary("/tmp/x") && is_temporary("/private/var/folders/a/T") && !is_temporary("/home/q/tmp/shop"));
        assert!(real_drive("ext4", "/") && real_drive("9p", "/mnt/c") && real_drive("apfs", "/Volumes/Work"));
        assert!(!real_drive("squashfs", "/snap/core/1") && !real_drive("overlay", "/") && !real_drive("vfat", "/boot/efi") && !real_drive("apfs", "/System/Volumes/Data"));
        let folders = vec![("a".into(), r"C:\dev\a".into()), ("ab".into(), r"C:\dev\a\b".into())];
        assert_eq!(project_for(r"C:\dev\a\b\src\", &folders).as_deref(), Some("ab"));
        assert_eq!(project_for(r"C:\dev\abc", &folders), None);
    }
}
