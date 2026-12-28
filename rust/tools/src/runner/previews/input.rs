use crate::{
    Value,
    profile::Profile,
    protocol::{Fields, object},
};

const MAX_EDITS: usize = 64;

pub(super) fn edit(source: &str, changes: &[Value]) -> Result<String, String> {
    if changes.len() > MAX_EDITS {
        return Err(
            "at most 64 edits at a time; send the whole source with loom_write_screen instead"
                .into(),
        );
    }

    let mut current = source.to_owned();
    for (index, change) in changes.iter().enumerate() {
        let fields = change
            .as_record()
            .ok_or_else(|| format!("edit {} must be an object", index + 1))?;
        if let Some(operation) = change.string("op") {
            if operation == "restore"
                || fields.values().iter().any(|value| value.as_str().is_none())
            {
                return Err("Invalid structural edit".into());
            }
            current = crate::runner::ast::apply(&current, std::slice::from_ref(change))?;
            continue;
        }

        let old = change
            .string("old")
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("edit {} has no old text", index + 1))?;
        let new = change.string("new").unwrap_or("");
        let position = current.find(old).ok_or_else(|| {
            format!(
                "edit {}: old text is not in the screen; copy it exactly from loom_read_screen, including spaces",
                index + 1
            )
        })?;
        let next = position + old.chars().next().map_or(0, char::len_utf8);
        if current[next..].contains(old) {
            return Err(format!(
                "edit {}: old text occurs more than once; include more of the surrounding lines",
                index + 1
            ));
        }

        if old.chars().next().is_some_and(char::is_uppercase)
            && new.chars().next().is_some_and(char::is_uppercase)
        {
            let offset = current[..position].encode_utf16().count();
            let structural = object([
                ("op", Value::string("replace")),
                ("offset", Value::string(&offset.to_string())),
                ("old", Value::string(old)),
                ("value", Value::string(new)),
            ]);
            if let Ok(replacement) =
                crate::runner::ast::apply(&current, std::slice::from_ref(&structural))
            {
                current = replacement;
                continue;
            }
        }

        current.replace_range(position..position + old.len(), new);
    }

    if current == source {
        return Err("the edits change nothing".into());
    }
    Ok(current)
}

pub(super) fn component(profile: Option<&Profile>, name: &str) -> Result<String, String> {
    let contract = profile
        .and_then(|profile| profile.contracts.get(name))
        .ok_or_else(|| format!("Unknown contract sample {name}"))?;
    let component = contract
        .string("name")
        .filter(|component| !component.is_empty())
        .ok_or_else(|| format!("Invalid contract sample {name}"))?;
    let sample = contract
        .string("sample")
        .ok_or_else(|| format!("Invalid contract sample {name}"))?;
    crate::runner::contracts::probe_component(component, sample).map(|(source, _)| source)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row<const N: usize>(fields: [(&'static str, Value); N]) -> Value {
        object(fields)
    }

    #[test]
    fn applies_text_edits_in_order() {
        let edits = [
            row([
                ("old", Value::string("before")),
                ("new", Value::string("after")),
            ]),
            row([
                ("old", Value::string("caption")),
                ("new", Value::string("title")),
            ]),
        ];
        assert_eq!(
            edit("Text(\"before\").id(\"caption\")", &edits).unwrap(),
            "Text(\"after\").id(\"title\")"
        );
    }

    #[test]
    fn prefers_a_structural_replacement_for_uppercase_views() {
        let edits = [row([
            ("old", Value::string("Text(\"old\")")),
            ("new", Value::string("Text(\"new\")")),
        ])];
        assert_eq!(edit("Text(\"old\")", &edits).unwrap(), "Text(\"new\")");
    }

    #[test]
    fn component_contract_probe_is_bare_and_declares_sample_state() {
        let contract = row([
            ("name", Value::string("Badge")),
            ("sample", Value::string("title: $label")),
        ]);
        let mut contracts = crate::catalog::Catalog::new();
        contracts.insert("Badge".into(), contract);
        let profile = Profile {
            name: "test".into(),
            prelude: None,
            prelude_path: None,
            reference_prelude: None,
            prelude_docs: None,
            docs: Default::default(),
            modules: Default::default(),
            module_paths: Default::default(),
            icons: None,
            contracts,
            libraries: Vec::new(),
            theme_directory: None,
        };
        assert_eq!(
            component(Some(&profile), "Badge").unwrap(),
            "state label = \"\"\nBadge(title: $label)"
        );
    }

    #[test]
    fn rejects_ambiguous_text_edits() {
        let overlap = row([("old", Value::string("aa")), ("new", Value::string("z"))]);
        assert!(
            edit("Text(\"aaa\")", &[overlap])
                .unwrap_err()
                .contains("more than once")
        );
        let repeated = row([
            ("old", Value::string("item")),
            ("new", Value::string("row")),
        ]);
        assert!(
            edit("item + item", &[repeated])
                .unwrap_err()
                .contains("more than once")
        );
        let missing = row([("old", Value::string("absent"))]);
        assert!(
            edit("Text(\"item\")", &[missing])
                .unwrap_err()
                .contains("not in the screen")
        );
    }
}
