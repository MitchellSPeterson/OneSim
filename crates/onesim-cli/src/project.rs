use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsProjectKind {
    Expo,
    BareRn,
}

impl JsProjectKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Expo => "expo",
            Self::BareRn => "react-native",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedProject {
    MetroUrl(String),
    Expo {
        dir: PathBuf,
        kind: JsProjectKind,
    },
    SwiftUi {
        path: PathBuf,
        inferred_root_view: Option<String>,
        candidate_views: Vec<String>,
    },
    Compose {
        path: PathBuf,
    },
    Prebuilt {
        path: PathBuf,
    },
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "build",
    ".build",
    "target",
    "DerivedData",
    ".gradle",
    ".expo",
    "Pods",
];

pub fn detect(target: &str, framework_override: Option<&str>) -> Result<DetectedProject> {
    if is_http_url(target) {
        validate_metro_url(target)?;
        if let Some(fw) = framework_override {
            let norm = normalize_framework(fw)?;
            if norm != "react-native" {
                bail!("Metro URL {target:?} can only be run as expo/react-native, not {fw:?}");
            }
        }
        return Ok(DetectedProject::MetroUrl(target.trim_end_matches('/').to_string()));
    }

    let path = Path::new(target);
    if !path.exists() {
        bail!("app path {target:?} does not exist");
    }

    if let Some(fw) = framework_override {
        return detect_with_override(path, fw);
    }

    if path.is_file() {
        if path.file_name().is_some_and(|n| n == "package.json") {
            let dir = match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => p,
                _ => Path::new("."),
            };
            return match detect_js_dir(dir)? {
                Some(kind) => Ok(DetectedProject::Expo { dir: dir.to_path_buf(), kind }),
                None => bail!("{} has no `expo` or `react-native` dependency", path.display()),
            };
        }
        if has_ext(path, "swift") {
            let (inferred_root_view, candidate_views) = infer_swiftui_root(&[path.to_path_buf()]);
            return Ok(DetectedProject::SwiftUi {
                path: path.to_path_buf(),
                inferred_root_view,
                candidate_views,
            });
        }
        if has_ext(path, "kt") {
            return Ok(DetectedProject::Compose { path: path.to_path_buf() });
        }
        if is_executable_file(path) {
            return Ok(DetectedProject::Prebuilt { path: path.to_path_buf() });
        }
        bail!(
            "unsupported file {}; expected a .swift file, .kt file, package.json, or executable",
            path.display()
        );
    }

    if !path.is_dir() {
        bail!("app path {} is neither a file nor a directory", path.display());
    }

    // Check JS/Expo first: Expo projects often also have ios/ and android/ native directories.
    if let Some(kind) = detect_js_dir(path)? {
        return Ok(DetectedProject::Expo { dir: path.to_path_buf(), kind });
    }

    let (swift_files, kt_files) = collect_native_sources(path);
    if !kt_files.is_empty() {
        return Ok(DetectedProject::Compose { path: path.to_path_buf() });
    }
    if !swift_files.is_empty() {
        let (inferred_root_view, candidate_views) = infer_swiftui_root(&swift_files);
        return Ok(DetectedProject::SwiftUi {
            path: path.to_path_buf(),
            inferred_root_view,
            candidate_views,
        });
    }

    bail!(
        "could not detect an app in {} (expected an Expo/React Native package.json, SwiftUI .swift files, Jetpack Compose .kt files, or a Metro http:// URL)",
        path.display()
    );
}

fn detect_with_override(path: &Path, fw: &str) -> Result<DetectedProject> {
    match normalize_framework(fw)? {
        "react-native" => {
            let dir = if path.is_file() && path.file_name().is_some_and(|n| n == "package.json") {
                match path.parent() {
                    Some(p) if !p.as_os_str().is_empty() => p,
                    _ => Path::new("."),
                }
            } else if path.is_dir() {
                path
            } else if is_executable_file(path) {
                return Ok(DetectedProject::Prebuilt { path: path.to_path_buf() });
            } else {
                bail!("--framework {fw} expects an Expo/React Native project directory or package.json");
            };
            let kind = detect_js_dir(dir)?.unwrap_or(if fw.eq_ignore_ascii_case("expo") {
                JsProjectKind::Expo
            } else {
                JsProjectKind::BareRn
            });
            Ok(DetectedProject::Expo { dir: dir.to_path_buf(), kind })
        }
        "swiftui" => {
            let files = if path.is_file() {
                vec![path.to_path_buf()]
            } else {
                let (swift_files, _) = collect_native_sources(path);
                if swift_files.is_empty() {
                    bail!("no .swift sources found in {}", path.display());
                }
                swift_files
            };
            let (inferred_root_view, candidate_views) = infer_swiftui_root(&files);
            Ok(DetectedProject::SwiftUi {
                path: path.to_path_buf(),
                inferred_root_view,
                candidate_views,
            })
        }
        "compose" => {
            if path.is_dir() {
                let (_, kt_files) = collect_native_sources(path);
                if kt_files.is_empty() {
                    bail!("no .kt sources found in {}", path.display());
                }
            }
            Ok(DetectedProject::Compose { path: path.to_path_buf() })
        }
        _ => unreachable!(),
    }
}

fn normalize_framework(fw: &str) -> Result<&'static str> {
    match fw.to_ascii_lowercase().as_str() {
        "expo" | "react-native" | "rn" => Ok("react-native"),
        "swiftui" => Ok("swiftui"),
        "compose" | "jetpack-compose" | "android" => Ok("compose"),
        _ => bail!("unknown --framework {fw:?} (expected expo, react-native, swiftui, compose)"),
    }
}

fn is_http_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

fn validate_metro_url(url: &str) -> Result<()> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or("");
    let authority = rest.split('/').next().unwrap_or("");
    let host = authority.split(':').next().unwrap_or("");
    if host.is_empty() {
        bail!("invalid Metro URL {url:?}");
    }
    Ok(())
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    let exe = |m: &fs::Metadata| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let exe = |_: &fs::Metadata| has_ext(path, "exe");
    path.metadata().is_ok_and(|m| m.is_file() && exe(&m))
}

fn detect_js_dir(dir: &Path) -> Result<Option<JsProjectKind>> {
    let pkg_path = dir.join("package.json");
    if !pkg_path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&pkg_path).with_context(|| format!("reading {}", pkg_path.display()))?;
    let val: Value = serde_json::from_str(&raw).with_context(|| format!("parsing {}", pkg_path.display()))?;
    let has_dep = |name: &str| {
        ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .any(|sec| val.get(sec).and_then(|o| o.get(name)).is_some())
    };
    if has_dep("expo") {
        Ok(Some(JsProjectKind::Expo))
    } else if has_dep("react-native") {
        Ok(Some(JsProjectKind::BareRn))
    } else {
        Ok(None)
    }
}

pub fn check_js_deps(dir: &Path) -> Result<()> {
    let mut cur = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let abs;
    if cur.is_relative() {
        if let Ok(joined) = std::env::current_dir().map(|c| c.join(cur)) {
            abs = joined;
            cur = &abs;
        }
    }
    let mut walk = Some(cur);
    for _ in 0..4 {
        let Some(d) = walk else { break };
        if d.join("node_modules").is_dir() {
            return Ok(());
        }
        walk = d.parent();
    }
    let install_cmd = if dir.join("pnpm-lock.yaml").is_file() {
        "pnpm install"
    } else if dir.join("yarn.lock").is_file() {
        "yarn install"
    } else if dir.join("bun.lock").is_file() || dir.join("bun.lockb").is_file() {
        "bun install"
    } else {
        "npm install"
    };
    bail!("node_modules not found in {}; run `{install_cmd}` first", dir.display());
}

fn collect_native_sources(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    fn walk(dir: &Path, depth: u32, swift: &mut Vec<PathBuf>, kt: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                if depth > 0 && p.file_name().and_then(|n| n.to_str()).is_none_or(|n| !SKIP_DIRS.contains(&n)) {
                    walk(&p, depth - 1, swift, kt);
                }
            } else if has_ext(&p, "swift") {
                swift.push(p);
            } else if has_ext(&p, "kt") {
                kt.push(p);
            }
        }
    }
    let mut swift = Vec::new();
    let mut kt = Vec::new();
    walk(dir, 6, &mut swift, &mut kt);
    (swift, kt)
}

/// Infer a SwiftUI entry view name when the sources have no `@main` or `main.swift`.
pub fn infer_swiftui_root(files: &[PathBuf]) -> (Option<String>, Vec<String>) {
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();

    for f in files {
        if f.file_name().is_some_and(|n| n == "main.swift") {
            return (None, Vec::new());
        }
        let Ok(src) = fs::read_to_string(f) else { continue };
        for line in src.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("@main") && trimmed[5..].chars().next().is_none_or(|c| c.is_whitespace() || c == '(') {
                return (None, Vec::new());
            }
            if let Some(name) = parse_swift_view_struct(trimmed) {
                if seen.insert(name.clone()) {
                    candidates.push(name);
                }
            }
        }
    }

    let inferred = if candidates.iter().any(|n| n == "ContentView") {
        Some("ContentView".to_string())
    } else if candidates.len() == 1 {
        Some(candidates[0].clone())
    } else {
        None
    };
    (inferred, candidates)
}

fn parse_swift_view_struct(trimmed: &str) -> Option<String> {
    if trimmed.starts_with("//") {
        return None;
    }
    // Look for `struct <Name>` at start or preceded by whitespace.
    let mut rest = trimmed;
    let struct_pos = loop {
        let idx = rest.find("struct")?;
        let before_ok = idx == 0 || rest[..idx].chars().next_back().is_some_and(char::is_whitespace);
        let after = &rest[idx + 6..];
        let after_ok = after.chars().next().is_some_and(char::is_whitespace);
        if before_ok && after_ok {
            break after.trim_start();
        }
        rest = &rest[idx + 6..];
    };

    let name_len = struct_pos
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(struct_pos.len());
    if name_len == 0 {
        return None;
    }
    let name = &struct_pos[..name_len];
    let mut tail = struct_pos[name_len..].trim_start();
    // Skip optional generic parameter list `<...>`.
    if tail.starts_with('<') {
        let mut depth = 0usize;
        let mut end = None;
        for (i, ch) in tail.char_indices() {
            match ch {
                '<' => depth += 1,
                '>' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        tail = tail[end?..].trim_start();
    }
    let colon = tail.strip_prefix(':')?;
    let clause = colon.split('{').next().unwrap_or(colon).split("where").next().unwrap_or(colon);
    let conforms_to_view = clause
        .split(',')
        .map(str::trim)
        .any(|t| t == "View" || t == "SwiftUI.View");
    conforms_to_view.then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("onesim-project-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_metro_urls_and_rejects_bad_urls() {
        assert_eq!(
            detect("http://localhost:8081/", None).unwrap(),
            DetectedProject::MetroUrl("http://localhost:8081".into())
        );
        assert_eq!(
            detect("https://127.0.0.1:8082", Some("expo")).unwrap(),
            DetectedProject::MetroUrl("https://127.0.0.1:8082".into())
        );
        assert!(detect("http://:8081", None).is_err());
        assert!(detect("http://localhost:8081", Some("swiftui")).is_err());
        assert!(detect("/definitely/missing/path", None).is_err());
    }

    #[test]
    fn expo_beats_native_ios_and_android_subfolders() {
        let dir = scratch("expo-with-native");
        fs::write(dir.join("package.json"), r#"{"dependencies":{"expo":"~58.0.0","react-native":"0.88.1"}}"#).unwrap();
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::create_dir_all(dir.join("android")).unwrap();
        fs::write(dir.join("ios/App.swift"), "@main struct MyApp: App {}").unwrap();
        fs::write(dir.join("android/MainActivity.kt"), "class MainActivity : ComponentActivity()").unwrap();

        assert_eq!(
            detect(dir.to_str().unwrap(), None).unwrap(),
            DetectedProject::Expo { dir: dir.clone(), kind: JsProjectKind::Expo }
        );
        // package.json file itself also resolves to the parent Expo project.
        assert_eq!(
            detect(dir.join("package.json").to_str().unwrap(), None).unwrap(),
            DetectedProject::Expo { dir: dir.clone(), kind: JsProjectKind::Expo }
        );
        // Override allows running the ios/ subfolder directly as SwiftUI.
        assert!(matches!(
            detect(dir.join("ios").to_str().unwrap(), Some("swiftui")).unwrap(),
            DetectedProject::SwiftUi { .. }
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_bare_rn_and_non_rn_package_json_falls_through_to_swiftui() {
        let rn = scratch("bare-rn");
        fs::write(rn.join("package.json"), r#"{"dependencies":{"react-native":"0.88.1"}}"#).unwrap();
        assert_eq!(
            detect(rn.to_str().unwrap(), None).unwrap(),
            DetectedProject::Expo { dir: rn.clone(), kind: JsProjectKind::BareRn }
        );

        let web_plus_swift = scratch("web-plus-swift");
        fs::write(web_plus_swift.join("package.json"), r#"{"dependencies":{"vite":"^6.0.0"}}"#).unwrap();
        fs::create_dir_all(web_plus_swift.join("Sources/App")).unwrap();
        fs::write(web_plus_swift.join("Sources/App/Home.swift"), "import SwiftUI\nstruct ContentView: View {}").unwrap();
        assert_eq!(
            detect(web_plus_swift.to_str().unwrap(), None).unwrap(),
            DetectedProject::SwiftUi {
                path: web_plus_swift.clone(),
                inferred_root_view: Some("ContentView".into()),
                candidate_views: vec!["ContentView".into()],
            }
        );
        let _ = fs::remove_dir_all(&rn);
        let _ = fs::remove_dir_all(&web_plus_swift);
    }

    #[test]
    fn detects_compose_and_swiftui_root_view_inference() {
        let compose = scratch("compose");
        fs::create_dir_all(compose.join("app/src/main/java")).unwrap();
        fs::write(compose.join("app/src/main/java/MainActivity.kt"), "class MainActivity").unwrap();
        assert_eq!(
            detect(compose.to_str().unwrap(), None).unwrap(),
            DetectedProject::Compose { path: compose.clone() }
        );
        assert_eq!(
            detect(compose.join("app/src/main/java/MainActivity.kt").to_str().unwrap(), None).unwrap(),
            DetectedProject::Compose { path: compose.join("app/src/main/java/MainActivity.kt") }
        );

        let single = scratch("single-view");
        fs::write(single.join("Counter.swift"), "public struct CounterView: SwiftUI.View { var body: some View { EmptyView() } }").unwrap();
        assert_eq!(
            detect(single.to_str().unwrap(), None).unwrap(),
            DetectedProject::SwiftUi {
                path: single.clone(),
                inferred_root_view: Some("CounterView".into()),
                candidate_views: vec!["CounterView".into()],
            }
        );

        let multi = scratch("multi-view");
        fs::write(multi.join("Views.swift"), "struct FirstView: View {}\nstruct SecondView: View {}").unwrap();
        assert_eq!(
            detect(multi.to_str().unwrap(), None).unwrap(),
            DetectedProject::SwiftUi {
                path: multi.clone(),
                inferred_root_view: None,
                candidate_views: vec!["FirstView".into(), "SecondView".into()],
            }
        );

        let with_main = scratch("main-app");
        fs::write(with_main.join("App.swift"), "@main\nstruct MyApp: App {}\nstruct ContentView: View {}").unwrap();
        assert_eq!(
            detect(with_main.to_str().unwrap(), None).unwrap(),
            DetectedProject::SwiftUi {
                path: with_main.clone(),
                inferred_root_view: None,
                candidate_views: vec![],
            }
        );

        let empty = scratch("empty");
        assert!(detect(empty.to_str().unwrap(), None).is_err());

        let _ = fs::remove_dir_all(&compose);
        let _ = fs::remove_dir_all(&single);
        let _ = fs::remove_dir_all(&multi);
        let _ = fs::remove_dir_all(&with_main);
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn check_js_deps_suggests_matching_package_manager() {
        let root = scratch("js-deps");
        let isolated = root.join("isolated");
        fs::create_dir_all(&isolated).unwrap();
        // Ensure no ancestor node_modules exists within 3 levels inside temp_dir.
        let deep = isolated.join("a/b/c/d");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("pnpm-lock.yaml"), "").unwrap();
        let err = check_js_deps(&deep).unwrap_err().to_string();
        assert!(err.contains("pnpm install"), "got: {err}");

        fs::create_dir_all(deep.join("node_modules")).unwrap();
        assert!(check_js_deps(&deep).is_ok());
        let _ = fs::remove_dir_all(&root);
    }
}
