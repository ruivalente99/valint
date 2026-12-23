use std::path::Path;
use std::process::ExitCode;
use valint::{format_diagnostics, CheckOptions, OutputFormat, ValintEngine};

fn main() -> ExitCode {
    let target = std::env::args().nth(1).unwrap_or_else(|| ".".to_string());
    let engine = match ValintEngine::from_root(Path::new(&target), None) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("valint: {err}");
            return ExitCode::FAILURE;
        }
    };

    let options = CheckOptions::default();
    let report = engine.check(&options);
    let rendered = format_diagnostics(
        &report.diagnostics,
        OutputFormat::Summary,
        &engine.root,
        report.files_scanned,
        report.elapsed,
    );
    print!("{rendered}");

    if report.has_failure(engine.config.project.strict) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
