#[allow(dead_code)]
#[path = "../../../platform/src/fonts.rs"]
mod fonts;

use fonts::{AndroidTextSystem, follow};
use gpui::{Font, FontRun, FontWeight, GlyphId, LineLayout, PlatformTextSystem, TestAppContext, font, px};
use skrifa::{FontRef, MetadataProvider, string::StringId};
use std::{
    cell::{Cell, RefCell},
    fs,
    ops::RangeInclusive,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    thread,
};

const PLEX: &[u8] = include_bytes!("../../../../gpui/fonts/IBMPlexSans-Regular.ttf");
const ROBOTO: (&str, &str, &[RangeInclusive<char>]) = ("Roboto-Regular.ttf", "Roboto", &[' '..='~']);
const THAI: &[RangeInclusive<char>] = &['\u{e01}'..='\u{e5b}'];
const HEBREW: &[RangeInclusive<char>] = &['\u{5d0}'..='\u{5ea}'];

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn letters_table(letters: &[RangeInclusive<char>]) -> Vec<u8> {
    let groups = letters.iter().map(|range| [*range.start() as u32, *range.end() as u32, 40]);
    let numbers = [(12 << 16), 16 + 12 * letters.len() as u32, 0, letters.len() as u32];
    let start = [0u16, 1, 3, 10, 0, 12].into_iter().flat_map(u16::to_be_bytes);
    start.chain(numbers.into_iter().chain(groups.flatten()).flat_map(u32::to_be_bytes)).collect()
}

fn names_table(family: &str) -> Vec<u8> {
    let name: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let records = [1u16, 4, 6].map(|id| [3, 1, 0x409, id, name.len() as u16, 0]);
    let start = [0u16, 3, 6 + 12 * 3].into_iter().chain(records.into_iter().flatten()).flat_map(u16::to_be_bytes);
    start.chain(name).collect()
}

fn weights_table() -> Vec<u8> {
    let start = [1u16, 0, 16, 2, 1, 20, 0, 4].into_iter().flat_map(u16::to_be_bytes);
    start.chain(*b"wght").chain([100u32 << 16, 400 << 16, 900 << 16, 256].into_iter().flat_map(u32::to_be_bytes)).collect()
}

fn font_file(family: &str, letters: &[RangeInclusive<char>], weight: u16, from: usize) -> Vec<u8> {
    let count = u16_at(PLEX, 4) as usize;
    let mut file = PLEX[..12 + 16 * count].to_vec();
    for record in (12..12 + 16 * count).step_by(16) {
        let start = u32_at(PLEX, record + 8);
        let mut table = PLEX[start..start + u32_at(PLEX, record + 12)].to_vec();
        match &PLEX[record..record + 4] {
            b"cmap" => table = letters_table(letters),
            b"name" => table = names_table(family),
            b"gasp" if family == "Roboto" => {
                file[record..record + 4].copy_from_slice(b"fvar");
                table = weights_table();
            }
            b"OS/2" => table[4..6].copy_from_slice(&weight.to_be_bytes()),
            _ => {}
        }
        file.resize(file.len().next_multiple_of(4), 0);
        let place = [from + file.len(), table.len()].map(|number| (number as u32).to_be_bytes()).concat();
        file[record + 8..record + 16].copy_from_slice(&place);
        file.extend(table);
    }
    file
}

fn collection(families: &[&str], letters: &[RangeInclusive<char>]) -> Vec<u8> {
    let mut file = [b"ttcf".as_slice(), &[0, 2, 0, 0], &(families.len() as u32).to_be_bytes(), &vec![0; 4 * families.len() + 12]].concat();
    for (index, family) in families.iter().enumerate() {
        file.resize(file.len().next_multiple_of(4), 0);
        let start = file.len();
        file[12 + 4 * index..16 + 4 * index].copy_from_slice(&(start as u32).to_be_bytes());
        file.extend(font_file(family, letters, 400, start));
    }
    file
}

fn phone(test: &str, files: &[(&str, Vec<u8>)]) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    for (name, bytes) in files {
        fs::write(folder.join(name), bytes).unwrap();
    }
    folder
}

fn plain((name, family, letters): (&'static str, &str, &[RangeInclusive<char>])) -> (&'static str, Vec<u8>) {
    (name, font_file(family, letters, 400, 0))
}

fn lay_out(system: &AndroidTextSystem, text: &str, weight: f32) -> (LineLayout, Vec<String>) {
    lay_out_in(system, &Font { weight: FontWeight(weight), ..font("Roboto") }, text)
}

fn lay_out_in(system: &AndroidTextSystem, font: &Font, text: &str) -> (LineLayout, Vec<String>) {
    let runs = [FontRun { len: text.len(), font_id: system.font_id(font).unwrap() }];
    let layout = system.layout_line(text, px(16.), &runs);
    let family = |run: &gpui::ShapedRun| {
        let data = system.font_data(run.font_id).unwrap();
        let font = FontRef::from_index(data.data.as_ref().as_ref(), data.index).unwrap();
        font.localized_strings(StringId::FAMILY_NAME).english_or_first().unwrap().to_string()
    };
    let families = layout.runs.iter().map(family).collect();
    (layout, families)
}

fn boxes(layout: &LineLayout) -> usize {
    layout.runs.iter().flat_map(|run| &run.glyphs).filter(|glyph| glyph.id == GlyphId(0)).count()
}

#[test]
fn a_script_opens_its_font_when_a_text_has_it() {
    let folder = phone(
        "script",
        &[
            plain(ROBOTO),
            plain(("NotoSansGrantha-Regular.ttf", "Noto Sans Grantha", &['\u{b85}'..='\u{bbf}', '\u{11300}'..='\u{11370}'])),
            plain(("NotoSansTamil-VF.ttf", "Noto Sans Tamil", &['\u{b82}'..='\u{bfa}'])),
            plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI)),
        ],
    );
    let system = AndroidTextSystem::open(&folder, "en-US");
    assert_eq!(lay_out(&system, "Hello", 400.).1, ["Roboto"]);
    assert_eq!(system.all_font_names(), ["Roboto"]);

    let (layout, families) = lay_out(&system, "\u{bb5}\u{ba3}", 400.);
    assert_eq!((boxes(&layout), families), (0, vec!["Noto Sans Tamil".to_owned()]));
    assert_eq!(system.all_font_names(), ["Noto Sans Tamil", "Roboto"]);
}

#[test]
fn a_bold_text_gets_the_bold_font_of_the_family() {
    let folder = phone(
        "bold",
        &[
            plain(ROBOTO),
            ("NotoSansThai-Bold.ttf", font_file("Noto Sans Thai", THAI, 700, 0)),
            plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI)),
            ("NotoSansThaiUI-Bold.ttf", font_file("Noto Sans Thai UI", THAI, 700, 0)),
        ],
    );
    let system = AndroidTextSystem::open(&folder, "en-US");
    let drawn = |text: &str, weight: f32| {
        let (layout, families) = lay_out(&system, text, weight);
        let data = system.font_data(layout.runs[0].font_id).unwrap();
        (families, FontRef::from_index(data.data.as_ref().as_ref(), data.index).unwrap().attributes().weight.value())
    };
    assert_eq!(drawn("\u{e01}", 400.), (vec!["Noto Sans Thai".to_owned()], 400.));
    assert_eq!(drawn("\u{e02}", 700.), (vec!["Noto Sans Thai".to_owned()], 700.));
}

#[test]
fn the_font_of_the_phones_language_is_there_from_the_start() {
    let files = [
        plain(ROBOTO),
        plain(("NotoNaskhArabic-Regular.ttf", "Noto Naskh Arabic", &['\u{620}'..='\u{6ff}'])),
        ("NotoSansCJK-Regular.ttc", collection(&["Noto Sans CJK JP", "Noto Sans CJK TC"], &['\u{3041}'..='\u{9fff}'])),
        plain(("NotoSansDevanagari-VF.ttf", "Noto Sans Devanagari", &['\u{900}'..='\u{97f}'])),
        plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI)),
        plain(("NotoSerifThai-Regular.ttf", "Noto Serif Thai", THAI)),
    ];
    let folder = phone("own-language", &files);
    let languages = [
        ("ar-EG", "\u{627}", Some("Noto Naskh Arabic")),
        ("fa", "\u{6af}", Some("Noto Naskh Arabic")),
        ("hi-IN", "\u{905}", Some("Noto Sans Devanagari")),
        ("ja-JP", "\u{3042}", Some("Noto Sans CJK JP")),
        ("th-TH", "\u{e01}", Some("Noto Sans Thai")),
        ("zh-Hant-TW", "\u{76f4}", Some("Noto Sans CJK TC")),
        ("en-US", "\u{e01}", None),
        ("sr-Latn-RS", "\u{e01}", None),
        ("", "\u{e01}", None),
    ];
    for (locale, text, own) in languages {
        let system = Arc::new(AndroidTextSystem::open(&folder, locale));
        let cx = TestAppContext::builder().with_text_system(system.clone()).build();
        cx.update(|cx| follow(cx, system.clone(), |_| ()));
        let mut opened = system.all_font_names();
        opened.retain(|name| name != "Roboto");
        assert_eq!((boxes(&lay_out(&system, text, 400.).0), opened), (usize::from(own.is_none()), own.into_iter().map(str::to_owned).collect()), "{locale}");
    }
}

#[test]
fn chinese_japanese_and_korean_follow_the_language() {
    let faces = ["JP", "KR", "SC", "TC", "HK"].map(|end| format!("Noto Sans CJK {end}"));
    let faces = faces.each_ref().map(String::as_str);
    let folder = phone("language", &[plain(ROBOTO), ("NotoSansCJK-Regular.ttc", collection(&faces, &['\u{3001}'..='\u{9fff}']))]);
    for (locale, end) in [("en-US", "JP"), ("ja-JP", "JP"), ("ko-KR", "KR"), ("zh-Hans-CN", "SC"), ("zh-Hans-HK", "SC"), ("zh-SG", "SC"), ("zh-Hant-TW", "TC"), ("zh-Hant-HK", "HK"), ("zh-TW", "TC")] {
        let system = AndroidTextSystem::open(&folder, locale);
        let (layout, families) = lay_out(&system, "\u{76f4}\u{9aa8}", 400.);
        assert_eq!((boxes(&layout), families), (0, vec![format!("Noto Sans CJK {end}")]), "{locale}");
    }
}

#[test]
fn a_letter_that_the_text_font_lacks_comes_from_the_font_of_the_phone_first() {
    let letters = [' '..='~', '\u{e0}'..='\u{ff}'];
    let folder =
        phone("first", &[plain(("DroidSansMono.ttf", "Droid Sans Mono", &[' '..='~'])), plain(("NotoSerif-Regular.ttf", "Noto Serif", &letters)), plain(("Roboto-Regular.ttf", "Roboto", &letters))]);
    let system = AndroidTextSystem::open(&folder, "en-US");
    assert_eq!(lay_out_in(&system, &font(".AppleSystemUIFontMonospaced"), "a\u{e9}").1, ["Droid Sans Mono", "Roboto"]);
}

#[test]
fn a_font_for_upright_text_does_not_draw_chinese_punctuation() {
    let folder = phone(
        "punctuation",
        &[
            plain(ROBOTO),
            ("NotoSansCJK-Regular.ttc", collection(&["Noto Sans CJK JP"], &['\u{3001}'..='\u{9fff}'])),
            plain(("NotoSansMongolian-Regular.ttf", "Noto Sans Mongolian", &['\u{1820}'..='\u{1842}', '\u{3001}'..='\u{3002}'])),
        ],
    );
    let system = AndroidTextSystem::open(&folder, "en-US");
    assert_eq!(lay_out(&system, "\u{1820}", 400.).1, ["Noto Sans Mongolian"]);
    assert_eq!(lay_out(&system, "\u{3001}", 400.).1, ["Noto Sans CJK JP"]);
}

#[test]
fn a_phone_with_other_fonts_shows_text() {
    let folder = phone("maker", &[plain(ROBOTO), plain(("MakerText.ttf", "Maker Thai", THAI)), ("Broken.ttf", b"nothing".to_vec()), ("Empty.ttc", b"ttcf\0\x01\0\0\0\0\0\0".to_vec())]);
    let system = AndroidTextSystem::open(&folder, "en-US");
    assert_eq!(lay_out(&system, "\u{e01}", 400.).1, ["Maker Thai"]);

    let system = AndroidTextSystem::open(&phone("bare", &[plain(ROBOTO)]), "th-TH");
    let (layout, families) = lay_out(&system, "a\u{e01}", 400.);
    assert_eq!((boxes(&layout), families), (1, vec!["Roboto".to_owned()]));
}

#[test]
fn a_letter_without_a_font_opens_nothing() {
    let folder = phone("absent", &[plain(ROBOTO), plain(("MakerIcons.ttf", "Maker Icons", &['\u{e000}'..='\u{e100}'])), plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI))]);
    let system = AndroidTextSystem::open(&folder, "en-US");
    for _ in 0..2 {
        assert_eq!(boxes(&lay_out(&system, "\u{e001}\u{16a0}", 400.).0), 2);
    }
    assert_eq!(system.all_font_names(), ["Roboto"]);
    assert_eq!(boxes(&lay_out(&system, "\u{e01}\u{e001}", 400.).0), 1);
}

#[test]
fn a_font_of_the_app_shows_a_letter_that_was_absent() {
    let system = AndroidTextSystem::open(&phone("own", &[plain(ROBOTO)]), "en-US");
    assert_eq!(boxes(&lay_out(&system, "\u{e01}", 400.).0), 1);
    system.add_fonts(vec![font_file("App Thai", THAI, 400, 0).into()]).unwrap();
    let (layout, families) = lay_out(&system, "\u{e01}", 400.);
    assert_eq!((boxes(&layout), families), (0, vec!["App Thai".to_owned()]));
}

#[test]
fn the_main_thread_opens_nothing_and_shows_the_texts_again_once() {
    let folder = phone("main", &[plain(ROBOTO), plain(("NotoSansHebrew-Regular.ttf", "Noto Sans Hebrew", HEBREW)), plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI))]);
    let system = Arc::new(AndroidTextSystem::open(&folder, "en-US"));
    let cx = TestAppContext::builder().with_text_system(system.clone()).build();
    let shown_again = Rc::new(Cell::new(0));
    let count = shown_again.clone();
    cx.update(|cx| follow(cx, system.clone(), move |_| count.set(count.get() + 1)));

    let texts = ["\u{e01}\u{e02}", "\u{e03}", "\u{5d0}"];
    for text in texts {
        assert_eq!(boxes(&lay_out(&system, text, 400.).0), text.chars().count());
    }
    assert_eq!(system.all_font_names(), ["Roboto"]);
    cx.run_until_parked();
    assert_eq!(shown_again.get(), 1);
    for text in texts {
        assert_eq!(boxes(&lay_out(&system, text, 400.).0), 0);
    }

    for _ in 0..3 {
        assert_eq!(boxes(&lay_out(&system, "\u{16a0}\u{e01}", 400.).0), 1);
        cx.run_until_parked();
    }
    assert_eq!(shown_again.get(), 1);
}

#[test]
fn a_style_that_starts_inside_a_letter_asks_for_its_fonts_once() {
    let files =
        [plain(ROBOTO), plain(("NotoSansAdlam-VF.ttf", "Noto Sans Adlam", &['\u{1e900}'..='\u{1e95f}'])), ("NotoSansCJK-Regular.ttc", collection(&["Noto Sans CJK JP"], &['\u{3041}'..='\u{30ff}']))];
    let folder = phone("inside", &files);
    for (mark, expected) in [("\u{3099}", 0), ("\u{332}", 1)] {
        let system = Arc::new(AndroidTextSystem::open(&folder, "en-US"));
        let cx = TestAppContext::builder().with_text_system(system.clone()).build();
        let shown_again = Rc::new(Cell::new(0));
        let count = shown_again.clone();
        cx.update(|cx| follow(cx, system.clone(), move |_| count.set(count.get() + 1)));
        let run = |len, weight| FontRun { len, font_id: system.font_id(&Font { weight, ..font("Roboto") }).unwrap() };
        let runs = [run("\u{304b}".len(), FontWeight::NORMAL), run(mark.len(), FontWeight::BOLD)];
        let mut left = Vec::new();
        for _ in 0..4 {
            left.push(boxes(&system.layout_line(&format!("\u{304b}{mark}"), px(16.), &runs)));
            cx.run_until_parked();
        }
        assert_eq!((left, shown_again.get()), (vec![2, expected, expected, expected], 1), "{mark:?}");
    }
}

#[test]
fn another_thread_gets_the_font_at_once() {
    let folder = phone("thread", &[plain(ROBOTO), plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI))]);
    let system = Arc::new(AndroidTextSystem::open(&folder, "en-US"));
    let cx = TestAppContext::builder().with_text_system(system.clone()).build();
    let shown_again = Rc::new(Cell::new(0));
    let count = shown_again.clone();
    cx.update(|cx| follow(cx, system.clone(), move |_| count.set(count.get() + 1)));
    let boxes_of = |system: &AndroidTextSystem| boxes(&lay_out(system, "\u{e01}", 400.).0);

    assert_eq!(boxes_of(&system), 1);
    let measured = system.clone();
    assert_eq!(thread::spawn(move || boxes_of(&measured)).join().unwrap(), 0);
    assert_eq!(boxes_of(&system), 0);
    cx.run_until_parked();
    assert_eq!(shown_again.get(), 1);
}

#[test]
fn the_order_of_the_texts_does_not_change_their_fonts() {
    let danda = '\u{964}'..='\u{965}';
    let comma = '\u{60c}'..='\u{60c}';
    let star = '\u{2605}'..='\u{2605}';
    let folder = phone(
        "order",
        &[
            plain(ROBOTO),
            plain(("NotoNaskhArabic-Regular.ttf", "Noto Naskh Arabic", &[comma.clone(), '\u{620}'..='\u{669}'])),
            plain(("NotoSansBengali-VF.ttf", "Noto Sans Bengali", &[danda.clone(), '\u{985}'..='\u{9b9}'])),
            ("NotoSansCJK-Regular.ttc", collection(&["Noto Sans CJK JP"], &[star.clone(), '\u{3001}'..='\u{9fff}'])),
            plain(("NotoSansDevanagari-VF.ttf", "Noto Sans Devanagari", &['\u{905}'..='\u{939}', danda])),
            plain(("NotoSansMongolian-Regular.ttf", "Noto Sans Mongolian", &['\u{1820}'..='\u{1842}', '\u{3001}'..='\u{3002}'])),
            plain(("NotoSansSymbols-Regular-Subsetted.ttf", "Noto Sans Symbols", &['\u{2318}'..='\u{2318}', star])),
            plain(("NotoSansSyriacEastern-Regular.ttf", "Noto Sans Syriac Eastern", &[comma, '\u{710}'..='\u{74a}'])),
        ],
    );
    let texts = [
        ("\u{628}\u{60c}", "Noto Naskh Arabic"),
        ("\u{712}\u{60c}", "Noto Sans Syriac Eastern"),
        ("\u{60c}", "Noto Naskh Arabic"),
        ("\u{995}\u{964}", "Noto Sans Bengali"),
        ("\u{915}\u{964}", "Noto Sans Devanagari"),
        ("\u{964}", "Noto Sans Bengali"),
        ("\u{65e5}\u{2605}", "Noto Sans CJK JP"),
        ("\u{2318}\u{2605}", "Noto Sans Symbols"),
        ("\u{2605}", "Noto Sans CJK JP"),
        ("\u{1820}\u{3002}", "Noto Sans Mongolian"),
        ("\u{3002}", "Noto Sans CJK JP"),
    ];
    let mut random = 0x2545_f491_4f6c_dd1d_u64;
    for _ in 0..40 {
        let mut order: Vec<usize> = (0..texts.len()).collect();
        for last in (1..order.len()).rev() {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            order.swap(last, (random % (last as u64 + 1)) as usize);
        }
        let system = Arc::new(AndroidTextSystem::open(&folder, "en-US"));
        let cx = TestAppContext::builder().with_text_system(system.clone()).build();
        let found = Rc::new(RefCell::new(Vec::new()));
        let told = found.clone();
        cx.update(|cx| follow(cx, system.clone(), move |letters| told.borrow_mut().extend_from_slice(letters)));
        let mut shown = [const { None }; 11];
        for &index in &order {
            shown[index] = Some(lay_out(&system, texts[index].0, 400.));
            cx.run_until_parked();
            for letter in found.take() {
                for (shown, (text, _)) in shown.iter_mut().zip(&texts).filter(|(shown, (text, _))| shown.is_some() && text.contains(&letter)) {
                    *shown = Some(lay_out(&system, text, 400.));
                }
            }
        }
        for (shown, (text, family)) in shown.into_iter().zip(&texts) {
            let (layout, families) = shown.unwrap();
            assert_eq!((boxes(&layout), families), (0, vec![family.to_string()]), "{text} after {order:?}");
        }
    }
}

#[test]
fn a_letter_that_comes_while_another_font_is_opened_is_not_forgotten() {
    let folder = phone("while", &[plain(ROBOTO), plain(("NotoSansHebrew-Regular.ttf", "Noto Sans Hebrew", HEBREW)), plain(("NotoSansThai-Regular.ttf", "Noto Sans Thai", THAI))]);
    for steps in 0..20 {
        let system = Arc::new(AndroidTextSystem::open(&folder, "en-US"));
        let cx = TestAppContext::builder().with_text_system(system.clone()).build();
        let found = Rc::new(RefCell::new(Vec::new()));
        let told = found.clone();
        cx.update(|cx| follow(cx, system.clone(), move |letters| told.borrow_mut().extend_from_slice(letters)));
        cx.run_until_parked();
        lay_out(&system, "\u{e01}", 400.);
        for _ in 0..steps {
            cx.tick();
        }
        let is_shown = boxes(&lay_out(&system, "\u{5d0}", 400.).0) == 0;
        cx.run_until_parked();
        let mut found = found.take();
        found.sort();
        assert!(!is_shown && found == ["\u{5d0}", "\u{e01}"], "after {steps} steps: {found:?}");
    }
}
