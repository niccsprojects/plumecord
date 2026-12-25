use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::dist::run as build;
use crate::module::{pack, refuse_unsafe};
use crate::sunbird::{io_err, root, with_patched_at};
use crate::{DevArgs, XtaskError};

const SHELL: &str = "127.0.0.1:4242";
const TOKEN: &str = "plumecord/debug-shell-token";
const STATUS: &str = "plumecord:status";
const ANSWER: Duration = Duration::from_secs(60);
const LOOK: Duration = Duration::from_secs(1);
const NO_SHELL: &str = "no Discord with a debug shell answers on 127.0.0.1:4242. In Discord open Plumecord Settings, General and turn on Debug shell. After a restart of Discord press Ctrl+Shift+X there once, the shell only listens from then on";
const NO_WASM_OPT: &str = "wasm-opt is missing. Get Binaryen from https://github.com/WebAssembly/binaryen/releases and put its bin folder on PATH, or set WASM_OPT to the program";

pub struct Shell {
    address: String,
    token: PathBuf,
}

impl Shell {
    #[must_use]
    pub const fn new(address: String, token: PathBuf) -> Self {
        Self { address, token }
    }

    fn find() -> Result<Self, XtaskError> {
        let local = std::env::var_os("LOCALAPPDATA").ok_or_else(|| {
            XtaskError::Build("module dev needs Plumecord, which runs on Windows".to_owned())
        })?;
        plumecord_discovery::data_dirs(Path::new(&local))
            .into_iter()
            .map(|data| Self::new(SHELL.to_owned(), data.join(TOKEN)))
            .find(|shell| shell.ask("GET", "/plugins", b"").is_ok())
            .ok_or_else(|| XtaskError::Build(NO_SHELL.to_owned()))
    }

    pub fn ask(&self, method: &str, path: &str, body: &[u8]) -> Result<String, String> {
        let token = fs::read_to_string(&self.token).map_err(|err| err.to_string())?;
        let mut answer = Vec::new();
        self.exchange(method, path, token.trim(), body, &mut answer)
            .map_err(|err| format!("Discord does not answer: {err}"))?;
        let answer = String::from_utf8_lossy(&answer);
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
        if head.split(' ').nth(1) == Some("200") {
            Ok(body.to_owned())
        } else {
            Err(body.to_owned())
        }
    }

    fn exchange(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: &[u8],
        answer: &mut Vec<u8>,
    ) -> std::io::Result<()> {
        let mut stream = TcpStream::connect(&self.address)?;
        stream.set_read_timeout(Some(ANSWER))?;
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nX-Sunbird-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.address,
            body.len()
        )?;
        stream.write_all(body)?;
        stream.read_to_end(answer).map(drop)
    }

    pub fn load(&self, name: &str, component: &[u8], on: &[String]) -> Result<(), String> {
        let path = format!("/plugins/{name}");
        self.ask("PUT", &path, component)?;
        self.ask("POST", &format!("{path}/enable"), b"")?;
        for toggle in on {
            let body = json!({ "key": toggle, "value": true }).to_string();
            self.ask("POST", &format!("{path}/setting"), body.as_bytes())?;
        }
        let listed = self.ask("GET", "/plugins", b"")?;
        failure(&listed, name).map_or(Ok(()), Err)
    }

    fn unavailable(&self, name: &str) -> Vec<String> {
        let stored = self
            .token
            .with_file_name("storage")
            .join(format!("{name}.json"));
        fs::read_to_string(stored).map_or_else(|_| Vec::new(), |stored| off(&stored))
    }
}

fn plugin(listed: &str, name: &str) -> Option<Value> {
    serde_json::from_str::<Vec<Value>>(listed)
        .ok()?
        .into_iter()
        .find(|plugin| plugin["name"] == name)
}

#[must_use]
pub fn failure(listed: &str, name: &str) -> Option<String> {
    plugin(listed, name)?["error"].as_str().map(str::to_owned)
}

#[must_use]
pub fn is_installed(listed: &str, name: &str) -> bool {
    plugin(listed, name).is_some_and(|plugin| plugin["installed"] == true)
}

#[must_use]
pub fn off(stored: &str) -> Vec<String> {
    let stored: Value = serde_json::from_str(stored).unwrap_or_default();
    stored[STATUS]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(toggle, why)| format!("{toggle} is off, {}", why.as_str().unwrap_or_default()))
        .collect()
}

fn starts_entry(line: &str) -> bool {
    let time = line.as_bytes();
    time.len() > 10
        && time[2] == b':'
        && time[5] == b':'
        && time[8..10] == *b" ["
        && time[0].is_ascii_digit()
}

#[must_use]
pub fn entries(log: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for line in log.lines() {
        match entries.last_mut() {
            Some(entry) if !starts_entry(line) => {
                entry.push('\n');
                entry.push_str(line);
            }
            _ => entries.push(line.to_owned()),
        }
    }
    entries.reverse();
    entries
}

#[must_use]
pub fn fresh(entries: Vec<String>, last: Option<&String>, name: &str) -> Vec<String> {
    let seen = last
        .and_then(|last| entries.iter().rposition(|entry| entry == last))
        .map_or(0, |at| at + 1);
    let own = [format!("[{name}] "), format!("] {name}: ")];
    entries
        .into_iter()
        .skip(seen)
        .filter(|entry| own.iter().any(|own| entry.contains(own)))
        .collect()
}

fn newest(dir: &Path) -> Option<SystemTime> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                newest(&path)
            } else {
                entry.metadata().ok()?.modified().ok()
            }
        })
        .max()
}

fn has_wasm_opt() -> bool {
    let tool = std::env::var_os("WASM_OPT").unwrap_or_else(|| "wasm-opt".into());
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn stop_on_enter() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&stop);
    std::thread::spawn(move || {
        if std::io::stdin()
            .read_line(&mut String::new())
            .is_ok_and(|read| read > 0)
        {
            told.store(true, Ordering::Relaxed);
        }
    });
    stop
}

pub fn run(args: &DevArgs) -> Result<(), XtaskError> {
    let root = std::path::absolute(root()).map_err(io_err("repository root"))?;
    let name = args.name.as_str();
    let dir = root.join("modules").join(name);
    if !dir.join("Cargo.toml").is_file() {
        return Err(XtaskError::Modules(format!(
            "modules/{name} holds no code, write a module with `cargo xtask module new {name}`"
        )));
    }
    if !has_wasm_opt() {
        return Err(XtaskError::Build(NO_WASM_OPT.to_owned()));
    }
    let shell = Shell::find()?;
    let target = root.join("target/sunbird");
    let out = root.join("target/module-dev");
    let tree = root.join("target/sunbird-tree");
    with_patched_at(&tree, |tree| {
        build(
            Command::new("cargo")
                .current_dir(tree)
                .env("CARGO_TARGET_DIR", &target)
                .args(["build", "--release", "--locked", "-p", "plugin-pack"]),
        )
    })?;
    let make = || {
        refuse_unsafe(std::slice::from_ref(&dir))?;
        pack(&tree, &target, std::slice::from_ref(&dir), &out, true)?;
        let component = out.join(format!("{name}.wasm"));
        fs::read(&component).map_err(io_err(component.display().to_string()))
    };

    let stop = stop_on_enter();
    let mut last = shell
        .ask("GET", "/logs", b"")
        .ok()
        .and_then(|log| entries(&log).pop());
    let (mut built, mut told) = (None, Vec::new());
    let mut on = args.on.as_slice();
    println!("press Enter to stop and take {name} out of Discord again");
    while !stop.load(Ordering::Relaxed) {
        let changed = newest(&dir);
        if built != Some(changed) {
            built = Some(changed);
            let loaded = make()
                .map_err(|err| err.to_string())
                .and_then(|component| shell.load(name, &component, on));
            match loaded {
                Ok(()) => {
                    on = &[];
                    println!("loaded {name}");
                }
                Err(why) => println!("not loaded, change the code to try again\n{why}"),
            }
        }
        if let Ok(log) = shell.ask("GET", "/logs", b"") {
            let entries = entries(&log);
            let newest = entries.last().cloned();
            for entry in fresh(entries, last.as_ref(), name) {
                println!("{entry}");
            }
            last = newest.or(last);
        }
        let off = shell.unavailable(name);
        if off != told {
            for line in &off {
                println!("{line}");
            }
            told = off;
        }
        std::thread::sleep(LOOK);
    }
    let there = shell
        .ask("GET", "/plugins", b"")
        .is_ok_and(|listed| is_installed(&listed, name));
    if !there {
        return Ok(());
    }
    shell
        .ask("DELETE", &format!("/plugins/{name}"), b"")
        .map_err(|why| {
            XtaskError::Build(format!(
                "{name} is still in Discord, remove it under Plugins: {why}"
            ))
        })?;
    println!("took {name} out of Discord");
    Ok(())
}
