//! Runs the theme export cases from `rust/tools/proof/theme_export.py` through `loom_tools::theme_export`.
//! Usage: theme_export <cases.json> <output directory>

use loom_tools::{Record, Value, json, theme_export as te};
use std::{cell::RefCell, fs, path::Path};

fn record(value: &Value) -> &Record {
    value.as_record().expect("object")
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value
        .as_record()
        .and_then(|r| r.get(key))
        .and_then(Value::as_str)
        .expect(key)
}

fn dump(raw: &Record) -> String {
    let Some(d) = te::decode(raw) else {
        return "nil".into();
    };
    let colors: Vec<String> = d
        .colors
        .iter()
        .map(|(key, (rgb, alpha))| format!("{key}={rgb:06x}:{}", (alpha * 255.0).round() as i64))
        .collect();
    let fonts = match &d.fonts {
        None => "none".to_string(),
        Some(fonts) => fonts
            .iter()
            .map(|(key, (size, weight))| format!("{key}={:016x}:{weight}", size.to_bits()))
            .collect::<Vec<_>>()
            .join(" "),
    };
    format!(
        "colors[{}] fonts[{}] dark={}",
        colors.join(" "),
        fonts,
        d.is_dark
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let bytes = fs::read(&args[1]).expect("cases file");
    let cases = json::read(&bytes, 1 << 20, 64, false).expect("valid cases");
    let out_root = Path::new(&args[2]);
    let mut report = String::new();
    for case in cases.as_list().expect("case list") {
        let name = string(case, "name");
        let case = record(case);
        report += &format!("case {name}\n");
        for point in case.get("hex").and_then(Value::as_list).unwrap_or(&[]) {
            let values: Vec<f64> = point
                .as_list()
                .unwrap()
                .iter()
                .map(|v| v.as_double().unwrap())
                .collect();
            report += &format!("hex {}\n", te::hex(&values).unwrap_or_else(|| "nil".into()));
        }
        for raw in case.get("decode").and_then(Value::as_list).unwrap_or(&[]) {
            report += &format!("decode {}\n", dump(record(raw)));
        }
        if let Some(ordering) = case.get("ordering").and_then(Value::as_record) {
            let names: Vec<String> = te::ordered_payloads(ordering)
                .into_iter()
                .map(|(n, _)| n)
                .collect();
            report += &format!("ordering {}\n", names.join(","));
        }
        let themes: Vec<(String, Record)> = case
            .get("themes")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .map(|t| {
                (
                    string(t, "name").to_string(),
                    record(t.as_record().unwrap().get("payload").unwrap()).clone(),
                )
            })
            .collect();
        let images: Vec<String> = case
            .get("images")
            .and_then(Value::as_list)
            .unwrap_or(&[])
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let png_map = case.get("png").and_then(Value::as_record);
        let requests = RefCell::new(Vec::<String>::new());
        let closure = |image: &str| {
            requests.borrow_mut().push(image.to_string());
            png_map
                .and_then(|map| map.get(image))
                .and_then(Value::as_str)
                .map(|s| s.as_bytes().to_vec())
        };
        let png: Option<&dyn Fn(&str) -> Option<Vec<u8>>> = if png_map.is_some() {
            Some(&closure)
        } else {
            None
        };
        let directory = out_root.join(name);
        fs::create_dir_all(&directory).unwrap();
        te::export(&themes, &directory, &images, png);
        report += &format!("requests1 {}\n", requests.borrow().join(","));
        requests.borrow_mut().clear();
        te::export(&themes, &directory, &images, png);
        report += &format!("requests2 {}\n", requests.borrow().join(","));
        report += &format!(
            "images {}\n",
            te::exported_image_names(&directory).join(",")
        );
        let found: Vec<String> = te::themes(&directory).into_iter().map(|(n, _)| n).collect();
        report += &format!("themes-in {}\n", found.join(","));
    }
    print!("{report}");
}
