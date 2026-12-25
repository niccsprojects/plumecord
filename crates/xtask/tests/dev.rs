use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::thread;

use xtask::dev::{Shell, entries, failure, fresh, is_installed, off};

fn answer(mut stream: &TcpStream, listed: &str) -> String {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let (mut length, mut token) = (0, String::new());
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
        let Some((name, value)) = header.trim_end().split_once(": ") else {
            break;
        };
        match name {
            "Content-Length" => length = value.parse().unwrap(),
            "X-Sunbird-Token" => value.clone_into(&mut token),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let asked = line.trim_end().trim_end_matches(" HTTP/1.1").to_owned();
    let (status, text) = if token != "secret" {
        ("403 Forbidden", "missing debug shell token")
    } else if asked == "GET /plugins" {
        ("200 OK", listed)
    } else {
        ("200 OK", "{}")
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    )
    .unwrap();
    format!("{asked} {}", String::from_utf8_lossy(&body))
        .trim_end()
        .to_owned()
}

fn with_shell<T>(
    token: &str,
    requests: usize,
    listed: &'static str,
    work: impl FnOnce(&Shell) -> T,
) -> (T, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("debug-shell-token");
    std::fs::write(&file, token).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        (0..requests)
            .map(|_| answer(&listener.accept().unwrap().0, listed))
            .collect::<Vec<_>>()
    });
    let result = work(&Shell::new(address, file));
    (result, server.join().unwrap())
}

#[test]
fn a_module_is_put_in_turned_on_and_its_toggles_set() {
    let listed = r#"[{ "name": "demo", "enabled": true, "error": null }]"#;
    let (loaded, asked) = with_shell("secret\n", 4, listed, |shell| {
        shell.load("demo", b"wasm", &["Demo".to_owned()])
    });
    assert_eq!(loaded, Ok(()));
    assert_eq!(
        asked,
        [
            "PUT /plugins/demo wasm",
            "POST /plugins/demo/enable",
            r#"POST /plugins/demo/setting {"key":"Demo","value":true}"#,
            "GET /plugins",
        ]
    );
}

#[test]
fn a_module_that_fails_to_start_says_why() {
    let listed = r#"[{ "name": "demo", "enabled": false, "error": "init: no" }]"#;
    let (loaded, _) = with_shell("secret", 3, listed, |shell| {
        shell.load("demo", b"wasm", &[])
    });
    assert_eq!(loaded, Err("init: no".to_owned()));
    assert_eq!(failure("[]", "demo"), None);
    assert!(!is_installed(listed, "demo"));
    assert!(is_installed(
        r#"[{ "name": "demo", "installed": true }]"#,
        "demo"
    ));
}

#[test]
fn a_shell_with_another_token_is_not_ours() {
    let (answer, _) = with_shell("old", 1, "[]", |shell| shell.ask("GET", "/plugins", b""));
    assert_eq!(answer, Err("missing debug shell token".to_owned()));
}

#[test]
fn the_log_reads_oldest_first_and_only_for_the_module() {
    let log = "10:00:03 [ERROR] [demo] trapped\n  at count\n10:00:02 [INFO] [other] hi\n10:00:01 [INFO] [demo] one";
    let all = entries(log);
    assert_eq!(
        all,
        [
            "10:00:01 [INFO] [demo] one",
            "10:00:02 [INFO] [other] hi",
            "10:00:03 [ERROR] [demo] trapped\n  at count",
        ]
    );
    let last = all[0].clone();
    assert_eq!(
        fresh(all.clone(), Some(&last), "demo"),
        ["10:00:03 [ERROR] [demo] trapped\n  at count"]
    );
    assert_eq!(fresh(all, None, "demo").len(), 2);
}

#[test]
fn a_toggle_that_could_not_start_is_told() {
    assert_eq!(
        off(r#"{ "plumecord:status": { "Demo": "no menu" }, "other": 1 }"#),
        ["Demo is off, no menu"]
    );
    assert_eq!(off("broken"), Vec::<String>::new());
}
