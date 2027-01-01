//! Starts the program. `montaje [proyecto.montaje] [medios...]`
use std::{path::PathBuf, sync::Arc};
use ve_app::{App, i18n::t, theme};

/// Warnings and errors to the terminal, enough to diagnose a user's report.
struct StderrLog;
impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn || m.target().starts_with("ve_")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> std::process::ExitCode {
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!("{}", t("cli.help"));
            return std::process::ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            println!("{} {}", ve_core::APP_NAME, env!("CARGO_PKG_VERSION"));
            return std::process::ExitCode::SUCCESS;
        }
        _ => {}
    }
    if let Some(r) = ve_app::cli::run(&args) {
        return match r {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e:#}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    match run(args.into_iter().map(PathBuf::from).collect()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}: {e}", t("cli.no_window"));
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(paths: Vec<PathBuf>) -> eframe::Result {
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    // The engines share this device, so it is created with what they need.
    setup.device_descriptor = Arc::new(ve_gpu::device_descriptor);
    #[cfg(target_os = "macos")]
    ve_app::system::macos::listen();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(ve_core::APP_NAME)
            .with_app_id("montaje")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_maximized(true),
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration { wgpu_setup: setup.into(), ..Default::default() },
        ..Default::default()
    };
    eframe::run_native(
        ve_core::APP_NAME,
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            #[cfg(target_os = "macos")]
            ve_app::system::macos::menu();
            let rs = cc.wgpu_render_state.clone().ok_or("sin GPU")?;
            let gpu = ve_gpu::Gpu::new(rs.device.clone(), rs.queue.clone());
            let mut app = App::new(gpu, Some(rs))?;
            app.requests = ve_app::system::Requests::shared();
            app.start(&cc.egui_ctx, paths);
            Ok(Box::new(app))
        }),
    )
}
