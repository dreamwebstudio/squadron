//! How many more agents fit on this PC, from what the agents here really used.
//! Every minute at work counts as one measurement. With too few of them there is no answer: Squadron does not guess.

use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const FILE: &str = "measured.json";
const MINUTE: Duration = Duration::from_secs(60);
const SAVE_EVERY: Duration = Duration::from_secs(300);
/// The last 24 hours of work are kept, and the answer starts after 15 minutes of it.
const KEEP: usize = 1440;
const ENOUGH: usize = 15;

/// What one agent used in one minute: percent of the processor, and MB of memory.
type Used = (f64, f64);

pub struct Room {
    file: PathBuf,
    minutes: VecDeque<Used>,
    /// This minute so far: the sum and number of processor readings, and the most memory.
    now: HashMap<String, (f64, u32, f64)>,
    began: Instant,
    saved: Instant,
}

/// The PC as it is now, and how full it may get, both in percent.
pub struct Pc {
    pub cpu: f64,
    pub cpu_limit: f64,
    pub memory: f64,
    pub memory_limit: f64,
    pub memory_total_mb: f64,
}

impl Room {
    pub fn new(folder: &std::path::Path) -> Self {
        let file = folder.join(FILE);
        let kept: Vec<Used> = std::fs::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let good = |&(cpu, mb): &Used| (0.0..=100.0).contains(&cpu) && mb.is_finite() && mb > 0.0;
        let minutes = kept.into_iter().filter(good).take(KEEP).collect();
        Room { file, minutes, now: HashMap::new(), began: Instant::now(), saved: Instant::now() }
    }

    /// Takes one reading of every agent at work: its id, processor and memory, with all it started.
    pub fn note(&mut self, working: &[(String, f64, f64)]) {
        if self.began.elapsed() >= MINUTE {
            self.end_minute();
        }
        for (id, cpu, mb) in working {
            let entry = self.now.entry(id.clone()).or_default();
            *entry = (entry.0 + cpu, entry.1 + 1, entry.2.max(*mb));
        }
    }

    fn end_minute(&mut self) {
        self.began = Instant::now();
        let before = self.minutes.len();
        self.minutes.extend(self.now.drain().map(|(_, (cpu, times, mb))| (cpu / times.max(1) as f64, mb)));
        while self.minutes.len() > KEEP {
            self.minutes.pop_front();
        }
        if self.saved.elapsed() >= SAVE_EVERY || (before < ENOUGH && self.minutes.len() >= ENOUGH) {
            self.saved = Instant::now();
            let rounded: Vec<Used> = self.minutes.iter().map(|(cpu, mb)| ((cpu * 100.0).round() / 100.0, mb.round())).collect();
            let _ = std::fs::write(&self.file, serde_json::to_vec(&rounded).unwrap_or_default());
        }
    }

    /// What an agent uses in a heavy minute. Nine out of ten minutes were lighter.
    fn heavy(&self) -> Used {
        let at = |pick: fn(&Used) -> f64| {
            let mut all: Vec<f64> = self.minutes.iter().map(pick).collect();
            all.sort_by(f64::total_cmp);
            all.get(all.len() * 9 / 10).copied().unwrap_or(0.0)
        };
        (at(|u| u.0), at(|u| u.1))
    }

    pub fn answer(&self, pc: &Pc) -> Value {
        if self.minutes.len() < ENOUGH {
            return json!({ "ready": false, "minutes": self.minutes.len(), "enough": ENOUGH });
        }
        let (cpu, mb) = self.heavy();
        let by_cpu = (pc.cpu_limit - pc.cpu).max(0.0) / cpu.max(0.1);
        let by_memory = (pc.memory_limit - pc.memory).max(0.0) / 100.0 * pc.memory_total_mb / mb.max(50.0);
        json!({
            "ready": true, "minutes": self.minutes.len(), "more": by_cpu.min(by_memory).floor(),
            "first": if by_cpu < by_memory { "cpu" } else { "memory" }, "cpu": cpu, "memory_mb": mb,
            "cpu_limit": pc.cpu_limit, "memory_limit": pc.memory_limit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(minutes: Vec<Used>) -> Room {
        Room { file: std::env::temp_dir().join(format!("squadron-room-{}.json", std::process::id())), minutes: minutes.into(), now: HashMap::new(), began: Instant::now(), saved: Instant::now() }
    }
    const PC: Pc = Pc { cpu: 20.0, cpu_limit: 95.0, memory: 70.0, memory_limit: 90.0, memory_total_mb: 64000.0 };

    #[test]
    fn says_nothing_before_it_knows() {
        assert_eq!(room(vec![(1.0, 300.0); ENOUGH - 1]).answer(&PC)["ready"], false);
        assert_eq!(room(vec![(1.0, 300.0); ENOUGH]).answer(&PC)["ready"], true);
    }

    #[test]
    fn counts_with_the_heavy_minutes_and_names_what_runs_out() {
        // 20% of 64000 MB is 12800 MB, and one minute in five took 2000 MB.
        let mut minutes = vec![(1.0, 300.0); 80];
        minutes.extend([(5.0, 2000.0); 20]);
        let seen = room(minutes).answer(&PC);
        assert_eq!((seen["more"].as_f64(), seen["first"].as_str()), (Some(6.0), Some("memory")));
        let seen = room(vec![(25.0, 100.0); 50]).answer(&PC);
        assert_eq!((seen["more"].as_f64(), seen["first"].as_str()), (Some(3.0), Some("cpu")));
        let full = Pc { memory: 93.0, ..PC };
        assert_eq!(room(vec![(1.0, 300.0); 50]).answer(&full)["more"].as_f64(), Some(0.0));
    }

    #[test]
    fn sums_up_a_minute_and_remembers_it() {
        let mut room = room(vec![(1.0, 300.0); ENOUGH - 1]);
        let at = |cpu, mb| vec![("a".to_string(), cpu, mb)];
        room.note(&at(2.0, 500.0));
        room.note(&at(4.0, 400.0));
        room.end_minute();
        assert_eq!(room.minutes.back(), Some(&(3.0, 500.0)));
        let kept: Vec<Used> = serde_json::from_slice(&std::fs::read(&room.file).unwrap()).unwrap();
        std::fs::remove_file(&room.file).unwrap();
        assert_eq!(kept.len(), ENOUGH);
    }
}
