# SysPulse

A fast, native Linux Task Manager & hardware monitor (inspired by Windows Task Manager & HWiNFO) written in Rust with `eframe`/`egui`.

SysPulse reads Linux system metrics directly from `/proc` and `/sys` with zero heavy monitoring dependencies.

## Features

- **Real-Time CPU Monitoring:** Overall utilization with a live rolling line chart plus per-core usage bars.
- **Memory & Swap Tracking:** Live RAM and Swap breakdown with a rolling usage chart.
- **Hardware Temperature Sensors:** Reads `/sys/class/thermal` and `/sys/class/hwmon` sensors with color-coded thermal bars.
- **Interactive Process Manager:** Search/filter by name or PID, sort by CPU%, Memory, PID, or Name, and safely terminate processes (`SIGTERM` / `SIGKILL`) with confirmation.
- **CLI Mode:** Instant terminal snapshots (`--snapshot`) and machine-readable JSON (`--json`).

## Usage

```bash
# Launch the native GUI
syspulse

# Print a clean system summary + top 10 processes to stdout
syspulse --snapshot

# Print full system metrics and processes as JSON
syspulse --json

# Show CLI options
syspulse --help
```

## Build from Source

```bash
cargo build --release
./target/release/syspulse
```

## Desktop Integration

Install the provided desktop entry for your Linux app launcher:

```bash
cp target/release/syspulse ~/.local/bin/syspulse
cp assets/syspulse.desktop ~/.local/share/applications/syspulse.desktop
```

## License

MIT License — Copyright (c) 2026 Manu. See [LICENSE](LICENSE).
