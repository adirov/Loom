use loom_code_editor::{DEFAULT_WIDTH, MinimapLayout, Raster, Rect, Role, Size};

fn rows(raster: &Raster) -> (Vec<Rect>, Vec<Role>) {
    let mut rows = (Vec::new(), Vec::new());
    raster.for_each_row(|rect, role| {
        rows.0.push(rect);
        rows.1.push(role);
    });
    rows
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.0001, "{a} {b}");
}

#[test]
fn empty_document_and_default_width() {
    let raster = Raster::new("", 0.0);
    assert_eq!(DEFAULT_WIDTH, 68.0);
    assert_eq!((raster.line_count, raster.logical_height, raster.pixel_width, raster.pixel_height), (1, 15, 136, 30));
    assert!(rows(&raster).0.is_empty());
}

#[test]
fn line_limit_and_bitmap_dimensions() {
    let text = vec!["state x = 1"; 2400].join("\n");
    let extra = format!("{text}\nText(1)");
    let (base, more) = (Raster::new(&text, 68.0), Raster::new(&extra, 68.0));
    assert_eq!((base.line_count, more.line_count), (2400, 2400));
    assert_eq!((base.logical_height, base.pixel_width, base.pixel_height), (7212, 136, 4800));
    near(base.scale_x, 2.0);
    near(base.scale_y(), 4800.0 / 7212.0);
    assert_eq!(rows(&base), rows(&more));
    assert_eq!(rows(&base).0.len(), 2400);
}

#[test]
fn rows_preserve_blank_lines_graphemes_and_role_precedence() {
    let source = "\r\n\t Text(\"👩🏽‍💻e\u{301}画\")\r\n\n  state x = \"a\"\n// \"comment\"\r\nword \"x\"\nplain";
    let raster = Raster::new(source, 68.0);
    let (rects, roles) = rows(&raster);
    assert_eq!(raster.line_count, 7);
    assert_eq!(rects.iter().map(Rect::min_y).collect::<Vec<_>>(), [9.0, 15.0, 18.0, 21.0, 24.0]);
    assert_eq!(roles, [Role::View, Role::Keyword, Role::Comment, Role::String, Role::Normal]);
    near(rects[0].min_x(), 8.3);
    near(rects[0].width, 7.15);
}

#[test]
fn unicode_rows_drop_a_carriage_return_only_before_a_line_feed() {
    let raster = Raster::new("\t界e\u{301}abc\r\n\t界e\u{301}abc\r", 68.0);
    let (rects, roles) = rows(&raster);
    assert_eq!(roles, [Role::Normal, Role::Normal]);
    near(rects[0].min_x(), 7.65);
    near(rects[0].width, 3.25);
    near(rects[1].width, 3.9);
}

#[test]
fn long_line_still_detects_quote_and_width_clamp() {
    let source = format!("{}\"x\"\r\n", "a".repeat(5000));
    let raster = Raster::new(&source, 20.0);
    let (rects, roles) = rows(&raster);
    assert_eq!((raster.pixel_width, raster.line_count), (96, 2));
    assert_eq!(roles, [Role::String]);
    assert_eq!(rects, [Rect::new(7.0, 6.0, 34.0, 1.5)]);
}

#[test]
fn diagnostic_slider_and_scroll_geometry() {
    let layout = MinimapLayout::new(100, Size { width: 68.0, height: 156.0 });
    near(layout.scale_y, 0.5);
    near(layout.content_height, 156.0);
    assert_eq!(layout.diagnostic_rect(0), None);
    assert_eq!(layout.diagnostic_rect(1), Some(Rect::new(2.0, 3.0, 64.0, 2.0)));
    assert_eq!(layout.diagnostic_rect(1000), Some(Rect::new(2.0, 153.0, 64.0, 2.0)));
    let slider = layout.slider_rect(1000.0, Rect::new(0.0, 250.0, 100.0, 200.0));
    near(slider.min_x(), 2.0);
    near(slider.min_y(), 39.0);
    near(slider.width, 64.0);
    near(slider.height, 31.2);
    near(layout.scroll_offset(78.0, 1000.0, 200.0), 400.0);
    near(layout.scroll_offset(-10.0, 1000.0, 200.0), 0.0);
    near(layout.scroll_offset(200.0, 1000.0, 200.0), 800.0);
}

#[test]
fn view_names_start_with_a_whole_uppercase_character() {
    let raster = Raster::new("A\u{301}bc\na\u{301}bc\nǅuro\nİsim\nßeta\n123", 68.);
    assert_eq!(rows(&raster).1, [Role::View, Role::Normal, Role::Normal, Role::View, Role::Normal, Role::Normal]);
}
