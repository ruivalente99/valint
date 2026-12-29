use clap::Args;
use cliclack::{confirm, select};
use console::style;
use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;
use tar::Archive;

const GITHUB_REPO: &str = "ruivalente99/valint";
const DEFAULT_API_BASE: &str = "https://api.github.com/repos/ruivalente99/valint";
const LOCAL_BIN_REL: &str = ".valint/bin";
const SHA256SUMS_ASSET: &str = "SHA256SUMS.txt";
const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;

#[cfg(windows)]
const BIN_NAME: &str = "valint.exe";
#[cfg(not(windows))]
const BIN_NAME: &str = "valint";

#[derive(Args, Debug, Clone)]
pub struct UpgradeArgs {
    /// Upgrade the global valint binary
    #[arg(short = 'g', long, conflicts_with = "local")]
    pub global: bool,

    /// Upgrade or install valint locally in <root>/.valint/bin/valint
    #[arg(short = 'l', long, conflicts_with = "global")]
    pub local: bool,

    /// Project root directory for --local (and local install detection)
    #[arg(long, default_value = ".")]
    pub root: PathBuf,

    /// Explicit target directory for the valint binary
    #[arg(long)]
    pub dir: Option<PathBuf>,

    /// Target version to install (e.g. 0.3.0 or v0.3.0; defaults to latest)
    #[arg(long = "version", alias = "tag")]
    pub target_version: Option<String>,

    /// Only check whether a newer version is available without modifying files
    #[arg(long)]
    pub check: bool,

    /// Reinstall even if already on the target version (also overrides Homebrew warning)
    #[arg(long)]
    pub force: bool,

    /// Installation method: auto | release | cargo
    #[arg(long, default_value = "auto")]
    pub method: String,

    /// Non-interactive mode (skip confirmation prompts)
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeMethod {
    Auto,
    Release,
    Cargo,
}

impl UpgradeMethod {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "release" | "binary" | "github" => Some(Self::Release),
            "cargo" => Some(Self::Cargo),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeScope {
    Global,
    Local,
    CustomDir,
}

impl UpgradeScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Local => "local",
            Self::CustomDir => "custom directory",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpgradeTarget {
    pub scope: UpgradeScope,
    pub bin_path: PathBuf,
    pub exists: bool,
    pub installed_version: Option<SemVer>,
    pub managed_by_homebrew: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pre {
            Some(ref pre) => write!(f, "{}.{}.{}-{}", self.major, self.minor, self.patch, pre),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut a_parts = a.split('.');
    let mut b_parts = b.split('.');
    loop {
        match (a_parts.next(), b_parts.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(pa), Some(pb)) => {
                let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => pa.cmp(pb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    // Ignore build metadata after '+'
    let without_build = stripped.split('+').next()?;
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

pub fn parse_version_output(stdout: &str) -> Option<SemVer> {
    stdout.split_whitespace().find_map(parse_semver)
}

pub fn platform_asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("valint-macos-arm64.tar.gz"),
        ("macos", "x86_64") => Some("valint-macos-x86_64.tar.gz"),
        ("linux", "aarch64") => Some("valint-linux-arm64.tar.gz"),
        ("linux", "x86_64") => Some("valint-linux-x86_64.tar.gz"),
        _ => None,
    }
}

fn path_contains_homebrew_cellar(path: &Path) -> bool {
    let normalized = path.to_string_lossy().replace('\\', "/");
    normalized.to_ascii_lowercase().contains("/cellar/valint/")
}

pub fn is_homebrew_managed(path: &Path) -> bool {
    if path_contains_homebrew_cellar(path) {
        return true;
    }
    fs::canonicalize(path).is_ok_and(|canon| path_contains_homebrew_cellar(&canon))
}

pub fn is_cargo_target_dir(path: &Path) -> bool {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    comps
        .windows(2)
        .any(|w| w[0] == "target" && (w[1] == "debug" || w[1] == "release"))
}

pub fn is_local_valint_bin(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(parent_name) = parent.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    if parent_name != "bin" {
        return false;
    }
    parent
        .parent()
        .and_then(Path::file_name)
        .and_then(OsStr::to_str)
        == Some(".valint")
}

fn find_global_in_path() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(BIN_NAME);
        if candidate.is_file()
            && !is_local_valint_bin(&candidate)
            && !is_cargo_target_dir(&candidate)
        {
            return Some(candidate);
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
}

pub fn resolve_global_bin_path(current_exe: Option<&Path>) -> PathBuf {
    if let Some(exe) = current_exe {
        if !is_local_valint_bin(exe) && !is_cargo_target_dir(exe) {
            return exe.to_path_buf();
        }
    }
    if let Some(found) = find_global_in_path() {
        return found;
    }
    if let Some(home) = home_dir() {
        let cargo_bin = home.join(".cargo").join("bin");
        if cargo_bin.is_dir() {
            return cargo_bin.join(BIN_NAME);
        }
        return home.join(".local").join("bin").join(BIN_NAME);
    }
    PathBuf::from("/usr/local/bin").join(BIN_NAME)
}

fn detect_installed_version(bin_path: &Path, current_exe: Option<&Path>) -> Option<SemVer> {
    if let Some(exe) = current_exe {
        let matches = match (fs::canonicalize(bin_path), fs::canonicalize(exe)) {
            (Ok(a), Ok(b)) => a == b,
            _ => bin_path == exe,
        };
        if matches {
            return parse_semver(env!("CARGO_PKG_VERSION"));
        }
    }
    if !bin_path.is_file() {
        return None;
    }
    let output = Command::new(bin_path).arg("--version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_version_output(&stdout).or_else(|| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        parse_version_output(&stderr)
    })
}

fn build_target(
    scope: UpgradeScope,
    bin_path: PathBuf,
    current_exe: Option<&Path>,
) -> UpgradeTarget {
    let exists = bin_path.is_file();
    let installed_version = detect_installed_version(&bin_path, current_exe);
    let managed_by_homebrew = exists && is_homebrew_managed(&bin_path);
    UpgradeTarget {
        scope,
        bin_path,
        exists,
        installed_version,
        managed_by_homebrew,
    }
}

pub fn local_bin_path(root: &Path) -> PathBuf {
    root.join(LOCAL_BIN_REL).join(BIN_NAME)
}

fn resolve_target(args: &UpgradeArgs, interactive: bool) -> io::Result<Option<UpgradeTarget>> {
    let current_exe = std::env::current_exe().ok();
    let current_ref = current_exe.as_deref();

    if let Some(ref dir) = args.dir {
        let abs_dir = if dir.is_absolute() {
            dir.clone()
        } else {
            std::env::current_dir()?.join(dir)
        };
        return Ok(Some(build_target(
            UpgradeScope::CustomDir,
            abs_dir.join(BIN_NAME),
            current_ref,
        )));
    }

    if args.local {
        let abs_root = if args.root.is_absolute() {
            args.root.clone()
        } else {
            std::env::current_dir()?.join(&args.root)
        };
        return Ok(Some(build_target(
            UpgradeScope::Local,
            local_bin_path(&abs_root),
            current_ref,
        )));
    }

    if args.global {
        return Ok(Some(build_target(
            UpgradeScope::Global,
            resolve_global_bin_path(current_ref),
            current_ref,
        )));
    }

    // Auto-detect scope when neither --global nor --local was specified
    if let Some(exe) = current_ref {
        if is_local_valint_bin(exe) {
            return Ok(Some(build_target(
                UpgradeScope::Local,
                exe.to_path_buf(),
                current_ref,
            )));
        }
    }

    let abs_root = if args.root.is_absolute() {
        args.root.clone()
    } else {
        std::env::current_dir()?.join(&args.root)
    };
    let candidate_local = local_bin_path(&abs_root);
    let global_path = resolve_global_bin_path(current_ref);

    if candidate_local.is_file() && interactive {
        let choice = select("Both local and global installations detected — which one to upgrade?")
            .item(
                UpgradeScope::Local,
                format!("Local ({})", candidate_local.display()),
                "Project-scoped binary in .valint/bin",
            )
            .item(
                UpgradeScope::Global,
                format!("Global ({})", global_path.display()),
                "System-wide valint binary",
            )
            .initial_value(UpgradeScope::Local)
            .interact();
        match choice {
            Ok(UpgradeScope::Local) => {
                return Ok(Some(build_target(
                    UpgradeScope::Local,
                    candidate_local,
                    current_ref,
                )));
            }
            Ok(UpgradeScope::Global) => {
                return Ok(Some(build_target(
                    UpgradeScope::Global,
                    global_path,
                    current_ref,
                )));
            }
            Ok(UpgradeScope::CustomDir) => unreachable!(),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => return Ok(None),
            Err(e) => return Err(e),
        }
    }

    Ok(Some(build_target(
        UpgradeScope::Global,
        global_path,
        current_ref,
    )))
}

pub fn parse_sha256sums(content: &str, asset_name: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(raw_name) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let cleaned = raw_name.trim_start_matches('*').trim_start_matches("./");
        if cleaned == asset_name
            || Path::new(cleaned).file_name().and_then(OsStr::to_str) == Some(asset_name)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use fmt::Write as _;
        let _ = write!(&mut hex, "{:02x}", byte);
    }
    hex
}

pub fn extract_binary_from_tar_gz(archive_bytes: &[u8], bin_name: &str) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(archive_bytes);
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|e| format!("failed to read release archive: {}", e))?;

    for entry in entries {
        let mut entry = entry.map_err(|e| format!("failed to read archive entry: {}", e))?;
        let path = entry
            .path()
            .map_err(|e| format!("invalid archive entry path: {}", e))?;
        if path.file_name().and_then(OsStr::to_str) == Some(bin_name) {
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("failed to extract `{}`: {}", bin_name, e))?;
            if buf.is_empty() {
                return Err(format!("extracted `{}` binary is empty", bin_name));
            }
            return Ok(buf);
        }
    }

    Err(format!("release archive did not contain `{}`", bin_name))
}

fn permission_hint(err: &io::Error) -> String {
    if err.kind() == io::ErrorKind::PermissionDenied {
        " (try running with sudo, or use `--local` / `--dir ~/.local/bin`)"
    } else {
        ""
    }
    .to_string()
}

pub fn install_binary_atomically(dest_path: &Path, binary_bytes: &[u8]) -> Result<(), String> {
    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    fs::create_dir_all(parent).map_err(|e| {
        format!(
            "failed to create directory {}: {}{}",
            parent.display(),
            e,
            permission_hint(&e)
        )
    })?;

    let tmp_path = parent.join(format!(".valint.upgrade.{}.tmp", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(binary_bytes)?;
        file.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = file.metadata()?.permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&tmp_path, perms)?;
        }
        file.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to write temporary binary {}: {}{}",
            tmp_path.display(),
            e,
            permission_hint(&e)
        ));
    }

    if let Err(e) = fs::rename(&tmp_path, dest_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to install binary at {}: {}{}",
            dest_path.display(),
            e,
            permission_hint(&e)
        ));
    }

    Ok(())
}

#[derive(Debug, Deserialize)]
struct ReleaseInfo {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

fn api_base() -> String {
    std::env::var("VALINT_UPGRADE_API_BASE")
        .ok()
        .map(|s| s.trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_API_BASE.to_string())
}

fn build_http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build()
}

fn github_get(agent: &ureq::Agent, url: &str) -> Result<ureq::Response, String> {
    let mut req = agent
        .get(url)
        .set(
            "User-Agent",
            &format!("valint/{}", env!("CARGO_PKG_VERSION")),
        )
        .set("Accept", "application/vnd.github+json");
    if let Ok(token) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
        if !token.trim().is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", token.trim()));
        }
    }
    req.call().map_err(|err| match err {
        ureq::Error::Status(404, _) => format!("release not found at {}", url),
        ureq::Error::Status(403, _) => format!(
            "GitHub API request forbidden or rate-limited at {} (set GITHUB_TOKEN to raise limits)",
            url
        ),
        ureq::Error::Status(code, resp) => {
            format!("HTTP {} from {}: {}", code, url, resp.status_text())
        }
        ureq::Error::Transport(t) => format!("network error contacting {}: {}", url, t),
    })
}

fn read_response_bytes(
    resp: ureq::Response,
    max_bytes: u64,
    label: &str,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    let mut reader = resp.into_reader().take(max_bytes + 1);
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("failed to download {}: {}", label, e))?;
    if buf.len() as u64 > max_bytes {
        return Err(format!(
            "{} exceeded maximum allowed download size ({} bytes)",
            label, max_bytes
        ));
    }
    Ok(buf)
}

fn fetch_release(agent: &ureq::Agent, requested: Option<&SemVer>) -> Result<ReleaseInfo, String> {
    let base = api_base();
    let url = match requested {
        Some(ver) => format!("{}/releases/tags/v{}", base, ver),
        None => format!("{}/releases/latest", base),
    };
    let resp = github_get(agent, &url)?;
    let body = resp
        .into_string()
        .map_err(|e| format!("failed to read release metadata: {}", e))?;
    serde_json::from_str(&body).map_err(|e| format!("failed to parse GitHub release JSON: {}", e))
}

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && io::stdout().is_terminal()
}

fn format_version(ver: Option<&SemVer>) -> String {
    match ver {
        Some(v) => format!("v{}", v),
        None => "not installed".to_string(),
    }
}

fn run_cargo_install(
    target: &UpgradeTarget,
    target_version: Option<&SemVer>,
) -> Result<(), String> {
    let git_url = format!("https://github.com/{}", GITHUB_REPO);
    let mut cmd = Command::new("cargo");
    cmd.args(["install", "--git", &git_url, "--force", "--locked"]);

    if let Some(ver) = target_version {
        cmd.args(["--tag", &format!("v{}", ver)]);
    }

    let temp_root = match target.scope {
        UpgradeScope::Global => None,
        UpgradeScope::Local => {
            // <root>/.valint/bin/valint -> cargo --root <root>/.valint
            let cargo_root = target
                .bin_path
                .parent()
                .and_then(Path::parent)
                .ok_or_else(|| {
                    "could not determine .valint directory for local cargo install".to_string()
                })?;
            fs::create_dir_all(cargo_root)
                .map_err(|e| format!("failed to create {}: {}", cargo_root.display(), e))?;
            cmd.args(["--root", &cargo_root.to_string_lossy()]);
            None
        }
        UpgradeScope::CustomDir => {
            let dir = target.bin_path.parent().unwrap_or_else(|| Path::new("."));
            if dir.file_name().and_then(OsStr::to_str) == Some("bin") {
                if let Some(parent) = dir.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {}", parent.display(), e))?;
                    cmd.args(["--root", &parent.to_string_lossy()]);
                    None
                } else {
                    let tmp = std::env::temp_dir()
                        .join(format!("valint-cargo-install-{}", std::process::id()));
                    let _ = fs::remove_dir_all(&tmp);
                    fs::create_dir_all(&tmp).map_err(|e| {
                        format!("failed to create temp install dir {}: {}", tmp.display(), e)
                    })?;
                    cmd.args(["--root", &tmp.to_string_lossy()]);
                    Some(tmp)
                }
            } else {
                let tmp = std::env::temp_dir()
                    .join(format!("valint-cargo-install-{}", std::process::id()));
                let _ = fs::remove_dir_all(&tmp);
                fs::create_dir_all(&tmp).map_err(|e| {
                    format!("failed to create temp install dir {}: {}", tmp.display(), e)
                })?;
                cmd.args(["--root", &tmp.to_string_lossy()]);
                Some(tmp)
            }
        }
    };

    let status = cmd.status().map_err(|e| {
        if let Some(ref tmp) = temp_root {
            let _ = fs::remove_dir_all(tmp);
        }
        format!("failed to run `cargo install`: {}", e)
    })?;

    if !status.success() {
        if let Some(ref tmp) = temp_root {
            let _ = fs::remove_dir_all(tmp);
        }
        return Err(format!("`cargo install` exited with status {}", status));
    }

    if let Some(tmp) = temp_root {
        let built = tmp.join("bin").join(BIN_NAME);
        let bytes = fs::read(&built).map_err(|e| {
            let _ = fs::remove_dir_all(&tmp);
            format!("failed to read built binary at {}: {}", built.display(), e)
        })?;
        let install_res = install_binary_atomically(&target.bin_path, &bytes);
        let _ = fs::remove_dir_all(&tmp);
        install_res?;
    }

    Ok(())
}

fn run_release_install(
    agent: &ureq::Agent,
    release: &ReleaseInfo,
    asset_name: &str,
    target: &UpgradeTarget,
) -> Result<(), String> {
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .ok_or_else(|| {
            format!(
                "release `{}` does not contain asset `{}` (try `--method cargo`)",
                release.tag_name, asset_name
            )
        })?;

    let archive_resp = github_get(agent, &asset.browser_download_url)?;
    let archive_bytes = read_response_bytes(archive_resp, MAX_DOWNLOAD_BYTES, asset_name)?;

    if let Some(sums_asset) = release.assets.iter().find(|a| a.name == SHA256SUMS_ASSET) {
        let sums_resp = github_get(agent, &sums_asset.browser_download_url)?;
        let sums_text = sums_resp
            .into_string()
            .map_err(|e| format!("failed to download {}: {}", SHA256SUMS_ASSET, e))?;
        let expected = parse_sha256sums(&sums_text, asset_name).ok_or_else(|| {
            format!(
                "SHA-256 entry for `{}` not found in {}",
                asset_name, SHA256SUMS_ASSET
            )
        })?;
        let actual = sha256_hex(&archive_bytes);
        if actual != expected {
            return Err(format!(
                "SHA-256 checksum mismatch for `{}` (expected {}, got {})",
                asset_name, expected, actual
            ));
        }
    }

    let binary_bytes = extract_binary_from_tar_gz(&archive_bytes, BIN_NAME)?;
    install_binary_atomically(&target.bin_path, &binary_bytes)?;
    Ok(())
}

pub fn run_upgrade(args: UpgradeArgs) -> ExitCode {
    let method = match UpgradeMethod::parse(&args.method) {
        Some(m) => m,
        None => {
            eprintln!(
                "error: unknown method `{}` (valid: auto, release, cargo)",
                args.method
            );
            return ExitCode::from(2);
        }
    };

    let requested_version = match args.target_version {
        Some(ref raw) => match parse_semver(raw) {
            Some(v) => Some(v),
            None => {
                eprintln!(
                    "error: invalid version `{}` (expected semver like 0.3.0 or v0.3.0)",
                    raw
                );
                return ExitCode::from(2);
            }
        },
        None => None,
    };

    let interactive = !args.yes && io::stdin().is_terminal() && io::stdout().is_terminal();
    let color = use_color();
    if interactive {
        let _ = ctrlc::set_handler(|| {});
    }

    let target = match resolve_target(&args, interactive) {
        Ok(Some(t)) => t,
        Ok(None) => {
            eprintln!("upgrade cancelled");
            return ExitCode::from(130);
        }
        Err(e) => {
            eprintln!("error: failed to resolve upgrade target: {}", e);
            return ExitCode::from(1);
        }
    };

    let agent = build_http_agent();
    let (release_opt, target_ver) = match method {
        UpgradeMethod::Cargo => {
            if args.check {
                match fetch_release(&agent, requested_version.as_ref()) {
                    Ok(rel) => {
                        let ver = parse_semver(&rel.tag_name);
                        (Some(rel), ver)
                    }
                    Err(e) => {
                        eprintln!("error: {}", e);
                        return ExitCode::from(1);
                    }
                }
            } else if let Some(ver) = requested_version {
                (None, Some(ver))
            } else {
                match fetch_release(&agent, None) {
                    Ok(rel) => {
                        let ver = parse_semver(&rel.tag_name);
                        (Some(rel), ver)
                    }
                    Err(_) => (None, None),
                }
            }
        }
        UpgradeMethod::Auto | UpgradeMethod::Release => {
            let rel = match fetch_release(&agent, requested_version.as_ref()) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(1);
                }
            };
            let ver = parse_semver(&rel.tag_name).or_else(|| requested_version.clone());
            (Some(rel), ver)
        }
    };

    if args.check {
        let current_str = format_version(target.installed_version.as_ref());
        let latest_str = format_version(target_ver.as_ref());
        println!("scope:     {}", target.scope.as_str());
        println!("path:      {}", target.bin_path.display());
        println!("installed: {}", current_str);
        println!("target:    {}", latest_str);

        if let (Some(ref inst), Some(ref latest)) = (&target.installed_version, &target_ver) {
            match inst.cmp(latest) {
                Ordering::Less => {
                    let msg = format!("update available: v{} -> v{}", inst, latest);
                    if color {
                        println!("{}", style(msg).yellow().bold());
                    } else {
                        println!("{}", msg);
                    }
                    let flag = match target.scope {
                        UpgradeScope::Local => " --local",
                        UpgradeScope::Global => " --global",
                        UpgradeScope::CustomDir => "",
                    };
                    println!("run `valint upgrade{}` to install", flag);
                }
                Ordering::Equal => {
                    let msg = format!("valint is up to date (v{})", inst);
                    if color {
                        println!("{}", style(msg).green().bold());
                    } else {
                        println!("{}", msg);
                    }
                }
                Ordering::Greater => {
                    println!(
                        "installed version (v{}) is newer than target (v{})",
                        inst, latest
                    );
                }
            }
        } else if !target.exists {
            println!("status:    not installed at target path");
        }
        if let Some(ref rel) = release_opt {
            if !rel.html_url.is_empty() {
                println!("release:   {}", rel.html_url);
            }
        }
        return ExitCode::SUCCESS;
    }

    if target.managed_by_homebrew && !args.force {
        eprintln!(
            "error: {} appears to be managed by Homebrew.",
            target.bin_path.display()
        );
        eprintln!("Run `brew upgrade valint` instead, or pass `--force` / `--local`.");
        return ExitCode::from(1);
    }

    if !args.force {
        if let (Some(ref inst), Some(ref latest)) = (&target.installed_version, &target_ver) {
            if inst == latest {
                println!("valint is already up to date (v{})", inst);
                return ExitCode::SUCCESS;
            }
        }
    }

    let asset_name = platform_asset_name(std::env::consts::OS, std::env::consts::ARCH);
    let effective_method = match method {
        UpgradeMethod::Release => UpgradeMethod::Release,
        UpgradeMethod::Cargo => UpgradeMethod::Cargo,
        UpgradeMethod::Auto => {
            if asset_name.is_some() {
                UpgradeMethod::Release
            } else {
                UpgradeMethod::Cargo
            }
        }
    };

    let method_label = match effective_method {
        UpgradeMethod::Release => "GitHub Release",
        UpgradeMethod::Cargo => "cargo install",
        UpgradeMethod::Auto => unreachable!(),
    };

    if interactive {
        let prompt = format!(
            "Upgrade valint ({}) at {} from {} to {} via {}?",
            target.scope.as_str(),
            target.bin_path.display(),
            format_version(target.installed_version.as_ref()),
            target_ver
                .as_ref()
                .map(|v| format!("v{}", v))
                .unwrap_or_else(|| "latest".to_string()),
            method_label
        );
        match confirm(prompt).initial_value(true).interact() {
            Ok(true) => {}
            Ok(false) => {
                println!("upgrade cancelled");
                return ExitCode::SUCCESS;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                eprintln!("upgrade cancelled");
                return ExitCode::from(130);
            }
            Err(e) => {
                eprintln!("error: interactive prompt failed: {}", e);
                return ExitCode::from(1);
            }
        }
    }

    let install_result = match effective_method {
        UpgradeMethod::Release => {
            let Some(name) = asset_name else {
                eprintln!(
                    "error: no prebuilt release binary for {}/{} (use `--method cargo`)",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                return ExitCode::from(1);
            };
            let Some(ref rel) = release_opt else {
                eprintln!("error: missing release metadata");
                return ExitCode::from(1);
            };
            run_release_install(&agent, rel, name, &target)
        }
        UpgradeMethod::Cargo => run_cargo_install(&target, target_ver.as_ref()),
        UpgradeMethod::Auto => unreachable!(),
    };

    if let Err(e) = install_result {
        eprintln!("error: {}", e);
        return ExitCode::from(1);
    }

    let verified_version = detect_installed_version(&target.bin_path, None);
    let summary = match (
        &target.installed_version,
        verified_version.as_ref().or(target_ver.as_ref()),
    ) {
        (Some(old), Some(new)) if old != new => {
            format!(
                "upgraded valint ({}) v{} -> v{} at {}",
                target.scope.as_str(),
                old,
                new,
                target.bin_path.display()
            )
        }
        (_, Some(new)) => {
            format!(
                "installed valint ({}) v{} at {}",
                target.scope.as_str(),
                new,
                target.bin_path.display()
            )
        }
        _ => {
            format!(
                "installed valint ({}) at {}",
                target.scope.as_str(),
                target.bin_path.display()
            )
        }
    };

    if color {
        println!("{} {}", style("✓").green().bold(), style(summary).bold());
    } else {
        println!("{}", summary);
    }

    if target.scope == UpgradeScope::Local {
        println!("usage: ./.valint/bin/valint check");
        println!("tip:   add `.valint/` to .gitignore if you do not want to commit the binary.");
    }

    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use tar::Builder;

    #[test]
    fn semver_parse_and_ordering() {
        let v030 = parse_semver("v0.3.0").unwrap();
        let v031 = parse_semver("0.3.1").unwrap();
        let v040_rc1 = parse_semver("0.4.0-rc.1").unwrap();
        let v040_rc2 = parse_semver("0.4.0-rc.2").unwrap();
        let v040 = parse_semver("v0.4.0").unwrap();

        assert_eq!(v030.to_string(), "0.3.0");
        assert!(v030 < v031);
        assert!(v031 < v040_rc1);
        assert!(v040_rc1 < v040_rc2);
        assert!(v040_rc2 < v040);
        assert!(parse_semver("not-a-version").is_none());
        assert!(parse_semver("1.2").is_none());
    }

    #[test]
    fn version_output_parsing() {
        let parsed = parse_version_output("valint 0.3.0\n").unwrap();
        assert_eq!(parsed, parse_semver("0.3.0").unwrap());
        assert!(parse_version_output("unknown").is_none());
    }

    #[test]
    fn platform_assets() {
        assert_eq!(
            platform_asset_name("macos", "aarch64"),
            Some("valint-macos-arm64.tar.gz")
        );
        assert_eq!(
            platform_asset_name("macos", "x86_64"),
            Some("valint-macos-x86_64.tar.gz")
        );
        assert_eq!(
            platform_asset_name("linux", "aarch64"),
            Some("valint-linux-arm64.tar.gz")
        );
        assert_eq!(
            platform_asset_name("linux", "x86_64"),
            Some("valint-linux-x86_64.tar.gz")
        );
        assert_eq!(platform_asset_name("windows", "x86_64"), None);
    }

    #[test]
    fn sha256_parsing_and_digest() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );

        let sums = "\
2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824  valint-macos-arm64.tar.gz
e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *./valint-linux-x86_64.tar.gz
";
        assert_eq!(
            parse_sha256sums(sums, "valint-macos-arm64.tar.gz").as_deref(),
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824")
        );
        assert_eq!(
            parse_sha256sums(sums, "valint-linux-x86_64.tar.gz").as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert_eq!(parse_sha256sums(sums, "missing.tar.gz"), None);
    }

    #[test]
    fn tar_gz_extract_and_atomic_install() {
        let payload = b"#!/bin/sh\necho valint 9.9.9\n";
        let gz_buf = Vec::new();
        let encoder = GzEncoder::new(gz_buf, Compression::default());
        let mut builder = Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "valint", &payload[..])
            .unwrap();
        let gz_bytes = builder.into_inner().unwrap().finish().unwrap();

        let extracted = extract_binary_from_tar_gz(&gz_bytes, "valint").unwrap();
        assert_eq!(extracted, payload);

        let dir = std::env::temp_dir().join(format!("valint-upgrade-unit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dest = dir.join(".valint/bin/valint");
        install_binary_atomically(&dest, &extracted).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), payload);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }

        // Overwrite atomically
        install_binary_atomically(&dest, b"new-content").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new-content");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_classifiers() {
        assert!(is_homebrew_managed(Path::new(
            "/opt/homebrew/Cellar/valint/0.3.0/bin/valint"
        )));
        assert!(!is_homebrew_managed(Path::new(
            "/Users/me/.cargo/bin/valint"
        )));
        assert!(is_cargo_target_dir(Path::new("/repo/target/debug/valint")));
        assert!(is_cargo_target_dir(Path::new(
            "/repo/target/release/valint"
        )));
        assert!(!is_cargo_target_dir(Path::new(
            "/Users/me/.cargo/bin/valint"
        )));
        assert!(is_local_valint_bin(Path::new(
            "/project/.valint/bin/valint"
        )));
        assert!(!is_local_valint_bin(Path::new("/usr/local/bin/valint")));
    }
}
