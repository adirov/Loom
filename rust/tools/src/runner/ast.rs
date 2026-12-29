use crate::{
    arguments::{Arguments, OPTIONS},
    docs::quote,
    files, json,
    protocol::Fields,
    repair::Change,
};
use loom_compiler::Options;
use std::{fs, io::Write, path::Path};

pub use loom_compiler::edit::{apply, restore};

type Result<T> = std::result::Result<T, String>;

pub fn command(args: &[String]) -> Result<String> {
    let mut allowed = OPTIONS.to_vec();
    allowed.push("--output");
    let args = Arguments::parse("ast", args, &allowed, &[])?;
    args.require("ast", 2..=2)?;
    let config = args.environment()?.discover_repository()?;
    let file = files::screen(config.root.as_deref(), args.words[0])
        .ok_or_else(|| format!("screen or path not found: {}", args.words[0]))?;
    let base = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let input = json::parse(args.words[1]).ok_or("Invalid JSON")?;
    let edits = input.as_list().ok_or("Expected structural operations")?;
    if edits.is_empty() || edits.iter().any(|op| op.string("op").is_none()) {
        return Err("Expected structural operations".into());
    }
    let source = apply(base.strip_prefix('\u{feff}').unwrap_or(&base), edits)?;
    let env = &config.env;
    let libraries = super::registry(&file, env)?;
    let root = files::module_root(&file);
    let resolve = |name: &str, from: Option<&str>| env.resolve(root, name, from);
    let options = Options {
        libraries: &libraries,
        trust: env.trust,
        prelude: env.prelude.as_ref(),
        resolver: Some(&resolve),
        source_id: file.to_str(),
        lints: false,
        pixels: false,
    };
    files::compile_file(&source, &options, false).map_err(|e| e.to_string())?;
    let change = Change::new(&file, base, source);
    if let Some(output) = args.values.get("--output") {
        let target = Path::new(output);
        let in_place = target.canonicalize().is_ok_and(|p| p == file) && !target.is_symlink();
        if target.extension().is_none_or(|s| s != "loom")
            || (!in_place && target.symlink_metadata().is_ok())
        {
            return Err("Choose a new .loom file or the original screen".into());
        }
        if !fs::read(&file).is_ok_and(|v| v == change.before.as_bytes()) {
            return Err("The screen changed".into());
        }
        if in_place {
            change.write(file.parent().unwrap())?;
        } else {
            let mut f = fs::File::create_new(target).map_err(|e| e.to_string())?;
            if let Err(error) = f.write_all(change.after.as_bytes()) {
                drop(f);
                let _ = fs::remove_file(target);
                return Err(error.to_string());
            }
        }
    }
    Ok(if args.json {
        format!(
            r#"{{"diff":{},"ok":true,"source":{}}}"#,
            quote(&change.diff),
            quote(&change.after)
        )
    } else {
        let mut text = change.diff;
        if text.ends_with('\n') {
            text.pop();
        }
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;

    #[test]
    fn edit_compiles_before_writing_and_protects_other_files() {
        let root = std::env::temp_dir().join(format!("loom-ast-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("card.loom");
        let base = "VStack {\n    Text(\"Hello\").id(\"title\")\n}\n";
        fs::write(&path, base).unwrap();
        fs::write(root.join("other.loom"), "Text(\"Other\")\n").unwrap();
        let run = |edits: &str, out: &str| {
            let mut args = vec![path.display().to_string(), edits.to_owned()];
            if out.is_empty() {
                args.push("--json".into())
            } else {
                args.extend(["--output".into(), root.join(out).display().to_string()])
            }
            command(&args)
        };
        let add = r#"[{"op":"addModifier","element":"title","value":"padding(8)"}]"#;
        let dry = json::parse(&run(add, "").unwrap()).unwrap();
        assert_eq!(dry.field("ok"), &Value::Bool(true));
        assert!(dry.string("source").unwrap().contains(".padding(8)"));
        assert!(dry.string("diff").unwrap().contains("padding(8)"));
        assert_eq!(fs::read_to_string(&path).unwrap(), base);
        let diff = run(&add.replace('8', "12"), "edited.loom").unwrap();
        assert!(diff.contains("padding(12)"));
        assert!(
            fs::read_to_string(root.join("edited.loom"))
                .unwrap()
                .contains(".padding(12)")
        );
        for out in ["other.loom", "out.txt"] {
            assert_eq!(
                run(add, out).unwrap_err(),
                "Choose a new .loom file or the original screen"
            )
        }
        assert!(
            run(
                r#"[{"op":"replace","element":"title","value":"MissingView()"}]"#,
                "never.loom"
            )
            .is_err()
        );
        assert!(!root.join("never.loom").exists());
        assert_eq!(
            run(
                r#"[{"op":"restore","element":"title","prior":"Text(\"Hi\")"}]"#,
                ""
            )
            .unwrap_err(),
            "Invalid structural edit"
        );
        assert_eq!(run("[]", "").unwrap_err(), "Expected structural operations");
        run(&add.replace('8', "6"), "card.loom").unwrap();
        assert!(fs::read_to_string(path).unwrap().contains(".padding(6)"));
        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn long_windows_diff_stops_at_line_limit() {
        let old: String = (1..=200).map(|n| format!("Text(\"{n}\")\r\n")).collect();
        let new = old.replace("Text", "Label");
        let diff = crate::diff::short(&old, &new, "screen.loom");
        assert!(diff.ends_with("more diff lines"));
        assert_eq!(diff.split('\n').count(), 81)
    }

    #[test]
    fn edit_compiles_with_local_svg_assets_and_rejects_missing_svg() {
        let root = std::env::temp_dir().join(format!("loom-ast-assets-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("card.loom");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16"/></svg>"#;
        fs::write(root.join("icon.svg"), svg).unwrap();
        fs::write(&path, "VStack {\n    Svg(\"icon.svg\").id(\"icon\")\n}\n").unwrap();
        let out = root.join("edited.loom");
        let diff = command(&[
            path.display().to_string(),
            r#"[{"op":"addModifier","element":"icon","value":"padding(4)"}]"#.into(),
            "--output".into(),
            out.display().to_string(),
        ])
        .unwrap();
        assert!(diff.contains("padding(4)"));
        assert!(fs::read_to_string(&out).unwrap().contains(".padding(4)"));

        let missing_out = root.join("never.loom");
        let err = command(&[
            path.display().to_string(),
            r#"[{"op":"set","element":"icon","parameter":"0","value":"\"missing.svg\""}]"#.into(),
            "--output".into(),
            missing_out.display().to_string(),
        ])
        .unwrap_err();
        assert!(err.contains("missing.svg"), "{err}");
        assert!(!missing_out.exists());

        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn edit_preserves_single_bom_for_json_output_and_in_place() {
        let root = std::env::temp_dir().join(format!("loom-ast-bom-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("card.loom");
        let base = "\u{feff}VStack {\n    Text(\"Hello\").id(\"title\")\n}\n";
        fs::write(&path, base).unwrap();

        let add = r#"[{"op":"addModifier","element":"title","value":"padding(8)"}]"#;
        let dry = json::parse(
            &command(&[path.display().to_string(), add.into(), "--json".into()]).unwrap(),
        )
        .unwrap();
        let source = dry.string("source").unwrap();
        let dry_diff = dry.string("diff").unwrap();
        assert!(source.starts_with('\u{feff}'));
        assert!(!source.starts_with("\u{feff}\u{feff}"));
        assert!(source.contains(".padding(8)"));
        assert!(!dry_diff.contains('\u{feff}'));
        assert!(!dry_diff.contains("-VStack {"));
        assert!(dry_diff.contains("-    Text(\"Hello\").id(\"title\")"));
        assert!(dry_diff.contains("+    Text(\"Hello\").id(\"title\").padding(8)"));
        assert_eq!(fs::read_to_string(&path).unwrap(), base);

        let out = root.join("edited.loom");
        let out_diff = command(&[
            path.display().to_string(),
            add.replace('8', "12"),
            "--output".into(),
            out.display().to_string(),
        ])
        .unwrap();
        let written = fs::read_to_string(&out).unwrap();
        assert!(written.starts_with('\u{feff}'));
        assert!(!written.starts_with("\u{feff}\u{feff}"));
        assert!(written.contains(".padding(12)"));
        assert!(!out_diff.contains('\u{feff}'));
        assert!(!out_diff.contains("-VStack {"));
        assert!(out_diff.contains("+    Text(\"Hello\").id(\"title\").padding(12)"));

        let in_place_diff = command(&[
            path.display().to_string(),
            add.replace('8', "6"),
            "--output".into(),
            path.display().to_string(),
        ])
        .unwrap();
        let updated = fs::read_to_string(&path).unwrap();
        assert!(updated.starts_with('\u{feff}'));
        assert!(!updated.starts_with("\u{feff}\u{feff}"));
        assert!(updated.contains(".padding(6)"));
        assert!(!in_place_diff.contains('\u{feff}'));
        assert!(!in_place_diff.contains("-VStack {"));
        assert!(in_place_diff.contains("+    Text(\"Hello\").id(\"title\").padding(6)"));

        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn unicode_and_sequential_edits_recompute_spans() {
        let source = "VStack {\n    Text(\"🐝\")\n    Text(\"Hi\").id(\"title\")\n}\n";
        let edits=json::parse(r#"[{"op":"set","element":"title","parameter":"0","value":"\"Changed\""},{"op":"wrap","element":"title","container":"HStack"},{"op":"addModifier","element":"title","value":"padding(3)"}]"#).unwrap();
        let after = apply(source, edits.as_list().unwrap()).unwrap();
        assert_eq!(
            after,
            "VStack {\n    Text(\"🐝\")\n    HStack {\n        Text(\"Changed\").id(\"title\").padding(3)\n    }\n}\n"
        )
    }
}
