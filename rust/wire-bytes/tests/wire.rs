mod answers;

use loom_wire_bytes::json::{Number, NumberMode, Scanner};
use loom_wire_bytes::{
    InflateBounds, InflateScratch, ROOM, adler32, crc32, decode_base64, decode_zstandard,
    inflate_raw, inflate_raw_bounded, inflate_raw_bounded_into, inflate_zlib, sha256, xxhash64,
};

const ZLIB: &str =
    "eAEFwTERgCAAAMD3jsVNR0fuLEADBgvQgcUItqAGEdwp4p1B+IcFASs2HDiRkFFQ8aChY+ADRFy40fDix44JG68H5Q==";
const LONG_RUN: &str = "eNrtwQEBAAAAgJD+r+4ICgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAGoADwAB";
const BLOCK: &str =
    "jIuhEsRQEMI+9pmKpTuZmvTvizt7DgJZGI+XL2fQMby3UffBoozk4BYGNmuVgVCUK0tL7+nKNv5E/xT9AAAA//8=";
const FRAME: &str =
    "KLUv/QRorQEAAkYMF8CnNdB779Yz/27N37a1sn8YDMNDKHYKV1+O/F5cOPsrT378bpz48ODA29fT0c/NBwB9prF0";

fn cells() -> Vec<u8> {
    (0..96u32)
        .map(|index| {
            if index % 4 == 0 {
                (index * index / 16) as u8
            } else {
                0
            }
        })
        .collect()
}

fn stored(count: u16) -> Vec<u8> {
    let zeros = vec![0; usize::from(count)];
    [
        &[1],
        &count.to_le_bytes()[..],
        &(!count).to_le_bytes(),
        &zeros,
    ]
    .concat()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn refuses_other_sizes_cuts_and_tails(
    read: fn(&[u8], usize) -> Option<Vec<u8>>,
    source: &[u8],
    content: &[u8],
) {
    assert_eq!(read(source, content.len()).as_deref(), Some(content));
    for expected in [0, content.len() - 1, content.len() + 1, 1 << 34, usize::MAX] {
        assert_eq!(read(source, expected), None, "{expected}");
    }
    for end in 0..source.len() {
        assert_eq!(read(&source[..end], content.len()), None, "{end}");
    }
    assert_eq!(read(&[source, &[0]].concat(), content.len()), None);
}

#[test]
fn unpacks_only_whole_streams_of_the_expected_size() {
    let zlib = decode_base64(ZLIB.as_bytes()).unwrap();
    refuses_other_sizes_cuts_and_tails(inflate_zlib, &zlib, &cells());
    refuses_other_sizes_cuts_and_tails(inflate_raw, &zlib[2..zlib.len() - 4], &cells());
    let frame = decode_base64(FRAME.as_bytes()).unwrap();
    refuses_other_sizes_cuts_and_tails(decode_zstandard, &frame, &cells());
}

#[test]
fn memory_follows_the_input_and_not_the_stated_size() {
    let huge = 1usize << 34;
    let stated = [
        &[0x28, 0xB5, 0x2F, 0xFD, 0xC0, 0x58][..],
        &huge.to_le_bytes(),
        &[0x23, 0, 0, 0],
    ]
    .concat();
    let filler = [&[0x50, 0x2A, 0x4D, 0x18, 0, 0, 8, 0][..], &vec![0; 1 << 19]].concat();
    assert_eq!(decode_zstandard(&[stated, filler].concat(), huge), None);
    for stated in [5 * 1032, 5 * 1032 + 1, huge, usize::MAX] {
        assert_eq!(inflate_raw(&[1, 0, 0, 0xFF, 0xFF], stated), None);
    }
    let run = decode_base64(LONG_RUN.as_bytes()).unwrap();
    assert_eq!(inflate_zlib(&run, 1 << 16), Some(vec![0; 1 << 16]));
}

#[cfg(target_os = "macos")]
#[test]
fn many_large_results_leave_no_memory_behind() {
    let resident = || {
        let id = std::process::id().to_string();
        let report = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &id])
            .output()
            .unwrap();
        let kilobytes = String::from_utf8(report.stdout).unwrap();
        kilobytes.trim().parse::<usize>().unwrap() << 10
    };
    let run = [2, 0, 0x10, 0];
    let last = [3, 0, 0x10, 0];
    let start = [0x28, 0xB5, 0x2F, 0xFD, 0, 0x58];
    let frame = [&start[..], &run.repeat(511), &last].concat();
    let before = resident();
    for _ in 0..20 {
        let output = decode_zstandard(&frame, 64 << 20).unwrap();
        assert_eq!(output.len(), 64 << 20);
    }
    let left = resident().saturating_sub(before);
    assert!(left < 256 << 20, "{left}");
}

#[test]
fn long_and_short_streams_unpack_to_the_same_bytes() {
    let block = decode_base64(BLOCK.as_bytes()).unwrap();
    for count in [0, 5000] {
        let source = [block.as_slice(), &stored(count)].concat();
        let output = inflate_raw(&source, 135 + usize::from(count)).unwrap();
        assert_eq!(crc32(&output[..135]), 0xD019_5129);
        assert_eq!(output[135..], vec![0; usize::from(count)]);
    }
    assert_eq!(inflate_raw(&stored(400), 10), None);
}

#[test]
fn inflate_scratch_reuses_tables_across_valid_and_refused_streams() {
    let zlib = decode_base64(ZLIB.as_bytes()).unwrap();
    let run = decode_base64(LONG_RUN.as_bytes()).unwrap();
    let raw_block = [decode_base64(BLOCK.as_bytes()).unwrap().as_slice(), &stored(0)].concat();
    let mut scratch = InflateScratch::default();
    for _ in 0..3 {
        assert_eq!(scratch.zlib(&zlib, 96), Some(cells()));
        assert_eq!(scratch.zlib(&zlib[..zlib.len() - 1], 96), None);
        assert_eq!(scratch.zlib(&run, 1 << 16), Some(vec![0; 1 << 16]));
        assert_eq!(scratch.raw(&raw_block, 135).map(|b| crc32(&b)), Some(0xD019_5129));
        assert_eq!(scratch.raw(&[0xFF; 8], 16), None);
    }
}

#[test]
fn hashes_match_the_known_values() {
    assert_eq!(crc32(&[0xFF; 70_000]), 0x80F9_5A0A);
    assert_eq!(adler32(&[0xFF; 70_000]), 0x2A28_6E81);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(adler32(b"123456789"), 0x091E_01DE);
    assert_eq!(
        xxhash64(b"Nobody inspects the spammish repetition"),
        0xFBCE_A83C_8A37_8BF1
    );
    assert_eq!(
        hex(&sha256::digest(&[b'a'; 1_000_000])),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
    assert_eq!(
        hex(&sha256::hmac(b"Jefe", b"what do ya want for nothing?")),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

#[test]
fn base64_refuses_wrong_letters_and_left_over_bits() {
    assert_eq!(
        decode_base64(b"+/+/AA==").as_deref(),
        Some(&[0xFB, 0xFF, 0xBF, 0][..])
    );
    for text in [
        "A", "A===", "====", "AB==", "AAB=", "=AAA", "A=AA", "AA=A", "AA==AAAA", "AA-A",
    ] {
        assert_eq!(decode_base64(text.as_bytes()), None, "{text}");
    }
}

#[test]
fn long_json_strings_stop_at_the_first_special_byte() {
    let tail = "漢".repeat(64);
    for length in 127..=192 {
        let prefix = "x".repeat(length);
        let plain = format!("\"{prefix}\",\"{tail}\"");
        let escaped = format!("\"{prefix}\\n{tail}\"");
        let decoded = format!("{prefix}\n{tail}");
        for (input, expected, end) in [
            (&plain, &prefix, length + 2),
            (&escaped, &decoded, escaped.len()),
        ] {
            for mut scanner in [
                Scanner::new(input.as_bytes(), false),
                Scanner::from_text(input, false),
            ] {
                assert_eq!(scanner.read_string(false).as_deref(), Some(expected.as_str()));
                assert_eq!(scanner.cursor(), end);
            }
        }
        let mut bytes = format!("\"{prefix}x{tail}\"").into_bytes();
        for invalid in [0, 31, 0xFF] {
            bytes[length + 1] = invalid;
            assert_eq!(Scanner::new(&bytes, false).read_string(false), None);
        }
    }
}

#[test]
fn json_refuses_broken_text_and_numbers() {
    for text in [
        &b"\"\xFF\""[..],
        b"\"\xED\xA0\x80\"",
        b"\"\\ud800\"",
        b"\"\n\"",
        b"\"open",
        b"\"\\x\"",
    ] {
        assert_eq!(Scanner::new(text, false).read_string(false), None);
        if let Ok(text) = std::str::from_utf8(text) {
            assert_eq!(Scanner::from_text(text, false).read_string(false), None);
        }
    }
    let mut scanner = Scanner::from_text("\u{FEFF}\"é\\n漢\"", true);
    assert_eq!(scanner.read_string(false).as_deref(), Some("é\n漢"));
    assert!(scanner.is_at_end());
    for text in ["-", "01", "1.", "1e", "1e400"] {
        assert_eq!(
            Scanner::new(text.as_bytes(), false).read_number(NumberMode::Exact),
            None
        );
    }
    let read = |text: &str, mode| Scanner::new(text.as_bytes(), false).read_number(mode);
    assert_eq!(
        read("-9223372036854775808.0", NumberMode::ExactIntegers),
        Some(Number::Int(i64::MIN))
    );
    assert_eq!(
        read("1e16", NumberMode::SafeIntegers),
        Some(Number::Double(1e16))
    );
    let zeros = |count| "0".repeat(count);
    for (text, expected) in [
        (format!("1.{}", zeros(16_382)), Some(1.0)),
        (format!("1.{}", zeros(16_383)), None),
        (format!("1.5e{}1", zeros(20_000)), Some(15.0)),
        (format!("9007199254740993e{}1", zeros(20_000)), None),
        (format!("1e{}23", zeros(20_000)), None),
    ] {
        assert_eq!(read(&text, NumberMode::Exact), expected.map(Number::Double));
    }
}

#[test]
fn recorded_inputs_keep_the_answers_of_swift() {
    for line in include_str!("recorded.txt").lines() {
        let mut parts = line.split(' ');
        let kind = parts.next().unwrap().as_bytes()[0];
        let option = parts.next().unwrap().parse().unwrap();
        let input = decode_base64(parts.next().unwrap().as_bytes()).unwrap();
        let expected = match parts.next().unwrap() {
            "refused" => None,
            sum => Some(sum.to_string()),
        };
        let found =
            answers::answer(kind, option, &input).map(|output| hex(&crc32(&output).to_be_bytes()));
        assert_eq!(found, expected, "{line}");
    }
}

#[test]
fn bounded_inflate_reports_consumed_finished_and_enforces_limits() {
    let zlib = decode_base64(ZLIB.as_bytes()).unwrap();
    let raw = &zlib[2..zlib.len() - 4];
    let content = cells();
    let with_tail = [raw, &[0xAA, 0xBB, 0xCC]].concat();

    let whole = inflate_raw_bounded(&with_tail, InflateBounds::new(1024), 16);
    assert!(whole.is_finished);
    assert_eq!(whole.consumed, raw.len());
    assert_eq!(whole.bytes, content);

    let exact = inflate_raw_bounded(&with_tail, InflateBounds::new(content.len()), 0);
    assert!(exact.is_finished);
    assert_eq!(exact.consumed, raw.len());
    assert_eq!(exact.bytes, content);

    let tight = inflate_raw_bounded(&with_tail, InflateBounds::new(content.len() - 1), 0);
    assert!(!tight.is_finished);
    assert!(tight.bytes.is_empty());

    let mut partial_bounds = InflateBounds::new(content.len() - 1);
    partial_bounds.keeps_partial = true;
    let partial = inflate_raw_bounded(&with_tail, partial_bounds, 0);
    assert!(!partial.is_finished);
    assert_eq!(partial.bytes, &content[..content.len() - 1]);

    let mut scratch = InflateScratch::default();
    let mut small = vec![0u8; 32 + ROOM];
    let st_small = scratch.raw_bounded_into(&with_tail, &mut small, InflateBounds::new(1024));
    assert!(!st_small.is_finished);
    assert!(st_small.hit_limit);

    let mut fit = vec![0u8; content.len() + ROOM];
    let st_fit = inflate_raw_bounded_into(&with_tail, &mut fit, InflateBounds::new(1024));
    assert!(st_fit.is_finished);
    assert!(!st_fit.hit_limit);
    assert_eq!(st_fit.written, content.len());
    assert_eq!(st_fit.consumed, raw.len());
    assert_eq!(&fit[..st_fit.written], content.as_slice());

    let empty_block = [0u8, 0, 0, 0xFF, 0xFF];
    let final_block = [1u8, 0, 0, 0xFF, 0xFF];
    let mut three_blocks = Vec::new();
    three_blocks.extend_from_slice(&empty_block);
    three_blocks.extend_from_slice(&empty_block);
    three_blocks.extend_from_slice(&final_block);
    let mut b3 = InflateBounds::new(0);
    b3.max_blocks = 3;
    assert!(inflate_raw_bounded(&three_blocks, b3, 0).is_finished);
    b3.max_blocks = 2;
    assert!(!inflate_raw_bounded(&three_blocks, b3, 0).is_finished);
}

#[test]
fn bounded_inflate_enforces_window_and_partial_output_on_truncation() {
    let run = decode_base64(LONG_RUN.as_bytes()).unwrap();
    let raw_run = &run[2..run.len() - 4];
    let mut prev_len = 0usize;
    let mut saw_non_empty = false;
    for cut in 1..raw_run.len() {
        let mut bounds = InflateBounds::new(1 << 16);
        bounds.keeps_partial = true;
        let partial = inflate_raw_bounded(&raw_run[..cut], bounds, 64);
        assert!(!partial.is_finished);
        assert!(partial.bytes.len() >= prev_len);
        assert!(partial.bytes.iter().all(|&b| b == 0));
        assert!(partial.consumed <= cut);
        if !partial.bytes.is_empty() {
            saw_non_empty = true;
        }
        prev_len = partial.bytes.len();
    }
    assert!(saw_non_empty && prev_len > 60_000);

    let mut bits_stream = Vec::new();
    let mut held = 0u64;
    let mut nbits = 0usize;
    let mut total_bits = 0usize;
    let mut put_counted = |val: u64, width: usize, out: &mut Vec<u8>| -> usize {
        held |= val << nbits;
        nbits += width;
        while nbits >= 8 {
            out.push(held as u8);
            held >>= 8;
            nbits -= 8;
        }
        total_bits += width;
        total_bits
    };
    put_counted(1, 1, &mut bits_stream);
    put_counted(1, 2, &mut bits_stream);
    let mut milestones = Vec::new();
    let mut produced = 0usize;
    for step in 0..40 {
        let end_bit = if step > 0 && step % 3 == 2 {
            put_counted(0b100_0000, 7, &mut bits_stream);
            produced += 3;
            put_counted(0, 5, &mut bits_stream)
        } else {
            produced += 1;
            put_counted(0b1000_1110, 8, &mut bits_stream)
        };
        milestones.push((end_bit, produced));
    }
    put_counted(0, 7, &mut bits_stream);
    if nbits > 0 {
        bits_stream.push(held as u8);
    }
    for cut in 1..bits_stream.len() {
        let expected_count = milestones
            .iter()
            .rev()
            .find(|&&(b, _)| b <= cut * 8)
            .map_or(0, |&(_, c)| c);
        for limit in [expected_count / 2, expected_count.saturating_sub(1), expected_count, 500] {
            let mut bounds = InflateBounds::new(limit);
            bounds.keeps_partial = true;
            let partial = inflate_raw_bounded(&bits_stream[..cut], bounds, 16);
            assert!(!partial.is_finished, "cut={cut} limit={limit}");
            assert_eq!(
                partial.bytes,
                vec![b'A'; expected_count.min(limit)],
                "cut={cut} limit={limit}"
            );
        }
    }

    let stored_block = |count: u16, is_last: bool| -> Vec<u8> {
        let header = u8::from(is_last);
        let mut out = vec![header];
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&(!count).to_le_bytes());
        out.extend(std::iter::repeat_n(b'x', usize::from(count)));
        out
    };
    let mut back_ref = stored_block(1000, false);
    let mut bits = 0u64;
    let mut count = 0usize;
    let mut push = |val: u64, width: usize| {
        bits |= val << count;
        count += width;
    };
    push(1, 1);
    push(1, 2);
    push(0b100_0000, 7);
    push(0b01001, 5);
    push(231, 8);
    push(0, 7);
    for i in 0..count.div_ceil(8) {
        back_ref.push((bits >> (i * 8)) as u8);
    }
    let mut b_small_win = InflateBounds::new(2000);
    b_small_win.window = 512;
    assert!(!inflate_raw_bounded(&back_ref, b_small_win, 2000).is_finished);
    let mut b_big_win = InflateBounds::new(2000);
    b_big_win.window = 1024;
    let ok = inflate_raw_bounded(&back_ref, b_big_win, 2000);
    assert!(ok.is_finished);
    assert_eq!(ok.bytes.len(), 1003);

    let mut zlib_small_win = vec![0x18, 0x19];
    zlib_small_win.extend_from_slice(&back_ref);
    zlib_small_win.extend_from_slice(&adler32(&ok.bytes).to_be_bytes());
    assert_eq!(inflate_zlib(&zlib_small_win, 1003), Some(ok.bytes));
}

#[test]
fn bounded_inflate_allows_declared_reserved_distances_and_rejects_emitted_ones() {
    let build_block = |distance_count: usize, emit_reserved: bool| -> Vec<u8> {
        let mut out = Vec::new();
        let mut held = 0u64;
        let mut nbits = 0usize;
        let mut put = |val: u64, width: usize| {
            held |= val << nbits;
            nbits += width;
            while nbits >= 8 {
                out.push(held as u8);
                held >>= 8;
                nbits -= 8;
            }
        };
        let put_code = |code: u64, width: usize, put: &mut dyn FnMut(u64, usize)| {
            for bit in (0..width).rev() {
                put((code >> bit) & 1, 1);
            }
        };
        put(1, 1);
        put(2, 2);
        put(258 - 257, 5);
        put((distance_count - 1) as u64, 5);
        put(15, 4);
        let order = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        for sym in order {
            put(if sym < 16 { 4 } else { 0 }, 3);
        }
        for sym in 0..258 {
            let len = match sym {
                65 => 1,
                256 | 257 => 2,
                _ => 0,
            };
            put_code(len, 4, &mut put);
        }
        for sym in 0..distance_count {
            let len = if sym == 0 || sym == distance_count - 1 { 1 } else { 0 };
            put_code(len, 4, &mut put);
        }
        put_code(0, 1, &mut put);
        put_code(3, 2, &mut put);
        put_code(u64::from(emit_reserved), 1, &mut put);
        put_code(2, 2, &mut put);
        if nbits > 0 {
            out.push(held as u8);
        }
        out
    };

    for distance_count in [31usize, 32] {
        let valid = build_block(distance_count, false);
        assert_eq!(inflate_raw(&valid, 4), None);
        let bounded = inflate_raw_bounded(&valid, InflateBounds::new(16), 16);
        assert!(bounded.is_finished, "distance_count={distance_count}");
        assert_eq!(bounded.bytes, b"AAAA");
        let mut buf = vec![0u8; 16 + ROOM];
        let st = inflate_raw_bounded_into(&valid, &mut buf, InflateBounds::new(16));
        assert!(st.is_finished && &buf[..st.written] == b"AAAA");

        let emitted = build_block(distance_count, true);
        assert!(!inflate_raw_bounded(&emitted, InflateBounds::new(16), 16).is_finished);
        let st_bad = inflate_raw_bounded_into(&emitted, &mut buf, InflateBounds::new(16));
        assert!(!st_bad.is_finished);
    }
}

#[test]
fn failed_fast_loop_reports_updated_output_and_consumed_bytes() {
    for bad_distance_code in [0b11111u64, 0b11110u64] {
        let mut stream = Vec::new();
        let mut held = 0u64;
        let mut nbits = 0usize;
        let mut put = |val: u64, width: usize, out: &mut Vec<u8>| {
            held |= val << nbits;
            nbits += width;
            while nbits >= 8 {
                out.push(held as u8);
                held >>= 8;
                nbits -= 8;
            }
        };
        put(1, 1, &mut stream);
        put(1, 2, &mut stream);
        for _ in 0..40 {
            put(0b1000_1110, 8, &mut stream);
        }
        let fail_byte_before = stream.len();
        put(0b100_0000, 7, &mut stream);
        put(bad_distance_code, 5, &mut stream);
        for _ in 0..40 {
            put(0b1000_1110, 8, &mut stream);
        }
        if nbits > 0 {
            stream.push(held as u8);
        }

        let mut bounds = InflateBounds::new(1024);
        bounds.keeps_partial = true;
        let result = inflate_raw_bounded(&stream, bounds, 128);
        assert!(!result.is_finished, "code={bad_distance_code}");
        assert_eq!(result.bytes, vec![b'A'; 40], "code={bad_distance_code}");
        assert!(
            result.consumed >= fail_byte_before && result.consumed <= fail_byte_before + 3,
            "code={bad_distance_code} consumed={} fail_byte_before={}",
            result.consumed,
            fail_byte_before
        );
    }
}
