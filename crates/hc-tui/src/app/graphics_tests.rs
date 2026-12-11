use super::*;
use hc_proto::watch::{WatchParams, Watcher};
use hc_vt::Vt;
use ratatui::{Terminal, backend::TestBackend};
use std::{sync::Arc, time::Instant};

fn image_vt() -> Vt {
    let mut vt = Vt::new(80, 24, 4096);
    vt.set_cell_px(8, 16);
    vt.set_graphics_budget(1024 * 1024).unwrap();
    vt.feed(b"\x1b[3;4H\x1b_Ga=T,t=d,f=24,i=7,s=1,v=1,c=1,r=1,q=2;/wAA\x1b\\");
    vt
}

fn render(app: &mut App, term: &mut Terminal<TestBackend>) -> Frame {
    term.draw(|f| super::super::draw::draw(app, f, Instant::now()))
        .unwrap();
    app.graphics.take_frame()
}

#[tokio::test]
async fn pane_image_round_trips_and_is_removed_when_covered() {
    let mut config = crate::config::Config::default();
    config.terminal.kitty_graphics = Some(true);
    let mut shell =
        crate::chrome::ClientShellConfig::from_config(&config, None, None, Default::default());
    shell.sidebar_start_collapsed = true;
    let mut app = App::new(
        Watcher::with_openers(
            Arc::new(|| Box::pin(std::future::pending())),
            Arc::new(|_| Box::pin(std::future::pending())),
            WatchParams::default(),
        ),
        Arc::new(|_| Box::pin(std::future::pending())),
        config.live_keybinds(),
        shell,
        Default::default(),
    );
    app.view = crate::sidebar::fixture::view(vec![crate::sidebar::fixture::term("t1")], vec![]);
    app.reconcile_published_view();
    app.focused = Some("t1".into());
    app.refresh_projection();
    // Install a retained background surface without simulating an opening
    // attach; an opening pane with a retained VT shows a reconnect overlay.
    let mut pane = app.new_pane();
    pane.install_vt(image_vt());
    app.observers.insert("t1".into(), pane);
    app.area = (80, 24);
    let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut host = Vt::new(80, 24, 0);
    host.set_graphics_budget(1024 * 1024).unwrap();
    host.set_cell_px(8, 16);

    let first = render(&mut app, &mut term);
    let inner = app.hit_map.panes[0].inner_rect;
    assert_eq!(
        first.live_ids.len(),
        1,
        "scene did not collect the pane image"
    );
    host.feed(&first.bytes);
    let found = host.graphics_placements(2);
    assert_eq!(
        found.len(),
        1,
        "host did not display {:?}",
        String::from_utf8_lossy(&first.bytes)
    );
    assert_ne!(found[0].image_id, 7);
    assert_eq!(
        found[0].cell,
        (i32::from(inner.x) + 3, i32::from(inner.y) + 2)
    );
    assert_eq!(found[0].pixels, [255, 0, 0]);
    assert!(render(&mut app, &mut term).bytes.is_empty());

    app.help = true;
    host.feed(&render(&mut app, &mut term).bytes);
    assert!(host.graphics_placements(2).is_empty());
    app.help = false;
    host.feed(&render(&mut app, &mut term).bytes);
    assert_eq!(host.graphics_placements(2).len(), 1);

    app.observers
        .get_mut("t1")
        .unwrap()
        .vt()
        .unwrap()
        .feed(b"\x1b_Ga=d,d=I,i=7,q=2;\x1b\\");
    host.feed(&render(&mut app, &mut term).bytes);
    assert!(host.graphics_placements(2).is_empty());
}

#[test]
fn moves_placement_without_uploading_again_and_clips_to_pane() {
    let vt = image_vt();
    let mut scene = Scene::default();
    let area = Rect::new(0, 0, 80, 24);
    let placement = |area| {
        let image = vt.graphics_placements(1).pop().unwrap();
        let placement = Placement::clipped(&image, area, vt.cell_px()).unwrap();
        BTreeMap::from([(
            (vt.id(), image.image_id),
            Visible {
                image,
                placements: vec![placement],
            },
        )])
    };
    scene.update(area, placement(area));
    let first = scene.take_frame();
    scene.update(area, placement(Rect::new(7, 5, 20, 12)));
    let next = scene.take_frame();
    assert_eq!(first.live_ids, next.live_ids);
    let text = std::str::from_utf8(&next.bytes).unwrap();
    assert!(text.contains("a=d,d=i,"));
    assert!(text.contains("\x1b[8;11H\x1b_Ga=p,"));
    assert!(!text.contains("a=t,"));

    let mut image = vt.graphics_placements(1).pop().unwrap();
    image.cell = (-1, -2);
    image.grid_size = (10, 8);
    image.image_px = (80, 128);
    image.render_px = (80, 128);
    image.source = (0, 0, 80, 128);
    let clipped = Placement::clipped(&image, Rect::new(7, 5, 3, 4), (8, 16)).unwrap();
    assert_eq!(clipped.cells, Rect::new(7, 5, 3, 4));
    let mut bytes = Vec::new();
    clipped.encode(&mut bytes, 1, 1);
    assert!(
        std::str::from_utf8(&bytes)
            .unwrap()
            .contains("x=8,y=32,w=24,h=64")
    );
}

#[test]
fn stable_config_key_overrides_legacy_opt_in() {
    let config: crate::config::Config =
        toml::from_str("[experimental]\nkitty_graphics = true").unwrap();
    assert!(config.kitty_graphics_enabled());
    let config: crate::config::Config =
        toml::from_str("[experimental]\nkitty_graphics = true\n[terminal]\nkitty_graphics = false")
            .unwrap();
    assert!(!config.kitty_graphics_enabled());
    assert!(!crate::config::Config::default().kitty_graphics_enabled());
}
