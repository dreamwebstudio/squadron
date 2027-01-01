//! Squadron Build, the app beside this one. Agents are started in Squadron Build and watched in Squadron Observe: two apps, each with a window of
//! its own. Each writes down where it is when it starts, so the other one can open it.

use crate::{desktop, quiet};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const NOTE: &str = "program.txt";

/// Writes down where this program is, for the other one.
pub fn leave_note() {
    let Some((folder, me)) = desktop::folder_from("SQUADRON_DIR").or_else(desktop::settings).zip(std::env::current_exe().ok()) else { return };
    let (file, me) = (folder.join(NOTE), me.display().to_string());
    if std::fs::read_to_string(&file).ok().as_deref() != Some(&me) {
        let _ = std::fs::create_dir_all(&folder).and_then(|_| std::fs::write(file, me));
    }
}

/// Where Squadron Build is: where it says itself, or in the same folder as this program.
pub fn find() -> Option<PathBuf> {
    let noted = |folder: Option<PathBuf>| folder.and_then(|f| std::fs::read_to_string(f.join(NOTE)).ok()).map(|t| PathBuf::from(t.trim()));
    // A test copy, with a port of its own, never finds the person's real one.
    if std::env::var_os("SQUADRON_PORT").is_some() {
        return noted(desktop::folder_from("SQUADRON_PARTNER")).filter(|p| is_it(p));
    }
    let beside = || std::env::current_exe().ok().and_then(|me| Some(me.parent()?.join(format!("Squadron Build{}", std::env::consts::EXE_SUFFIX))));
    // Its settings folder kept the first name it had.
    noted(desktop::settings_of("Hangar")).filter(|p| is_it(p)).or_else(|| beside().filter(|p| is_it(p)))
}

fn is_it(program: &Path) -> bool {
    program.is_absolute() && program.file_stem().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("squadron build")) && program.is_file()
}

/// Shows Squadron Build, or starts it.
pub fn open(words: &[&str]) -> Result<(), String> {
    let program = find().ok_or("Squadron Build is not on this PC.")?;
    let mut child = quiet(&program).args(words).current_dir(program.parent().unwrap_or(&program)).spawn().map_err(|e| format!("Squadron Build did not open: {e}"))?;
    // On Linux and Mac somebody has to notice when it ends.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// A chat in Squadron Build, if this is the id of one.
pub fn chat(id: &str) -> Option<&str> {
    Some(id).filter(|c| !c.is_empty() && c.len() <= 40 && c.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Squadron Build runs some of its chats with Claude Code or Codex, and Squadron sees those by itself as well. They are shown once:
/// as Squadron sees them, with the name they have there, and with what only that app knows, such as that it needs the person.
/// Gives back the reports that stay on their own.
pub fn join(seen: &mut [Value], reports: Vec<Value>) -> Vec<Value> {
    let mut same: HashMap<String, (Value, Value)> = HashMap::new();
    let mut rest: Vec<Value> = Vec::new();
    for report in reports {
        let session = report["session"].as_str().unwrap_or("");
        let twin = (session.len() >= 8).then(|| seen.iter_mut().find(|a| a["lead"] == true && a["id"].as_str().is_some_and(|id| id == session || id.strip_prefix("x:") == Some(session)))).flatten();
        let Some(twin) = twin else { rest.push(report); continue };
        twin["name"] = report["name"].clone();
        twin["hangar"] = report["hangar"].clone();
        if matches!(report["k"].as_str(), Some("you" | "stuck" | "wait")) {
            for part in ["k", "w", "why", "since"] {
                twin[part] = report[part].clone();
            }
        }
        same.insert(report["id"].as_str().unwrap_or("").into(), (twin["id"].clone(), twin["sid"].clone()));
    }
    // Its helpers go on working for it.
    for one in &mut rest {
        for (part, side) in [("boss", 0), ("sid", 1)] {
            if let Some(twin) = one[part].as_str().and_then(|id| same.get(id)) {
                one[part] = if side == 0 { twin.0.clone() } else { twin.1.clone() };
            }
        }
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shows_a_chat_of_hangar_once() {
        let mut seen = vec![json!({ "id": "0a1b-claude", "sid": "0a1b-claude", "lead": true, "name": "abc", "k": "run", "w": "Running" }), json!({ "id": "x:thread-77", "sid": "x:thread-77", "lead": true, "name": "def", "k": "run", "w": "Working" })];
        let report = |id: &str, session: &str, k: &str, boss: &str| json!({ "id": format!("r:hangar-{id}"), "sid": if boss.is_empty() { format!("r:hangar-{id}") } else { boss.into() }, "boss": boss, "lead": boss.is_empty(), "session": session, "hangar": id, "name": format!("Chat {id}"), "k": k, "w": "Asks", "why": "", "since": 5 });
        let rest = join(&mut seen, vec![report("a1", "0a1b-claude", "you", ""), report("a2", "thread-77", "run", ""), report("a3", "", "run", "r:hangar-a1"), report("a4", "", "run", "")]);
        assert_eq!(rest.iter().map(|r| (r["hangar"].as_str().unwrap(), r["boss"].as_str().unwrap(), r["sid"].as_str().unwrap())).collect::<Vec<_>>(), [("a3", "0a1b-claude", "0a1b-claude"), ("a4", "", "r:hangar-a4")]);
        // The name is the one from Squadron Build. What it does is what this app sees, unless it needs the person.
        assert_eq!((seen[0]["name"].as_str(), seen[0]["k"].as_str(), seen[0]["w"].as_str(), seen[0]["hangar"].as_str()), (Some("Chat a1"), Some("you"), Some("Asks"), Some("a1")));
        assert_eq!((seen[1]["k"].as_str(), seen[1]["w"].as_str(), seen[1]["hangar"].as_str()), (Some("run"), Some("Working"), Some("a2")));
    }

    #[test]
    fn takes_only_the_id_of_a_chat() {
        assert_eq!((chat("1a2ceee77df003"), chat(""), chat("--along"), chat("a b"), chat("../x")), (Some("1a2ceee77df003"), None, None, None, None));
    }
}
