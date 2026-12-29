//! Where the settings live, and the screen that makes them on a new PC.
//!
//! Settings made by hand, next to the .exe, are used as they are and never written here.
//! Everyone else gets a folder of their own: %APPDATA%\Squadron, ~/.config/squadron or ~/Library/Application Support/Squadron.

use crate::desktop::{self, folder_from, home};
use crate::system::is_drive;
use crate::{projects, text, App};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The settings folder: the one asked for, else the one next to the .exe if it holds settings, else the person's own.
pub fn folder() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    choose(folder_from("SQUADRON_DIR"), beside, desktop::settings())
}

fn choose(asked: Option<PathBuf>, beside: Option<PathBuf>, own: Option<PathBuf>) -> PathBuf {
    let has = |d: &Path, name: &str| d.join(name).is_file();
    let filled = beside.clone().filter(|d| has(d, "groups.json") || (has(d, "projects.json") && has(d, "dev.ps1")));
    asked.or(filled).or(own).or(beside).unwrap_or_default()
}

/// The .exe sits in a folder that holds its settings.
#[cfg(all(any(windows, target_os = "linux"), feature = "share"))]
pub fn kept_beside() -> bool {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).is_some_and(|beside| choose(None, Some(beside.clone()), Some(PathBuf::new())) == beside)
}

/// Nothing has been chosen on this PC yet.
pub fn needed(workspace: &Path) -> bool {
    !workspace.join("groups.json").exists() && !by_hand(workspace)
}

/// Settings with a list of Docker projects or a dev.ps1 are looked after by hand.
pub fn by_hand(workspace: &Path) -> bool {
    ["projects.json", "dev.ps1"].iter().any(|name| workspace.join(name).exists())
}

/// A folder the person can choose.
#[derive(Serialize)]
struct Place {
    path: String,
    /// True: every folder inside is a project. False: only the ones in `projects` are.
    whole: bool,
    projects: Vec<String>,
    /// How many folders are inside.
    folders: usize,
}

const SIGNS: [&str; 11] = [".git", "package.json", "Cargo.toml", "go.mod", "pyproject.toml", "requirements.txt", "composer.json", "pom.xml", "build.gradle", "CMakeLists.txt", "pubspec.yaml"];
/// Never searched: the system, apps, and folders that tools fill.
const SKIP: [&str; 22] = [
    "windows", "program files", "program files (x86)", "programdata", "appdata", "recovery", "perflogs", "users", "system volume information", "node_modules", "vendor",
    "music", "pictures", "videos", "movies", "library", "applications", "snap", "temp", "go", "sdk", "scoop",
];
/// Folders that hold all sorts of things, so only the projects found in them count.
const MIXED: [&str; 3] = ["desktop", "documents", "downloads"];

struct Look {
    project: bool,
    /// An extra worktree of a project that is somewhere else.
    copy: bool,
    inside: Vec<PathBuf>,
}

fn look_in(folder: &Path) -> Option<Look> {
    let mut look = Look { project: false, copy: false, inside: vec![] };
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        look.copy |= name == ".git" && entry.file_type().is_ok_and(|t| t.is_file());
        look.project |= SIGNS.contains(&name.as_str()) || name.ends_with(".sln");
        // file_type does not follow links, so a link never leads the search in a circle.
        if !name.starts_with(['.', '_', '$']) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            look.inside.push(entry.path());
        }
    }
    look.inside.sort();
    Some(look)
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase()
}

fn mixed(path: &Path) -> bool {
    let name = name_of(path);
    path.parent().is_none() || MIXED.contains(&name.as_str()) || name.starts_with("onedrive") || home().is_some_and(|h| projects::key(&h.to_string_lossy()) == projects::key(&path.to_string_lossy()))
}

fn starts() -> Vec<PathBuf> {
    // On Linux and Mac the main drive holds the system itself. The person's own things are in their home folder.
    let mut drives: Vec<PathBuf> = sysinfo::Disks::new_with_refreshed_list().iter().filter(|d| !d.is_removable() && is_drive(d) && d.mount_point() != Path::new("/")).map(|d| d.mount_point().to_path_buf()).collect();
    drives.sort();
    home().into_iter().chain(drives).collect()
}

/// Looks a few folders deep for projects, nearest first, and stops after a few seconds.
fn search(starts: Vec<PathBuf>, limit: Duration) -> Vec<Place> {
    let began = Instant::now();
    let mut seen = HashSet::new();
    let mut held: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut counts: HashMap<PathBuf, usize> = HashMap::new();
    let mut queue: VecDeque<(PathBuf, usize)> = starts.into_iter().map(|p| (p, 0)).collect();
    while let Some((folder, depth)) = queue.pop_front() {
        if began.elapsed() > limit {
            break;
        }
        if !seen.insert(projects::key(&folder.to_string_lossy())) {
            continue;
        }
        let Some(look) = look_in(&folder) else { continue };
        if look.copy {
            continue;
        }
        if look.project && depth > 0 && !mixed(&folder) {
            if let Some(parent) = folder.parent() {
                held.entry(parent.to_path_buf()).or_default().push(folder.to_string_lossy().into_owned());
            }
            continue;
        }
        counts.insert(folder.clone(), look.inside.len());
        if depth < 4 {
            queue.extend(look.inside.into_iter().filter(|p| !SKIP.contains(&name_of(p).as_str())).map(|p| (p, depth + 1)));
        }
    }
    let mut places: Vec<Place> = held
        .into_iter()
        .map(|(parent, projects)| {
            let folders = counts.get(&parent).copied().unwrap_or(0);
            Place { whole: !mixed(&parent) && projects.len() * 2 >= folders, path: parent.to_string_lossy().into_owned(), projects, folders }
        })
        .collect();
    places.sort_by(|a, b| b.projects.len().cmp(&a.projects.len()).then(b.whole.cmp(&a.whole)).then(a.path.cmp(&b.path)));
    places.truncate(15);
    places
}

/// One folder the person typed or chose earlier.
fn place(folder: &Path) -> Result<Place, String> {
    let path = folder.to_string_lossy().into_owned();
    let look = look_in(folder).ok_or("That folder could not be opened.")?;
    if look.project && !mixed(folder) {
        return Ok(Place { projects: vec![path.clone()], path, whole: false, folders: 0 });
    }
    let folders = look.inside.len();
    let projects: Vec<String> = look.inside.iter().filter(|p| look_in(p).is_some_and(|l| l.project)).map(|p| p.to_string_lossy().into_owned()).collect();
    if mixed(folder) && projects.is_empty() {
        return Err("No projects found right inside that folder. Add the folder that holds them.".into());
    }
    Ok(Place { path, whole: !mixed(folder), projects, folders })
}

/// What is chosen now, and what else this PC has.
pub fn read(app: &App) -> Result<Value, String> {
    if by_hand(&app.workspace) {
        return Err("These groups are kept by hand, in groups.json.".into());
    }
    let mut current = vec![];
    for group in projects::groups(&app.workspace).unwrap_or_default().groups {
        for (path, whole) in group.inside.iter().map(|p| (p, true)).chain(group.folders.iter().map(|p| (p, false))) {
            let look = look_in(Path::new(path));
            let inside: Vec<String> = look.iter().flat_map(|l| &l.inside).map(|p| p.to_string_lossy().into_owned()).collect();
            let projects = if whole { inside.clone() } else { vec![path.clone()] };
            current.push(json!({ "group": group.name, "path": path, "whole": whole, "projects": projects, "folders": inside.len(), "gone": look.is_none() }));
        }
    }
    Ok(json!({ "current": current, "found": search(starts(), Duration::from_secs(4)) }))
}

/// "Copy as path" in File Explorer puts quotes around the folder.
pub fn look(input: &Value) -> Result<Value, String> {
    let path = PathBuf::from(text(input, "path")?.trim().trim_matches('"').trim());
    if !path.is_absolute() || !path.is_dir() {
        let example = if cfg!(windows) { "Copy its full address from File Explorer, such as C:\\Projects." } else { "Use its full address, such as /home/you/projects." };
        return Err(format!("That folder was not found. {example}"));
    }
    // Drops a slash at the end, but not the one in C:\
    let path: PathBuf = path.components().collect();
    Ok(json!(place(&path)?))
}

pub fn save(app: &App, input: &Value) -> Result<Value, String> {
    write(&app.workspace, input)?;
    *app.projects.lock().unwrap() = None;
    Ok(json!({ "message": "" }))
}

fn write(workspace: &Path, input: &Value) -> Result<(), String> {
    if by_hand(workspace) {
        return Err("These groups are kept by hand, in groups.json.".into());
    }
    let old = projects::groups(workspace).unwrap_or_default();
    let known: HashSet<&String> = old.groups.iter().flat_map(|g| g.inside.iter().chain(&g.folders)).collect();
    let mut new: projects::Groups = serde_json::from_value(json!({ "groups": input["groups"], "ignore": old.ignore })).map_err(|_| "Those groups could not be read.")?;
    let mut names = HashSet::new();
    for group in &mut new.groups {
        group.name = group.name.trim().to_string();
        let name = group.name.to_lowercase();
        if name.is_empty() || name.chars().count() > 40 {
            return Err("Give every group a name of up to 40 letters.".into());
        }
        if name == "all" || name == "other" {
            return Err(format!("Squadron uses the name {} itself. Choose another.", group.name));
        }
        if !names.insert(name) {
            return Err(format!("There are two groups called {}.", group.name));
        }
        // A folder chosen earlier may be on a drive that is not plugged in now.
        if let Some(path) = group.inside.iter().chain(&group.folders).find(|p| !known.contains(p) && !(Path::new(p).is_absolute() && Path::new(p).is_dir())) {
            return Err(format!("That folder was not found: {path}"));
        }
    }
    let failed = |e: std::io::Error| format!("Could not save in {}: {e}", workspace.display());
    std::fs::create_dir_all(workspace).map_err(failed)?;
    let file = workspace.join("groups.json");
    if file.exists() {
        std::fs::copy(&file, workspace.join("groups.previous.json")).map_err(failed)?;
    }
    // Written next to it first, so a power cut cannot leave half a file.
    let part = workspace.join("groups.new.json");
    std::fs::write(&part, serde_json::to_string_pretty(&new).unwrap()).map_err(failed)?;
    std::fs::rename(&part, &file).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub fn empty_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("squadron-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn chooses_the_settings_folder() {
        let root = empty_folder("choose");
        let (beside, own) = (root.join("app"), root.join("own"));
        fs::create_dir_all(&beside).unwrap();
        let pick = |asked: Option<PathBuf>| choose(asked, Some(beside.clone()), Some(own.clone()));
        assert_eq!(pick(None), own);
        // Some other app's projects.json, for example in Downloads, is not ours.
        fs::write(beside.join("projects.json"), "{}").unwrap();
        assert_eq!(pick(None), own);
        fs::write(beside.join("dev.ps1"), "").unwrap();
        assert_eq!(pick(None), beside);
        assert_eq!(pick(Some(root.join("asked"))), root.join("asked"));
        assert!(needed(&own) && !needed(&beside));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn finds_projects() {
        let root = empty_folder("find");
        for folder in ["code/a/.git", "code/b/.git", "code/b/deep/.git", "code/notes", "stuff/one/.git", "stuff/x", "stuff/y", "stuff/z", "Desktop/site/.git", "node_modules/p/.git", "trees/fix"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("trees/fix/.git"), "gitdir: ../../code/a").unwrap();
        let found = search(vec![root.clone()], Duration::from_secs(20));
        let seen: Vec<(String, bool, usize)> = found.iter().map(|p| (name_of(Path::new(&p.path)), p.whole, p.projects.len())).collect();
        assert_eq!(seen, [("code".into(), true, 2), ("desktop".into(), false, 1), ("stuff".into(), false, 1)]);
        assert!(!place(&root.join("code/a")).unwrap().whole);
        assert!(place(&root.join("stuff")).unwrap().whole);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn saves_groups_and_keeps_the_last_ones() {
        let root = empty_folder("save");
        let (settings, code) = (root.join("settings"), root.join("code"));
        fs::create_dir_all(code.join("shop")).unwrap();
        let groups = |name: &str, path: &Path| json!({ "groups": [{ "name": name, "inside": [path] }] });
        assert!(write(&settings, &groups("All", &code)).is_err());
        assert!(write(&settings, &groups("Work", &root.join("gone"))).is_err());
        assert!(needed(&settings));
        write(&settings, &groups(" Work ", &code)).unwrap();
        assert!(!needed(&settings));
        let list = projects::load_from(&settings, &[]);
        assert_eq!((list.groups, list.projects[0].name.as_str(), list.problems), (vec!["Work".to_string()], "shop", vec![]));
        // A folder that was chosen before may be missing for a while.
        fs::remove_dir_all(&code).unwrap();
        write(&settings, &groups("Play", &code)).unwrap();
        assert!(fs::read_to_string(settings.join("groups.previous.json")).unwrap().contains("Work"));
        // Settings kept by hand are never written.
        fs::write(settings.join("projects.json"), r#"{"projects":[]}"#).unwrap();
        assert!(write(&settings, &json!({ "groups": [] })).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}
