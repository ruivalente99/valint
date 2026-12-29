#![cfg(feature = "cli")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "valint-cli-upgrade-{}-{}-{}",
        name,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn valint_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_valint"))
}

#[test]
fn cli_upgrade_help_lists_expected_flags() {
    let out = valint_cmd().args(["upgrade", "--help"]).output().unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for flag in [
        "--global",
        "--local",
        "--root",
        "--dir",
        "--version",
        "--check",
        "--force",
        "--method",
        "--yes",
    ] {
        assert!(
            stdout.contains(flag),
            "upgrade --help missing `{}`:\n{}",
            flag,
            stdout
        );
    }
}

#[test]
fn cli_upgrade_global_and_local_conflict() {
    let out = valint_cmd()
        .args(["upgrade", "--global", "--local"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn cli_upgrade_invalid_method_exits_2() {
    let out = valint_cmd()
        .args(["upgrade", "--method", "bogus", "--yes"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown method"));
}

#[test]
fn cli_upgrade_invalid_version_exits_2() {
    let out = valint_cmd()
        .args(["upgrade", "--version", "not-a-version", "--yes"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid version"));
}

#[cfg(any(
    all(
        target_os = "macos",
        any(target_arch = "aarch64", target_arch = "x86_64")
    ),
    all(
        target_os = "linux",
        any(target_arch = "aarch64", target_arch = "x86_64")
    )
))]
mod mock_release_tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;
    use tar::Builder;

    fn current_asset_name() -> &'static str {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => "valint-macos-arm64.tar.gz",
            ("macos", "x86_64") => "valint-macos-x86_64.tar.gz",
            ("linux", "aarch64") => "valint-linux-arm64.tar.gz",
            ("linux", "x86_64") => "valint-linux-x86_64.tar.gz",
            _ => unreachable!(),
        }
    }

    fn build_mock_tarball(version: &str) -> Vec<u8> {
        let script = format!("#!/bin/sh\necho \"valint {}\"\n", version);
        let bytes = script.as_bytes();
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, "valint", bytes).unwrap();
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|b| format!("{:02x}", b)).collect()
    }

    fn spawn_mock_server(
        asset_name: &'static str,
        tarball: Vec<u8>,
        checksum_override: Option<String>,
        max_requests: usize,
    ) -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let release_json = format!(
            r#"{{
  "tag_name": "v0.9.9",
  "html_url": "{base}/releases/v0.9.9",
  "assets": [
    {{
      "name": "{asset}",
      "browser_download_url": "{base}/downloads/{asset}"
    }},
    {{
      "name": "SHA256SUMS.txt",
      "browser_download_url": "{base}/downloads/SHA256SUMS.txt"
    }}
  ]
}}"#,
            base = base_url,
            asset = asset_name
        );
        let digest = checksum_override.unwrap_or_else(|| sha256_hex(&tarball));
        let sums_body = format!("{}  {}\n", digest, asset_name);

        let release_json = Arc::new(release_json);
        let tarball = Arc::new(tarball);
        let sums_body = Arc::new(sums_body);

        let handle = thread::spawn(move || {
            for stream in listener.incoming().take(max_requests) {
                let mut stream = stream.unwrap();
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap();
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (status, content_type, body): (&str, &str, Vec<u8>) = match path {
                    "/releases/latest" => (
                        "200 OK",
                        "application/json",
                        release_json.as_bytes().to_vec(),
                    ),
                    p if p == format!("/downloads/{}", asset_name) => {
                        ("200 OK", "application/gzip", tarball.as_ref().clone())
                    }
                    "/downloads/SHA256SUMS.txt" => {
                        ("200 OK", "text/plain", sums_body.as_bytes().to_vec())
                    }
                    _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
                };

                let header = format!(
                    "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status,
                    content_type,
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
                stream.flush().unwrap();
            }
        });

        (base_url, handle)
    }

    #[test]
    fn cli_upgrade_mock_server_check_and_local_install_with_sha256() {
        let root = temp_dir("mock-install");
        let asset_name = current_asset_name();
        let tarball = build_mock_tarball("0.9.9");
        // 1 request for --check, 3 for install (json, tarball, sums), 1 for idempotent re-run
        let (base_url, server) = spawn_mock_server(asset_name, tarball, None, 5);

        // 1. --check against local target
        let check_out = valint_cmd()
            .env("VALINT_UPGRADE_API_BASE", &base_url)
            .args(["upgrade", "--local", "--check", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            check_out.status.success(),
            "check stderr: {}",
            String::from_utf8_lossy(&check_out.stderr)
        );
        let check_stdout = String::from_utf8_lossy(&check_out.stdout);
        assert!(check_stdout.contains("scope:     local"));
        assert!(check_stdout.contains("target:    v0.9.9"));

        // 2. --local --yes full download + SHA256 verify + extract + atomic install
        let install_out = valint_cmd()
            .env("VALINT_UPGRADE_API_BASE", &base_url)
            .args(["upgrade", "--local", "--yes", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            install_out.status.success(),
            "install stderr: {}",
            String::from_utf8_lossy(&install_out.stderr)
        );
        let local_bin = root.join(".valint/bin/valint");
        assert!(local_bin.is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&local_bin).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }

        let ver_out = Command::new(&local_bin).arg("--version").output().unwrap();
        assert!(ver_out.status.success());
        assert_eq!(
            String::from_utf8_lossy(&ver_out.stdout).trim(),
            "valint 0.9.9"
        );

        // 3. Re-running reports already up to date
        let rerun_out = valint_cmd()
            .env("VALINT_UPGRADE_API_BASE", &base_url)
            .args(["upgrade", "--local", "--yes", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            rerun_out.status.success(),
            "rerun stderr: {}",
            String::from_utf8_lossy(&rerun_out.stderr)
        );
        assert!(String::from_utf8_lossy(&rerun_out.stdout).contains("already up to date (v0.9.9)"));

        server.join().unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_upgrade_mock_server_rejects_bad_sha256() {
        let root = temp_dir("mock-bad-sha");
        let asset_name = current_asset_name();
        let tarball = build_mock_tarball("0.9.9");
        let bad_digest = "0".repeat(64);
        let (base_url, server) = spawn_mock_server(asset_name, tarball, Some(bad_digest), 3);

        let out = valint_cmd()
            .env("VALINT_UPGRADE_API_BASE", &base_url)
            .args(["upgrade", "--local", "--yes", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("checksum mismatch"),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!root.join(".valint/bin/valint").exists());

        server.join().unwrap();
        let _ = fs::remove_dir_all(&root);
    }
}
