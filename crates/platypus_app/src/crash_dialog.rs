// Copyright 2026 The Platypus Authors
// SPDX-License-Identifier: Apache-2.0

//! The crash dialog's process: `<exe> --crash-report <file> [--plain]`, started by a game that
//! crashed (`crash.rs`), so the dialog never runs in the broken process. It shows Platypus's own
//! dialog (`crash_dialog.tsx`, run as a small game by this same program with `--crash-dialog
//! <folder>`) and falls back to the system's plain dialog when that one can't run (no GPU, a
//! broken install, its own crash) or when `--plain` asks for it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The flag of the supervisor process (followed by the report's path).
pub const REPORT_FLAG: &str = "--crash-report";
/// Asks for the plain dialog only.
pub const PLAIN_FLAG: &str = "--plain";
/// The game's `crashReports.url` (followed by it): the dialog offers to send the report.
pub const UPLOAD_FLAG: &str = "--upload";
/// The flag of the Platypus dialog's own process (followed by its game folder).
pub const DIALOG_FLAG: &str = "--crash-dialog";
/// Set in the Platypus dialog's process: a crash there must not open another dialog.
pub const CHILD_ENV: &str = "PLATYPUS_CRASH_DIALOG";
/// The Platypus dialog's exit code for "open the report's folder" (0 just closes).
const EXIT_OPEN_FOLDER: i32 = 10;

const DIALOG_SOURCE: &str = include_str!("crash_dialog.tsx");
/// `sendReport` for the dialog: a `fetch` where the host has one (the `webrtc` feature brings
/// web-ui's networking), else a stub (and no button).
#[cfg(feature = "webrtc")]
const SEND_SOURCE: Option<&str> = Some(include_str!("crash_send.tsx"));
#[cfg(not(feature = "webrtc"))]
const SEND_SOURCE: Option<&str> = None;
const NO_SEND_SOURCE: &str =
    "async function sendReport(done: (ok: boolean) => void): Promise<void> {\n  done(false);\n}\n";

/// What a report says, for the dialog.
struct Report {
    game: String,
    reason: String,
    text: String,
}

impl Report {
    fn read(path: &Path) -> Report {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| format!("The crash report could not be read ({e}).\n"));
        Report::parse(text)
    }

    fn parse(text: String) -> Report {
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_string())
        };
        Report {
            game: field("Game:").unwrap_or_else(|| "The game".into()),
            reason: field("Reason:").unwrap_or_else(|| "An unknown error".into()),
            text,
        }
    }
}

/// When this process was started as a crash dialog, shows it and returns the exit code.
pub fn main_if_asked() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let at = args.iter().position(|a| a == REPORT_FLAG)?;
    let path = PathBuf::from(args.get(at + 1)?);
    let plain = args.iter().any(|a| a == PLAIN_FLAG);
    let upload = args
        .iter()
        .position(|a| a == UPLOAD_FLAG)
        .and_then(|i| args.get(i + 1))
        .and_then(|u| u.to_str())
        .map(str::to_owned);
    let report = Report::read(&path);
    if plain || !platypus_dialog(&report, &path, upload.as_deref()) {
        plain_dialog(&report, &path);
    }
    Some(0)
}

/// Runs Platypus's dialog as a game of its own; false when it could not show (then the plain one
/// does). The folder is written to the temp folder and removed afterwards.
fn platypus_dialog(report: &Report, path: &Path, upload: Option<&str>) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let dir = std::env::temp_dir().join(format!("platypus-crash-dialog-{}", std::process::id()));
    if write_dialog_game(&dir, report, path, upload).is_err() {
        return false;
    }
    let status = Command::new(exe)
        .arg(DIALOG_FLAG)
        .arg(&dir)
        .env(CHILD_ENV, "1")
        // Its log stays with it, not in a settings folder of its own.
        .env("PLATYPUS_LOG_FILE", dir.join("dialog.log"))
        .status();
    let shown = match status.ok().and_then(|s| s.code()) {
        Some(0) => true,
        Some(EXIT_OPEN_FOLDER) => {
            reveal(path);
            true
        }
        _ => false,
    };
    let _ = std::fs::remove_dir_all(&dir);
    shown
}

/// The dialog's source: the report's text as constants, the dialog's TSX, and its `sendReport`
/// (`UPLOAD_URL` is "" when there is nowhere to send, or no way to: then no button shows).
fn dialog_source(report: &Report, path: &Path, upload: Option<&str>) -> String {
    let s = |v: &str| serde_json::to_string(v).unwrap_or_else(|_| "\"\"".into());
    let (url, send) = match (upload, SEND_SOURCE) {
        (Some(url), Some(send)) => (url, send),
        _ => ("", NO_SEND_SOURCE),
    };
    format!(
        "const GAME = {};\nconst REASON = {};\nconst DETAILS = {};\nconst REPORT_PATH = {};\nconst UPLOAD_URL = {};\n{send}{DIALOG_SOURCE}",
        s(&report.game),
        s(&report.reason),
        s(&report.text),
        s(&path.display().to_string()),
        s(url),
    )
}

/// The dialog's game folder: `project.json` and `build/game.pbundle` (see [`dialog_source`]).
fn write_dialog_game(
    dir: &Path,
    report: &Report,
    path: &Path,
    upload: Option<&str>,
) -> std::io::Result<()> {
    let source = dialog_source(report, path, upload);
    let title = format!("{} crashed", report.game);
    let project = serde_json::json!({
        "name": "crash-report",
        "title": title,
        "company": "Platypus",
        "identifier": "dev.platypus.crash-report",
        "display": { "mode": "Windowed", "width": 640, "height": 420, "resizable": false },
        "fps": false,
    });
    let bundle = serde_json::json!({
        "format": 1,
        "title": title,
        "company": "Platypus",
        "identifier": "dev.platypus.crash-report",
        "entry": "crash_dialog.tsx",
        "source": source,
        "files": [],
        "css": null,
        "assets": [],
        "patterns": [],
        // Only UI: the light renderer.
        "renderer": "ui",
    });
    std::fs::create_dir_all(dir.join("build"))?;
    std::fs::write(dir.join("project.json"), project.to_string())?;
    std::fs::write(dir.join("build").join("game.pbundle"), bundle.to_string())
}

/// Shows the report's file in the system's file browser.
fn reveal(path: &Path) {
    #[cfg(windows)]
    let _ = Command::new("explorer")
        .arg(format!("/select,{}", path.display()))
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(Path::new(".")))
        .spawn();
}

/// The system's own message box: what still works when Platypus's dialog does not.
#[cfg(windows)]
fn plain_dialog(report: &Report, path: &Path) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONERROR, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = wide(&format!(
        "{} stopped unexpectedly. It ran into an error it could not recover from and had to close.\n\n{}\n\nA crash report was saved to:\n{}\n\nOpen the folder that has it?",
        report.game,
        report.reason,
        path.display()
    ));
    let caption = wide(&format!("{} crashed", report.game));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the call.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    if answer == IDYES {
        reveal(path);
    }
}

#[cfg(not(windows))]
fn plain_dialog(report: &Report, path: &Path) {
    eprintln!(
        "{} stopped unexpectedly: {}\nA crash report was saved to {}",
        report.game,
        report.reason,
        path.display()
    );
}

#[cfg(test)]
mod tests {
    use super::Report;

    // M9-API-918
    #[test]
    fn a_report_gives_the_dialog_its_game_and_reason() {
        let r = Report::parse(
            "Platypus crash report\nGame: Zombie Horders\nReason: Heap corruption at 0x1\n\ndetails\n"
                .into(),
        );
        assert_eq!(r.game, "Zombie Horders");
        assert_eq!(r.reason, "Heap corruption at 0x1");
        assert!(r.text.ends_with("details\n"));
        let empty = Report::parse(String::new());
        assert_eq!(empty.game, "The game");
        assert_eq!(empty.reason, "An unknown error");
    }

    use std::path::Path;

    fn report() -> Report {
        Report::parse("Platypus crash report\nGame: Fox Run\nReason: Boom\n\nstack\n".into())
    }

    /// Compiles `source` and runs frames until it quits (its exit code) or a few seconds pass.
    fn run_until_quit(source: String) -> Option<i32> {
        use platypus_engine_api::app::{Request, take_requests};
        let mut scene = platypus_scene::Scene::new();
        let mut ui = web_ui_dom::UiTree::new(640.0, 420.0);
        let bundle = crate::native::Bundle {
            source,
            ..Default::default()
        };
        let mut n =
            crate::native::Native::load(bundle, &mut scene, &mut ui).expect("the dialog compiles");
        crate::web_host::start("crash-report-test");
        let started = std::time::Instant::now();
        let mut ms = 0.0;
        while started.elapsed().as_secs() < 10 {
            crate::web_host::pump();
            n.frame(&mut scene, &mut ui, 0.016, ms);
            ms += 16.0;
            for r in take_requests() {
                if let Request::Quit(code) = r {
                    return Some(code);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }

    // M11-CRS-02
    #[test]
    fn without_a_url_the_dialog_has_no_send_and_still_compiles() {
        let source = super::dialog_source(&report(), Path::new("crash-1.txt"), None);
        assert!(source.contains("const UPLOAD_URL = \"\";"));
        let code = run_until_quit(format!(
            "{source}\nsendReport((ok: boolean) => Application.quit(ok ? 21 : 22));\n"
        ));
        assert_eq!(code, Some(22), "the stub says it could not send");
    }

    // M11-CRS-03
    #[cfg(feature = "webrtc")]
    #[test]
    fn send_report_posts_the_report_as_json_to_the_url() {
        use std::io::{Read, Write};
        if !platypus_net::socket_tests("send_report_posts_the_report_as_json_to_the_url") {
            return;
        }
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/crash", server.local_addr().unwrap());
        let got = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            // Headers, then as much body as Content-Length says.
            loop {
                let n = s.read(&mut chunk).unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).into_owned();
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + length || n == 0 {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            String::from_utf8_lossy(&buf).into_owned()
        });
        let source = super::dialog_source(&report(), Path::new("crash-1.txt"), Some(&url));
        let code = run_until_quit(format!(
            "{source}\nsendReport((ok: boolean) => Application.quit(ok ? 21 : 22));\n"
        ));
        let request = got.join().unwrap();
        assert_eq!(code, Some(21), "sent: {request}");
        assert!(request.starts_with("POST /crash "), "{request}");
        assert!(request.contains("\"game\":\"Fox Run\""), "{request}");
        assert!(request.contains("\"reason\":\"Boom\""), "{request}");
        assert!(request.contains("stack"), "the whole report: {request}");
    }
}
