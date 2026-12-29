pub(super) use loom_wire_bytes::encode_png as encode;

#[test]
fn stores_straight_rgba_for_a_premultiplied_pixel() {
    let png = encode(1, 1, &[32, 64, 96, 128]).unwrap();
    let idat = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
    let rgba = loom_wire_bytes::inflate_zlib(&png[41..41 + idat], 5).unwrap();
    assert_eq!(rgba, [0, 191, 128, 64, 128]);
}
