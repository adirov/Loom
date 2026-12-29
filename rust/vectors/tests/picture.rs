use loom_vectors::table::{self, Entry, MAX_ENTRIES, Scaling, Table, TableIndex, scaling_of_svg};
use loom_vectors::vector::{Gradient, Limits, Node, Picture};
use loom_vectors::vector_effect::{VectorEffect, VectorShadow};

fn triangle() -> Picture<'static> {
    let shape = Node { end: 2, verb_count: 4, ..Node::default() };
    Picture {
        width: 24.0,
        height: 24.0,
        view_box: [0.0, 0.0, 24.0, 24.0],
        verbs: vec![0, 1, 1, 4].into(),
        points: [1.0, 2.0, 20.0, 2.0, 10.0, 22.0].into_iter().collect(),
        nodes: vec![Node { is_group: true, end: 2, effect: 0, ..Node::default() }, shape].into(),
        effects: vec![VectorEffect {
            blur: 1.5,
            shadows: vec![VectorShadow { dx: -2.0, dy: 3.0, color: 0x1234_5678, ..VectorShadow::default() }],
            ..VectorEffect::default()
        }]
        .into(),
        ..Picture::default()
    }
}

#[test]
fn a_picture_is_the_same_after_writing_and_reading() {
    let bytes = triangle().encode();
    let picture = Picture::decode(&bytes, &Limits::SKIN_ICON).unwrap();
    assert_eq!(picture, triangle());
    assert_eq!(picture.encode(), bytes);
}

#[test]
fn every_shortened_picture_is_refused() {
    let bytes = triangle().encode();
    for end in 0..bytes.len() {
        assert!(Picture::decode(&bytes[..end], &Limits::APP).is_err(), "{end}");
    }
    let error = Picture::decode(&[&bytes[..], &[0]].concat(), &Limits::APP).unwrap_err();
    assert_eq!(error.to_string(), format!("loom decode error at {}: trailing bytes", bytes.len()));
}

#[test]
fn limits_of_untrusted_pictures_stay() {
    let mut picture = triangle();
    picture.nodes = (1..=2_001).map(|end| Node { end, ..Node::default() }).collect();
    picture.effects.to_mut().clear();
    assert_eq!(picture.validate(&Limits::APP), Ok(()));
    assert_eq!(picture.validate(&Limits::UNTRUSTED), Err("too many elements"));
}

#[test]
fn a_picture_may_use_all_of_a_limit() {
    let with = |change: &dyn Fn(&mut Picture<'static>)| {
        let mut picture = triangle();
        change(&mut picture);
        picture.validate(&Limits { max_points: 6, ..Limits::APP })
    };
    let shapes = |count| {
        move |picture: &mut Picture<'static>| {
            picture.nodes = (1..=count).map(|end| Node { end, verb_count: 4, ..Node::default() }).collect();
        }
    };
    assert_eq!(with(&shapes(3)), Ok(()));
    assert_eq!(with(&shapes(4)), Err("too many path references"));
    assert_eq!(with(&|picture| picture.align = 9), Ok(()));
    assert_eq!(with(&|picture| picture.align = 10), Err("bad alignment"));
    let stops = |second| {
        move |picture: &mut Picture<'static>| {
            let stops = vec![(0.5, 1), (second, 2)];
            let coordinates = [0.0; 6];
            picture.gradients =
                vec![Gradient { is_radial: false, is_user_space: false, spread: 0, transform: -1, coordinates, stops }]
                    .into();
        }
    };
    assert_eq!(with(&stops(0.5)), Ok(()));
    assert_eq!(with(&stops(0.4)), Err("bad gradient offset"));
}

#[test]
fn a_table_finds_its_pictures_by_name() {
    let picture = triangle().encode();
    let entry = |name, scaling| Entry { name, scaling, picture: &picture };
    let bytes = table::encode(&[entry("small-1.dot", Scaling::Raster), entry("Icon_Check", Scaling::Vector)]).unwrap();
    let table = Table::open(bytes.clone(), Limits::APP).unwrap();
    assert_eq!(table.names(), ["Icon_Check", "small-1.dot"]);
    assert_eq!(table.scaling("small-1.dot"), Some(Scaling::Raster));
    assert_eq!(table.picture("Icon_Check"), Some(triangle()));
    assert_eq!(table.picture("Icon_Missing"), None);
    for end in 0..bytes.len() {
        assert!(Table::open(bytes[..end].into(), Limits::APP).is_err(), "{end}");
    }
    let same = [entry("a", Scaling::Vector), entry("a", Scaling::Vector)];
    assert_eq!(table::encode(&same).unwrap_err(), "duplicate vector name a");
    assert_eq!(table::encode(&[entry("../a", Scaling::Vector)]).unwrap_err(), "bad vector name ../a");
    let long = "x".repeat(129);
    assert!(table::encode(&[entry(&long[1..], Scaling::Vector)]).is_ok());
    assert!(table::encode(&[entry(&long, Scaling::Vector)]).is_err());
}

#[test]
fn scaling_comes_from_the_root_element() {
    for (text, scaling) in [
        ("<svg data-loom-scaling = 'raster' width=\"4\"></svg>", Some(Scaling::Raster)),
        ("<svg width='a \" b' data-loom-scaling='raster'></svg>", Some(Scaling::Raster)),
        ("<!-- <svg data-loom-scaling=\"raster\"> --> <svg></svg>", Some(Scaling::Vector)),
        ("<svg><g data-loom-scaling=\"raster\"/></svg>", Some(Scaling::Vector)),
        ("<!DOCTYPE svg [[ ]><svg> ]><svg data-loom-scaling=\"raster\"></svg>", Some(Scaling::Raster)),
        ("<svg data-loom-scaling=\"bitmap\"></svg>", None),
        ("<svg data-loom-scaling=\"raster></svg>", None),
    ] {
        assert_eq!(scaling_of_svg(text), scaling, "{text}");
    }
}

#[test]
fn a_table_remembers_pictures_and_refusals() {
    let picture = triangle().encode();
    let broken = [&picture[..], &[0]].concat();
    let names: Vec<_> = (0..1000).map(|number| format!("icon.{number}")).collect();
    let entry = |(place, name)| {
        let picture = if place % 7 == 0 { &broken } else { &picture };
        Entry { name, scaling: Scaling::Vector, picture }
    };
    let entries: Vec<_> = names.iter().map(String::as_str).enumerate().map(entry).collect();
    let table = Table::open(table::encode(&entries).unwrap(), Limits::APP).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..3 {
                    for (place, name) in names.iter().enumerate() {
                        assert_eq!(table.picture(name), (place % 7 != 0).then(triangle), "{name}");
                    }
                }
            });
        }
    });
}

#[test]
fn a_byte_order_mark_does_not_belong_to_a_name() {
    let picture = triangle().encode();
    let entry = |name| Entry { name, scaling: Scaling::Vector, picture: &picture };
    let mut bytes = table::encode(&[entry("abcd")]).unwrap();
    bytes[9..12].copy_from_slice("\u{feff}".as_bytes());
    let table = Table::open(bytes, Limits::APP).unwrap();
    assert_eq!(table.names(), ["d"]);
    assert!(table.contains("d") && !table.contains("\u{feff}d"));
}

#[test]
fn table_index_handles_empty_max_and_damaged_inputs() {
    let empty = table::encode(&[]).unwrap();
    let index = TableIndex::open(&empty).unwrap();
    assert_eq!(index.len(), 0);
    assert!(index.is_empty());
    assert!(index.names(&empty).is_empty());
    assert!(!index.contains(&empty, "a"));

    let picture = triangle().encode();
    let names: Vec<_> = (0..MAX_ENTRIES).map(|i| format!("i{i:05}")).collect();
    let entries: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| Entry {
            name,
            scaling: if i % 2 == 0 { Scaling::Vector } else { Scaling::Raster },
            picture: &picture,
        })
        .collect();
    let full = table::encode(&entries).unwrap();
    let full_index = TableIndex::open(&full).unwrap();
    assert_eq!(full_index.len(), MAX_ENTRIES);
    assert_eq!(full_index.names(&full).len(), MAX_ENTRIES);
    for (i, name) in names.iter().enumerate() {
        let place = full_index.find(&full, name).unwrap();
        let (scaling, start, length) = full_index.entry_span(&full, place).unwrap();
        assert_eq!(scaling, (i % 2) as u8);
        assert_eq!(&full[start as usize..start as usize + length as usize], picture.as_slice());
    }
    assert!(full_index.entry_span(&[], 0).is_none());
    assert!(full_index.find(&[], "i00000").is_none());

    let mut overflow = entries;
    overflow.push(Entry { name: "extra", scaling: Scaling::Vector, picture: &picture });
    assert_eq!(table::encode(&overflow).unwrap_err(), format!("more than {MAX_ENTRIES} vectors"));

    let mut state: u64 = 0x5eed_3954;
    for _ in 0..256 {
        let mut random = vec![0u8; 64];
        for byte in &mut random {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            *byte = (state >> 56) as u8;
        }
        assert!(TableIndex::open(&random).is_err());
    }
}
