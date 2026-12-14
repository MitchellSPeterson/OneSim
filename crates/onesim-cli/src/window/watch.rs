use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

const POLL_INTERVAL: Duration = Duration::from_millis(300);
const DEBOUNCE: Duration = Duration::from_millis(150);
const SLEEP_SLICE: Duration = Duration::from_millis(50);

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "build",
    ".build",
    "target",
    "DerivedData",
    ".gradle",
    ".expo",
];

pub struct Watcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Watcher {
    pub fn start<F>(root: PathBuf, is_compose: bool, mut on_change: F) -> Self
    where
        F: FnMut() + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = thread::spawn(move || {
            let mut baseline = snapshot(&root, is_compose);
            while !flag.load(Ordering::Relaxed) {
                if sleep_interruptible(&flag, POLL_INTERVAL) {
                    break;
                }
                let next = snapshot(&root, is_compose);
                if next != baseline {
                    if sleep_interruptible(&flag, DEBOUNCE) {
                        break;
                    }
                    baseline = snapshot(&root, is_compose);
                    if !flag.load(Ordering::Relaxed) {
                        on_change();
                    }
                }
            }
        });
        Self { stop, handle: Some(handle) }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn sleep_interruptible(stop: &AtomicBool, total: Duration) -> bool {
    let mut left = total;
    while !left.is_zero() {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let step = left.min(SLEEP_SLICE);
        thread::sleep(step);
        left = left.saturating_sub(step);
    }
    stop.load(Ordering::Relaxed)
}

#[derive(PartialEq, Eq)]
struct FileStamp {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

fn watches_ext(path: &Path, is_compose: bool) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if is_compose {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "kt" | "xml" | "ttf" | "otf" | "ttc" | "png" | "jpg" | "jpeg"
        )
    } else {
        ext.eq_ignore_ascii_case("swift")
    }
}

fn snapshot(root: &Path, is_compose: bool) -> Vec<FileStamp> {
    fn walk(dir: &Path, is_compose: bool, out: &mut Vec<FileStamp>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if p.file_name().and_then(|n| n.to_str()).is_none_or(|n| !SKIP_DIRS.contains(&n)) {
                    walk(&p, is_compose, out);
                }
            } else if watches_ext(&p, is_compose) {
                if let Ok(meta) = entry.metadata() {
                    out.push(FileStamp {
                        path: p,
                        modified: meta.modified().ok(),
                        len: meta.len(),
                    });
                }
            }
        }
    }

    let mut out = Vec::new();
    if root.is_file() {
        if let Ok(meta) = fs::metadata(root) {
            out.push(FileStamp {
                path: root.to_path_buf(),
                modified: meta.modified().ok(),
                len: meta.len(),
            });
        }
    } else if root.is_dir() {
        walk(root, is_compose, &mut out);
        out.sort_by(|a, b| a.path.cmp(&b.path));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Instant, UNIX_EPOCH};

    fn scratch(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("onesim-watch-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn watcher_detects_edits_ignores_build_dirs_and_drops_fast() {
        let dir = scratch("swift");
        let app = dir.join("App.swift");
        let build_dir = dir.join("build");
        fs::create_dir_all(&build_dir).unwrap();
        fs::write(&app, "struct A {}").unwrap();

        let hits = Arc::new(AtomicUsize::new(0));
        let hits_c = hits.clone();
        let watcher = Watcher::start(dir.clone(), false, move || {
            hits_c.fetch_add(1, Ordering::SeqCst);
        });

        // Writing inside an ignored build dir must not fire.
        fs::write(build_dir.join("Generated.swift"), "struct Ignored {}").unwrap();
        thread::sleep(Duration::from_millis(450));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Editing a watched source file fires once.
        fs::write(&app, "struct A { let x = 1 }").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while hits.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        assert!(hits.load(Ordering::SeqCst) >= 1, "expected edit notification");

        // Adding a new file fires too.
        let prev = hits.load(Ordering::SeqCst);
        fs::write(dir.join("Extra.swift"), "struct Extra {}").unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while hits.load(Ordering::SeqCst) == prev && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(25));
        }
        assert!(hits.load(Ordering::SeqCst) > prev, "expected new-file notification");

        // Drop shuts down quickly.
        let t0 = Instant::now();
        drop(watcher);
        assert!(t0.elapsed() < Duration::from_millis(300));

        let _ = fs::remove_dir_all(&dir);
    }
}
