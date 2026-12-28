#![forbid(unsafe_code)]

use loom_tools::{
    Value,
    docs::quote,
    lsp::{
        frames::{self, Frames, Item},
        navigation,
        server::{self, Server},
        text::{Position, Text},
    },
    protocol::Fields,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const PARTS: &str = "component Tile(text) { Text(text) }\nlet caption = \"Inbox\"";
const ONE: &str = "import parts from \"./parts.loom\"\nparts.Tile(text: parts.caption)";
const TWO: &str = "import \"./parts.loom\"\nTile(text: \"b\")";

fn append(frames: &mut Frames, bytes: &[u8]) -> Vec<Item> {
    let mut items = Vec::new();
    frames.append(bytes, |item| items.push(item));
    items
}

fn exchange(server: &mut Server, messages: &[String]) -> Vec<Value> {
    let mut stream = Vec::new();
    for message in messages {
        frames::write(&mut stream, message.as_bytes()).unwrap();
    }
    let mut replies = Vec::new();
    Frames::default().append(&stream, |item| {
        if let Ok(value) = server::parse(&item)
            && let Some(reply) = server.handle(Ok(value), false)
        {
            replies.push(reply)
        }
    });
    replies
}

fn open(uri: &str, text: &str) -> String {
    format!(
        r#"{{"method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"text":{},"version":1}}}}}}"#,
        quote(uri),
        quote(text)
    )
}

fn ask(id: i64, method: &str, uri: &str, line: i64, character: i64) -> String {
    format!(
        r#"{{"id":{id},"method":"textDocument/{method}","params":{{"textDocument":{{"uri":{}}},"position":{{"line":{line},"character":{character}}},"context":{{"includeDeclaration":true}}}}}}"#,
        quote(uri)
    )
}

fn span(v: &Value) -> [i64; 4] {
    let a = v.field("start");
    let b = v.field("end");
    [
        a.integer("line").unwrap(),
        a.integer("character").unwrap(),
        b.integer("line").unwrap(),
        b.integer("character").unwrap(),
    ]
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "loom-lsp-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let loom = dir.join("Loom");
        fs::create_dir_all(&loom).unwrap();
        for (path, source) in files {
            fs::create_dir_all(loom.join(path).parent().unwrap()).unwrap();
            fs::write(loom.join(path), source).unwrap();
        }
        Self(loom.canonicalize().unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.0.parent().unwrap());
    }
}

fn spellings(uri: &str) -> Vec<String> {
    let tail = uri.strip_prefix("file://").expect("a file:// URI");
    vec![
        uri.into(),
        format!("file:{tail}"),
        format!("FiLe:{tail}"),
        format!("file://{}", tail.replacen(':', "%3A", 1)),
        format!("file://localhost{tail}"),
        format!("FILE://{tail}"),
        format!("file://LOCALHOST{tail}"),
        format!("fIlE://LocalHost{tail}"),
    ]
}

#[test]
fn messages_are_cut_from_the_stream_wherever_it_is_split() {
    let mut first = Vec::new();
    let emoji = r#"{"id":1,"method":"ё🙂"}"#;
    frames::write(&mut first, emoji.as_bytes()).unwrap();
    let mut second = Vec::new();
    frames::write(&mut second, br#"{"id":2}"#).unwrap();
    let stream = [first, second.clone()].concat();
    let expected = append(&mut Frames::default(), &stream);
    assert_eq!(expected.len(), 2);
    for cut in 0..=stream.len() {
        let mut frames = Frames::default();
        let mut got = append(&mut frames, &stream[..cut]);
        got.extend(append(&mut frames, &stream[cut..]));
        assert_eq!(got, expected, "{cut}")
    }
    let mut large = Frames::default();
    assert_eq!(
        append(&mut large, b"Content-Length: 9000000\r\n\r\n"),
        [Item::TooLarge(9_000_000)]
    );
    assert_eq!(append(&mut large, &vec![65; 8_999_999]), []);
    assert_eq!(
        append(&mut large, &[b"A".as_slice(), &second].concat()),
        expected[1..]
    );
    for header in [
        "Content-Length: -1\r\n\r\n",
        "Content-Length: x\r\n\r\n",
        "Other: 1\r\n\r\n",
        &"a".repeat(5000),
    ] {
        let mut frames = Frames::default();
        assert_eq!(append(&mut frames, header.as_bytes()), [Item::Broken]);
        assert!(append(&mut frames, &second).is_empty());
    }
}

#[test]
fn edits_as_ranges_give_the_same_text_as_the_whole_text() {
    let mut state = 2861u64;
    let mut next = |limit: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize % limit
    };
    let pieces = [
        "a",
        "é",
        "e\u{301}",
        "🙂",
        "\n",
        "\r\n",
        "\r",
        "👩‍👧",
        "\"",
        " ",
        "Text",
    ];
    let mut content = Text::new(String::new());
    let mut expected = Vec::new();
    for _ in 0..3000 {
        let start = next(expected.len() + 1);
        let end = expected.len().min(start + next(4));
        let from = content.position(start);
        let to = content.position(end);
        let first = content.offset(from);
        let last = content.offset(to);
        let new = (0..next(3))
            .map(|_| pieces[next(pieces.len())])
            .collect::<String>();
        if first > last {
            continue;
        }
        expected.splice(first..last, new.encode_utf16());
        expected = String::from_utf16_lossy(&expected).encode_utf16().collect();
        assert!(content.replace(from, to, &new));
        assert_eq!(
            content.as_str().encode_utf16().collect::<Vec<_>>(),
            expected
        );
        assert_eq!(content.units(), expected.len());
        if expected.len() > 60 {
            content = Text::new(String::new());
            expected.clear()
        }
    }
    let content = Text::new("ab\ncd".into());
    assert_eq!(
        content.offset(Position {
            line: 0,
            character: 99
        }),
        2
    );
    assert_eq!(
        content.offset(Position {
            line: 9,
            character: 0
        }),
        5
    );
}

#[test]
fn every_accepted_local_uri_spelling_decodes_to_the_same_path() {
    let folder = Folder::new("spellings", &[]);
    let name = "Пример File # %.loom";
    let expected = folder.0.join(name);
    for uri in spellings(&navigation::uri(&folder.0.join(name))) {
        assert_eq!(navigation::file(&uri), Some(expected.clone()), "{uri}");
    }
}

#[test]
fn remote_malformed_and_nonlocal_uris_stay_refused() {
    for uri in [
        "file://example.com/one.loom",
        "FILE://EXAMPLE.COM/C:/one.loom",
        "file://LocalHost.evil.com/C:/one.loom",
        "file://localhost:8080/C:/one.loom",
        "file://127.0.0.1/one.loom",
        "https://localhost/one.loom",
        "untitled:one.loom",
        "file:///C:/one.loom?a=b",
        "FILE:///C:/one.loom#фрагмент",
        "file:///C:/one.loom%zz",
        "file:///C:/one.loom%2",
        "file:///C%zz:/one.loom",
        "file:one.loom",
        "file:localhost/one.loom",
        "file:/one.loom?query",
        "file:/one.loom#fragment",
        "file:/one%zz.loom",
        "file://",
        "file:",
        "FILE",
        "",
        "файл:///C:/one.loom",
        "FILE://сервер/C:/one.loom",
        "file://🙂/one.loom",
    ] {
        assert_eq!(navigation::file(uri), None, "{uri}");
    }
}

#[test]
fn definitions_and_references_match_for_every_local_uri_spelling() {
    for (one, style) in [
        ("one.loom", "ascii"),
        ("one file.loom", "spaces"),
        ("Документ # %.loom", "cyrillic"),
    ] {
        let folder = Folder::new(
            style,
            &[("parts.loom", PARTS), (one, ONE), ("two.loom", TWO)],
        );
        let parts = navigation::uri(&folder.0.join("parts.loom"));
        let two = navigation::uri(&folder.0.join("two.loom"));
        for uri in spellings(&navigation::uri(&folder.0.join(one))) {
            let mut server = Server::default();
            let replies = exchange(
                &mut server,
                &[
                    r#"{"id":1,"method":"initialize","params":{}}"#.into(),
                    open(&uri, ONE),
                    ask(3, "definition", &uri, 1, 8),
                    ask(4, "references", &uri, 1, 8),
                    r#"{"id":5,"method":"shutdown"}"#.into(),
                    r#"{"method":"exit"}"#.into(),
                ],
            );
            assert_eq!(server.exit, Some(0), "{uri}");
            assert_eq!(replies.len(), 4, "{uri}");
            let place = replies[1].field("result");
            assert_eq!(place.string("uri"), Some(parts.as_str()), "{uri}");
            assert_eq!(span(place.field("range")), [0, 10, 0, 14], "{uri}");
            let refs = replies[2].field("result").as_list().unwrap();
            assert_eq!(refs.len(), 3, "{uri}");
            let uris: Vec<_> = refs.iter().filter_map(|v| v.string("uri")).collect();
            assert_eq!(uris, [parts.as_str(), uri.as_str(), two.as_str()], "{uri}");
        }
    }
}

#[test]
fn definition_uses_an_edited_module_opened_without_an_authority() {
    let folder = Folder::new("edited", &[("parts.loom", PARTS), ("one.loom", ONE)]);
    let uri = navigation::uri(&folder.0.join("one.loom"));
    let parts = navigation::uri(&folder.0.join("parts.loom")).replacen("file://", "file:", 1);
    let replies = exchange(
        &mut Server::default(),
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open(&uri, ONE),
            open(&parts, &format!("\n{PARTS}")),
            ask(2, "definition", &uri, 1, 8),
        ],
    );
    let place = replies[1].field("result");
    assert_eq!(place.string("uri"), Some(parts.as_str()));
    assert_eq!(span(place.field("range")), [1, 10, 1, 14]);
}

#[test]
fn a_remote_uri_still_gets_null_navigation_without_any_host_access() {
    let uri = "file://example.com/Loom/one.loom";
    let mut server = Server::default();
    let replies = exchange(
        &mut server,
        &[
            r#"{"id":1,"method":"initialize","params":{}}"#.into(),
            open(uri, ONE),
            ask(3, "definition", uri, 1, 8),
            ask(4, "references", uri, 1, 8),
            r#"{"id":5,"method":"shutdown"}"#.into(),
            r#"{"method":"exit"}"#.into(),
        ],
    );
    assert_eq!(server.exit, Some(0));
    assert_eq!(replies.len(), 4);
    assert_eq!(replies[1].field("result"), &Value::Null);
    assert_eq!(replies[2].field("result"), &Value::Null);
}
