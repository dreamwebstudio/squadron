//! What the person chose on the Settings screen: a theme, and the limits to be told about.
//! Limits only warn. Squadron never stops anything because one is passed.

use crate::App;
use serde_json::{json, Value};
use std::path::Path;

pub const THEMES: [&str; 6] = ["graphite", "deep", "nebula", "aurora", "mars", "steel"];
/// Each limit with its usual value and the highest one that makes sense. 0 turns a limit off.
const LIMITS: [(&str, u64, u64); 7] = [("cpu", 95, 100), ("memory", 90, 100), ("drive", 90, 100), ("card", 85, 110), ("agents", 0, 200), ("containers", 0, 500), ("usage", 80, 100)];

pub fn read(workspace: &Path) -> Value {
    let kept = std::fs::read_to_string(workspace.join("settings.json")).ok().and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok());
    clean(&kept.unwrap_or(Value::Null), &Value::Null)
}

/// Keeps what makes sense from `new`, then from `old`, then the usual values.
fn clean(new: &Value, old: &Value) -> Value {
    let theme = [new, old].into_iter().filter_map(|v| v["theme"].as_str()).find(|t| THEMES.contains(t)).unwrap_or(THEMES[0]);
    let limits: serde_json::Map<String, Value> = LIMITS
        .iter()
        .map(|&(name, usual, most)| {
            let set = [new, old].into_iter().find_map(|v| v["limits"][name].as_u64()).unwrap_or(usual);
            (name.to_string(), json!(set.min(most)))
        })
        .collect();
    // Whether the window about checklists has been seen.
    let welcomed = [new, old].iter().any(|v| v["welcomed"] == true);
    // What the person pays a month for their plans, to set against what the API would cost. 0 is not filled in.
    let paid = [new, old].into_iter().find_map(|v| v["paid"].as_f64()).filter(|n| (0.0..=100_000.0).contains(n)).unwrap_or(0.0);
    // Whether Squadron Build opens along with this app, on a PC that has it.
    let together = [new, old].into_iter().find_map(|v| v["together"].as_bool()).unwrap_or(true);
    json!({ "theme": theme, "limits": limits, "welcomed": welcomed, "paid": paid, "together": together })
}

pub fn save(app: &App, input: &Value) -> Result<Value, String> {
    let mut kept = app.settings.lock().unwrap();
    let new = clean(input, &kept);
    std::fs::create_dir_all(&app.workspace).and_then(|_| std::fs::write(app.workspace.join("settings.json"), serde_json::to_string_pretty(&new).unwrap_or_default())).map_err(|e| format!("Could not save the settings: {e}"))?;
    *kept = new.clone();
    Ok(new)
}

/// What is measured against the limits.
#[derive(Default)]
pub struct Now {
    /// The average of the last minute, so a short burst does not count.
    pub cpu: f64,
    pub memory: f64,
    /// Name and how full it is.
    pub drives: Vec<(String, f64)>,
    pub card: Option<f64>,
    pub agents: usize,
    pub containers: usize,
    /// Name and how much is used up.
    pub usage: Vec<(String, f64)>,
}

/// The limits that are passed right now, each with words for people.
pub fn passed(settings: &Value, now: &Now) -> Vec<Value> {
    let limit = |name: &str| settings["limits"][name].as_f64().filter(|&n| n > 0.0);
    let mut list = Vec::new();
    let mut check = |name: &str, value: f64, text: String| {
        if limit(name).is_some_and(|most| value >= most) {
            list.push(json!({ "limit": name, "value": value.round(), "text": text }));
        }
    };
    for (name, used) in &now.usage {
        check("usage", *used, format!("{name} {used:.0}% used"));
    }
    check("cpu", now.cpu, format!("CPU at {:.0}%", now.cpu));
    check("memory", now.memory, format!("Memory at {:.0}%", now.memory));
    for (name, used) in &now.drives {
        check("drive", *used, format!("{} {used:.0}% full", name.trim_end_matches('\\')));
    }
    if let Some(heat) = now.card {
        check("card", heat, format!("Graphics card at {heat:.0}°C"));
    }
    check("agents", now.agents as f64, format!("{} agents open", now.agents));
    check("containers", now.containers as f64, format!("{} containers running", now.containers));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_settings_that_make_sense() {
        let usual = clean(&Value::Null, &Value::Null);
        assert_eq!((usual["theme"].as_str(), usual["limits"]["memory"].as_u64()), (Some("graphite"), Some(90)));
        let one = clean(&json!({ "theme": "mars", "limits": { "cpu": 70 } }), &usual);
        let two = clean(&json!({ "theme": "<b>", "limits": { "memory": 5000, "agents": -2, "other": 1 } }), &one);
        assert_eq!((two["theme"].as_str(), two["limits"]["cpu"].as_u64(), two["limits"]["memory"].as_u64(), two["limits"]["agents"].as_u64()), (Some("mars"), Some(70), Some(100), Some(0)));
        assert!(two["limits"]["other"].is_null());
        let paid = clean(&json!({ "paid": 220 }), &two);
        assert_eq!((clean(&json!({ "theme": "mars" }), &paid)["paid"].as_f64(), clean(&json!({ "paid": -5 }), &paid)["paid"].as_f64()), (Some(220.0), Some(0.0)));
        assert_eq!((&two["welcomed"], &clean(&one, &json!({ "welcomed": true }))["welcomed"]), (&json!(false), &json!(true)));
    }

    #[test]
    fn tells_which_limits_are_passed() {
        let settings = json!({ "limits": { "cpu": 90, "memory": 0, "drive": 80, "usage": 75, "agents": 3 } });
        let now = Now { cpu: 89.0, memory: 99.0, drives: vec![("C:\\".into(), 81.2), ("D:\\".into(), 10.0)], agents: 3, usage: vec![("Weekly".into(), 76.0)], ..Now::default() };
        let words: Vec<String> = passed(&settings, &now).iter().map(|p| p["text"].as_str().unwrap().to_string()).collect();
        assert_eq!(words, ["Weekly 76% used", "C: 81% full", "3 agents open"]);
    }
}
