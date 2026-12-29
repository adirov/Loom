use loom_compiler::fixture::COMMANDS;

pub fn validate(name: &str, count: usize, keys: &[&str], unary: bool) -> Result<(), String> {
    let (size, labels): (usize, &[&str]) = if unary {
        (1, &[])
    } else {
        match name {
            "set" => (0, keys),
            "tap" | "menu" => (1, &["x", "y"]),
            "type" | "select" | "swipe" => (2, &[]),
            "advance" | "expect" | "focus" | "key" => (1, &[]),
            "scroll" => (usize::from(!keys.contains(&"to")), &["id", "to"]),
            "handle" => (1, &["args"]),
            "expectCall" | "expectEvent" => (1, &["args", "count"]),
            "move" => {
                return if count == if keys.contains(&"to") { 1 } else { 2 }
                    && keys.iter().all(|&key| key == "to")
                {
                    Ok(())
                } else {
                    Err(BAD_MOVE.into())
                };
            }
            other => {
                return Err(format!(
                    "unknown test command {other}; commands: {}",
                    COMMANDS.join(", ")
                ));
            }
        }
    };
    if count == size && (name == "set" && !unary || keys.iter().all(|key| labels.contains(key))) {
        return Ok(());
    }
    let extra = if labels.is_empty() {
        String::new()
    } else {
        let mut names = labels.to_vec();
        names.sort();
        format!(" and optional {}", names.join(", "))
    };
    Err(format!("{name} expects {size} positional arguments{extra}"))
}

pub const BAD_MOVE: &str = "move takes a row id and its new index: move(\"row-id\", to: 2)";

pub fn invocation(
    name: &str,
    count: usize,
    function: Option<loom_compiler::DocumentFunction>,
    handler: impl FnOnce() -> bool,
) -> Result<i32, String> {
    use loom_compiler::{DocumentFunction as Function, fixture::expression::ALLOWED};
    match function {
        Some(Function::Pure { index, arity }) => {
            if count != arity {
                let plural = if arity == 1 { "" } else { "s" };
                return Err(format!(
                    "{name} takes {arity} argument{plural}, the test passes {}",
                    count
                ));
            }
            Ok(index)
        }
        Some(Function::Action { asynchronous: true }) => Err(format!(
            "{name} is an async func, and a test expression calls only pure functions; mock its library calls in the mock file, run the on handler that awaits it with handle(…), advance(ms), then expect the state it sets"
        )),
        Some(Function::Action {
            asynchronous: false,
        }) => Err(format!(
            "{name} is an action function (it assigns state, emits or calls actions), and a test expression calls only pure functions; run it through its on handler with handle(…) and expect the state it sets, or move the value it computes into a pure func"
        )),
        Some(Function::HigherOrder) => Err(format!(
            "{name} takes a function argument, which a test expression cannot hold; test the pure function that calls it"
        )),
        None => match name {
            _ if handler() => Err(format!(
                "{name} is an on handler, and a test expression calls only pure functions; run it with handle(\"{name}\", args: […]) and expect the state it sets"
            )),
            _ if name.contains('.') => Err(format!(
                "{name} is a library function, and a test expression calls only the document's pure functions; mock it under \"libraries\" in the mock file and call the document function that uses it"
            )),
            _ => Err(format!(
                "unknown function {name} in a test: the document has no func {name}. {ALLOWED}"
            )),
        },
    }
}

pub fn expect_count(
    command: &str,
    name: &str,
    expected: &loom_compiler::Value,
    actual: usize,
) -> Result<(), String> {
    match expected {
        loom_compiler::Value::Int(n) if *n >= 0 => {
            if actual as i64 != *n {
                return Err(format!("{command} {name}: expected {n}, got {actual}"));
            }
            Ok(())
        }
        _ => Err("count must be a non-negative integer".into()),
    }
}

pub fn select_index(
    id: &str,
    index: f64,
    count: usize,
    text: impl FnOnce() -> String,
) -> Result<(), String> {
    if index.fract() != 0.
        || index < 0.
        || index >= i64::MAX as f64
        || count > 0 && index >= count as f64
    {
        let suffix = if count > 0 {
            format!("; it has {count} segments, from 0")
        } else {
            String::new()
        };
        return Err(format!(
            "cannot select in #{id}: index {} is out of range{suffix}",
            text()
        ));
    }
    Ok(())
}

use loom_compiler::PropKey;
use loom_runtime::{
    controls::reorder,
    layout::{page::PageLayout, tree::NIL},
    session::{EvaluatedProperty, Session},
};

pub struct Rows<'a, 'doc> {
    pub runtime: &'a Session<'doc>,
    pub page: &'a PageLayout,
}

pub fn property<'a>(
    runtime: &'a Session<'_>,
    index: usize,
    key: PropKey,
) -> Option<&'a EvaluatedProperty> {
    runtime
        .instances()
        .get(index)?
        .properties
        .slice(runtime.properties())?
        .iter()
        .rev()
        .find(|p| p.key == key as u16)
}
impl Rows<'_, '_> {
    fn flag(&self, index: usize, key: PropKey) -> bool {
        property(self.runtime, index, key)
            .is_some_and(|p| self.runtime.values().truth(p.value).unwrap_or(false))
    }
    pub fn reorderable_row(&self, i: usize) -> Option<(usize, usize)> {
        let instances = self.runtime.instances();
        let mut row = i;
        while let Some(parent) = instances[row].parent {
            let parent = parent as usize;
            if reorder::row_group(instances[row].kind, instances[parent].kind)
                && property(self.runtime, parent, PropKey::OnMove)
                    .is_some_and(|p| p.action.is_some())
            {
                return Some((parent, row));
            }
            row = parent;
        }
        None
    }
    fn is_movable_element(&self, e: u32) -> bool {
        let page = self.page;
        let tree = &page.layout.tree;
        if page
            .instance(e)
            .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
        {
            return false;
        }
        tree.children(e).iter().all(|&child| {
            if reorder::descends(tree.n(child).kind) {
                self.is_movable_element(child)
            } else {
                !page
                    .instance(child)
                    .is_some_and(|inst| self.flag(inst as usize, PropKey::MoveDisabled))
            }
        })
    }
    fn movable_range(&self, owner: usize, from: usize) -> Option<std::ops::RangeInclusive<usize>> {
        let e = self.page.element(owner)?;
        let tree = &self.page.layout.tree;
        let lazy = tree.is_lazy(e).then(|| tree.rows(e));
        let rows = lazy.map_or(tree.children(e), |rows| &rows.elements);
        let headers = lazy.map(|rows| rows.headers.as_slice());
        reorder::movable_range(from, rows.len(), usize::MAX, headers, |index| {
            let row = rows.get(index).copied().filter(|&row| row != NIL)?;
            Some(self.is_movable_element(row))
        })
    }
    pub fn plan(&self, i: usize, index: i64) -> Result<Option<(u32, u32)>, String> {
        let instances = self.runtime.instances();
        let ancestors =
            std::iter::successors(Some(i), |i| instances.get(*i)?.parent.map(|p| p as usize));
        if ancestors.into_iter().any(|p| self.flag(p, PropKey::Busy)) {
            return Err("it is busy".into());
        }
        let Some((owner, row)) = self.reorderable_row(i) else {
            return Err("neither it nor a row around it is in a loop with .onMove { … }".into());
        };
        let Some(from) = self.runtime.instances()[row].row_index else {
            return Err("its row is not realised; scroll(…) to it first".into());
        };
        let Some(range) = self.movable_range(owner, from as usize) else {
            return Err("its row cannot move (.moveDisabled)".into());
        };
        if !usize::try_from(index).is_ok_and(|target| range.contains(&target)) {
            return Err(format!(
                "index {index} is outside {}…{}, where its row can move",
                range.start(),
                range.end()
            ));
        }
        if index == from as i64 {
            return Ok(None);
        }
        Ok(Some((owner as u32, from)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_shapes_and_errors() {
        assert_eq!(validate("scroll", 0, &["to", "id"], false), Ok(()));
        assert_eq!(validate("scroll", 1, &["id"], false), Ok(()));
        assert_eq!(validate("move", 1, &["to"], false), Ok(()));
        assert_eq!(validate("move", 2, &["to"], false), Err(BAD_MOVE.into()));
        assert_eq!(
            validate("tap", 2, &[], false),
            Err("tap expects 1 positional arguments and optional x, y".into())
        );
        assert_eq!(
            validate("set", 1, &["z", "a"], false),
            Err("set expects 0 positional arguments and optional a, z".into())
        );
        assert!(validate("scenario", 1, &[], true).is_ok());
        assert!(validate("fixture", 0, &[], true).is_err());
        assert!(validate("scenario", 1, &[], false).is_err());
    }
}
