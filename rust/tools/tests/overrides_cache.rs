//! The cases of `OverrideCompileCache` that decide when a compile is repeated.

use loom_compiler::{ModuleSource, Trust};
use loom_tools::overrides::compile_cache::{
    CompileCache, Failure, Inputs, MAXIMUM_ENTRIES, Modules,
};
use std::{cell::RefCell, collections::BTreeMap};

fn inputs<'a>(source: &'a [u8], libraries: &'a BTreeMap<String, String>) -> Inputs<'a> {
    Inputs {
        source,
        prelude: None,
        trust: Trust::User,
        refuses_sensitive: true,
        libraries,
        source_id: None,
    }
}

#[test]
fn a_repeat_with_the_same_inputs_is_not_compiled_again() {
    let cache: CompileCache<usize> = CompileCache::new();
    let libraries = BTreeMap::new();
    let first = cache.document("s", &inputs(b"a", &libraries), None, |_| Ok(1));
    let second = cache.document("s", &inputs(b"a", &libraries), None, |_| Ok(2));
    assert_eq!((first, second), (Ok(1), Ok(1)));
    assert_eq!(cache.compiles(), 1);
    assert_eq!(
        cache.document("s", &inputs(b"b", &libraries), None, |_| Ok(3)),
        Ok(3)
    );
    let mut other = inputs(b"b", &libraries);
    other.trust = Trust::App;
    assert_eq!(cache.document("s", &other, None, |_| Ok(4)), Ok(4));
    assert_eq!(cache.compiles(), 3);
}

#[test]
fn a_failure_is_kept_unless_it_is_transient() {
    let cache: CompileCache<usize> = CompileCache::new();
    let libraries = BTreeMap::new();
    let failure = |transient| Failure {
        message: "no".into(),
        transient,
    };
    assert_eq!(
        cache.document("s", &inputs(b"a", &libraries), None, |_| Err(failure(
            false
        ))),
        Err(failure(false))
    );
    assert_eq!(
        cache.document("s", &inputs(b"a", &libraries), None, |_| Ok(1)),
        Err(failure(false))
    );
    assert_eq!(
        cache.document("t", &inputs(b"a", &libraries), None, |_| Err(failure(true))),
        Err(failure(true))
    );
    assert_eq!(
        cache.document("t", &inputs(b"a", &libraries), None, |_| Ok(2)),
        Ok(2)
    );
}

#[test]
fn a_changed_import_answer_compiles_again() {
    let cache: CompileCache<String> = CompileCache::new();
    let libraries = BTreeMap::new();
    let text = RefCell::new("one".to_owned());
    let modules = |_: &str, _: Option<&str>| {
        Ok(ModuleSource {
            id: "m".into(),
            text: text.borrow().clone(),
        })
    };
    let resolver: Modules = &modules;
    let compile = |modules: Option<Modules>| {
        let source = modules.unwrap()("./m.loom", None).map_err(|message| Failure {
            message,
            transient: false,
        })?;
        Ok(source.text)
    };
    assert_eq!(
        cache.document("s", &inputs(b"import", &libraries), Some(resolver), compile),
        Ok("one".into())
    );
    assert_eq!(
        cache.document("s", &inputs(b"import", &libraries), Some(resolver), compile),
        Ok("one".into())
    );
    assert_eq!(cache.compiles(), 1);
    *text.borrow_mut() = "two".into();
    assert_eq!(
        cache.document("s", &inputs(b"import", &libraries), Some(resolver), compile),
        Ok("two".into())
    );
    assert_eq!(cache.compiles(), 2);
    // An entry made with modules does not answer a call without, and the other way round.
    assert_eq!(
        cache.document("s", &inputs(b"import", &libraries), None, |_| Ok(
            "none".into()
        )),
        Ok("none".into())
    );
}

#[test]
fn the_oldest_entries_leave_first() {
    let cache: CompileCache<usize> = CompileCache::new();
    let libraries = BTreeMap::new();
    for index in 0..=MAXIMUM_ENTRIES {
        cache
            .document(
                &format!("s{index}"),
                &inputs(b"a", &libraries),
                None,
                |_| Ok(index),
            )
            .unwrap();
    }
    assert_eq!(cache.compiles(), MAXIMUM_ENTRIES + 1);
    cache
        .document("s1", &inputs(b"a", &libraries), None, |_| Ok(0))
        .unwrap();
    assert_eq!(
        cache.compiles(),
        MAXIMUM_ENTRIES + 1,
        "a recent entry stays"
    );
    cache
        .document("s0", &inputs(b"a", &libraries), None, |_| Ok(0))
        .unwrap();
    assert_eq!(
        cache.compiles(),
        MAXIMUM_ENTRIES + 2,
        "the oldest was dropped"
    );
}
