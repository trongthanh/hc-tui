//! `reuse_editor`: which configs reuse nvim, the panel's listen socket,
//! the exec script's choices, and picking the tab's open panel.
use super::*;
use crate::app::link_open::panel_script;
use crate::app::link_open::tests::{gesture_app, link};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn nvim_config() -> LocalLinksConfig {
    LocalLinksConfig {
        enabled: true,
        ..LocalLinksConfig::default()
    }
}

#[test]
fn only_an_nvim_text_command_with_the_option_on_is_reused() {
    assert!(reuses_nvim(&nvim_config()));
    for (text, reuse, want) in [
        ("/opt/homebrew/bin/nvim -u NONE", true, true),
        ("vim", true, false),
        ("hx", true, false),
        ("nvim", false, false),
    ] {
        let config = LocalLinksConfig {
            text: text.into(),
            reuse_editor: reuse,
            ..nvim_config()
        };
        assert_eq!(reuses_nvim(&config), want, "{text} reuse={reuse}");
        assert_eq!(panel_script(&config).contains("--listen"), want, "{text}");
    }
}

fn uid() -> String {
    let out = Command::new("id").arg("-u").output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A scratch dir holding a stub `nvim` that appends its arguments, one
/// per line, to `calls`.
fn stub_nvim(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("hc-tui-reuse-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let calls = dir.join("calls");
    let stub = dir.join("nvim");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\nfor a; do printf '%s\\n' \"$a\"; done >> '{}'\n",
            calls.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, calls)
}

fn socket_path(tid: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/hc-tui-nvim-{}/{tid}.sock", uid()))
}

#[test]
fn the_panel_nvim_listens_on_its_terminal_socket() {
    let (dir, calls) = stub_nvim("listen");
    std::fs::write(dir.join("a.md"), b"").unwrap();
    let tid = format!("hc-tui-test-listen-{}", std::process::id());
    let argv = crate::app::link_open::panel_argv(&nvim_config(), "a.md");
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let status = Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(&dir)
        .env("PATH", path)
        .env("HC_TERMINAL_ID", &tid)
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let sock = socket_path(&tid);
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap(),
        format!("--listen\n{}\na.md\n", sock.display())
    );
    let bin = PathBuf::from(format!("{}.bin", sock.display()));
    assert_eq!(
        std::fs::read_to_string(&bin).unwrap().trim(),
        dir.join("nvim").to_str().unwrap()
    );
    std::fs::remove_file(bin).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

fn run_reuse(
    config: &LocalLinksConfig,
    path: &str,
    cwd: &Path,
    tid: &str,
    line: Option<u32>,
) -> i32 {
    let line = reuse_line(config, path, cwd.to_str().unwrap(), tid, line);
    Command::new("/bin/sh")
        .args(["-c", &line])
        .env("HOME", cwd)
        .stdin(Stdio::null())
        .status()
        .unwrap()
        .code()
        .unwrap()
}

#[test]
fn the_exec_script_opens_only_regular_files_through_a_live_socket() {
    let (dir, calls) = stub_nvim("exec");
    std::fs::create_dir(dir.join("sub")).unwrap();
    std::fs::write(dir.join("it's.md"), b"").unwrap();
    std::fs::write(dir.join("pic.PNG"), b"").unwrap();
    let config = nvim_config();
    let tid = format!("hc-tui-test-exec-{}", std::process::id());
    assert_eq!(
        run_reuse(&config, "it's.md", &dir, &tid, None),
        12,
        "no socket yet"
    );
    let sock = socket_path(&tid);
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&sock);
    let listener = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let bin = PathBuf::from(format!("{}.bin", sock.display()));
    std::fs::write(&bin, format!("{}\n", dir.join("nvim").display())).unwrap();

    assert_eq!(run_reuse(&config, "sub", &dir, &tid, None), 10, "folder");
    assert_eq!(run_reuse(&config, "missing.md", &dir, &tid, None), 10);
    assert_eq!(run_reuse(&config, "pic.PNG", &dir, &tid, None), 11, "image");
    assert!(!calls.exists(), "nothing reached nvim");
    assert_eq!(run_reuse(&config, "it's.md", &dir, &tid, Some(7)), 0);
    let file = dir
        .join("it's.md")
        .display()
        .to_string()
        .replace('\'', "''");
    assert_eq!(
        std::fs::read_to_string(&calls).unwrap(),
        format!(
            "--server\n{}\n--remote-expr\nexecute('edit ' .. fnameescape('{file}')) .. execute('7')\n",
            sock.display()
        )
    );
    drop(listener);
    std::fs::remove_file(&sock).unwrap();
    std::fs::remove_file(&bin).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_click_reuses_the_tabs_open_panel_and_otherwise_splits() {
    let mut app = gesture_app(true);
    let target = link("/home/user/b.rs", Some(4)).unwrap();
    let creation = app.link_panel_creation(&target).unwrap();
    assert!(
        app.link_reuse_action("t1", &target, creation).is_err(),
        "no panel open: split"
    );
    let t1 = crate::sidebar::fixture::term("t1");
    let mut panel = crate::sidebar::fixture::term("t9");
    panel.created_ms = 9;
    panel.labels = t1.labels.clone();
    panel
        .labels
        .insert(crate::app::link_open::LINK_PANEL_LABEL.into(), "1".into());
    app.view.inventory_mut().replace(2, vec![t1, panel]);
    app.reconcile_published_view();
    assert_eq!(app.reusable_link_panel("t1").as_deref(), Some("t9"));
    assert_eq!(
        app.reusable_link_panel("t9"),
        None,
        "never the clicked pane"
    );
    let creation = app.link_panel_creation(&target).unwrap();
    let Ok(Action::ReuseLinkPanel {
        panel,
        line,
        fallback,
        ..
    }) = app.link_reuse_action("t1", &target, creation)
    else {
        panic!("expected a reuse attempt");
    };
    assert_eq!(panel, "t9");
    assert!(line.starts_with("/bin/sh -c "));
    assert!(line.contains("'/home/user/b.rs'") && line.contains("'t9' '4'"));
    assert_eq!(fallback.params.argv.last().unwrap(), "/home/user/b.rs");
    app.shell.local_links.reuse_editor = false;
    let creation = app.link_panel_creation(&target).unwrap();
    assert!(app.link_reuse_action("t1", &target, creation).is_err());
}

/// The real thing, when `nvim` is installed: a listening headless nvim
/// gets the file as its current buffer, at the fragment's line.
#[test]
fn a_real_listening_nvim_opens_the_file_at_the_line() {
    let Ok(found) = Command::new("sh").args(["-c", "command -v nvim"]).output() else {
        return;
    };
    let nvim = String::from_utf8_lossy(&found.stdout).trim().to_owned();
    if nvim.is_empty() {
        return;
    }
    let (dir, _) = stub_nvim("real");
    std::fs::write(dir.join("notes.md"), "one\ntwo\nthree\n").unwrap();
    let tid = format!("hc-tui-test-real-{}", std::process::id());
    let sock = socket_path(&tid);
    std::fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&sock);
    let bin = PathBuf::from(format!("{}.bin", sock.display()));
    std::fs::write(&bin, format!("{nvim}\n")).unwrap();
    let mut server = Command::new(&nvim)
        .args(["--headless", "--clean", "--listen"])
        .arg(&sock)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // The socket appears once nvim is up; bounded, no fixed sleep.
    for _ in 0..200 {
        if sock.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let code = run_reuse(&nvim_config(), "notes.md", &dir, &tid, Some(3));
    let ask = |expr: &str| {
        let out = Command::new(&nvim)
            .args(["--server", sock.to_str().unwrap(), "--remote-expr", expr])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let name = ask("expand('%:p')");
    let line = ask("line('.')");
    let _ = ask("execute('qa!')");
    let _ = server.wait();
    let _ = std::fs::remove_file(&sock);
    std::fs::remove_file(&bin).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, 0);
    assert_eq!(name, dir.join("notes.md").display().to_string());
    assert_eq!(line, "3");
}
