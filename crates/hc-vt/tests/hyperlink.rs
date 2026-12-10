use hc_vt::Vt;

#[test]
fn hyperlink_uri_reads_the_osc8_target_under_a_cell() {
    let mut vt = Vt::new(40, 5, 0);
    vt.feed(b"see \x1b]8;;file:///home/user/notes.md\x1b\\notes\x1b]8;;\x1b\\ here");
    assert_eq!(vt.hyperlink_uri(0, 0).unwrap(), None, "plain text");
    for col in 4..9 {
        assert_eq!(
            vt.hyperlink_uri(col, 0).unwrap().as_deref(),
            Some("file:///home/user/notes.md"),
            "linked cell {col}"
        );
    }
    assert_eq!(
        vt.hyperlink_uri(10, 0).unwrap(),
        None,
        "after the link ends"
    );
}

#[test]
fn hyperlink_uri_outside_the_buffer_is_none() {
    let vt = Vt::new(10, 3, 0);
    assert_eq!(vt.hyperlink_uri(10, 0).unwrap(), None);
    assert_eq!(vt.hyperlink_uri(0, 1_000).unwrap(), None);
}

#[test]
fn hyperlink_spans_group_runs_and_skip_unflagged_rows() {
    let mut vt = Vt::new(40, 5, 0);
    vt.feed(b"plain row\r\n");
    vt.feed(b"\x1b]8;;file:///a\x1b\\aa\x1b]8;;\x1b\\ \x1b]8;;file:///b\x1b\\bbb\x1b]8;;\x1b\\");
    assert!(vt.hyperlink_spans(0).unwrap().is_empty());
    let spans = vt.hyperlink_spans(1).unwrap();
    assert_eq!(
        spans
            .iter()
            .map(|s| (s.start, s.end, s.uri.as_str()))
            .collect::<Vec<_>>(),
        [(0, 2, "file:///a"), (3, 6, "file:///b")]
    );
    assert!(vt.hyperlink_spans(99).unwrap().is_empty());
}

#[test]
fn a_screen_repaint_drops_the_links_hc_core_does_not_replay() {
    // The core's screen-only paint after a switch: reset, erase, and the
    // same text with no OSC 8 — the reason hc-tui remembers links.
    let mut vt = Vt::new(40, 5, 0);
    vt.feed(b"\x1b]8;;file:///a\x1b\\link\x1b]8;;\x1b\\");
    assert!(vt.hyperlink_uri(0, 0).unwrap().is_some());
    vt.feed(b"\x18\x1b[!p\x1b[H\x1b[2Jlink");
    assert_eq!(vt.hyperlink_uri(0, 0).unwrap(), None);
}
