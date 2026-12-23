use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::process::Command;

fn read_raw_target_keys(spec_text: &str) -> BTreeMap<String, Vec<String>> {
    let target_re = Regex::new(r"^  (\w+):\s*$").unwrap();
    let key_re = Regex::new(r"^    (\w+):").unwrap();
    let mut targets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    let mut inside = false;

    for line in spec_text.lines() {
        if line.trim_end() == "targets:" {
            inside = true;
            continue;
        }
        if inside && !line.is_empty() && !line.starts_with(' ') && !line.starts_with('#') {
            break;
        }
        if !inside {
            continue;
        }
        if let Some(cap) = target_re.captures(line) {
            let name = cap[1].to_string();
            targets.entry(name.clone()).or_default();
            current = Some(name);
        } else if let (Some(ref target), Some(cap)) = (&current, key_re.captures(line)) {
            targets
                .entry(target.clone())
                .or_default()
                .push(cap[1].to_string());
        }
    }

    targets
}

pub fn check(root: &Path, config: &Config) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Spec) {
        return Vec::new();
    }
    let Some(ref spec_rel) = config.spec.spec_file else {
        return Vec::new();
    };
    let spec_path = root.join(spec_rel);
    if !spec_path.is_file() {
        return Vec::new();
    }

    let sev_dropped = config.severity_for("spec/dropped-target-key", Category::Spec);
    let sev_missing_target = config.severity_for("spec/missing-target", Category::Spec);
    let sev_missing_res = config.severity_for("spec/missing-required-resource", Category::Spec);
    let sev_unexpected_res = config.severity_for("spec/unexpected-bundle-resource", Category::Spec);

    let mut diags = Vec::new();

    // Run `xcodegen dump --type parsed-json` from project root
    let output = Command::new("xcodegen")
        .args(["dump", "--type", "parsed-json"])
        .current_dir(root)
        .output();

    let resolved_targets = match output {
        Ok(out) if out.status.success() => {
            let json: Value = match serde_json::from_slice(&out.stdout) {
                Ok(v) => v,
                Err(_) => return diags,
            };
            json.get("targets")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        }
        _ => return diags, // xcodegen unavailable; skip gracefully
    };

    let spec_text = match fs::read_to_string(&spec_path) {
        Ok(t) => t,
        Err(_) => return diags,
    };

    let raw = read_raw_target_keys(&spec_text);
    let consumed: HashSet<&str> = config
        .spec
        .parse_consumed_keys
        .iter()
        .map(String::as_str)
        .collect();

    for (target, keys) in &raw {
        let Some(resolved) = resolved_targets.get(target).and_then(Value::as_object) else {
            if sev_missing_target != Severity::Off {
                diags.push(Diagnostic::new(
                    &spec_path,
                    1,
                    1,
                    "spec/missing-target",
                    Category::Spec,
                    sev_missing_target,
                    format!("target `{}` is missing from resolved XcodeGen spec", target),
                ));
            }
            continue;
        };

        if sev_dropped != Severity::Off {
            for key in keys {
                if !resolved.contains_key(key) && !consumed.contains(key.as_str()) {
                    diags.push(Diagnostic::new(
                        &spec_path,
                        1,
                        1,
                        "spec/dropped-target-key",
                        Category::Spec,
                        sev_dropped,
                        format!(
                            "`{}.{}` is silently ignored by XcodeGen — check key spelling",
                            target, key
                        ),
                    ));
                }
            }
        }
    }

    if sev_missing_res != Severity::Off {
        for req in &config.spec.required_target_resources {
            let ships = resolved_targets
                .get(&req.target)
                .and_then(|t| t.get("sources"))
                .and_then(Value::as_array)
                .is_some_and(|sources| {
                    sources.iter().any(|s| {
                        s.get("path").and_then(Value::as_str) == Some(req.path.as_str())
                            && s.get("buildPhase").and_then(Value::as_str) == Some("resources")
                    })
                });
            if !ships {
                diags.push(Diagnostic::new(
                    &spec_path,
                    1,
                    1,
                    "spec/missing-required-resource",
                    Category::Spec,
                    sev_missing_res,
                    format!(
                        "target `{}` does not ship `{}` with buildPhase: resources",
                        req.target, req.path
                    ),
                ));
            }
        }
    }

    // Check Copy Bundle Resources phase in generated pbxproj
    if sev_unexpected_res != Severity::Off {
        if let Some(ref pbx_rel) = config.spec.pbxproj_file {
            let pbx_path = root.join(pbx_rel);
            if let Ok(pbx) = fs::read_to_string(&pbx_path) {
                let phase_re =
                    Regex::new(r"(?s)isa = PBXResourcesBuildPhase;.*?files = \((.*?)\);").unwrap();
                let file_re = Regex::new(r"/\* (.+?) in Resources \*/").unwrap();
                let allowed = &config.spec.allowed_resource_suffixes;
                for phase in phase_re.captures_iter(&pbx) {
                    for fcap in file_re.captures_iter(&phase[1]) {
                        let name = &fcap[1];
                        if !allowed.iter().any(|sfx| name.ends_with(sfx.as_str())) {
                            diags.push(Diagnostic::new(
                                &pbx_path,
                                1,
                                1,
                                "spec/unexpected-bundle-resource",
                                Category::Spec,
                                sev_unexpected_res,
                                format!(
                                    "`{}` is copied into bundle resources but does not match allowed suffixes",
                                    name
                                ),
                            ));
                        }
                    }
                }
            }
        }
    }

    diags
}
