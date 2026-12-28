#[allow(dead_code)]
#[path = "../examples/compare/main.rs"]
mod compare;

use std::fmt::Write as _;

fn noise(seed: u64, count: usize) -> Vec<f64> {
    let mut state = seed;
    let next = |_| {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (state >> 58) as f64 - 9.0
    };
    (0..count).map(next).collect()
}

fn numbers(item: &str) -> Vec<f64> {
    let count = |text: &str| text.parse::<usize>().expect("count");
    let number = |text: &str| text.parse::<f64>().expect("number");
    if let Some((first, end)) = item.split_once("..") {
        return (count(first)..count(end)).map(|index| index as f64).collect();
    }
    match item.split_once('*') {
        Some((seed, times)) if seed.starts_with('~') => noise(count(&seed[1..]) as u64, count(times)),
        Some((value, times)) => vec![number(value); count(times)],
        None => vec![number(item)],
    }
}

fn whole(word: &str) -> String {
    let Some(list) = word.strip_prefix("n:") else { return word.into() };
    list.split(',').flat_map(numbers).fold(String::from("n"), |mut hex, number| {
        write!(hex, "{:016x}", number.to_bits()).expect("write");
        hex
    })
}

fn short(answer: &str) -> String {
    let mix = |hash: u64, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    format!("{:016x}", answer.bytes().fold(0xcbf29ce484222325, mix))
}

fn is_near(rust: &str, swift: &str) -> bool {
    let bits = |word: &str| (word.len() == 16).then(|| u64::from_str_radix(word, 16).ok()).flatten();
    let same = |(rust, swift): (&str, &str)| {
        rust == swift || bits(rust).zip(bits(swift)).is_some_and(|(rust, swift)| rust.abs_diff(swift) <= 8)
    };
    rust.split(' ').count() == swift.split(' ').count() && rust.split(' ').zip(swift.split(' ')).all(same)
}

fn nan_spelling(answers: &str) -> &str {
    let Some((other, variants)) = answers.split_once(' ') else { return answers };
    let (windows, apple) = variants.split_once(' ').expect("Windows and Apple answers");
    if cfg!(windows) {
        windows
    } else if cfg!(target_vendor = "apple") {
        apple
    } else {
        other
    }
}

#[test]
fn answers_are_the_ones_that_swift_gave() {
    let recorded = include_str!("recorded.txt").lines().map(|line| line.rsplit_once(" = ").expect("answer"));
    let cases = recorded.clone().map(|(case, _)| case.split(' ').map(whole).collect::<Vec<_>>().join(" "));
    let answers = compare::answers(&cases.collect::<Vec<_>>().join("\n"));
    assert_eq!(answers.lines().count(), recorded.clone().count());
    let rounded: Vec<_> =
        include_str!("rounded.txt").lines().map(|line| line.split_once(' ').expect("answer")).collect();
    assert!(rounded.iter().all(|(key, swift)| short(swift) == *key));
    for ((case, swift), rust) in recorded.zip(answers.lines()) {
        // Windows rounds sines and cosines in the last bits differently
        if cfg!(windows) && rounded.iter().any(|(key, answer)| *key == swift && is_near(rust, answer)) {
            continue;
        }
        assert_eq!(short(rust), nan_spelling(swift), "{case}\n{rust}");
    }
}
