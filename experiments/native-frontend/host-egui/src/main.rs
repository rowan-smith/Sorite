//! `sorite-native-exp`: the feasibility experiment's window.

use std::time::Instant;

use host_egui::app::{App, Args};

const HELP: &str = "\
sorite-native-exp [OPTIONS] [FILE...]

Feasibility experiment: a native editor view on the Sorite core. Not a product.

  --config <DIR>            Configuration directory
  --wrap                    Start with soft wrap on
  --split                   Start with two views of the first file
  --no-blink                Keep the caret solid (to measure the cost of blinking)
  --blink-forever           Never stop blinking after ten idle seconds (same purpose)
  --demo                    Show stand-in inlay hints, a fold and an inline completion
  --perf-startup            Print startup timing as JSON after the first frame, then exit
  --perf-idle-memory <SECS> Print process-tree memory after SECS idle seconds, then exit
  --perf-typing <N>         Type N characters into the first FILE, print timings, exit (no save)
  --perf-tabs <N>           Switch between the opened FILEs N times, print timings, exit
  --perf-scroll <N>         Scroll the first FILE by three rows for N frames, print timings, exit
  --perf-webview <N>        Not available in this host (see the ledger)
";

fn main() -> std::process::ExitCode {
    let process_start = Instant::now();
    let mut args = Args::default();
    let mut iter = std::env::args().skip(1);
    let number = |v: Option<String>, flag: &str| -> Result<u64, String> {
        v.and_then(|v| v.parse().ok()).ok_or(format!("{flag} expects a whole number"))
    };
    while let Some(arg) = iter.next() {
        let r = match arg.as_str() {
            "--help" | "-h" => {
                print!("{HELP}");
                return std::process::ExitCode::SUCCESS;
            }
            "--config" => iter.next().map(|d| args.config = Some(d.into())).ok_or("--config needs a directory".to_owned()),
            "--wrap" => Ok(args.wrap = true),
            "--split" => Ok(args.split = true),
            "--no-blink" => Ok(args.blink = false),
            "--blink-forever" => Ok(args.blink_forever = true),
            "--demo" => Ok(args.demo = true),
            "--perf-startup" => Ok(args.perf_startup = true),
            "--perf-idle-memory" => number(iter.next(), &arg).map(|n| args.perf_idle_memory = Some(n)),
            "--perf-typing" => number(iter.next(), &arg).map(|n| args.perf_typing = Some(n as usize)),
            "--perf-tabs" => number(iter.next(), &arg).map(|n| args.perf_tabs = Some(n as usize)),
            "--perf-scroll" => number(iter.next(), &arg).map(|n| args.perf_scroll = Some(n as usize)),
            flag if flag.starts_with("--") => Err(format!("unknown option {flag}\n\n{HELP}")),
            file => Ok(args.files.push(file.into())),
        };
        if let Err(message) = r {
            eprintln!("{message}");
            return std::process::ExitCode::from(2);
        }
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Sorite native editor experiment")
            .with_app_id("sorite-native-exp")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([480.0, 320.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Sorite native editor experiment",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, args, process_start)))),
    );
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("sorite-native-exp: could not start the window: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}
