use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cmdline: String,
    pub state: char,
    pub cpu_percent: f32,
    pub memory_kib: u64,
    pub threads: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    Cpu,
    Memory,
    Pid,
    Name,
}

#[derive(Debug, Default)]
pub struct ProcessSampler {
    prev_proc_ticks: HashMap<u32, u64>,
    prev_total_cpu_ticks: u64,
}

impl ProcessSampler {
    pub fn new(initial_total_cpu_ticks: u64) -> Self {
        let mut sampler = Self {
            prev_proc_ticks: HashMap::new(),
            prev_total_cpu_ticks: initial_total_cpu_ticks,
        };
        // Prime initial per-process CPU ticks so the next sample computes deltas accurately
        let _ = sampler.sample(initial_total_cpu_ticks);
        sampler
    }

    pub fn sample(&mut self, current_total_cpu_ticks: u64) -> Vec<ProcessInfo> {
        let total_delta = current_total_cpu_ticks.saturating_sub(self.prev_total_cpu_ticks);
        let mut next_ticks = HashMap::new();
        let mut processes = Vec::new();

        let Ok(entries) = fs::read_dir("/proc") else {
            return processes;
        };

        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(name_str) = fname.to_str() else {
                continue;
            };
            let Ok(pid) = name_str.parse::<u32>() else {
                continue;
            };

            let proc_dir = entry.path();
            let Ok(stat_str) = fs::read_to_string(proc_dir.join("stat")) else {
                continue;
            };
            let Some(parsed) = parse_proc_pid_stat(&stat_str) else {
                continue;
            };

            let proc_ticks = parsed.utime.saturating_add(parsed.stime);
            next_ticks.insert(pid, proc_ticks);

            let cpu_percent = if total_delta > 0 {
                if let Some(&prev) = self.prev_proc_ticks.get(&pid) {
                    let delta = proc_ticks.saturating_sub(prev);
                    ((delta as f64 / total_delta as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    0.0
                }
            } else {
                0.0
            };

            let status_info = fs::read_to_string(proc_dir.join("status"))
                .map(|s| parse_proc_pid_status(&s))
                .unwrap_or_default();

            let cmdline = fs::read(proc_dir.join("cmdline"))
                .ok()
                .map(|bytes| {
                    let text: String = bytes
                        .split(|&b| b == 0)
                        .filter(|s| !s.is_empty())
                        .map(|s| String::from_utf8_lossy(s).into_owned())
                        .collect::<Vec<_>>()
                        .join(" ");
                    text
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| parsed.comm.clone());

            processes.push(ProcessInfo {
                pid,
                name: parsed.comm,
                cmdline,
                state: parsed.state,
                cpu_percent,
                memory_kib: status_info.vm_rss_kib,
                threads: status_info.threads.max(1),
            });
        }

        self.prev_proc_ticks = next_ticks;
        self.prev_total_cpu_ticks = current_total_cpu_ticks;
        processes
    }
}

#[derive(Debug, PartialEq, Eq)]
struct PidStat {
    comm: String,
    state: char,
    utime: u64,
    stime: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PidStatus {
    vm_rss_kib: u64,
    threads: u32,
}

fn parse_proc_pid_stat(content: &str) -> Option<PidStat> {
    let open = content.find('(')?;
    let close = content.rfind(')')?;
    if close <= open {
        return None;
    }

    let comm = content[open + 1..close].to_string();
    let rest = content.get(close + 1..)?.trim();
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // fields[0] = state, fields[11] = utime (14th overall), fields[12] = stime (15th overall)
    if fields.len() < 13 {
        return None;
    }

    let state = fields[0].chars().next().unwrap_or('?');
    let utime = fields[11].parse::<u64>().ok()?;
    let stime = fields[12].parse::<u64>().ok()?;

    Some(PidStat {
        comm,
        state,
        utime,
        stime,
    })
}

fn parse_proc_pid_status(content: &str) -> PidStatus {
    let mut info = PidStatus::default();
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(val) = rest.split_whitespace().next().and_then(|s| s.parse().ok()) {
                info.vm_rss_kib = val;
            }
        } else if let Some(rest) = line.strip_prefix("Threads:") {
            if let Some(val) = rest.split_whitespace().next().and_then(|s| s.parse().ok()) {
                info.threads = val;
            }
        }
    }
    info
}

pub fn sort_processes(procs: &mut [ProcessInfo], column: SortColumn, descending: bool) {
    procs.sort_by(|a, b| {
        let ord = match column {
            SortColumn::Cpu => a
                .cpu_percent
                .partial_cmp(&b.cpu_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.memory_kib.cmp(&b.memory_kib)),
            SortColumn::Memory => a
                .memory_kib
                .cmp(&b.memory_kib)
                .then_with(|| a.pid.cmp(&b.pid)),
            SortColumn::Pid => a.pid.cmp(&b.pid),
            SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        if descending { ord.reverse() } else { ord }
    });
}

pub fn kill_process(pid: u32, force: bool) -> Result<(), String> {
    let signal = if force { "-9" } else { "-15" };
    let output = Command::new("kill")
        .arg(signal)
        .arg(pid.to_string())
        .output()
        .map_err(|e| format!("Failed to invoke kill: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(format!("kill {signal} {pid} failed with status {}", output.status))
        } else {
            Err(stderr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_pid_stat_with_parens_in_name() {
        let sample = "4242 (my (weird) proc) S 1 4242 4242 0 -1 4194304 100 0 0 0 120 35 0 0 20 0 4 0 12345 1000000 500";
        let parsed = parse_proc_pid_stat(sample).expect("should parse stat");
        assert_eq!(parsed.comm, "my (weird) proc");
        assert_eq!(parsed.state, 'S');
        assert_eq!(parsed.utime, 120);
        assert_eq!(parsed.stime, 35);
    }

    #[test]
    fn test_parse_proc_pid_status() {
        let sample = "Name:\tsyspulse\nState:\tR (running)\nPid:\t1234\nVmRSS:\t   48120 kB\nThreads:\t6\n";
        let status = parse_proc_pid_status(sample);
        assert_eq!(status.vm_rss_kib, 48120);
        assert_eq!(status.threads, 6);
    }
}
