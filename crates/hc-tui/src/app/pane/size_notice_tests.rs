use super::*;

async fn report_size(
    pane: &mut Pane,
    rx: &mut mpsc::Receiver<PaneEv>,
    core: &mut FakeCore,
    cols: u8,
) {
    core.send_stream(CH, Kind::Resize, &[cols, 0, 24, 0]).await;
    timeout(T, async {
        while !matches!(&pane.state, State::Live(live) if live.core_grid == (cols.into(), 24)) {
            step(pane, rx).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn delayed_reports_during_local_resizes_do_not_flash_the_ownership_notice() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;

    // The drag crosses the same size twice before the core reports catch up.
    for cols in [81, 82, 81] {
        pane.allocated(cols, 24);
        let resize = read_kind(&mut core, CH, Kind::Resize).await;
        assert_eq!(resize.payload.as_slice(), &[cols as u8, 0, 24, 0]);
        assert!(pane.notice().is_none());
    }
    for cols in [81, 82, 81] {
        report_size(&mut pane, &mut rx, &mut core, cols).await;
        assert!(pane.notice().is_none());
    }
    let due = pane.next_wake().expect("notice deadline armed");
    assert!(
        !pane.fire_retry(due),
        "the grid caught up; no redraw needed"
    );
    assert!(pane.notice().is_none());
    assert!(pane.next_wake().is_none());
}

#[tokio::test]
async fn a_grid_mismatch_that_outlasts_the_resize_grace_still_offers_control() {
    let (mut pane, mut rx, mut accept) = rig();
    pane.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step_until_live(&mut pane, &mut rx).await;
    paint(&mut pane, &mut rx, &mut core, b"ready").await;
    pane.allocated(81, 24);
    read_kind(&mut core, CH, Kind::Resize).await;
    let due = pane.next_wake().expect("notice deadline armed");
    assert!(!pane.fire_retry(due - std::time::Duration::from_millis(1)));
    assert!(pane.notice().is_none());
    assert!(
        pane.fire_retry(due),
        "redraw even without another core event"
    );
    assert!(pane.notice().is_some_and(|notice| notice.take_control));
    assert!(pane.next_wake().is_none(), "the deadline is one-shot");
    report_size(&mut pane, &mut rx, &mut core, 81).await;
    assert!(pane.notice().is_none());
}
