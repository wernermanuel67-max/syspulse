use crate::metrics::{
    CpuRawSnapshot, SystemMetrics, compute_cpu_metrics, format_kib, format_uptime, read_hostname,
    read_load_average, read_memory_metrics, read_proc_stat, read_temperatures, read_uptime_secs,
};
use crate::processes::{ProcessInfo, ProcessSampler, SortColumn, kill_process, sort_processes};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const HISTORY_LEN: usize = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Overview,
    Processes,
    Sensors,
}

#[derive(Debug, Clone)]
struct PendingKill {
    pid: u32,
    name: String,
    force: bool,
}

pub struct SysPulseApp {
    tab: ActiveTab,
    prev_cpu: CpuRawSnapshot,
    metrics: SystemMetrics,
    proc_sampler: ProcessSampler,
    processes: Vec<ProcessInfo>,
    cpu_history: VecDeque<f32>,
    ram_history: VecDeque<f32>,
    last_refresh: Instant,
    refresh_interval: Duration,
    paused: bool,
    search_query: String,
    sort_col: SortColumn,
    sort_desc: bool,
    pending_kill: Option<PendingKill>,
    status_message: Option<(String, bool, Instant)>,
}

impl SysPulseApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_theme(&cc.egui_ctx);

        let initial_cpu = read_proc_stat();
        let proc_sampler = ProcessSampler::new(initial_cpu.overall.total);
        let mem = read_memory_metrics();
        let initial_ram_pct = mem.used_percent();

        let mut cpu_history = VecDeque::with_capacity(HISTORY_LEN);
        let mut ram_history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            cpu_history.push_back(0.0);
            ram_history.push_back(initial_ram_pct);
        }

        let metrics = SystemMetrics {
            hostname: read_hostname(),
            uptime_secs: read_uptime_secs(),
            load_avg: read_load_average(),
            cpu: compute_cpu_metrics(&initial_cpu, &initial_cpu),
            memory: mem,
            temperatures: read_temperatures(),
        };

        let mut app = Self {
            tab: ActiveTab::Overview,
            prev_cpu: initial_cpu,
            metrics,
            proc_sampler,
            processes: Vec::new(),
            cpu_history,
            ram_history,
            last_refresh: Instant::now() - Duration::from_secs(2),
            refresh_interval: Duration::from_secs(1),
            paused: false,
            search_query: String::new(),
            sort_col: SortColumn::Cpu,
            sort_desc: true,
            pending_kill: None,
            status_message: None,
        };
        app.refresh_now();
        app
    }

    fn refresh_now(&mut self) {
        let curr_cpu = read_proc_stat();
        let cpu = compute_cpu_metrics(&self.prev_cpu, &curr_cpu);
        let memory = read_memory_metrics();
        let load_avg = read_load_average();
        let uptime_secs = read_uptime_secs();
        let temperatures = read_temperatures();

        let mut processes = self.proc_sampler.sample(curr_cpu.overall.total);
        sort_processes(&mut processes, self.sort_col, self.sort_desc);

        if self.cpu_history.len() >= HISTORY_LEN {
            self.cpu_history.pop_front();
        }
        self.cpu_history.push_back(cpu.overall_percent);

        if self.ram_history.len() >= HISTORY_LEN {
            self.ram_history.pop_front();
        }
        self.ram_history.push_back(memory.used_percent());

        self.prev_cpu = curr_cpu;
        self.metrics.cpu = cpu;
        self.metrics.memory = memory;
        self.metrics.load_avg = load_avg;
        self.metrics.uptime_secs = uptime_secs;
        self.metrics.temperatures = temperatures;
        self.processes = processes;
        self.last_refresh = Instant::now();
    }

    fn set_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort_col = col;
            self.sort_desc = !matches!(col, SortColumn::Name | SortColumn::Pid);
        }
        sort_processes(&mut self.processes, self.sort_col, self.sort_desc);
    }

    fn render_top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(18, 22, 30))
                    .inner_margin(egui::Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SysPulse")
                            .size(19.0)
                            .strong()
                            .color(Color32::from_rgb(56, 189, 248)),
                    );
                    ui.label(
                        RichText::new("v1.0.0")
                            .size(12.0)
                            .color(Color32::from_rgb(148, 163, 184)),
                    );

                    ui.separator();

                    ui.selectable_value(&mut self.tab, ActiveTab::Overview, "Overview");
                    ui.selectable_value(
                        &mut self.tab,
                        ActiveTab::Processes,
                        format!("Processes ({})", self.processes.len()),
                    );
                    ui.selectable_value(
                        &mut self.tab,
                        ActiveTab::Sensors,
                        format!("Sensors ({})", self.metrics.temperatures.len()),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let pause_label = if self.paused { "Resume" } else { "Pause" };
                        if ui.button(pause_label).clicked() {
                            self.paused = !self.paused;
                        }

                        egui::ComboBox::from_id_salt("refresh_rate")
                            .width(70.0)
                            .selected_text(format!("{:.1}s", self.refresh_interval.as_secs_f32()))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.refresh_interval,
                                    Duration::from_millis(500),
                                    "0.5s",
                                );
                                ui.selectable_value(
                                    &mut self.refresh_interval,
                                    Duration::from_secs(1),
                                    "1.0s",
                                );
                                ui.selectable_value(
                                    &mut self.refresh_interval,
                                    Duration::from_secs(2),
                                    "2.0s",
                                );
                            });

                        ui.separator();

                        ui.label(
                            RichText::new(format!(
                                "{}  |  Up {}  |  Load {:.2} {:.2} {:.2}",
                                self.metrics.hostname,
                                format_uptime(self.metrics.uptime_secs),
                                self.metrics.load_avg.one,
                                self.metrics.load_avg.five,
                                self.metrics.load_avg.fifteen,
                            ))
                            .size(12.5)
                            .color(Color32::from_rgb(148, 163, 184)),
                        );
                    });
                });
            });
    }

    fn render_overview(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);

            // Top charts row: CPU and Memory side-by-side
            ui.columns(2, |cols| {
                card_frame().show(&mut cols[0], |ui| {
                    let cpu_pct = self.metrics.cpu.overall_percent;
                    draw_history_chart(
                        ui,
                        &format!("CPU Utilization ({} cores)", self.metrics.cpu.core_count),
                        &format!("{cpu_pct:.1}%"),
                        &self.cpu_history,
                        Color32::from_rgb(56, 189, 248),
                        Color32::from_rgba_unmultiplied(56, 189, 248, 38),
                        160.0,
                    );
                });

                card_frame().show(&mut cols[1], |ui| {
                    let mem = &self.metrics.memory;
                    let mem_pct = mem.used_percent();
                    draw_history_chart(
                        ui,
                        &format!(
                            "Memory ({} / {})",
                            format_kib(mem.used_kib),
                            format_kib(mem.total_kib)
                        ),
                        &format!("{mem_pct:.1}%"),
                        &self.ram_history,
                        Color32::from_rgb(168, 85, 247),
                        Color32::from_rgba_unmultiplied(168, 85, 247, 38),
                        160.0,
                    );
                });
            });

            ui.add_space(10.0);

            // Memory & Swap detailed bar card
            card_frame().show(ui, |ui| {
                ui.label(RichText::new("Memory & Swap Breakdown").strong().size(14.5));
                ui.add_space(6.0);

                let mem = &self.metrics.memory;
                draw_labeled_bar(
                    ui,
                    "RAM",
                    mem.used_percent(),
                    &format!(
                        "{} used  /  {} available  /  {} total",
                        format_kib(mem.used_kib),
                        format_kib(mem.available_kib),
                        format_kib(mem.total_kib)
                    ),
                    Color32::from_rgb(168, 85, 247),
                );
                ui.add_space(4.0);
                if mem.swap_total_kib > 0 {
                    draw_labeled_bar(
                        ui,
                        "Swap",
                        mem.swap_percent(),
                        &format!(
                            "{} used  /  {} total",
                            format_kib(mem.swap_used_kib),
                            format_kib(mem.swap_total_kib)
                        ),
                        Color32::from_rgb(245, 158, 11),
                    );
                } else {
                    ui.label(
                        RichText::new("Swap: disabled")
                            .size(12.5)
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                }
            });

            ui.add_space(10.0);

            // Per-core CPU usage bars
            card_frame().show(ui, |ui| {
                ui.label(RichText::new("Per-Core CPU Activity").strong().size(14.5));
                ui.add_space(6.0);

                let core_count = self.metrics.cpu.core_percents.len();
                let num_cols = if core_count >= 8 { 4 } else { 2.min(core_count.max(1)) };
                let rows = core_count.div_ceil(num_cols);

                ui.columns(num_cols, |cols| {
                    for (idx, &pct) in self.metrics.cpu.core_percents.iter().enumerate() {
                        let col_idx = idx / rows.max(1);
                        let target = &mut cols[col_idx.min(num_cols - 1)];
                        draw_core_bar(target, idx, pct);
                    }
                });
            });

            // Quick thermal summary on Overview
            if !self.metrics.temperatures.is_empty() {
                ui.add_space(10.0);
                card_frame().show(ui, |ui| {
                    ui.label(RichText::new("Hardware Temperatures (Top Sensors)").strong().size(14.5));
                    ui.add_space(6.0);
                    for sensor in self.metrics.temperatures.iter().take(6) {
                        draw_temp_row(ui, &sensor.label, &sensor.source, sensor.celsius);
                    }
                });
            }
        });
    }

    fn render_processes(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);

        // Search & summary toolbar
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text("Search by process name, command, or PID...")
                    .desired_width(300.0),
            );
            if !self.search_query.is_empty() && ui.button("Clear").clicked() {
                self.search_query.clear();
            }

            if let Some((msg, is_err, ts)) = &self.status_message {
                if ts.elapsed() < Duration::from_secs(6) {
                    ui.separator();
                    let color = if *is_err {
                        Color32::from_rgb(248, 113, 113)
                    } else {
                        Color32::from_rgb(74, 222, 128)
                    };
                    ui.label(RichText::new(msg).color(color));
                }
            }
        });

        ui.add_space(6.0);

        // Sort header row
        let mut clicked_sort: Option<SortColumn> = None;
        ui.horizontal(|ui| {
            let header_btn = |ui: &mut egui::Ui, label: &str, col: SortColumn, width: f32| -> bool {
                let arrow = if self.sort_col == col {
                    if self.sort_desc { " ▼" } else { " ▲" }
                } else {
                    ""
                };
                ui.add_sized(
                    [width, 24.0],
                    egui::Button::new(RichText::new(format!("{label}{arrow}")).strong()),
                )
                .clicked()
            };

            if header_btn(ui, "PID", SortColumn::Pid, 72.0) {
                clicked_sort = Some(SortColumn::Pid);
            }
            if header_btn(ui, "Process Name", SortColumn::Name, 240.0) {
                clicked_sort = Some(SortColumn::Name);
            }
            ui.add_sized([54.0, 24.0], egui::Label::new(RichText::new("State").strong()));
            ui.add_sized([64.0, 24.0], egui::Label::new(RichText::new("Threads").strong()));
            if header_btn(ui, "CPU %", SortColumn::Cpu, 86.0) {
                clicked_sort = Some(SortColumn::Cpu);
            }
            if header_btn(ui, "Memory", SortColumn::Memory, 108.0) {
                clicked_sort = Some(SortColumn::Memory);
            }
            ui.label(RichText::new("Actions").strong());
        });

        if let Some(col) = clicked_sort {
            self.set_sort(col);
        }

        ui.separator();

        let query = self.search_query.trim().to_lowercase();
        let filtered: Vec<&ProcessInfo> = self
            .processes
            .iter()
            .filter(|p| {
                if query.is_empty() {
                    true
                } else {
                    p.name.to_lowercase().contains(&query)
                        || p.cmdline.to_lowercase().contains(&query)
                        || p.pid.to_string().contains(&query)
                }
            })
            .collect();

        let row_height = 24.0;
        let mut kill_request: Option<PendingKill> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, filtered.len(), |ui, row_range| {
                for idx in row_range {
                    let proc = filtered[idx];
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [72.0, row_height],
                            egui::Label::new(
                                RichText::new(proc.pid.to_string())
                                    .monospace()
                                    .color(Color32::from_rgb(148, 163, 184)),
                            ),
                        );

                        let name_resp = ui.add_sized(
                            [240.0, row_height],
                            egui::Label::new(RichText::new(&proc.name).strong()).truncate(),
                        );
                        name_resp.on_hover_text(&proc.cmdline);

                        ui.add_sized(
                            [54.0, row_height],
                            egui::Label::new(RichText::new(proc.state.to_string()).monospace()),
                        );
                        ui.add_sized(
                            [64.0, row_height],
                            egui::Label::new(RichText::new(proc.threads.to_string()).monospace()),
                        );

                        let cpu_color = usage_color(proc.cpu_percent);
                        ui.add_sized(
                            [86.0, row_height],
                            egui::Label::new(
                                RichText::new(format!("{:.1}%", proc.cpu_percent))
                                    .monospace()
                                    .color(cpu_color),
                            ),
                        );

                        ui.add_sized(
                            [108.0, row_height],
                            egui::Label::new(
                                RichText::new(format_kib(proc.memory_kib)).monospace(),
                            ),
                        );

                        if ui
                            .small_button("Kill")
                            .on_hover_text("Send SIGTERM (graceful termination)")
                            .clicked()
                        {
                            kill_request = Some(PendingKill {
                                pid: proc.pid,
                                name: proc.name.clone(),
                                force: false,
                            });
                        }

                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Force")
                                        .small()
                                        .color(Color32::from_rgb(248, 113, 113)),
                                )
                                .small(),
                            )
                            .on_hover_text("Send SIGKILL (immediate termination)")
                            .clicked()
                        {
                            kill_request = Some(PendingKill {
                                pid: proc.pid,
                                name: proc.name.clone(),
                                force: true,
                            });
                        }
                    });
                }
            });

        if let Some(req) = kill_request {
            self.pending_kill = Some(req);
        }
    }

    fn render_sensors(&self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.0);
            card_frame().show(ui, |ui| {
                ui.label(
                    RichText::new("Hardware Temperature Sensors (/sys/class/hwmon & /sys/class/thermal)")
                        .strong()
                        .size(15.0),
                );
                ui.add_space(8.0);

                if self.metrics.temperatures.is_empty() {
                    ui.label(
                        RichText::new("No readable temperature sensors detected on this system.")
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                } else {
                    for sensor in &self.metrics.temperatures {
                        draw_temp_row(ui, &sensor.label, &sensor.source, sensor.celsius);
                    }
                }
            });
        });
    }

    fn render_kill_confirmation(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_kill.clone() else {
            return;
        };

        let mut close_dialog = false;
        let mut execute_kill = false;

        egui::Window::new("Confirm Process Termination")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let sig_name = if pending.force { "SIGKILL (-9)" } else { "SIGTERM (-15)" };
                ui.label(format!(
                    "Send {sig_name} to process '{}' (PID {})?",
                    pending.name, pending.pid
                ));
                if pending.force {
                    ui.label(
                        RichText::new("Warning: SIGKILL terminates immediately without saving state.")
                            .color(Color32::from_rgb(248, 113, 113)),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        close_dialog = true;
                    }
                    if ui
                        .button(
                            RichText::new(if pending.force { "Force Kill" } else { "Terminate" })
                                .color(Color32::from_rgb(248, 113, 113))
                                .strong(),
                        )
                        .clicked()
                    {
                        execute_kill = true;
                        close_dialog = true;
                    }
                });
            });

        if execute_kill {
            match kill_process(pending.pid, pending.force) {
                Ok(()) => {
                    self.status_message = Some((
                        format!(
                            "Sent {} to '{}' (PID {})",
                            if pending.force { "SIGKILL" } else { "SIGTERM" },
                            pending.name,
                            pending.pid
                        ),
                        false,
                        Instant::now(),
                    ));
                    self.refresh_now();
                }
                Err(err) => {
                    self.status_message = Some((
                        format!("Failed to terminate PID {}: {err}", pending.pid),
                        true,
                        Instant::now(),
                    ));
                }
            }
        }

        if close_dialog {
            self.pending_kill = None;
        }
    }
}

impl eframe::App for SysPulseApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.paused && self.last_refresh.elapsed() >= self.refresh_interval {
            self.refresh_now();
        }
        ctx.request_repaint_after(Duration::from_millis(250));

        self.render_top_bar(ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(13, 17, 23))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| match self.tab {
                ActiveTab::Overview => self.render_overview(ui),
                ActiveTab::Processes => self.render_processes(ui),
                ActiveTab::Sensors => self.render_sensors(ui),
            });

        self.render_kill_confirmation(ctx);
    }
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(13, 17, 23);
    visuals.window_fill = Color32::from_rgb(22, 27, 36);
    visuals.extreme_bg_color = Color32::from_rgb(15, 20, 28);
    visuals.selection.bg_fill = Color32::from_rgb(30, 64, 110);
    ctx.set_visuals(visuals);
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_rgb(22, 27, 36))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 65)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
}

fn usage_color(pct: f32) -> Color32 {
    if pct >= 85.0 {
        Color32::from_rgb(248, 113, 113)
    } else if pct >= 60.0 {
        Color32::from_rgb(251, 191, 36)
    } else {
        Color32::from_rgb(56, 189, 248)
    }
}

fn temp_color(celsius: f32) -> Color32 {
    if celsius >= 80.0 {
        Color32::from_rgb(248, 113, 113)
    } else if celsius >= 65.0 {
        Color32::from_rgb(251, 191, 36)
    } else {
        Color32::from_rgb(74, 222, 128)
    }
}

fn draw_history_chart(
    ui: &mut egui::Ui,
    title: &str,
    value_text: &str,
    history: &VecDeque<f32>,
    line_color: Color32,
    fill_color: Color32,
    height: f32,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().size(14.5));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value_text).strong().size(18.0).color(line_color));
        });
    });
    ui.add_space(6.0);

    let desired_size = Vec2::new(ui.available_width(), height);
    let (rect, _response) = ui.allocate_exact_size(desired_size, Sense::hover());
    let painter = ui.painter_at(rect);

    // Chart background
    painter.rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(15, 20, 28));
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, Color32::from_rgb(38, 46, 60)),
        egui::StrokeKind::Inside,
    );

    // Horizontal grid lines at 25%, 50%, 75%
    for frac in [0.25_f32, 0.5, 0.75] {
        let y = rect.bottom() - rect.height() * frac;
        painter.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0_f32, Color32::from_rgb(30, 38, 50)),
        );
    }

    if history.len() < 2 {
        return;
    }

    let step_x = rect.width() / (history.len() - 1) as f32;
    let mut points = Vec::with_capacity(history.len());

    for (i, &val) in history.iter().enumerate() {
        let clamped = val.clamp(0.0, 100.0) / 100.0;
        let x = rect.left() + i as f32 * step_x;
        let y = rect.bottom() - clamped * (rect.height() - 6.0) - 3.0;
        points.push(Pos2::new(x, y));
    }

    // Filled area under curve using vertical strips for crisp rendering
    for pair in points.windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        let avg_y = (p0.y + p1.y) * 0.5;
        let strip = Rect::from_min_max(Pos2::new(p0.x, avg_y), Pos2::new(p1.x, rect.bottom()));
        painter.rect_filled(strip, CornerRadius::ZERO, fill_color);
    }

    painter.add(egui::Shape::line(points.clone(), Stroke::new(2.0_f32, line_color)));

    if let Some(&last) = points.last() {
        painter.circle_filled(last, 3.5, line_color);
    }
}

fn draw_labeled_bar(ui: &mut egui::Ui, label: &str, pct: f32, detail: &str, color: Color32) {
    ui.horizontal(|ui| {
        ui.add_sized([46.0, 18.0], egui::Label::new(RichText::new(label).strong()));
        ui.label(
            RichText::new(format!("{pct:.1}%"))
                .monospace()
                .strong()
                .color(color),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(detail)
                    .size(12.0)
                    .color(Color32::from_rgb(148, 163, 184)),
            );
        });
    });
    draw_progress_bar(ui, pct / 100.0, color, 10.0);
}

fn draw_core_bar(ui: &mut egui::Ui, core_idx: usize, pct: f32) {
    let color = usage_color(pct);
    ui.horizontal(|ui| {
        ui.add_sized(
            [52.0, 18.0],
            egui::Label::new(
                RichText::new(format!("CPU {core_idx}"))
                    .monospace()
                    .size(12.0)
                    .color(Color32::from_rgb(148, 163, 184)),
            ),
        );
        ui.add_sized(
            [48.0, 18.0],
            egui::Label::new(
                RichText::new(format!("{pct:5.1}%"))
                    .monospace()
                    .size(12.0)
                    .color(color),
            ),
        );
        draw_progress_bar(ui, pct / 100.0, color, 9.0);
    });
    ui.add_space(3.0);
}

fn draw_temp_row(ui: &mut egui::Ui, label: &str, source: &str, celsius: f32) {
    let color = temp_color(celsius);
    ui.horizontal(|ui| {
        ui.add_sized(
            [260.0, 20.0],
            egui::Label::new(RichText::new(label).size(13.0)).truncate(),
        );
        ui.add_sized(
            [90.0, 20.0],
            egui::Label::new(
                RichText::new(source)
                    .size(11.5)
                    .color(Color32::from_rgb(120, 134, 155)),
            ),
        );
        ui.add_sized(
            [68.0, 20.0],
            egui::Label::new(
                RichText::new(format!("{celsius:5.1} °C"))
                    .monospace()
                    .strong()
                    .color(color),
            ),
        );
        draw_progress_bar(ui, (celsius / 100.0).clamp(0.0, 1.0), color, 9.0);
    });
    ui.add_space(3.0);
}

fn draw_progress_bar(ui: &mut egui::Ui, fraction: f32, color: Color32, height: f32) {
    let frac = fraction.clamp(0.0, 1.0);
    let desired = Vec2::new(ui.available_width().max(60.0), height);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(30, 38, 50));
    let fill_width = rect.width() * frac;
    if fill_width > 0.5 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_width, rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(4), color);
    }
}
