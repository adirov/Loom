use loom_audio_payload::Container;

#[test]
fn reads_only_supported_brands_and_respects_declared_extension() {
    for brand in [
        b"M4A ", b"M4B ", b"mp42", b"mp41", b"isom", b"iso2", b"dash", b"M4V ",
    ] {
        let mut file = *b"\0\0\0\x14ftypabcd";
        file[8..].copy_from_slice(brand);
        assert!(Container::matches_extension(&file, "M4A"));
        assert!(!Container::matches_extension(&file, "aac"));
        file[..4].copy_from_slice(&0xfeedfacfu32.to_be_bytes());
        assert_eq!(Container::sniff(&file), Some(Container::M4a));
        assert!(!Container::matches_extension(&file, "m4a"));
    }
    assert_eq!(Container::sniff(b"\0\0\0\x14ftypavif"), None);
    assert!(!Container::looks_executable(b"#!"));
    assert!(Container::looks_executable(b"#!sh"));
}

#[test]
fn adts_checks_the_sync_bits_and_rate_before_accepting() {
    let mut header = [0; 12];
    header[0] = 255;
    for second in 0..=255u8 {
        header[1] = second;
        for index in 0..16 {
            header[2] = index << 2;
            let expected = (second & 0xf6 == 0xf0 && index < 13).then_some(Container::Aac);
            assert_eq!(Container::sniff(&header), expected);
            assert_eq!(Container::sniff(&header[..11]), None);
        }
    }
}
