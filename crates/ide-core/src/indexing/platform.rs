//! Coarse platform readings for the indexing governor: memory pressure,
//! battery and thermal state. Read only while indexing work is queued, at
//! most every [`super::governor::SAMPLE_EVERY`]; never polled when idle.
//!
//! Linux reads `/proc/meminfo` and `/sys/class/power_supply`. Other
//! platforms report nothing yet (`None`: no constraint, shown as unknown);
//! their readers need system calls without an approved exception (ADR 0064). No
//! platform reports thermal state here yet.

use super::governor::{MemoryPressure, Signals};

pub(crate) fn sample(signals: &mut Signals) {
    signals.memory = memory();
    signals.on_battery = on_battery();
    signals.thermal = None;
}

/// Pressure from available against total memory.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn pressure(available: u64, total: u64) -> Option<MemoryPressure> {
    if total == 0 {
        return None;
    }
    Some(if available * 10 < total {
        MemoryPressure::Critical
    } else if available * 4 < total {
        MemoryPressure::Elevated
    } else {
        MemoryPressure::Normal
    })
}

/// Free against total memory, from a small text the kernel makes: cheap
/// enough for any thread, but read it only when something depends on it.
#[cfg(target_os = "linux")]
pub(crate) fn memory() -> Option<MemoryPressure> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| -> Option<u64> {
        text.lines()
            .find(|l| l.starts_with(name))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    };
    pressure(field("MemAvailable:")?, field("MemTotal:")?)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn memory() -> Option<MemoryPressure> {
    None
}

/// On battery: a battery is present and no mains supply is online.
#[cfg(target_os = "linux")]
fn on_battery() -> Option<bool> {
    let dir = std::fs::read_dir("/sys/class/power_supply").ok()?;
    let mut battery = false;
    let mut mains_online = false;
    for entry in dir.flatten().take(32) {
        let path = entry.path();
        let kind = std::fs::read_to_string(path.join("type")).unwrap_or_default();
        match kind.trim() {
            "Battery" => battery = true,
            "Mains" | "USB"
                if std::fs::read_to_string(path.join("online")).is_ok_and(|s| s.trim() == "1") =>
            {
                mains_online = true;
            }
            _ => {}
        }
    }
    battery.then_some(!mains_online)
}

#[cfg(not(target_os = "linux"))]
fn on_battery() -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_levels() {
        assert_eq!(pressure(50, 100), Some(MemoryPressure::Normal));
        assert_eq!(pressure(20, 100), Some(MemoryPressure::Elevated));
        assert_eq!(pressure(5, 100), Some(MemoryPressure::Critical));
        assert_eq!(pressure(5, 0), None);
    }
}
