use super::{LoomBridgeAnswer, bytes, frame::Writer, host::Asker, library::Library, list, packet};
use loom_runtime::{
    binary::DecodeProfile,
    document::{Document, decode},
    model::ExprId,
    session::expression,
};
use std::sync::Arc;

pub(crate) fn prepare(_: u64, source: &[u8]) -> LoomBridgeAnswer {
    super::keep(
        |_| 0,
        || {
            let program = decode(source, DecodeProfile::Standard).ok()?;
            for (index, &name) in program.functions.iter().enumerate() {
                if program.constants.string(name)? != format!("expression.f{index}") {
                    return None;
                }
            }
            Some(program.into_owned())
        },
    )
}

pub(crate) fn evaluate(
    id: u64,
    expr: u32,
    app: bool,
    input: Option<&[u8]>,
    asker: Asker,
) -> LoomBridgeAnswer {
    bytes(|| {
        let program = super::find::<Document<'static>>(id)?;
        packet(input?, |values| {
            let &[slots, locals] = list(values)? else {
                return None;
            };
            let environment = Arc::new(Library::hosted(asker, false)).environment();
            expression::evaluate(
                &program,
                ExprId(expr),
                list(slots)?,
                list(locals)?,
                environment,
                app,
                |values, result, work| {
                    let mut out = Writer(Vec::new());
                    out.count(work)?;
                    out.value(values, result, 0)?;
                    Some(out.0)
                },
            )
            .ok()?
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        REFUSED_ANSWER, find, free,
        page::{host, library, motion_tests::test_document},
    };
    use loom_runtime::session::Input::*;

    fn input(items: &[loom_runtime::session::Input<'_>]) -> Vec<u8> {
        let mut writer = Writer(b"LPI1".to_vec());
        library::input(&mut writer, List(items)).unwrap();
        writer.0
    }

    fn take(answer: LoomBridgeAnswer) -> Arc<Vec<u8>> {
        let result = find::<Vec<u8>>(answer.id).unwrap();
        assert!(free(answer.id));
        result
    }

    extern "C" fn ask(_: u64, kind: u32, request: u64, _: usize) {
        if kind == host::BUILTIN || kind == host::FUNCTION {
            let mut reply = Writer(b"LPI1".to_vec());
            library::input(&mut reply, Text("translated")).unwrap();
            host::answer(request, Some(&reply.0));
        }
    }

    #[test]
    fn evaluates_without_opening_a_page_and_reuses_the_program() {
        let source = test_document("state name = \"Ada\"\nText(text: name + \"!\")");
        let program = prepare(0, &source);
        let asker = Asker::new(program.id, ask);
        for name in ["A", "B"] {
            let args = input(&[List(&[Text(name)]), List(&[])]);
            let bytes = take(evaluate(program.id, 0, false, Some(&args), asker));
            let expected = input(&[Text(&format!("{name}!"))]);
            assert_eq!(&bytes[4..], &expected[9..]);
            assert!(u32::from_le_bytes(bytes[..4].try_into().unwrap()) > 0);
            assert_eq!(
                evaluate(program.id, u32::MAX, false, Some(&args), asker).state,
                REFUSED_ANSWER.state
            );
            assert_eq!(
                evaluate(program.id, 0, false, Some(&args[..args.len() - 1]), asker).state,
                REFUSED_ANSWER.state
            );
        }
        assert!(free(program.id));
        assert_eq!(prepare(0, &source[..8]).state, REFUSED_ANSWER.state);
    }

    #[test]
    fn calls_only_the_numbered_host_bindings() {
        let mut source = test_document("import format\nstate n = 2\nText(text: format.number(n))");
        assert_eq!(prepare(0, &source).state, REFUSED_ANSWER.state);
        let name = b"format.number";
        let index = source
            .windows(name.len())
            .position(|word| word == name)
            .unwrap();
        source[index..index + name.len()].copy_from_slice(b"expression.f0");
        let program = prepare(0, &source);
        let args = input(&[List(&[Int(3)]), List(&[])]);
        let bytes = take(evaluate(
            program.id,
            0,
            false,
            Some(&args),
            Asker::new(program.id, ask),
        ));
        assert_eq!(&bytes[4..], &input(&[Text("translated")])[9..]);
        assert!(free(program.id));
    }

    #[test]
    fn resolves_localization_with_the_host() {
        let source = test_document("state key = \"hello\"\nText(text: l10n(key))");
        let program = prepare(0, &source);
        let args = input(&[List(&[Text("world")]), List(&[])]);
        let bytes = take(evaluate(
            program.id,
            0,
            false,
            Some(&args),
            Asker::new(program.id, ask),
        ));
        assert_eq!(&bytes[4..], &input(&[Text("translated")])[9..]);
        assert!(free(program.id));
    }
}
