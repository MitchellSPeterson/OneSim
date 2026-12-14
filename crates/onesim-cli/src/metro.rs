use crate::project::{check_js_deps, JsProjectKind};
use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_LOG_LINES: usize = 80;

pub struct MetroServer {
    url: String,
    child: Option<Child>,
    log_tail: Arc<Mutex<VecDeque<String>>>,
}

impl MetroServer {
    pub fn start(project_dir: &Path, kind: JsProjectKind, port: Option<u16>, timeout: Duration) -> Result<Self> {
        check_js_deps(project_dir)?;
        let port = pick_port(port)?;
        let url = format!("http://localhost:{port}");

        let mut cmd = build_metro_command(project_dir, kind, port);
        cmd.current_dir(project_dir)
            .env("CI", "1")
            .env("EXPO_NO_TELEMETRY", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        eprintln!("starting Metro on {url}...");
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn Metro in {}", project_dir.display()))?;
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");

        let log_tail = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)));
        spawn_log_reader(stdout, log_tail.clone());
        spawn_log_reader(stderr, log_tail.clone());

        let mut server = Self { url, child: Some(child), log_tail };
        server.wait_ready(port, timeout)?;
        Ok(server)
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    fn recent_logs(&self) -> String {
        let g = self.log_tail.lock().unwrap_or_else(|e| e.into_inner());
        let start = g.len().saturating_sub(20);
        g.iter().skip(start).cloned().collect::<Vec<_>>().join("\n")
    }

    fn wait_ready(&mut self, port: u16, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(child) = &mut self.child {
                if let Ok(Some(status)) = child.try_wait() {
                    let logs = self.recent_logs();
                    bail!("Metro exited early ({status})\n{logs}");
                }
            }
            if probe_status(port) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                let logs = self.recent_logs();
                self.stop();
                bail!("Metro did not become ready within {}s on port {port}\n{logs}", timeout.as_secs());
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn stop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        let pid = child.id();
        #[cfg(unix)]
        {
            let pgid = format!("-{pid}");
            let _ = Command::new("kill")
                .args(["-TERM", &pgid])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let deadline = Instant::now() + Duration::from_millis(500);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if matches!(child.try_wait(), Ok(None)) {
                let _ = Command::new("kill")
                    .args(["-KILL", &pgid])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        #[cfg(not(unix))]
        {
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for MetroServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_metro_command(project_dir: &Path, kind: JsProjectKind, port: u16) -> Command {
    let port_str = port.to_string();
    match kind {
        JsProjectKind::Expo => {
            for rel in ["node_modules/expo/bin/cli", "node_modules/expo/bin/cli.js"] {
                let cli = project_dir.join(rel);
                if cli.is_file() {
                    let mut c = Command::new("node");
                    c.arg(cli).args(["start", "--port", &port_str]);
                    return c;
                }
            }
            let mut c = Command::new(if cfg!(windows) { "npx.cmd" } else { "npx" });
            c.args(["expo", "start", "--port", &port_str]);
            c
        }
        JsProjectKind::BareRn => {
            let cli = project_dir.join("node_modules/react-native/cli.js");
            if cli.is_file() {
                let mut c = Command::new("node");
                c.arg(cli).args(["start", "--port", &port_str]);
                return c;
            }
            let mut c = Command::new(if cfg!(windows) { "npx.cmd" } else { "npx" });
            c.args(["react-native", "start", "--port", &port_str]);
            c
        }
    }
}

fn spawn_log_reader(stream: impl Read + Send + 'static, tail: Arc<Mutex<VecDeque<String>>>) {
    std::thread::spawn(move || {
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            log::debug!("[metro] {line}");
            let mut g = tail.lock().unwrap_or_else(|e| e.into_inner());
            if g.len() == MAX_LOG_LINES {
                g.pop_front();
            }
            g.push_back(line);
        }
    });
}

fn port_available(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

pub fn pick_port(requested: Option<u16>) -> Result<u16> {
    if let Some(p) = requested {
        if !port_available(p) {
            bail!("port {p} is already in use; pass --url http://localhost:{p} to attach or choose another --port");
        }
        return Ok(p);
    }
    if port_available(8081) {
        return Ok(8081);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).context("allocating an ephemeral Metro port")?;
    Ok(listener.local_addr()?.port())
}

pub fn probe_status(port: u16) -> bool {
    probe_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
        || probe_addr(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port))
}

fn probe_addr(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let req = format!("GET /status HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n", addr.port());
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() >= 8192 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let status_line = text.lines().next().unwrap_or("");
    status_line.contains(" 200 ") && text.contains("packager-status:running")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_mock_status(response: &'static str) -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut conn, _)) = listener.accept() {
                let mut req = [0u8; 512];
                let _ = conn.read(&mut req);
                let _ = conn.write_all(response.as_bytes());
                let _ = conn.flush();
            }
        });
        (port, handle)
    }

    #[test]
    fn probe_status_recognizes_running_metro_and_rejects_errors() {
        let (ok_port, h1) = spawn_mock_status("HTTP/1.1 200 OK\r\nContent-Length: 23\r\n\r\npackager-status:running");
        assert!(probe_status(ok_port));
        let _ = h1.join();

        let (err_port, h2) = spawn_mock_status("HTTP/1.1 500 Internal Server Error\r\n\r\npackager-status:running");
        assert!(!probe_status(err_port));
        let _ = h2.join();

        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(!probe_status(closed_port));
    }

    #[test]
    fn pick_port_rejects_busy_requested_port_and_allocates_when_unset() {
        let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let p = busy.local_addr().unwrap().port();
        let err = pick_port(Some(p)).unwrap_err().to_string();
        assert!(err.contains("already in use"), "got: {err}");
        drop(busy);

        let chosen = pick_port(None).unwrap();
        assert!(chosen > 0);
    }
}
