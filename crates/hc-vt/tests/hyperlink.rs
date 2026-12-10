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
