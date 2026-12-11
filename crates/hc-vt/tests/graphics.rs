use hc_vt::{PixelFormat, Vt};

#[test]
fn reads_visible_inline_pixels_and_tracks_replacement() {
    let mut vt = Vt::new(12, 8, 4096);
    vt.set_cell_px(8, 16);
    vt.set_graphics_budget(1024 * 1024).unwrap();
    vt.feed(b"\x1b[3;4H\x1b_Ga=T,t=d,f=24,i=7,s=1,v=1,c=1,r=1,q=2;");
    vt.feed(b"/wAA\x1b\\");

    let placements = vt.graphics_placements(8);
    assert_eq!(placements.len(), 1);
    let red = &placements[0];
    assert_eq!(red.image_id, 7);
    assert_eq!(red.format, PixelFormat::Rgb);
    assert_eq!(red.pixels, [255, 0, 0]);
    assert_eq!(red.image_px, (1, 1));
    assert_eq!(red.source, (0, 0, 1, 1));
    assert_eq!(red.cell, (3, 2));
    assert_eq!(red.grid_size, (1, 1));
    let generation = red.generation;
    assert!(vt.graphics_placements(0).is_empty());

    vt.feed(b"\x1b[3;4H\x1b_Ga=T,t=d,f=24,i=7,s=1,v=1,c=1,r=1,q=2;AP8A\x1b\\");
    let placements = vt.graphics_placements(8);
    assert_eq!(placements.len(), 1);
    assert_eq!(placements[0].pixels, [0, 255, 0]);
    assert_ne!(placements[0].generation, generation);

    vt.feed(b"\x1b_Ga=d,d=I,i=7,q=2\x1b\\");
    assert!(vt.graphics_placements(8).is_empty());
}

#[test]
fn decodes_direct_png_with_alpha() {
    let mut vt = Vt::new(12, 8, 4096);
    vt.set_cell_px(8, 16);
    vt.set_graphics_budget(1024 * 1024).unwrap();
    vt.feed(concat!(
        "\x1b_Ga=T,t=d,f=100,i=9,c=1,r=1,q=2;",
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DQAAAEgQGALFXOsAAAAABJRU5ErkJggg==",
        "\x1b\\"
    ).as_bytes());
    let placements = vt.graphics_placements(1);
    assert_eq!(placements.len(), 1);
    assert_eq!(placements[0].format, PixelFormat::Rgba);
    assert_eq!(placements[0].pixels, [255, 0, 0, 128]);
}

#[test]
fn zero_budget_does_not_retain_an_inline_image() {
    let mut vt = Vt::new(12, 8, 4096);
    vt.set_graphics_budget(0).unwrap();
    vt.feed(b"\x1b_Ga=T,t=d,f=24,i=7,s=1,v=1,c=1,r=1,q=2;/wAA\x1b\\");
    assert!(vt.graphics_placements(8).is_empty());
}
