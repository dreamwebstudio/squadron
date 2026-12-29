//! Teaches the person's agents to keep the checklist that Squadron shows.
//!
//! They can paste a text into an agent, which then sets itself up, or let Squadron make the same change.
//! Squadron only writes when they press that button, and keeps everything else in those files.

use crate::desktop::{folder_from, home};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NOTE: &str = include_str!("agents.md");
#[cfg(any(test, all(any(windows, target_os = "linux"), feature = "share")))]
const START: &str = "<!-- Squadron -->";
#[cfg(any(test, all(any(windows, target_os = "linux"), feature = "share")))]
const END: &str = "<!-- /Squadron -->";
/// Newer Claude models have no checklist tool in Claude Code until this is on.
const SWITCH: &str = "CLAUDE_CODE_ENABLE_TODO_TOOLS";

/// The folders where the agents keep their own files.
pub struct Homes {
    claude: PathBuf,
    chatgpt: PathBuf,
}

impl Homes {
    pub fn new() -> Homes {
        let place = |name: &str, usual: &str| folder_from(name).unwrap_or_else(|| home().unwrap_or_default().join(usual));
        Homes { claude: place("CLAUDE_CONFIG_DIR", ".claude"), chatgpt: place("CODEX_HOME", ".codex") }
    }

    fn notes(&self) -> [PathBuf; 2] {
        [self.claude.join("CLAUDE.md"), self.chatgpt.join("AGENTS.md")]
    }

    fn show(&self, port: u16) -> Value {
        let [claude, chatgpt] = self.notes();
        let settings = self.claude.join("settings.json");
        // The files that still need a change. None left means the tool is set up.
        let left = |files: Vec<(PathBuf, bool)>| files.into_iter().filter(|(_, ready)| !ready).map(|(file, _)| file.display().to_string()).collect::<Vec<_>>();
        let tools = [("Claude Code", &self.claude, left(vec![(claude.clone(), noted(&claude)), (settings.clone(), switched(&settings))])), ("ChatGPT", &self.chatgpt, left(vec![(chatgpt.clone(), noted(&chatgpt))]))];
        let tools: Vec<Value> = tools.iter().map(|(name, home, files)| json!({ "name": name, "here": home.is_dir(), "ready": files.is_empty(), "files": files })).collect();
        json!({ "text": self.text(port), "tools": tools })
    }

    /// What the person pastes. It has the real places in it, so the agent does not have to look for them.
    fn text(&self, port: u16) -> String {
        let [claude, chatgpt] = self.notes();
        format!(
            "Set yourself up for Squadron, an app on my PC that shows me how far along my agents are. Do this once, for all my projects, so change your own user-wide files and not this project.\n\n\
            1. Add the note below to the end of your user-wide instructions. Make the file if it is missing, keep everything that is in it, and skip this if the note is already there.\n\
            \x20  - Claude Code: {}\n\
            \x20  - ChatGPT or Codex: {}\n\
            \x20  - Any other tool: your own user-wide instructions. Also read http://127.0.0.1:{port}/hook and report your work there.\n\
            2. Only in Claude Code: in {}, set \"{SWITCH}\" to \"1\" inside \"env\". It turns on your task list tool. Keep every other setting.\n\
            3. Follow the note from now on, and tell me in one line when you are done.\n\nThe note:\n\n{}",
            claude.display(),
            chatgpt.display(),
            self.claude.join("settings.json").display(),
            NOTE.replace('\r', "").trim_end()
        )
    }

    /// Makes the same changes for the agents that are on this PC.
    fn set_up(&self) -> Result<Vec<&'static str>, String> {
        let [claude, chatgpt] = self.notes();
        let mut done = vec![];
        if self.claude.is_dir() {
            switch_on(&self.claude.join("settings.json"))?;
            add_note(&claude)?;
            done.push("Claude Code");
        }
        if self.chatgpt.is_dir() {
            add_note(&chatgpt)?;
            done.push("ChatGPT");
        }
        if done.is_empty() { Err("Claude Code and ChatGPT were not found on this PC. Paste the text into the agent you use.".into()) } else { Ok(done) }
    }

    /// Takes out the note again, and nothing the person wrote.
    #[cfg(any(test, all(any(windows, target_os = "linux"), feature = "share")))]
    pub fn forget(&self) {
        for file in self.notes() {
            let Ok(old) = std::fs::read_to_string(&file) else { continue };
            let Some(from) = old.find(START) else { continue };
            let Some(to) = old[from..].find(END).map(|n| from + n + END.len()) else { continue };
            let (before, after) = (old[..from].trim_end(), old[to..].trim_start());
            let new = if before.is_empty() || after.is_empty() { format!("{before}{after}") } else { format!("{before}\n\n{after}") };
            let _ = if new.is_empty() { std::fs::remove_file(&file) } else { replace(&file, &old, &(new.trim_end().to_string() + "\n")) };
        }
    }
}

pub fn read(port: u16) -> Value {
    Homes::new().show(port)
}

pub fn save(port: u16) -> Result<Value, String> {
    let homes = Homes::new();
    let done = homes.set_up()?;
    let mut answer = homes.show(port);
    answer["message"] = json!(format!("{} set up. New sessions keep a checklist from now on.", if done.len() > 1 { format!("{} are", done.join(" and ")) } else { format!("{} is", done[0]) }));
    Ok(answer)
}

/// An agent may have put the note in its own words, so the marks are not needed.
fn noted(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|t| t.contains("Squadron") && t.contains("checklist"))
}

fn plain(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

fn is_on(value: &Value) -> bool {
    value == 1 || value == true || value.as_str().is_some_and(|v| ["1", "true", "yes", "on"].contains(&v.to_ascii_lowercase().as_str()))
}

fn switched(file: &Path) -> bool {
    std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(plain(&t)).ok()).is_some_and(|v| is_on(&v["env"][SWITCH]))
}

/// Written into the same file, because agents keep it open. If that fails halfway, the old text goes back.
fn replace(file: &Path, old: &str, new: &str) -> std::io::Result<()> {
    std::fs::write(file, new).inspect_err(|_| {
        let _ = std::fs::write(file, old);
    })
}

/// The text of a file, or nothing if it does not exist yet. Anything else is left alone.
fn text_of(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read {}, so it was not changed: {e}", file.display())),
    }
}

fn put(file: &Path, old: Option<String>, new: &str) -> Result<(), String> {
    match old {
        Some(old) => replace(file, &old, new),
        None => std::fs::write(file, new),
    }
    .map_err(|e| format!("Could not change {}: {e}", file.display()))
}

fn add_note(file: &Path) -> Result<(), String> {
    if noted(file) {
        return Ok(());
    }
    let old = text_of(file)?;
    let note = NOTE.replace('\r', "");
    let kept = old.as_deref().unwrap_or("").trim_end();
    let new = if kept.is_empty() { note } else { format!("{kept}\n\n{note}") };
    let new = if kept.contains("\r\n") { new.replace("\r\n", "\n").replace('\n', "\r\n") } else { new };
    put(file, old, &new)
}

fn switch_on(file: &Path) -> Result<(), String> {
    if switched(file) {
        return Ok(());
    }
    let old = text_of(file)?;
    let text = old.as_deref().map(plain).unwrap_or("").trim();
    let odd = || format!("{} is not written the usual way, so it was not changed. Paste the text into Claude Code instead.", file.display());
    let mut all: Value = if text.is_empty() { json!({}) } else { serde_json::from_str(text).map_err(|_| odd())? };
    all.as_object_mut().ok_or_else(odd)?.entry("env").or_insert_with(|| json!({})).as_object_mut().ok_or_else(odd)?.insert(SWITCH.into(), json!("1"));
    let new = serde_json::to_string_pretty(&all).map_err(|_| odd())? + "\n";
    put(file, old, &new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn homes(name: &str) -> (PathBuf, Homes) {
        let root = std::env::temp_dir().join(format!("squadron-connect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let homes = Homes { claude: root.join(".claude"), chatgpt: root.join(".codex") };
        fs::create_dir_all(&homes.claude).unwrap();
        (root, homes)
    }
    fn ready(homes: &Homes) -> Vec<bool> {
        homes.show(1)["tools"].as_array().unwrap().iter().map(|t| t["ready"] == true).collect()
    }

    #[test]
    fn sets_up_and_forgets_without_touching_the_rest() {
        let (root, homes) = homes("keep");
        let (note, settings) = (homes.claude.join("CLAUDE.md"), homes.claude.join("settings.json"));
        fs::write(&note, "# Mine\r\n\r\nBe kind.\r\n").unwrap();
        fs::write(&settings, "\u{feff}{ \"zebra\": 1, \"env\": { \"B\": \"é\" }, \"allow\": [1.5, null] }").unwrap();
        assert_eq!(ready(&homes), [false, false]);
        assert_eq!(homes.set_up().unwrap(), ["Claude Code"]);
        assert_eq!(ready(&homes), [true, false]);
        assert!(!homes.chatgpt.exists());
        let text = fs::read_to_string(&settings).unwrap();
        let all: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(all, json!({ "zebra": 1, "env": { "B": "é", SWITCH: "1" }, "allow": [1.5, null] }));
        assert!(text.find("zebra") < text.find("env") && text.find("env") < text.find("allow"));
        let first = fs::read_to_string(&note).unwrap();
        assert!(first.starts_with("# Mine\r\n\r\nBe kind.\r\n\r\n<!-- Squadron -->\r\n") && !first.replace("\r\n", "").contains('\n'));
        // A second time changes nothing.
        homes.set_up().unwrap();
        assert_eq!((fs::read_to_string(&note).unwrap(), fs::read_to_string(&settings).unwrap()), (first, text));
        homes.forget();
        assert_eq!(fs::read_to_string(&note).unwrap(), "# Mine\r\n\r\nBe kind.\n");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn makes_missing_files_and_leaves_broken_ones() {
        let (root, homes) = homes("new");
        fs::create_dir_all(&homes.chatgpt).unwrap();
        assert_eq!(homes.set_up().unwrap(), ["Claude Code", "ChatGPT"]);
        assert_eq!(ready(&homes), [true, true]);
        homes.forget();
        assert!(!homes.claude.join("CLAUDE.md").exists() && !homes.chatgpt.join("AGENTS.md").exists());
        for broken in ["{ \"env\": ", "[]", "{ \"env\": 3 }"] {
            fs::write(homes.claude.join("settings.json"), broken).unwrap();
            assert!(homes.set_up().is_err());
            assert_eq!(fs::read_to_string(homes.claude.join("settings.json")).unwrap(), broken);
        }
        fs::remove_dir_all(&root).unwrap();
        assert!(homes.set_up().is_err());
    }
}
