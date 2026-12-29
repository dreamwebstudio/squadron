//! The project list, plus folder size and worktree checks. Nothing here deletes files.

use crate::{quiet, setup, text, App};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Deserialize, Default)]
struct Registry {
    projects: Vec<Registered>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Registered {
    name: String,
    path: String,
    docker_project: String,
    #[serde(default)]
    ports: String,
    #[serde(default)]
    note: String,
}

#[derive(Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    /// Every folder inside these is a project.
    #[serde(default)]
    pub inside: Vec<String>,
    /// These folders are projects themselves.
    #[serde(default)]
    pub folders: Vec<String>,
    /// Names from projects.json.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    registered: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Groups {
    pub groups: Vec<Group>,
    #[serde(default)]
    pub ignore: Vec<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Choices {
    /// Folder to group, for projects moved in the window.
    #[serde(default)]
    moved: BTreeMap<String, String>,
    /// Folder to its first port, for projects started in the window.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    ports: BTreeMap<String, u16>,
}

#[derive(Serialize, Clone)]
pub struct Project {
    pub name: String,
    pub path: String,
    pub group: String,
    pub docker: Option<String>,
    ports: String,
    note: String,
    git: bool,
    /// Extra worktrees git knows about.
    worktrees: usize,
    /// Seconds since 1970, of the last commit or folder change.
    changed: u64,
}

#[derive(Default, Clone)]
pub struct List {
    pub groups: Vec<String>,
    pub projects: Vec<Project>,
    pub problems: Vec<String>,
    /// Folders a new project can go in.
    pub roots: Vec<Root>,
}

#[derive(Serialize, Clone)]
pub struct Root {
    pub path: String,
    group: String,
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<T, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("{name}: {e}"))
}

pub fn key(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path.trim_end_matches('/');
    // On Linux, Shop and shop are two folders.
    if cfg!(target_os = "linux") { path.to_string() } else { path.to_ascii_lowercase() }
}

/// The list for the window, which asks every few seconds: reading every folder can wait a little.
pub fn recent(app: &App) -> List {
    let mut kept = app.projects.lock().unwrap();
    match &*kept {
        Some((at, list)) if at.elapsed() < Duration::from_secs(20) => list.clone(),
        _ => kept.insert((Instant::now(), load(app))).1.clone(),
    }
}

pub fn load(app: &App) -> List {
    let stacks = app.docker.lock().unwrap().stacks();
    load_from(&app.workspace, &stacks)
}

pub fn groups(workspace: &Path) -> Result<Groups, String> {
    read_json(&workspace.join("groups.json"))
}

/// `stacks` are the names of Docker's compose projects and the folders they were started from.
pub fn load_from(workspace: &Path, stacks: &[(String, String)]) -> List {
    let mut list = List::default();
    if setup::needed(workspace) {
        return list;
    }
    let by_hand = setup::by_hand(workspace);
    let registry: Registry = if by_hand { read_json(&workspace.join("projects.json")) } else { Ok(Registry::default()) }.unwrap_or_else(|e| {
        list.problems.push(e);
        Registry::default()
    });
    let config = groups(workspace).unwrap_or_else(|e| {
        list.problems.push(e);
        Groups::default()
    });
    let choices: Choices = read_json(&workspace.join("choices.json")).unwrap_or_default();
    // A chosen folder inside another chosen folder holds projects, so it is not one itself.
    let holders: HashSet<String> = config.groups.iter().flat_map(|g| &g.inside).filter(|_| !by_hand).map(|p| key(p)).collect();
    let ignore: HashSet<String> = config.ignore.iter().map(|p| key(p)).collect();
    let mut seen = HashSet::new();

    let mut add = |list: &mut List, group: &str, path: &str, registered: Option<&Registered>| {
        if !Path::new(path).is_dir() || (registered.is_none() && ignore.contains(&key(path))) || !seen.insert(key(path)) {
            return;
        }
        let folder = Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (worktrees, changed) = git_facts(Path::new(path));
        list.projects.push(Project {
            name: registered.map_or(folder, |r| r.name.clone()),
            path: path.to_string(),
            group: choices.moved.get(&key(path)).cloned().unwrap_or_else(|| group.to_string()),
            docker: registered.map(|r| r.docker_project.clone()),
            ports: registered.map_or(String::new(), |r| r.ports.clone()),
            note: registered.map_or(String::new(), |r| r.note.clone()),
            git: Path::new(path).join(".git").exists(),
            worktrees,
            changed,
        });
    };

    // Registered projects first, so a folder scan does not list them twice.
    for item in &registry.projects {
        let group = config
            .groups
            .iter()
            .find(|g| g.registered.contains(&item.name) || g.inside.iter().any(|p| key(&item.path).starts_with(&format!("{}/", key(p)))))
            .map_or("Other", |g| g.name.as_str());
        add(&mut list, group, &item.path, Some(item));
    }
    for group in &config.groups {
        for path in &group.folders {
            add(&mut list, &group.name, path, None);
        }
    }
    for group in &config.groups {
        for parent in &group.inside {
            let Ok(entries) = std::fs::read_dir(parent) else { continue };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') && !name.starts_with('_') && entry.path().is_dir() && !holders.contains(&key(&entry.path().to_string_lossy())) {
                    add(&mut list, &group.name, &entry.path().to_string_lossy(), None);
                }
            }
        }
    }

    if !by_hand {
        find_docker(&mut list.projects, stacks);
        list.roots = config.groups.iter().flat_map(|g| g.inside.iter().map(|p| Root { path: p.clone(), group: g.name.clone() })).filter(|r| Path::new(&r.path).is_dir()).collect();
    }
    list.groups = config.groups.iter().map(|g| g.name.clone()).collect();
    if list.projects.iter().any(|p| !list.groups.contains(&p.group)) {
        list.groups.push("Other".into());
        for project in &mut list.projects {
            if !config.groups.iter().any(|g| g.name == project.group) {
                project.group = "Other".into();
            }
        }
    }
    list.projects.sort_by(|a, b| b.changed.cmp(&a.changed));
    list
}

/// Without a list made by hand, a project's containers are the ones started from its folder.
fn find_docker(projects: &mut [Project], stacks: &[(String, String)]) {
    for project in projects.iter_mut() {
        if ["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"].iter().any(|f| Path::new(&project.path).join(f).is_file()) {
            project.docker = Some(compose_name(&project.name));
        }
    }
    // Deepest first, so what was started nearest to the project's own folder wins.
    let mut stacks: Vec<_> = stacks.iter().map(|(name, folder)| (name, key(folder))).collect();
    stacks.sort_by_key(|(_, folder)| std::cmp::Reverse(folder.len()));
    for (name, folder) in stacks {
        let holds = |p: &&mut Project| format!("{folder}/").starts_with(&format!("{}/", key(&p.path)));
        if let Some(project) = projects.iter_mut().filter(holds).max_by_key(|p| p.path.len()) {
            project.docker = Some(name.clone());
        }
    }
}

/// The name Docker gives a project that does not set one.
fn compose_name(folder: &str) -> String {
    let name: String = folder.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    name.trim_start_matches(['-', '_']).to_string()
}

/// Makes a project in one of the chosen folders. With a dev.ps1, that script does this instead.
pub fn create(app: &App, name: &str, input: &Value) -> Result<Value, String> {
    let parent = text(input, "parent").map_err(|_| "Choose a folder for it")?;
    if !load(app).roots.iter().any(|r| r.path == parent) {
        return Err("That folder is no longer one of yours".into());
    }
    let template = match text(input, "type")? {
        "empty" => None,
        "node" => Some(include_str!("templates/node.yaml")),
        "wordpress" => Some(include_str!("templates/wordpress.yaml")),
        _ => return Err("Unknown Docker setup".into()),
    };
    let path = Path::new(parent).join(name);
    if path.exists() {
        return Err(format!("There is already a folder called {name}"));
    }
    let failed = |e: std::io::Error| format!("Could not create it: {e}");
    std::fs::create_dir(&path).map_err(failed)?;
    let folder = path.to_string_lossy().into_owned();
    let mut readme = format!("# {name}\n");
    let mut message = format!("Created {folder}");
    if let Some(template) = template {
        let port = change_choices(app, |choices| {
            let free = |port: &u16| !choices.ports.values().any(|p| p == port) && std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok();
            let port = (8200..9000).step_by(10).find(free).unwrap_or(8200);
            choices.ports.insert(key(&folder), port);
            port
        })?;
        std::fs::write(path.join("compose.yaml"), template.replace("__NAME__", name).replace("__PORT__", &port.to_string())).map_err(failed)?;
        readme += &format!("\nStart: `docker compose up -d`, then open http://127.0.0.1:{port}\n\nStop: `docker compose stop`\n");
        message += "\nTo set up Docker, open a terminal there and run: docker compose up -d";
    }
    std::fs::write(path.join("README.md"), readme).map_err(failed)?;
    std::fs::write(path.join(".gitignore"), ".env\nnode_modules/\nvendor/\ndist/\n*.log\n").map_err(failed)?;
    if git(&folder, &["init", "--quiet"]).is_none() {
        message += "\nGit is not installed, so it has no history yet.";
    }
    Ok(json!({ "message": message }))
}

/// Cheap facts from the .git folder, without starting git.
fn git_facts(path: &Path) -> (usize, u64) {
    let seconds = |p: &Path| {
        std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
    };
    let git = path.join(".git");
    let worktrees = std::fs::read_dir(git.join("worktrees")).map_or(0, |d| d.count());
    let changed = seconds(&git.join("logs").join("HEAD")).max(seconds(&git.join("index"))).max(seconds(path));
    (worktrees, changed)
}

/// Requests may only name folders already on the list.
pub fn find(app: &App, path: &str) -> Result<Project, String> {
    load(app).projects.into_iter().find(|p| p.path == path).ok_or_else(|| "That project is no longer on the list".into())
}

pub fn set_group(app: &App, input: &Value) -> Result<Value, String> {
    let project = find(app, text(input, "path")?)?;
    let group = text(input, "group")?;
    if !load(app).groups.iter().any(|g| g == group) {
        return Err("Unknown group".into());
    }
    change_choices(app, |choices| choices.moved.insert(key(&project.path), group.to_string()))?;
    *app.projects.lock().unwrap() = None;
    Ok(json!({ "message": format!("Moved {} to {group}", project.name) }))
}

fn change_choices<T>(app: &App, change: impl FnOnce(&mut Choices) -> T) -> Result<T, String> {
    static SAVING: Mutex<()> = Mutex::new(());
    let _guard = SAVING.lock().unwrap();
    let file = app.workspace.join("choices.json");
    let mut choices: Choices = if file.exists() { read_json(&file)? } else { Choices::default() };
    let result = change(&mut choices);
    std::fs::write(&file, serde_json::to_string_pretty(&choices).unwrap()).map_err(|e| format!("Could not save: {e}"))?;
    Ok(result)
}

pub fn size(app: &App, input: &Value) -> Result<Value, String> {
    let project = find(app, text(input, "path")?)?;
    let mut parts: Vec<(String, u64)> = vec![];
    for entry in std::fs::read_dir(&project.path).map_err(|e| e.to_string())?.flatten() {
        let bytes = folder_bytes(entry.path());
        parts.push((entry.file_name().to_string_lossy().into_owned(), bytes));
    }
    parts.sort_by(|a, b| b.1.cmp(&a.1));
    let total: u64 = parts.iter().map(|p| p.1).sum();
    parts.truncate(5);
    Ok(json!({ "total": total, "biggest": parts }))
}

fn folder_bytes(start: PathBuf) -> u64 {
    let mut total = 0;
    let mut stack = vec![start];
    while let Some(path) = stack.pop() {
        // symlink_metadata: never follow links out of the project.
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            stack.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

/// A project's own git settings can name programs for git to run. These are switched off here, and so is fetching.
fn git(path: &str, args: &[&str]) -> Option<String> {
    let safe = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "log.showSignature=false", "--no-optional-locks", "-C"];
    let output = quiet("git").args(safe).arg(path).args(args).env("GIT_ALLOW_PROTOCOL", "none").env("GIT_NO_LAZY_FETCH", "1").output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim_end().to_string())
}

/// True when comparing files is known to start nothing that the project brought along: no filters of its own,
/// and no submodules, which have git settings of their own. Git LFS sets itself up as a filter, and is fine.
fn safe_to_compare(path: &str) -> bool {
    let Some(settings) = git(path, &["config", "--list", "--includes", "--show-scope", "--null"]) else { return false };
    let words: Vec<&str> = settings.split('\0').collect();
    let own_program = words.chunks_exact(2).any(|pair| {
        let (key, value) = pair[1].split_once('\n').unwrap_or((pair[1], ""));
        let filter = key.starts_with("filter.") && (key.ends_with(".clean") || key.ends_with(".process"));
        let lfs = ["git-lfs clean -- %f", "git-lfs filter-process"].contains(&value);
        !["system", "global", "command"].contains(&pair[0]) && (filter && !lfs || key.starts_with("lfs.extension."))
    });
    // ":/" is the whole project, also when this folder is only a part of it. Git marks a submodule with 160000.
    !own_program && git(path, &["ls-files", "--stage", "-z", "--", ":/"]).is_some_and(|files| !files.split('\0').any(|f| f.starts_with("160000 ")))
}

/// Checks every extra worktree. "done" means nothing in it exists only on this PC,
/// apart from files git ignores.
pub fn trees(app: &App, input: &Value) -> Result<Value, String> {
    let project = find(app, text(input, "path")?)?;
    let listing = git(&project.path, &["worktree", "list", "--porcelain"]).ok_or("Git could not read this project")?;
    let paths: Vec<String> = listing.lines().filter_map(|l| l.strip_prefix("worktree ")).skip(1).map(String::from).collect();
    let queue = Arc::new(Mutex::new(paths));
    let done = Arc::new(Mutex::new(vec![]));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let (queue, done) = (queue.clone(), done.clone());
            std::thread::spawn(move || loop {
                let Some(path) = queue.lock().unwrap().pop() else { break };
                let row = check_tree(&path);
                done.lock().unwrap().push(row);
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
    let mut rows = std::mem::take(&mut *done.lock().unwrap());
    rows.sort_by_key(|r| (r["verdict"].as_str().unwrap_or("").to_string(), r["last"].as_str().unwrap_or("").to_string()));
    Ok(json!({ "trees": rows }))
}

fn check_tree(path: &str) -> Value {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if !Path::new(path).is_dir() {
        return json!({ "name": name, "path": path, "verdict": "missing", "last": "" });
    }
    let status = if safe_to_compare(path) { git(path, &["status", "--porcelain", "--ignore-submodules=all"]) } else { None };
    let ahead = git(path, &["rev-list", "--count", "HEAD", "--not", "--remotes"]).and_then(|n| n.parse::<u32>().ok());
    let last = git(path, &["log", "-1", "--format=%cs"]).unwrap_or_default();
    let (verdict, count) = match (status, ahead) {
        (Some(s), _) if !s.is_empty() => ("unsaved", s.lines().count() as u32),
        (Some(_), Some(n)) if n > 0 => ("unpushed", n),
        (Some(_), Some(_)) => ("done", 0),
        _ => ("unknown", 0),
    };
    json!({ "name": name, "path": path, "verdict": verdict, "count": count, "last": last })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_nothing_a_project_brings_along() {
        let folder = std::env::temp_dir().join(format!("squadron-git-{}", std::process::id()));
        let at = |name: &str| folder.join(name).to_string_lossy().replace('\\', "/");
        let run = |path: &str, args: &[&str]| assert!(quiet("git").args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-C", path]).args(args).output().unwrap().status.success(), "{args:?}");
        let (shop, mark) = (at("shop"), at("mark"));
        std::fs::create_dir_all(&shop).unwrap();
        run(&shop, &["init", "--quiet"]);
        std::fs::write(folder.join("shop/a.txt"), "one").unwrap();
        run(&shop, &["add", "."]);
        run(&shop, &["commit", "--quiet", "-m", "one"]);
        assert_eq!(check_tree(&shop)["verdict"], "unpushed");
        std::fs::write(folder.join("shop/a.txt"), "two!").unwrap();
        assert_eq!(check_tree(&shop)["verdict"], "unsaved");

        run(&shop, &["update-index", "--add", "--cacheinfo", "160000,1111111111111111111111111111111111111111,part"]);
        assert_eq!(check_tree(&shop)["verdict"], "unknown");
        run(&shop, &["update-index", "--force-remove", "part"]);

        // Each trap leaves a file behind when it runs. Plain git runs it, so finding no file means something.
        let trap = format!("touch '{mark}'; cat");
        let sprung = || std::fs::remove_file(&mark).is_ok();
        run(&shop, &["config", "core.fsmonitor", &trap]);
        assert_eq!(check_tree(&shop)["verdict"], "unsaved");
        assert!(!sprung());
        run(&shop, &["status"]);
        assert!(sprung());

        run(&shop, &["config", "core.fsmonitor", "false"]);
        run(&shop, &["config", "filter.trap.clean", &trap]);
        std::fs::write(folder.join("shop/.gitattributes"), "* filter=trap").unwrap();
        // As long as before, so git has to look inside.
        std::fs::write(folder.join("shop/a.txt"), "two").unwrap();
        assert_eq!(check_tree(&shop)["verdict"], "unknown");
        assert!(!sprung());
        run(&shop, &["status"]);
        assert!(sprung());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn matches_containers_to_folders() {
        let project = |path: &str| Project { name: path.rsplit('\\').next().unwrap().into(), path: path.into(), group: String::new(), docker: None, ports: String::new(), note: String::new(), git: false, worktrees: 0, changed: 0 };
        let mut list = [project(r"C:\code\shop"), project(r"C:\code\shop\admin"), project(r"C:\code\shopping")];
        let stack = |name: &str, folder: &str| (name.to_string(), folder.to_string());
        // Capital letters make no difference, except on Linux.
        let shop = if cfg!(target_os = "linux") { r"C:\code\shop" } else { r"c:\code\shop" };
        find_docker(&mut list, &[stack("shop", shop), stack("shop-dev", r"C:\code\shop\dev"), stack("admin", "C:/code/shop/admin/docker"), stack("else", r"D:\x")]);
        assert_eq!(list.map(|p| p.docker), [Some("shop".into()), Some("admin".into()), None]);
        assert_eq!(compose_name("_My Shop.v2"), "myshopv2");
    }
}
