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
}

impl Monitor {
    pub fn new() -> Self {
        Monitor { system: System::new(), disks: Disks::new_with_refreshed_list(), disks_at: Instant::now(), kept: None }
    }

    /// One entry per agent, including the load of everything it started, such as
    /// builds, tests and helper agents.
    fn agents(&self, found: &HashMap<Pid, (&'static str, String)>, folders: &[(String, String)], threads: f32) -> Vec<Value> {
        let mut work: HashMap<Pid, (f32, u64, f32, String)> = HashMap::new();
        for process in self.system.processes().values().filter(|p| p.thread_kind().is_none()) {
            // Walk up to the outermost agent. The limit guards against reused process ids.
            let (mut owner, mut at) = (None, Some(process.pid()));
            for _ in 0..32 {
                let Some(pid) = at else { break };
                if found.contains_key(&pid) {
                    owner = Some(pid);
                }
                at = self.system.process(pid).and_then(|p| p.parent());
            }
            let Some(owner) = owner else { continue };
            let cpu = process.cpu_usage() / threads;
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
            kept["cpu"] = json!(self.system.global_cpu_usage());
            kept["cores"] = cores;
            kept["memory_used"] = json!(self.system.used_memory());
            return kept.clone();
        }
        if self.disks_at.elapsed() > Duration::from_secs(30) {
            self.disks.refresh(true);
            self.disks_at = Instant::now();
        }
        let once = UpdateKind::OnlyIfNotSet;
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory().with_cwd(once).with_cmd(once).with_exe(once),
        );

        let threads = self.system.cpus().len().max(1) as f32;
        let mut programs: HashMap<String, (f32, u64, u32)> = HashMap::new();
        let mut found: HashMap<Pid, (&'static str, String)> = HashMap::new();
        for process in self.system.processes().values() {
            if process.thread_kind().is_some() {
                continue;
            }
            let name = program_name(process);
            let cpu = process.cpu_usage() / threads;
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
