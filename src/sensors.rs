//! Fan speeds and temperatures.
//!
//! An NVIDIA card reports its own through nvidia-smi, which comes with its driver. Windows does not
//! share the fans on the motherboard, so those are read from LibreHardwareMonitor when it runs with
//! its web server on. Linux shares them by itself. Nothing here changes a fan or any other setting.

use crate::App;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MONITOR: ([u8; 4], u16) = ([127, 0, 0, 1], 8085);

/// Keeps the readings fresh while the window is open, and rests when nobody is looking.
pub fn watch(app: Arc<App>) {
    std::thread::spawn(move || {
        let (mut next_card, mut next_monitor) = (Instant::now(), Instant::now());
        let (mut card, mut monitor) = (Value::Null, Value::Null);
        loop {
            if app.last_seen.lock().unwrap().elapsed() < Duration::from_secs(8) {
                if Instant::now() >= next_card {
                    card = graphics_card().unwrap_or(Value::Null);
                    next_card = Instant::now() + Duration::from_secs(if card.is_null() { 60 } else { 10 });
                }
                if Instant::now() >= next_monitor {
                    monitor = if cfg!(target_os = "linux") { read_linux(Path::new("/sys/class/hwmon")) } else { hardware_monitor().map_or(Value::Null, |tree| read_monitor(&tree)) };
                    next_monitor = Instant::now() + Duration::from_secs(if monitor.is_null() { 30 } else { 4 });
                }
                *app.sensors.lock().unwrap() = json!({ "card": card, "monitor": monitor });
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

fn graphics_card() -> Option<Value> {
    let output = crate::quiet("nvidia-smi")
        .args(["--query-gpu=name,fan.speed,temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    read_card(&String::from_utf8_lossy(&output.stdout))
}

/// "NVIDIA GeForce RTX 5070, 0, 32, 5, 5264, 12227, 27.14". A card without a fan says "[N/A]".
fn read_card(text: &str) -> Option<Value> {
    let parts: Vec<&str> = text.lines().next()?.split(',').map(str::trim).collect();
    let number = |i: usize| parts.get(i).and_then(|p| p.parse::<f64>().ok());
    number(2)?;
    let name = parts[0].trim_start_matches("NVIDIA ").trim_start_matches("GeForce ");
    Some(json!({ "name": name, "fan": number(1), "temp": number(2), "use": number(3), "memory_mb": number(4), "memory_total_mb": number(5), "watts": number(6) }))
}

fn hardware_monitor() -> Option<Value> {
    let limit = Duration::from_millis(400);
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from(MONITOR), limit).ok()?;
    stream.set_read_timeout(Some(limit)).ok()?;
    stream.set_write_timeout(Some(limit)).ok()?;
    stream.write_all(b"GET /data.json HTTP/1.0\r\nHost: localhost:8085\r\nConnection: close\r\n\r\n").ok()?;
    let mut answer = Vec::new();
    stream.take(4 << 20).read_to_end(&mut answer).ok()?;
    let start = answer.iter().position(|b| *b == b'{')?;
    let end = answer.iter().rposition(|b| *b == b'}')?;
    serde_json::from_slice(answer.get(start..=end)?).ok()
}

/// LibreHardwareMonitor gives a tree of sensors with values such as "1,204 RPM" and "61.5 °C".
fn read_monitor(tree: &Value) -> Value {
    fn walk(node: &Value, fans: &mut Vec<Value>, cpu: &mut Option<f64>, depth: usize) {
        let (name, value) = (node["Text"].as_str().unwrap_or(""), node["Value"].as_str().unwrap_or(""));
        if let Some(rpm) = value.strip_suffix(" RPM") {
            let digits: String = rpm.split(['.', ',']).collect::<Vec<_>>().join("");
            // "1204.0" and "1,204" both mean 1204
            let whole = match rpm.rsplit_once(['.', ',']) {
                Some((start, end)) if end.len() != 3 => start.replace([',', '.'], ""),
                _ => digits,
            };
            if let Ok(rpm) = whole.trim().parse::<u32>() {
                fans.push(json!({ "name": crate::words::short(name, 40), "rpm": rpm }));
            }
        }
        if value.ends_with("°C") && cpu.is_none() && ["CPU Package", "Core (Tctl/Tdie)", "Core (Tctl)"].contains(&name) {
            *cpu = value.trim_end_matches("°C").trim().replace(',', ".").parse().ok();
        }
        if depth < 12 {
            for child in node["Children"].as_array().into_iter().flatten() {
                walk(child, fans, cpu, depth + 1);
            }
        }
    }
    let (mut fans, mut cpu) = (Vec::new(), None);
    walk(tree, &mut fans, &mut cpu, 0);
    json!({ "fans": fans, "cpu_temp": cpu })
}

/// Linux keeps every sensor in a small file: fan1_input is a speed, temp1_input a temperature in thousandths.
fn read_linux(sensors: &Path) -> Value {
    let read = |file: &Path| std::fs::read_to_string(file).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let mut chips: Vec<_> = std::fs::read_dir(sensors).into_iter().flatten().flatten().map(|e| e.path()).collect();
    chips.sort();
    let (mut fans, mut cpu) = (Vec::new(), None);
    for chip in chips {
        let name = read(&chip.join("name")).unwrap_or_default();
        if ["k10temp", "coretemp", "zenpower", "cpu_thermal"].contains(&name.as_str()) && cpu.is_none() {
            cpu = read(&chip.join("temp1_input")).and_then(|t| t.parse::<f64>().ok()).map(|t| t / 1000.0);
        }
        // The fan of a graphics card is shown with the card.
        if ["amdgpu", "nouveau", "i915", "xe"].contains(&name.as_str()) {
            continue;
        }
        for i in 1..=12 {
            let Some(rpm) = read(&chip.join(format!("fan{i}_input"))).and_then(|t| t.parse::<u32>().ok()) else { continue };
            let label = read(&chip.join(format!("fan{i}_label")));
            // A place for a fan with nothing plugged in reads 0 and has no name.
            if rpm > 0 || label.is_some() {
                fans.push(json!({ "name": crate::words::short(&label.unwrap_or_else(|| format!("Fan {i}")), 40), "rpm": rpm }));
            }
        }
    }
    if fans.is_empty() && cpu.is_none() { Value::Null } else { json!({ "fans": fans, "cpu_temp": cpu }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_sensors_of_linux() {
        let root = std::env::temp_dir().join(format!("squadron-hwmon-{}", std::process::id()));
        for (file, text) in [("hwmon0/name", "k10temp"), ("hwmon0/temp1_input", "61500"), ("hwmon1/name", "nct6799"), ("hwmon1/fan1_input", "0"), ("hwmon1/fan2_input", "1204"), ("hwmon1/fan3_input", "0"), ("hwmon1/fan3_label", "Pump"), ("hwmon2/name", "amdgpu"), ("hwmon2/fan1_input", "900")] {
            std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
            std::fs::write(root.join(file), format!("{text}\n")).unwrap();
        }
        assert_eq!(read_linux(&root), json!({ "fans": [{ "name": "Fan 2", "rpm": 1204 }, { "name": "Pump", "rpm": 0 }], "cpu_temp": 61.5 }));
        assert_eq!(read_linux(&root.join("none")), Value::Null);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reads_a_graphics_card() {
        let card = read_card("NVIDIA GeForce RTX 5070, 0, 32, 5, 5264, 12227, 27.14\r\n").unwrap();
        assert_eq!((card["name"].as_str(), card["fan"].as_f64(), card["temp"].as_f64()), (Some("RTX 5070"), Some(0.0), Some(32.0)));
        assert_eq!(read_card("Tesla T4, [N/A], 40, 0, 1, 2, 3").unwrap()["fan"], Value::Null);
        assert!(read_card("NVIDIA-SMI has failed").is_none());
        assert!(read_card("").is_none());
    }

    #[test]
    fn reads_a_hardware_monitor() {
        let leaf = |name: &str, value: &str| json!({ "Text": name, "Value": value, "Children": [] });
        let tree = json!({ "Text": "Sensor", "Value": "Value", "Children": [{ "Text": "PC", "Value": "", "Children": [
            { "Text": "Fans", "Value": "", "Children": [leaf("CPU Fan", "1204 RPM"), leaf("Case", "1,204 RPM"), leaf("Pump", "980.0 RPM")] },
            { "Text": "Temperatures", "Value": "", "Children": [leaf("Core (Tctl/Tdie)", "61.5 °C")] },
        ] }] });
        let seen = read_monitor(&tree);
        assert_eq!(seen["fans"].as_array().unwrap().iter().map(|f| f["rpm"].as_u64().unwrap()).collect::<Vec<_>>(), [1204, 1204, 980]);
        assert_eq!(seen["cpu_temp"], 61.5);
    }
}
