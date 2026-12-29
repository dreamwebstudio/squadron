//! Reads containers and their usage while the window is open, and starts or stops them when asked.

use crate::{quiet, App};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Clone, Default, Serialize)]
pub struct Snapshot {
    /// "checking", "missing" (not installed), "off" or "on"
    pub status: &'static str,
    pub containers: Vec<Container>,
}

impl Snapshot {
    /// Each compose project and the folder it was started from.
    pub fn stacks(&self) -> Vec<(String, String)> {
        let mut list: Vec<_> = self.containers.iter().filter(|c| !c.project.is_empty() && !c.folder.is_empty()).map(|c| (c.project.clone(), c.folder.clone())).collect();
        list.sort();
        list.dedup();
        list
    }
}

#[derive(Clone, Serialize)]
pub struct Container {
    pub name: String,
    pub project: String,
    pub service: String,
    pub running: bool,
    /// 100 means one full CPU thread.
    pub cpu: f64,
    pub memory_mb: f64,
    /// The folder it was started from.
    #[serde(skip)]
    folder: String,
    /// It waits for other containers of its project.
    #[serde(skip)]
    waits: bool,
}

const LIST_EVERY: Duration = Duration::from_secs(10);
const USAGE_EVERY: Duration = Duration::from_secs(30);
/// Without Docker there is nothing to ask, only a look now and then for whether it was installed.
const MISSING_EVERY: Duration = Duration::from_secs(60);

pub fn watch(app: Arc<App>) {
    app.docker.lock().unwrap().status = "checking";
    std::thread::spawn(move || {
        let (mut next, mut next_usage) = (Instant::now(), Instant::now());
        let mut usage = HashMap::new();
        loop {
            // Start and Stop ask for a fresh look; otherwise asking costs CPU, so ask rarely
            // and not at all when the window is hidden.
            if app.docker_changed.swap(false, Ordering::Relaxed) {
                (next, next_usage) = (Instant::now(), Instant::now());
            }
            if Instant::now() >= next && app.last_seen.lock().unwrap().elapsed() < Duration::from_secs(12) {
                let found = containers();
                next = Instant::now() + if found.as_ref().is_err_and(|e| *e == "missing") { MISSING_EVERY } else { LIST_EVERY };
                let running = found.iter().flatten().any(|c| c.running);
                publish(&app, &found, &usage);
                // The usage figures take Docker about two seconds of work.
                if running && Instant::now() >= next_usage {
                    usage = docker(&["stats", "--no-stream", "--format", "{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}"]).map_or_else(|_| HashMap::new(), |s| parse_stats(&s));
                    next_usage = Instant::now() + USAGE_EVERY;
                    publish(&app, &found, &usage);
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn publish(app: &App, found: &Result<Vec<Container>, &'static str>, usage: &HashMap<String, (f64, f64)>) {
    let mut containers = found.clone().unwrap_or_default();
    for container in containers.iter_mut().filter(|c| c.running) {
        if let Some((cpu, memory)) = usage.get(&container.name) {
            container.cpu = *cpu;
            container.memory_mb = *memory;
        }
    }
    let fresh = Snapshot { status: found.as_ref().map_or_else(|e| *e, |_| "on"), containers };
    let stacks = fresh.stacks();
    let before = std::mem::replace(&mut *app.docker.lock().unwrap(), fresh);
    // Projects find their containers by folder, so a change there needs a new list.
    if before.stacks() != stacks {
        *app.projects.lock().unwrap() = None;
    }
}

/// The error is the status to show: "missing" or "off".
fn docker(args: &[&str]) -> Result<String, &'static str> {
    let output = quiet("docker").args(args).output().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "missing" } else { "off" })?;
    if output.status.success() { Ok(String::from_utf8_lossy(&output.stdout).into_owned()) } else { Err("off") }
}

/// Start and Stop for a PC without a dev.ps1. Only containers that exist are touched, and none is ever deleted.
pub fn act(action: &str, project: &str, name: &str) -> Result<String, String> {
    let all = containers().map_err(|e| if e == "missing" { "Docker is not installed on this PC." } else { "Docker is not running. Open Docker Desktop first." })?;
    let run = |words: &[&str], list: &[&Container], failed: &str| {
        let names = list.iter().map(|c| c.name.as_str());
        let args: Vec<&str> = words.iter().copied().chain(names).collect();
        if list.is_empty() { Ok(()) } else { docker(&args).map(|_| ()).map_err(|_| failed.to_string()) }
    };
    if action == "quiet" {
        run(&["update", "--restart=no"], &all.iter().collect::<Vec<_>>(), "Some containers could not be changed.")?;
        return Ok(format!("Auto-restart is off for {} containers.", all.len()));
    }
    let (mut mine, others): (Vec<_>, Vec<_>) = all.iter().partition(|c| c.project == project);
    if mine.is_empty() {
        return Ok(format!("{name} has no containers yet. Open a terminal in its folder and run this once:\ndocker compose up -d"));
    }
    if action == "down" {
        mine.retain(|c| c.running);
        run(&["stop"], &mine, "Some containers did not stop.")?;
        return Ok(format!("{name} stopped. Its data is kept."));
    }
    if action == "only" {
        run(&["stop"], &others.into_iter().filter(|c| c.running).collect::<Vec<_>>(), "Some other containers did not stop.")?;
    }
    // Databases and the like come first, then what waits for them.
    mine.sort_by_key(|c| c.waits);
    run(&["start"], &mine, "Some containers did not start.")?;
    Ok(format!("{name} is on."))
}

fn containers() -> Result<Vec<Container>, &'static str> {
    docker(&["ps", "-a", "--format", "{{.Names}}|{{.State}}|{{.Labels}}"]).map(|text| parse_containers(&text))
}

fn label<'a>(labels: &'a str, key: &str) -> &'a str {
    let key = format!("com.docker.compose.{key}=");
    labels.split(',').find_map(|part| part.strip_prefix(key.as_str())).unwrap_or("")
}

fn parse_containers(text: &str) -> Vec<Container> {
    text.lines()
        .filter_map(|line| {
            let mut part = line.splitn(3, '|');
            let (name, state, labels) = (part.next()?, part.next()?, part.next().unwrap_or(""));
            (label(labels, "oneoff") != "True").then(|| Container {
                name: name.into(),
                project: label(labels, "project").into(),
                service: label(labels, "service").into(),
                running: state == "running",
                cpu: 0.0,
                memory_mb: 0.0,
                folder: label(labels, "project.working_dir").into(),
                waits: !label(labels, "depends_on").is_empty(),
            })
        })
        .collect()
}

fn parse_stats(text: &str) -> HashMap<String, (f64, f64)> {
    text.lines()
        .filter_map(|line| {
            let mut part = line.split('|');
            let (name, cpu, memory) = (part.next()?, part.next()?, part.next()?);
            Some((name.to_string(), (cpu.trim_end_matches('%').parse().unwrap_or(0.0), megabytes(memory))))
        })
        .collect()
}

/// "1.5GiB / 2GiB" to 1536.
fn megabytes(text: &str) -> f64 {
    let used = text.split('/').next().unwrap_or("").trim();
    let end = used.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(used.len());
    let value: f64 = used[..end].parse().unwrap_or(0.0);
    match used[end..].chars().next() {
        Some('G') => value * 1024.0,
        Some('M') => value,
        Some('K') | Some('k') => value / 1024.0,
        _ => value / 1024.0 / 1024.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_docker_output() {
        let list = parse_containers(
            "a-db-1|running|x=1,com.docker.compose.depends_on=q:y,com.docker.compose.project=a,com.docker.compose.project.working_dir=/z,com.docker.compose.service=db\n\
             run|exited|com.docker.compose.oneoff=True\nloose|exited|\n",
        );
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].project.as_str(), list[0].service.as_str(), list[0].running), ("a", "db", true));
        assert_eq!((list[0].folder.as_str(), list[0].waits, list[1].waits), ("/z", true, false));
        assert_eq!(list[1].project, "");
        assert_eq!(Snapshot { status: "on", containers: list }.stacks(), [("a".to_string(), "/z".to_string())]);
        assert_eq!(megabytes("1.5GiB / 2GiB"), 1536.0);
        assert_eq!(megabytes("512KiB / 2GiB"), 0.5);
        assert_eq!(parse_stats("a|12.5%|10MiB / 1GiB")["a"], (12.5, 10.0));
    }
}
