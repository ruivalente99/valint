use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use valint::{CheckOptions, Config, ValintEngine};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_swift_source(index: usize) -> String {
    format!(
        r##"import SwiftUI
import OSLog

/// Synthetic view #{index} generated for valint micro-benchmarking.
struct FeatureView{index}: View {{
    private let logger = Logger(subsystem: "dev.valint.bench", category: "feature-{index}")
    let title: String = "Feature {index}"
    let subtitle: String = "Detalhes do item {index} — café"
    let pattern = /^[a-zA-Zçãõé]+$/
    let mask = 0xDEAD_BEEF
    let threshold = 1.25e-5
    @State private var count: Int = {count}

    /* outer /* nested comment #{index} */ end */
    var body: some View {{
        let ratio = (count + 10) / 3 / 2
        VStack(spacing: 12) {{
            Text(title)
                .font(.headline)
            Text("Total: \(ratio) (\(subtitle))")
                .foregroundColor(.secondary)
            Button(action: handleTap) {{
                Text("Continuar")
            }}
            .padding(16)
        }}
        .accessibilityLabel("Cartão \(title)")
    }}

    private func handleTap() {{
        count += 1
        logger.info("Tapped feature {index} count=\(count)")
        let raw = #"escaped \"quote\" and value \#(count)"#
        if !raw.isEmpty {{
            print("debug \(raw)")
        }}
    }}
}}
"##,
        count = index % 100
    )
}

fn make_test_source(index: usize) -> String {
    format!(
        r#"import XCTest

final class FeatureView{index}Tests: XCTestCase {{
    func testInitialState() {{
        let value = {index} + 1
        XCTAssertTrue(value > 0)
    }}
}}
"#
    )
}

fn median_duration(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    let mid = samples.len() / 2;
    if samples.len() % 2 == 1 {
        samples[mid]
    } else {
        (samples[mid - 1] + samples[mid]) / 2
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let file_count: usize = match args.next() {
        Some(raw) => match raw.parse::<usize>() {
            Ok(n) if n > 0 => n,
            _ => {
                eprintln!("usage: bench_scan [file_count > 0] [iterations > 0]");
                return ExitCode::FAILURE;
            }
        },
        None => 200,
    };
    let iterations: usize = match args.next() {
        Some(raw) => match raw.parse::<usize>() {
            Ok(n) if n > 0 => n,
            _ => {
                eprintln!("usage: bench_scan [file_count > 0] [iterations > 0]");
                return ExitCode::FAILURE;
            }
        },
        None => 5,
    };

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!("valint-bench-{}-{nonce}", std::process::id()));
    let _guard = TempDirGuard(root.clone());

    let sources_dir = root.join("Sources");
    let tests_dir = root.join("Tests");
    if let Err(err) = fs::create_dir_all(&sources_dir).and_then(|_| fs::create_dir_all(&tests_dir))
    {
        eprintln!("bench_scan: failed to create temp directories: {err}");
        return ExitCode::FAILURE;
    }

    let test_files = (file_count / 10).max(1);
    let src_files = file_count.saturating_sub(test_files);
    let mut total_loc = 0usize;

    for i in 0..src_files {
        let content = make_swift_source(i);
        total_loc += content.lines().count();
        let path = sources_dir.join(format!("FeatureView{i:04}.swift"));
        if let Err(err) = fs::write(&path, content) {
            eprintln!("bench_scan: failed to write {}: {err}", path.display());
            return ExitCode::FAILURE;
        }
    }
    for i in 0..test_files {
        let content = make_test_source(i);
        total_loc += content.lines().count();
        let path = tests_dir.join(format!("FeatureView{i:04}Tests.swift"));
        if let Err(err) = fs::write(&path, content) {
            eprintln!("bench_scan: failed to write {}: {err}", path.display());
            return ExitCode::FAILURE;
        }
    }

    let mut config = Config::default();
    config.project.sources = vec!["Sources".to_string()];
    config.project.tests = vec!["Tests".to_string()];

    let engine = ValintEngine::from_config(root, config);
    let opts = CheckOptions::default();

    // Warmup run (populates OS page cache and Rayon thread pool).
    let warmup = engine.check(&opts);

    let mut samples = Vec::with_capacity(iterations);
    let mut last_report = warmup;
    for _ in 0..iterations {
        let start = Instant::now();
        last_report = engine.check(&opts);
        samples.push(start.elapsed());
    }

    let median = median_duration(samples);
    let median_secs = median.as_secs_f64().max(f64::EPSILON);
    let files_per_sec = last_report.files_scanned as f64 / median_secs;
    let loc_per_sec = total_loc as f64 / median_secs;

    println!(
        "valint bench_scan ({iterations} timed runs after 1 warmup): files={} loc={} median={:.2}ms ({:.0} files/s, {:.0} LOC/s) diagnostics={} (errors={}, warnings={}, info={})",
        last_report.files_scanned,
        total_loc,
        median.as_secs_f64() * 1000.0,
        files_per_sec,
        loc_per_sec,
        last_report.diagnostics.len(),
        last_report.error_count(),
        last_report.warning_count(),
        last_report.info_count(),
    );

    ExitCode::SUCCESS
}
