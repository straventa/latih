//! Starts the real `latih` and the example app, each with a time limit.

// Each test file uses only some of these.
#![allow(dead_code)]

use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const LIMIT: Duration = Duration::from_secs(60);

/// A port nobody listens on, never given twice in one test run. It is below the
/// ports a system picks by itself, so nothing takes it before the test does.
/// It is asked for, not opened: on macOS a program that another test starts at
/// that moment can inherit an open port, and then holds it.
pub fn free_port() -> u16 {
    static GIVEN: AtomicU32 = AtomicU32::new(0);
    loop {
        let n = std::process::id() + GIVEN.fetch_add(1, Ordering::Relaxed);
        let port = 20_000 + (n % 10_000) as u16;
        if TcpStream::connect(("127.0.0.1", port)).is_err() {
            return port;
        }
    }
}

/// A process that is stopped when the test ends.
pub struct Running(pub Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// An empty folder of its own.
pub fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub struct Done {
    pub code: i32,
    pub out: String,
    pub err: String,
}

pub fn latih(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Done {
    let out = dir.join("out.txt");
    let err = dir.join("err.txt");
    let child = Command::new(env!("CARGO_BIN_EXE_latih"))
        .args(args)
        .envs(env.iter().copied())
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(File::create(&out).unwrap())
        .stderr(File::create(&err).unwrap())
        .spawn()
        .unwrap();
    let mut running = Running(child);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = running.0.try_wait().unwrap() {
            break status;
        }
        assert!(start.elapsed() < LIMIT, "latih {args:?} did not end");
        std::thread::sleep(Duration::from_millis(20));
    };
    Done {
        code: status.code().unwrap_or(-1),
        out: fs::read_to_string(out).unwrap(),
        err: fs::read_to_string(err).unwrap(),
    }
}

/// Runs `latih init` and changes lines of latih.toml.
pub fn init(dir: &Path, changes: &[(&str, &str)]) {
    let done = latih(dir, &["init"], &[]);
    assert_eq!(done.code, 0, "{}", done.err);
    let path = dir.join("latih.toml");
    let mut text = fs::read_to_string(&path).unwrap();
    for (key, line) in changes {
        let start = text
            .lines()
            .find(|l| l.trim_start_matches("# ").starts_with(&format!("{key} =")))
            .unwrap_or_else(|| panic!("no {key} in latih.toml"))
            .to_string();
        text = text.replace(&start, line);
    }
    fs::write(path, text).unwrap();
}

/// Starts a program and returns the first line it prints.
fn start(command: &mut Command) -> (Running, String) {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program starts (the tests need node on PATH)");
    let stdout = child.stdout.take().unwrap();
    let running = Running(child);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout).lines();
        let _ = send.send(lines.next().and_then(Result::ok));
        // Read on, so that the program never blocks on a full pipe.
        lines.for_each(drop);
    });
    let line = receive
        .recv_timeout(LIMIT)
        .expect("no line in time")
        .expect("the program ended at once");
    (running, line)
}

/// Starts `latih up` on a free port and returns the port.
pub fn up(dir: &Path) -> (Running, u16) {
    let (running, line) = start(
        Command::new(env!("CARGO_BIN_EXE_latih"))
            .args(["up", "--port", "0"])
            .current_dir(dir),
    );
    let port = line.rsplit(':').next().and_then(|p| p.parse().ok());
    (running, port.expect("`up` prints its address"))
}

/// Starts `latih up` with a public address, which it prints in place of its
/// own, so the port is chosen here.
pub fn up_public(dir: &Path, url: &str, token: &str) -> (Running, u16) {
    let port = free_port();
    let (running, _) = start(
        Command::new(env!("CARGO_BIN_EXE_latih"))
            .args(["up", "--port", &port.to_string(), "--public-url", url])
            .env("LATIH_TOKEN", token)
            .current_dir(dir),
    );
    (running, port)
}

/// Starts the example app and returns the port it listens on.
pub fn app(dir: &Path, latih_port: u16, signing: &str, broken: &str) -> (Running, u16) {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/node-receiver/server.mjs");
    let (running, line) = start(
        Command::new("node")
            .arg(script)
            .current_dir(dir)
            .env("PORT", "0")
            .env("LATIH_URL", format!("http://127.0.0.1:{latih_port}"))
            .env("LATIH_SIGNING", signing)
            .env("BREAK", broken),
    );
    let address = line.split([',', ' ']).find(|w| w.starts_with("127.0.0.1:"));
    let port = address.and_then(|a| a.rsplit(':').next()?.parse().ok());
    (running, port.expect("the app prints its address"))
}

/// One HTTP request with these headers, and the status and body of the answer.
pub fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(LIMIT)).unwrap();
    let mut request = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(n, _)| *n == "Host") {
        request.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    ));
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    let status = reply
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap();
    let body = reply.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_string())
}

pub fn post(port: u16, path: &str, body: &Value) -> (u16, Value) {
    let headers = [("Content-Type", "application/json")];
    let (status, body) = http(port, "POST", path, &headers, &body.to_string());
    (status, serde_json::from_str(&body).unwrap_or_default())
}

pub fn view(port: u16) -> Value {
    let (status, body) = http(port, "GET", "/_latih/view", &[], "");
    assert_eq!(status, 200);
    serde_json::from_str(&body).unwrap()
}
