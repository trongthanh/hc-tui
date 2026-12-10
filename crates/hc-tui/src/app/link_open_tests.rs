//! `[ui.local_links]`: link parsing, the panel script's choices, and the
//! modifier-click gesture over a pane's OSC 8 cells.
use super::*;
use crate::app::input::MouseInput;
use crate::operations::Change;
use hc_proto::watch::{WatchParams, Watcher};
use ratatui::{Terminal, backend::TestBackend};
use std::sync::Arc;

pub(in crate::app) fn link(path: &str, line: Option<u32>) -> Option<LocalLink> {
    Some(LocalLink {
        path: path.into(),
        line,
    })
}

#[test]
fn file_uris_and_bare_paths_resolve_to_local_paths() {
    assert_eq!(
        local_link_path("file:///home/user/a.md"),
        link("/home/user/a.md", None)
    );
    assert_eq!(
        local_link_path("file://host-a/home/user/My%20Notes.md"),
        link("/home/user/My Notes.md", None)
    );
    assert_eq!(
        local_link_path("FILE://localhost/srv/x.rs#L42"),
        link("/srv/x.rs", Some(42))
    );
    assert_eq!(
        local_link_path("file:/tmp/y?q=1#7"),
        link("/tmp/y", Some(7))
    );
    assert_eq!(local_link_path("/home/user/z"), link("/home/user/z", None));
    assert_eq!(local_link_path("~/notes"), link("~/notes", None));
    assert_eq!(local_link_path("src/main.rs"), link("src/main.rs", None));
}

#[test]
fn other_schemes_and_broken_uris_are_not_local_links() {
    for uri in [
        "https://example.com/a.png",
        "mailto:alice@example.com",
        "ssh://host-a/home/user",
        "file://host-a",
        "file:///bad%zz",
        "",
    ] {
        assert_eq!(local_link_path(uri), None, "{uri}");
    }
}

#[test]
fn only_the_exact_configured_modifier_matches() {
    assert!(modifier_matches(LinkModifier::Ctrl, Mods::CTRL));
    assert!(!modifier_matches(LinkModifier::Ctrl, Mods::NONE));
    assert!(!modifier_matches(
        LinkModifier::Ctrl,
        Mods::CTRL.union(Mods::SHIFT)
    ));
    assert!(modifier_matches(
        LinkModifier::CtrlAlt,
        Mods::CTRL.union(Mods::ALT)
    ));
    assert!(modifier_matches(LinkModifier::None, Mods::NONE));
}

/// Run the panel script under `/bin/sh` with stub commands and report
/// what it printed — the program the panel would have become.
fn run_panel(config: &LocalLinksConfig, path: &str, cwd: &std::path::Path) -> String {
    let argv = panel_argv(config, path);
    let out = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .current_dir(cwd)
        .env("HOME", cwd)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn stub_config() -> LocalLinksConfig {
    LocalLinksConfig {
        enabled: true,
        directory: "echo DIR \"$PWD\"".into(),
        text: "echo TEXT".into(),
        image: "echo IMAGE".into(),
        ..LocalLinksConfig::default()
    }
}

#[test]
fn the_panel_script_picks_a_shell_viewer_or_editor_by_path() {
    let dir = std::env::temp_dir().join(format!("hc-tui-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = dir.canonicalize().unwrap();
    std::fs::create_dir(root.join("sub dir")).unwrap();
    std::fs::write(root.join("pic.PNG"), b"").unwrap();
    std::fs::write(root.join("it's.md"), b"").unwrap();
    let config = stub_config();
    let root_s = root.to_str().unwrap();
    assert_eq!(
        run_panel(&config, &format!("{root_s}/sub dir"), &root),
        format!("DIR {root_s}/sub dir")
    );
    assert_eq!(
        run_panel(&config, "~/sub dir", &root),
        format!("DIR {root_s}/sub dir")
    );
    assert_eq!(run_panel(&config, "pic.PNG", &root), "IMAGE pic.PNG");
    assert_eq!(run_panel(&config, "it's.md", &root), "TEXT it's.md");
    assert!(run_panel(&config, "missing.txt", &root).contains("no such file or directory"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_default_panel_script_is_valid_sh() {
    let script = panel_script(&LocalLinksConfig::default());
    let status = std::process::Command::new("/bin/sh")
        .args(["-n", "-c", &script])
        .status()
        .unwrap();
    assert!(status.success(), "{script}");
}

#[test]
fn image_extensions_cannot_inject_shell_text() {
    let config = LocalLinksConfig {
        image_extensions: vec!["png) rm -rf x ;; *".into(), ".JPG".into()],
        ..stub_config()
    };
    let script = panel_script(&config);
    assert!(script.contains("*.pngrmrfx|*.jpg)"), "{script}");
}

#[test]
fn a_vi_family_editor_gets_the_fragment_line() {
    let nvim = panel_script(&LocalLinksConfig::default());
    assert!(nvim.contains(
        r#"exec nvim ${hc_sock:+--listen "$hc_sock"} ${HC_LINK_LINE:+"+$HC_LINK_LINE"} "$p""#
    ));
    let vim = panel_script(&LocalLinksConfig {
        text: "vim".into(),
        ..LocalLinksConfig::default()
    });
    assert!(vim.contains(r#"exec vim ${HC_LINK_LINE:+"+$HC_LINK_LINE"} "$p""#));
    let other = panel_script(&LocalLinksConfig {
        text: "hx".into(),
        ..LocalLinksConfig::default()
    });
    assert!(other.contains(r#"exec hx "$p""#));
}

pub(in crate::app) fn gesture_app(enabled: bool) -> App {
    let watcher = Watcher::with_openers(
        Arc::new(|| Box::pin(std::future::pending())),
        Arc::new(|_| Box::pin(std::future::pending())),
        WatchParams::default(),
    );
    let open: super::super::OpenAttach = Arc::new(|_| Box::pin(std::future::pending()));
    let mut config = crate::config::Config::default();
    config.ui.local_links.enabled = enabled;
    let mut shell =
        super::super::ClientShellConfig::from_config(&config, None, None, Default::default());
    shell.sidebar_start_collapsed = true;
    let mut app = App::new(
        watcher,
        open,
        config.live_keybinds(),
        shell,
        Default::default(),
    );
    app.view = crate::sidebar::fixture::view(vec![crate::sidebar::fixture::term("t1")], vec![]);
    app.reconcile_published_view();
    app.focused = Some("t1".into());
    app.refresh_projection();
    app.sync_target();
    let mut vt = hc_vt::Vt::new(60, 10, 4096);
    vt.feed(
        b"\x1b]8;;file:///home/user/a.rs#L3\x1b\\a.rs\x1b]8;;\x1b\\ \
          \x1b]8;;https://example.com\x1b\\web\x1b]8;;\x1b\\",
    );
    app.pane.install_vt(vt);
    app.area = (80, 24);
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    term.draw(|f| super::super::draw::draw(&mut app, f, std::time::Instant::now()))
        .unwrap();
    app
}

fn press(app: &App, button: MouseButton, col: u16, mods: Mods) -> MouseInput {
    let r = app
        .hit_map
        .panes
        .iter()
        .find(|p| p.pane_id == "t1")
        .unwrap()
        .inner_rect;
    MouseInput {
        kind: MouseEventKind::Down(button),
        col: r.x + col,
        row: r.y,
        mods,
        sgr_position: None,
    }
}

#[tokio::test]
async fn ctrl_click_on_a_local_link_names_its_pane_and_path() {
    let app = gesture_app(true);
    let found = app.local_link_at(&press(&app, MouseButton::Left, 1, Mods::CTRL));
    assert_eq!(
        found,
        Some(("t1".into(), link("/home/user/a.rs", Some(3)).unwrap()))
    );
    let right = app.local_link_at(&press(&app, MouseButton::Right, 0, Mods::CTRL));
    assert!(right.is_some(), "macOS ctrl-click arrives as a right press");
}

#[tokio::test]
async fn plain_clicks_web_links_and_a_disabled_gesture_are_left_alone() {
    let app = gesture_app(true);
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 1, Mods::NONE)),
        None
    );
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 6, Mods::CTRL)),
        None,
        "https link"
    );
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 4, Mods::CTRL)),
        None,
        "unlinked cell"
    );
    let off = gesture_app(false);
    assert_eq!(
        off.local_link_at(&press(&off, MouseButton::Left, 1, Mods::CTRL)),
        None
    );
}

#[tokio::test]
async fn the_panel_is_a_one_shot_split_right_of_the_clicked_pane() {
    let app = gesture_app(true);
    let creation = app
        .link_panel_creation(&link("/home/user/a.rs", Some(3)).unwrap())
        .unwrap();
    assert_eq!(creation.params.argv[0], "/bin/sh");
    assert_eq!(creation.params.argv.last().unwrap(), "/home/user/a.rs");
    assert_eq!(creation.params.line, None);
    assert!(!creation.params.keep);
    assert!(creation.params.rm);
    assert_eq!(
        creation.params.env.get("HC_LINK_LINE").map(String::as_str),
        Some("3")
    );
    assert!(matches!(
        creation.edit.change,
        Change::Split { ref target, vertical: false, zoomed: false, .. } if target == "t1"
    ));
}

#[tokio::test]
async fn an_ended_link_panel_is_forgotten_from_the_layout() {
    let mut app = gesture_app(true);
    let creation = app
        .link_panel_creation(&link("/home/user/a.rs", None).unwrap())
        .unwrap();
    assert_eq!(
        creation
            .params
            .labels
            .get(LINK_PANEL_LABEL)
            .map(String::as_str),
        Some("1")
    );
    let t1 = crate::sidebar::fixture::term("t1");
    let mut panel = crate::sidebar::fixture::term("t9");
    panel.created_ms = 9;
    panel.labels.insert(LINK_PANEL_LABEL.into(), "1".into());
    app.view.inventory_mut().replace(2, vec![t1.clone(), panel]);
    app.reconcile_published_view();
    assert_eq!(
        app.link_panels.get("t9"),
        Some(&9),
        "a live panel is tracked"
    );
    assert!(app.notice.is_none());
    app.view.inventory_mut().replace(3, vec![t1]);
    app.reconcile_published_view();
    assert!(app.link_panels.is_empty(), "the removed panel is forgotten");
    // No operations store in this harness: the submitted Forget surfaces
    // as the unavailable notice instead of a write.
    assert!(app.notice.is_some(), "Forget was submitted");
}

/// hc core's screen-only repaint after a focus switch: the same text,
/// no OSC 8 (herdr-core `Terminal::paint(0)` prefix).
fn repaint_without_links(app: &mut App) {
    let vt = app.pane.vt().expect("the pane has a VT");
    vt.feed(b"\x18\x1b[!p\x1b[H\x1b[2Ja.rs web");
}

#[tokio::test]
async fn a_link_survives_the_repaint_of_a_focus_switch() {
    // Without a remember, the repaint kills the link: the reported bug.
    let mut forgetful = gesture_app(true);
    repaint_without_links(&mut forgetful);
    assert_eq!(
        forgetful.local_link_at(&press(&forgetful, MouseButton::Left, 1, Mods::CTRL)),
        None
    );
    // The switch remembers first, so the click still finds the link.
    let mut app = gesture_app(true);
    app.remember_links();
    repaint_without_links(&mut app);
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 1, Mods::CTRL)),
        Some(("t1".into(), link("/home/user/a.rs", Some(3)).unwrap()))
    );
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 6, Mods::CTRL)),
        None,
        "the remembered https link is still not a local link"
    );
}

#[tokio::test]
async fn a_changed_row_does_not_reuse_a_remembered_link() {
    let mut app = gesture_app(true);
    app.remember_links();
    let vt = app.pane.vt().unwrap();
    vt.feed(b"\x18\x1b[!p\x1b[H\x1b[2Jother text");
    assert_eq!(
        app.local_link_at(&press(&app, MouseButton::Left, 1, Mods::CTRL)),
        None
    );
}
