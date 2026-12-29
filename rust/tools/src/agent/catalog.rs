use loom_compiler::{Value, json, language::Fields};

const CATALOG: &str = include_str!("../../resources/agent.json");

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Reading,
    Editing,
    Agent,
    Command,
}

impl Scope {
    fn includes(self, name: &str) -> bool {
        match name {
            "loom_docs" | "loom_strings" | "loom_list_screens" | "loom_read_screen"
            | "loom_check" | "loom_graph" => true,
            "loom_write_screen"
            | "loom_edit_screen"
            | "loom_revert_screen"
            | "loom_history"
            | "loom_undo"
            | "loom_redo"
            | "loom_goto"
            | "loom_read_components"
            | "loom_write_components"
            | "loom_revert_components" => !matches!(self, Self::Reading),
            "loom_ast" | "loom_budget" | "loom_contract_test" | "loom_diff" | "loom_task"
            | "loom_previews" | "loom_render" | "loom_query" | "loom_tree" | "loom_why" => {
                matches!(self, Self::Agent | Self::Command)
            }
            _ => {
                matches!(self, Self::Agent)
                    || matches!(self, Self::Command) && cfg!(target_os = "macos")
            }
        }
    }
}

pub(super) fn specs(scope: Scope) -> Vec<Value> {
    let example = if matches!(scope, Scope::Command) {
        "app.settings"
    } else {
        ""
    };
    let all = json::parse(&CATALOG.replace("{exampleScreenID}", example)).unwrap();
    all.as_list()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry
                .string("name")
                .is_some_and(|name| scope.includes(name))
        })
        .cloned()
        .collect()
}

pub fn host(scope: &str) -> Result<String, String> {
    let scope = match scope {
        "reading" => Scope::Reading,
        "editing" => Scope::Editing,
        "agent" => Scope::Agent,
        _ => return Err("unknown tool catalog".into()),
    };
    let entries = specs(scope);
    let mut output = String::new();
    json::write_value(&Value::list(entries), &mut output);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_catalogs_keep_tool_and_parameter_order() {
        for (scope, count) in [("reading", 6), ("editing", 16), ("agent", 33)] {
            let data = host(scope).unwrap();
            let entries = json::parse(&data).unwrap();
            let rows = entries.as_list().unwrap();
            assert_eq!(rows.len(), count);
            assert_eq!(rows[0].string("name"), Some("loom_docs"));
            assert_eq!(rows[3].string("name"), Some("loom_read_screen"));
            assert_eq!(
                rows[3].field("parameters").as_list().unwrap()[0]
                    .as_list()
                    .unwrap()[2]
                    .as_str(),
                Some("screen id, e.g. ")
            );
            assert_eq!(
                rows[1].field("parameters").as_list().unwrap()[0]
                    .as_list()
                    .unwrap()[0]
                    .as_str(),
                Some("query")
            );
            for row in rows {
                for parameter in row.field("parameters").as_list().unwrap() {
                    let fields = parameter.as_list().unwrap();
                    assert_eq!(fields.len(), 3);
                    assert!(fields.iter().all(|field| field.as_str().is_some()));
                }
            }
        }
        assert!(host("other").is_err());
    }
}
