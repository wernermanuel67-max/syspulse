use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub total: u64,
    pub idle: u64,
}

impl CpuTimes {
    pub fn usage_percent(prev: CpuTimes, curr: CpuTimes) -> f32 {
        let total_delta = curr.total.saturating_sub(prev.total);
        if total_delta == 0 {
            return 0.0;
        }
        let idle_delta = curr.idle.saturating_sub(prev.idle);
        let active = total_delta.saturating_sub(idle_delta);
        ((active as f64 / total_delta as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[derive(Debug, Clone, Default)]
pub struct CpuRawSnapshot {
    pub overall: CpuTimes,
    pub cores: Vec<CpuTimes>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CpuMetrics {
    pub overall_percent: f32,
    pub core_percents: Vec<f32>,
    pub core_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct MemoryMetrics {
    pub total_kib: u64,
    pub available_kib: u64,
    pub used_kib: u64,
    pub swap_total_kib: u64,
    pub swap_used_kib: u64,
}

impl MemoryMetrics {
    pub fn used_percent(&self) -> f32 {
        if self.total_kib == 0 {
            return 0.0;
        }
        ((self.used_kib as f64 / self.total_kib as f64) * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn swap_percent(&self) -> f32 {
        if self.swap_total_kib == 0 {
            return 0.0;
        }
        ((self.swap_used_kib as f64 / self.swap_total_kib as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LoadAverage {
    pub one: f32,
    pub five: f32,
    pub fifteen: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TempSensor {
    pub label: String,
    pub source: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SystemMetrics {
    pub hostname: String,
    pub uptime_secs: u64,
    pub load_avg: LoadAverage,
    pub cpu: CpuMetrics,
    pub memory: MemoryMetrics,
    pub temperatures: Vec<TempSensor>,
}

pub fn parse_proc_stat(content: &str) -> CpuRawSnapshot {
    let mut overall = CpuTimes::default();
    let mut cores = Vec::new();

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else {
            continue;
        };

        if label == "cpu" || (label.starts_with("cpu") && label[3..].chars().all(|c| c.is_ascii_digit())) {
            let nums: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
            if nums.len() < 4 {
                continue;
            }
            // user, nice, system, idle, iowait, irq, softirq, steal
            let idle = nums[3].saturating_add(nums.get(4).copied().unwrap_or(0));
            let total: u64 = nums.iter().take(8).copied().sum();
            let times = CpuTimes { total, idle };

            if label == "cpu" {
                overall = times;
            } else {
                cores.push(times);
            }
        }
    }

    CpuRawSnapshot { overall, cores }
}

pub fn read_proc_stat() -> CpuRawSnapshot {
    match fs::read_to_string("/proc/stat") {
        Ok(content) => parse_proc_stat(&content),
        Err(_) => CpuRawSnapshot::default(),
    }
}

pub fn compute_cpu_metrics(prev: &CpuRawSnapshot, curr: &CpuRawSnapshot) -> CpuMetrics {
    let overall_percent = CpuTimes::usage_percent(prev.overall, curr.overall);
    let core_count = curr.cores.len();
    let core_percents = curr
        .cores
        .iter()
        .enumerate()
        .map(|(idx, &curr_core)| {
            prev.cores
                .get(idx)
                .map(|&prev_core| CpuTimes::usage_percent(prev_core, curr_core))
                .unwrap_or(0.0)
        })
        .collect();

    CpuMetrics {
        overall_percent,
        core_percents,
        core_count,
    }
}

pub fn parse_proc_meminfo(content: &str) -> MemoryMetrics {
    let mut mem_total = 0u64;
    let mut mem_available = None;
    let mut mem_free = 0u64;
    let mut buffers = 0u64;
    let mut cached = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;

    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else {
            continue;
        };
        let Some(val_str) = parts.next() else {
            continue;
        };
        let Ok(val) = val_str.parse::<u64>() else {
            continue;
        };

        match key {
            "MemTotal:" => mem_total = val,
            "MemAvailable:" => mem_available = Some(val),
            "MemFree:" => mem_free = val,
            "Buffers:" => buffers = val,
            "Cached:" => cached = val,
            "SwapTotal:" => swap_total = val,
            "SwapFree:" => swap_free = val,
            _ => {}
        }
    }

    let available_kib = mem_available.unwrap_or_else(|| mem_free.saturating_add(buffers).saturating_add(cached));
    let used_kib = mem_total.saturating_sub(available_kib);
    let swap_used_kib = swap_total.saturating_sub(swap_free);

    MemoryMetrics {
        total_kib: mem_total,
        available_kib,
        used_kib,
        swap_total_kib: swap_total,
        swap_used_kib,
    }
}

pub fn read_memory_metrics() -> MemoryMetrics {
    match fs::read_to_string("/proc/meminfo") {
        Ok(content) => parse_proc_meminfo(&content),
        Err(_) => MemoryMetrics::default(),
    }
}

pub fn read_load_average() -> LoadAverage {
    let Ok(content) = fs::read_to_string("/proc/loadavg") else {
        return LoadAverage::default();
    };
    let mut parts = content.split_whitespace();
    let one = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let five = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let fifteen = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    LoadAverage { one, five, fifteen }
}

pub fn read_uptime_secs() -> u64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0)
}

pub fn read_hostname() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "linux".to_string())
}

pub fn read_temperatures() -> Vec<TempSensor> {
    let mut sensors = Vec::new();

    // 1. Read /sys/class/hwmon/hwmon*/temp*_input (usually most detailed, e.g. coretemp, k10temp, nvme)
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        let mut hwmon_paths: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        hwmon_paths.sort();

        for hwmon in hwmon_paths {
            let chip_name = fs::read_to_string(hwmon.join("name"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| {
                    hwmon
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("hwmon")
                        .to_string()
                });

            if let Ok(files) = fs::read_dir(&hwmon) {
                let mut temp_inputs: Vec<_> = files
                    .filter_map(|f| f.ok().map(|f| f.path()))
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| n.starts_with("temp") && n.ends_with("_input"))
                            .unwrap_or(false)
                    })
                    .collect();
                temp_inputs.sort();

                for input_path in temp_inputs {
                    let Some(fname) = input_path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    let prefix = fname.trim_end_matches("_input");
                    let label_path = hwmon.join(format!("{prefix}_label"));
                    let sensor_label = fs::read_to_string(label_path)
                        .map(|s| s.trim().to_string())
                        .ok()
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| prefix.to_string());

                    if let Some(celsius) = read_millidegrees(&input_path) {
                        sensors.push(TempSensor {
                            label: format!("{chip_name}: {sensor_label}"),
                            source: "hwmon".to_string(),
                            celsius,
                        });
                    }
                }
            }
        }
    }

    // 2. Read /sys/class/thermal/thermal_zone*/temp
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        let mut zones: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("thermal_zone"))
                    .unwrap_or(false)
            })
            .collect();
        zones.sort();

        for zone in zones {
            let zone_type = fs::read_to_string(zone.join("type"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| {
                    zone.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("thermal")
                        .to_string()
                });
            if let Some(celsius) = read_millidegrees(&zone.join("temp")) {
                sensors.push(TempSensor {
                    label: zone_type,
                    source: "thermal_zone".to_string(),
                    celsius,
                });
            }
        }
    }

    sensors
}

fn read_millidegrees(path: &Path) -> Option<f32> {
    let raw = fs::read_to_string(path).ok()?;
    let milli: i64 = raw.trim().parse().ok()?;
    let celsius = milli as f32 / 1000.0;
    if (-50.0..=200.0).contains(&celsius) {
        Some(celsius)
    } else {
        None
    }
}

pub fn format_kib(kib: u64) -> String {
    const MIB: f64 = 1024.0;
    const GIB: f64 = 1024.0 * 1024.0;
    const TIB: f64 = 1024.0 * 1024.0 * 1024.0;

    let val = kib as f64;
    if val >= TIB {
        format!("{:.2} TiB", val / TIB)
    } else if val >= GIB {
        format!("{:.2} GiB", val / GIB)
    } else if val >= MIB {
        format!("{:.1} MiB", val / MIB)
    } else {
        format!("{kib} KiB")
    }
}

pub fn format_uptime(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    if days > 0 {
        format!("{days}d {hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_stat_and_cpu_usage() {
        let snap1 = "\
cpu  100 20 30 850 50 0 0 0 0 0
cpu0 50 10 15 425 25 0 0 0 0 0
cpu1 50 10 15 425 25 0 0 0 0 0
intr 12345
";
        let snap2 = "\
cpu  150 20 50 900 50 0 0 0 0 0
cpu0 100 10 25 450 25 0 0 0 0 0
cpu1 50 10 25 450 25 0 0 0 0 0
";
        let r1 = parse_proc_stat(snap1);
        let r2 = parse_proc_stat(snap2);

        assert_eq!(r1.cores.len(), 2);
        assert_eq!(r2.cores.len(), 2);

        let metrics = compute_cpu_metrics(&r1, &r2);
        assert_eq!(metrics.core_count, 2);
        // Overall delta: total = 1170 - 1050 = 120, idle = 950 - 900 = 50, active = 70 => 58.33%
        assert!((metrics.overall_percent - 58.3333).abs() < 0.1);
        // Core 0 delta: total = 610 - 525 = 85, idle = 475 - 450 = 25, active = 60 => 70.59%
        assert!((metrics.core_percents[0] - 70.588).abs() < 0.1);
        // Core 1 delta: total = 560 - 525 = 35, idle = 475 - 450 = 25, active = 10 => 28.57%
        assert!((metrics.core_percents[1] - 28.571).abs() < 0.1);
    }

    #[test]
    fn test_parse_proc_meminfo() {
        let sample = "\
MemTotal:       16384000 kB
MemFree:         2000000 kB
MemAvailable:    6144000 kB
Buffers:          500000 kB
Cached:          3500000 kB
SwapTotal:       4194304 kB
SwapFree:        3145728 kB
";
        let mem = parse_proc_meminfo(sample);
        assert_eq!(mem.total_kib, 16_384_000);
        assert_eq!(mem.available_kib, 6_144_000);
        assert_eq!(mem.used_kib, 10_240_000);
        assert_eq!(mem.swap_total_kib, 4_194_304);
        assert_eq!(mem.swap_used_kib, 1_048_576);
        assert!((mem.used_percent() - 62.5).abs() < 0.01);
        assert!((mem.swap_percent() - 25.0).abs() < 0.01);
    }

    #[test]
    fn test_format_kib() {
        assert_eq!(format_kib(512), "512 KiB");
        assert_eq!(format_kib(2048), "2.0 MiB");
        assert_eq!(format_kib(1024 * 1024 * 16), "16.00 GiB");
        assert_eq!(format_kib(1024 * 1024 * 1024 * 2), "2.00 TiB");
    }

    #[test]
    fn test_format_uptime() {
        assert_eq!(format_uptime(45), "00:00:45");
        assert_eq!(format_uptime(3661), "01:01:01");
        assert_eq!(format_uptime(90061), "1d 01:01:01");
    }
}
