mod app;
mod metrics;
mod processes;

use crate::app::SysPulseApp;
use crate::metrics::{
    SystemMetrics, compute_cpu_metrics, format_kib, format_uptime, read_hostname,
    read_load_average, read_memory_metrics, read_proc_stat, read_temperatures, read_uptime_secs,
};
use crate::processes::{ProcessInfo, ProcessSampler, SortColumn, sort_processes};
use serde::Serialize;
use std::env;
use std::process;
use std::thread;
use std::time::Duration;

#[derive(Serialize)]
struct SnapshotOutput {
    system: SystemMetrics,
    top_processes: Vec<ProcessInfo>,
}

fn collect_snapshot() -> SnapshotOutput {
    let prev_cpu = read_proc_stat();
    let mut sampler = ProcessSampler::new(prev_cpu.overall.total);

    // Brief sampling window so CPU% deltas are meaningful in CLI mode
    thread::sleep(Duration::from_millis(250));

    let curr_cpu = read_proc_stat();
    let cpu = compute_cpu_metrics(&prev_cpu, &curr_cpu);
    let memory = read_memory_metrics();
    let load_avg = read_load_average();
    let uptime_secs = read_uptime_secs();
    let hostname = read_hostname();
    let temperatures = read_temperatures();

    let mut procs = sampler.sample(curr_cpu.overall.total);
    sort_processes(&mut procs, SortColumn::Cpu, true);
    procs.truncate(10);

    SnapshotOutput {
        system: SystemMetrics {
            hostname,
            uptime_secs,
            load_avg,
            cpu,
            memory,
            temperatures,
        },
        top_processes: procs,
    }
}

fn print_help() {
    println!(
        "\
SysPulse v{} — Native Linux Task Manager & Hardware Monitor

USAGE:
    syspulse [OPTIONS]

OPTIONS:
    --snapshot       Print a formatted system summary and top 10 processes
    --json           Print system metrics and top 10 processes as JSON
    -h, --help       Show this help message
    -V, --version    Show version information

Run without options to launch the native GUI.",
        env!("CARGO_PKG_VERSION")
    );
}

fn print_snapshot(snap: &SnapshotOutput) {
    let sys = &snap.system;
    println!(
        "SysPulse v{} — {} (uptime: {})",
        env!("CARGO_PKG_VERSION"),
        sys.hostname,
        format_uptime(sys.uptime_secs)
    );
    println!("{}", "=".repeat(64));
    println!(
        "CPU:    {:5.1}% ({} cores)  |  Load Avg: {:.2} {:.2} {:.2}",
        sys.cpu.overall_percent,
        sys.cpu.core_count,
        sys.load_avg.one,
        sys.load_avg.five,
        sys.load_avg.fifteen
    );
    println!(
        "Memory: {} / {} ({:.1}%)",
        format_kib(sys.memory.used_kib),
        format_kib(sys.memory.total_kib),
        sys.memory.used_percent()
    );
    if sys.memory.swap_total_kib > 0 {
        println!(
            "Swap:   {} / {} ({:.1}%)",
            format_kib(sys.memory.swap_used_kib),
            format_kib(sys.memory.swap_total_kib),
            sys.memory.swap_percent()
        );
    }

    if !sys.temperatures.is_empty() {
        println!("\nTemperatures:");
        for t in sys.temperatures.iter().take(6) {
            println!("  {:<32} {:5.1} °C ({})", t.label, t.celsius, t.source);
        }
    }

    println!("\nTop 10 Processes (by CPU / Memory):");
    println!(
        "  {:>7}  {:<24}  {:>5}  {:>7}  {:>10}",
        "PID", "NAME", "STATE", "CPU %", "MEMORY"
    );
    for p in &snap.top_processes {
        let name: String = p.name.chars().take(24).collect();
        println!(
            "  {:>7}  {:<24}  {:>5}  {:>6.1}%  {:>10}",
            p.pid,
            name,
            p.state,
            p.cpu_percent,
            format_kib(p.memory_kib)
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    if let Some(arg) = args.first().map(|s| s.as_str()) {
        match arg {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("syspulse {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--snapshot" => {
                let snap = collect_snapshot();
                print_snapshot(&snap);
                return;
            }
            "--json" => {
                let snap = collect_snapshot();
                match serde_json::to_string_pretty(&snap) {
                    Ok(json) => println!("{json}"),
                    Err(err) => {
                        eprintln!("Failed to serialize JSON: {err}");
                        process::exit(1);
                    }
                }
                return;
            }
            other => {
                eprintln!("Unknown option: {other}\nRun 'syspulse --help' for usage.");
                process::exit(2);
            }
        }
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([760.0, 500.0])
            .with_title("SysPulse — Linux Task Manager & Hardware Monitor"),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "SysPulse",
        options,
        Box::new(|cc| Ok(Box::new(SysPulseApp::new(cc)))),
    ) {
        eprintln!("Failed to launch SysPulse GUI: {err}");
        process::exit(1);
    }
}
