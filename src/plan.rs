//! The checklist an agent keeps while it works, and how much of it is finished.
//!
//! Agents write these lists themselves, each tool in its own way. Squadron only counts what they
//! ticked off, so an agent without a list has no percentage.

use crate::words::short;
use serde_json::{json, Value};

const MOST: usize = 60;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Todo,
    Now,
    Done,
}

#[derive(Clone)]
struct Item {
    id: String, // only for lists that are built one task at a time
    text: String,
    state: State,
}

#[derive(Default, Clone)]
pub struct Plan {
    items: Vec<Item>,
    about: String,
    /// The list was seen from its beginning, not joined halfway.
    pub whole: bool,
    /// When it last changed.
    pub at: i64,
}

fn state(word: &str) -> State {
    match word.trim().to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "completed" | "complete" | "done" | "finished" => State::Done,
        "in_progress" | "doing" | "now" | "active" | "working" => State::Now,
        _ => State::Todo,
    }
}

/// Is this a tool that changes a checklist?
pub fn is_plan(tool: &str) -> bool {
    matches!(tool, "TodoWrite" | "TaskCreate" | "TaskUpdate" | "update_plan") || (tool.starts_with("mcp__ccd_turn__") && (tool.ends_with("__update_plan") || tool.ends_with("__wrap_up")))
}

impl Plan {
    /// Takes one call of a checklist tool. TaskCreate only counts once `created` tells its number.
    pub fn take(&mut self, tool: &str, input: &Value, ts: i64) {
        if !is_plan(tool) || tool == "TaskCreate" {
            return;
        }
        self.at = ts;
        if tool.ends_with("__wrap_up") {
            self.items.iter_mut().for_each(|i| i.state = State::Done);
        } else if tool == "TaskUpdate" {
            let id = input["taskId"].as_str().map_or_else(|| input["taskId"].to_string(), str::to_string);
            if input["status"] == "deleted" {
                self.items.retain(|i| i.id != id);
            } else if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                if let Some(word) = input["status"].as_str() {
                    item.state = state(word);
                }
                if let Some(text) = input["subject"].as_str() {
                    item.text = short(text, 140);
                }
            }
        } else if let Some(list) = ["items", "todos", "plan"].iter().find_map(|k| input[*k].as_array()) {
            self.set(list);
            self.about = short(input["intro"].as_str().unwrap_or(""), 200);
        } else {
            self.step(input);
        }
    }

    /// A whole new list: `content`, `step` or `text`, with a `status`.
    pub fn set(&mut self, list: &[Value]) {
        let text = |v: &Value| short(["content", "step", "text"].iter().find_map(|k| v[*k].as_str()).or(v.as_str()).unwrap_or(""), 140);
        let one = |v: &Value| Item { id: String::new(), text: text(v), state: if v["done"] == true { State::Done } else { state(v["status"].as_str().unwrap_or("")) } };
        self.items = list.iter().map(one).filter(|i| !i.text.is_empty()).take(MOST).collect();
        self.about.clear();
        self.whole = true;
    }

    /// "The next one", or step numbers that count from 1.
    fn step(&mut self, input: &Value) {
        let number = |v: &Value| v.as_u64().and_then(|n| (n as usize).checked_sub(1));
        if input["advance"] == true {
            self.items.iter_mut().filter(|i| i.state == State::Now).for_each(|i| i.state = State::Done);
            if let Some(next) = self.items.iter_mut().find(|i| i.state == State::Todo) {
                next.state = State::Now;
            }
        }
        for n in input["done"].as_array().into_iter().flatten().filter_map(number) {
            if let Some(item) = self.items.get_mut(n) {
                item.state = State::Done;
            }
        }
        if let Some(n) = number(&input["start"]) {
            if let Some(item) = self.items.get_mut(n) {
                item.state = State::Now;
            }
        }
    }

    /// The answer to TaskCreate: "Task #3 created successfully: Write the tests".
    pub fn created(&mut self, answer: &str, ts: i64) {
        let Some((id, text)) = answer.strip_prefix("Task #").and_then(|a| a.split_once(" created successfully: ")) else { return };
        // Everything before it was finished, so this begins a new list.
        if self.finished() || self.items.iter().any(|i| i.id.is_empty()) {
            self.items.clear();
            self.about.clear();
        }
        if self.items.len() < MOST && !self.items.iter().any(|i| i.id == id) {
            self.items.push(Item { id: id.into(), text: short(text, 140), state: State::Todo });
        }
        self.at = ts;
    }

    /// The person asks for something new. A finished list belongs to what they asked before.
    pub fn asked(&mut self) {
        if self.finished() {
            *self = Plan::default();
        }
    }

    pub fn finished(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|i| i.state == State::Done)
    }

    pub fn show(&self) -> Value {
        view(&self.about, "steps", &self.items)
    }
}

/// An agent that wrote no list but gave parts of the work to helpers: each helper is a line, with
/// its name and whether it has finished.
pub fn of_helpers(helpers: Vec<(String, bool)>) -> Value {
    let items: Vec<Item> = helpers.into_iter().map(|(text, done)| Item { id: String::new(), text, state: if done { State::Done } else { State::Now } }).take(MOST).collect();
    view("", "helpers", &items)
}

fn view(about: &str, unit: &str, items: &[Item]) -> Value {
    if items.is_empty() {
        return Value::Null;
    }
    let (done, total) = (items.iter().filter(|i| i.state == State::Done).count(), items.len());
    let word = |s| match s {
        State::Done => "done",
        State::Now => "now",
        State::Todo => "todo",
    };
    let list: Vec<Value> = items.iter().map(|i| json!({ "text": i.text, "s": word(i.state) })).collect();
    json!({ "about": about, "unit": unit, "done": done, "total": total, "percent": done * 100 / total, "items": list })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "mcp__ccd_turn__update_plan";

    fn states(p: &Plan) -> String {
        p.items.iter().map(|i| match i.state { State::Done => 'x', State::Now => '>', State::Todo => '.' }).collect()
    }

    #[test]
    fn follows_a_list_step_by_step() {
        let mut p = Plan::default();
        assert_eq!(p.show(), Value::Null);
        p.take(LIST, &json!({ "intro": "Fixing it", "items": [{ "content": "Look", "status": "in_progress" }, { "content": "Fix", "status": "pending" }, { "content": "Test", "status": "pending" }] }), 1);
        assert_eq!((states(&p).as_str(), p.whole), (">..", true));
        p.take(LIST, &json!({ "advance": true }), 2);
        assert_eq!(states(&p), "x>.");
        let seen = p.show();
        assert_eq!((seen["percent"].as_i64(), seen["done"].as_i64(), seen["total"].as_i64(), seen["about"].as_str(), seen["items"][1]["s"].as_str()), (Some(33), Some(1), Some(3), Some("Fixing it"), Some("now")));
        p.take(LIST, &json!({ "done": [2, 0, 99], "start": 3 }), 3);
        assert_eq!(states(&p), "xx>");
        p.asked();
        assert_eq!(states(&p), "xx>"); // a question in between keeps the list
        p.take("mcp__ccd_turn__wrap_up", &json!({ "recap": "Done" }), 4);
        assert_eq!((states(&p).as_str(), p.show()["percent"].as_i64()), ("xxx", Some(100)));
        p.asked();
        assert_eq!(p.show(), Value::Null);
    }

    #[test]
    fn follows_lists_of_other_tools() {
        let mut p = Plan::default();
        p.take("TodoWrite", &json!({ "todos": [{ "content": "One", "status": "completed" }, { "content": "Two", "status": "pending" }] }), 1);
        assert_eq!(states(&p), "x.");
        p.take("update_plan", &json!({ "plan": [{ "step": "One", "status": "in_progress" }] }), 1);
        assert_eq!(states(&p), ">");
        // One task at a time, known by the number in the answer.
        for (n, text) in [("1", "Read"), ("2", "Write")] {
            p.created(&format!("Task #{n} created successfully: {text}"), 2);
        }
        p.take("TaskUpdate", &json!({ "taskId": "1", "status": "completed" }), 3);
        p.take("TaskUpdate", &json!({ "taskId": "2", "status": "in_progress", "subject": "Write it" }), 3);
        assert_eq!((states(&p).as_str(), p.items[1].text.as_str()), ("x>", "Write it"));
        p.take("TaskUpdate", &json!({ "taskId": "2", "status": "deleted" }), 4);
        assert_eq!(states(&p), "x");
        p.created("Task #3 created successfully: Next job", 5);
        assert_eq!((states(&p).as_str(), p.items[0].text.as_str()), (".", "Next job"));
        p.created("no such thing", 6);
        p.take("Bash", &json!({ "items": [] }), 6);
        assert_eq!(states(&p), ".");
    }
}
