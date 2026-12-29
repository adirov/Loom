#![forbid(unsafe_code)]
use loom_tools::lsp::{names::Names, text::Text};

#[test]
fn names_lead_to_visible_declarations() {
    fn check(marked: &str, definition: Option<&str>, uses: &[&str]) {
        let caret = marked[..marked.find('‸').unwrap()].encode_utf16().count();
        let source = marked.replace('‸', "");
        let names = Names::new(&source);
        let text = Text::new(source);
        let label = |at: usize, name: &str| {
            let p = text.position(at);
            format!("{}:{} {name}", p.line, p.character)
        };
        let found = names.at(caret).and_then(|r| names.resolve(r));
        assert_eq!(
            found.map(|d| label(d.range.start, &d.name)).as_deref(),
            definition,
            "{marked}"
        );
        let results: Vec<_> = names
            .references
            .iter()
            .filter(|r| found.is_some() && names.resolve(r) == found)
            .map(|r| label(r.range.start, &r.name))
            .collect();
        assert_eq!(results, uses, "{marked}");
    }
    check(
        "state total = 1\nText(\"🙂 \\(tot‸al + 1)\")\nText(\"total\").id(total: 2)",
        Some("0:6 total"),
        &["0:6 total", "1:11 total"],
    );
    check(
        "component Row(title) { Text(title‸) }\nstate title = 1\nText(title)",
        Some("0:14 title"),
        &["0:14 title", "0:28 title"],
    );
    check(
        "component Row(title) { Text(title) }\nstate title = 1\nText(ti‸tle)",
        Some("1:6 title"),
        &["1:6 title", "2:5 title"],
    );
    check(
        "state item = 0\nfor item, i in [1] key item { Text(it‸em); Text(i) }\nText(item)",
        Some("1:4 item"),
        &["1:4 item", "1:23 item", "1:35 item"],
    );
    check(
        "state x = 1\nText(map([1], x => x‸ + 1))\nText(x)",
        Some("1:14 x"),
        &["1:14 x", "1:19 x"],
    );
    check(
        "state x = 9\nVStack { Text(\"🌍\"); let f = x => sum([x], x => x + 1); Text(str(f(2)) + str(x‸)) }",
        Some("0:6 x"),
        &["0:6 x", "1:77 x"],
    );
    check(
        "state x = 9\nVStack { let f = x => x > 0\n    ? [x].map(x => x + 1)[0]\n    : -x‸ Text(str(f(2)) + str(x)) }",
        Some("1:17 x"),
        &["1:17 x", "1:22 x", "2:7 x", "3:7 x"],
    );
    check(
        "state x = 9\nfunc f(x) = x + 1; Text(str(f(2)) + str(x‸))",
        Some("0:6 x"),
        &["0:6 x", "1:40 x"],
    );
    check(
        "state x = 9\non load() { let f = x => sum([x], x => x + 1)x‸ = f(x) }\nText(str(x))",
        Some("0:6 x"),
        &["0:6 x", "1:45 x", "1:51 x", "2:9 x"],
    );
    check(
        "state x = 9\nText(str(map([2], x => x + sum([3], x => x‸",
        Some("1:36 x"),
        &["1:36 x", "1:41 x"],
    );
    check(
        "on size(n) { after(1) { open = }\non color(n) { tone = n‸ }",
        Some("0:8 n"),
        &["0:8 n", "1:9 n", "1:21 n"],
    );
    check(
        "func f(a, b) = a + b‸\nstate a = f(1, 2)\nstate b = a",
        Some("0:10 b"),
        &["0:10 b", "0:19 b"],
    );
    check(
        "type Item { id: string, next: Ite‸m }\nstate items: [Item] = []",
        Some("0:5 Item"),
        &["0:5 Item", "0:30 Item", "1:14 Item"],
    );
    check(
        "state on = false\nToggle(isOn: $o‸n)",
        Some("0:6 on"),
        &["0:6 on", "1:14 on"],
    );
    check(
        "state a = 1\nstate b = 2\nText(a == 1 ? b‸ : a)",
        Some("1:6 b"),
        &["1:6 b", "2:14 b"],
    );
    check(
        "VStack { let wide = 1; Text(wide‸) }\nText(wide)",
        Some("0:13 wide"),
        &["0:13 wide", "0:28 wide"],
    );
    check("Text(\"a\").pad‸ding(8)", None, &[]);
    check("Text(unknown‸)", None, &[]);
    check(
        "VStack { let a = 1; let b = a; Text(b‸) }",
        Some("0:24 b"),
        &["0:24 b", "0:36 b"],
    );
    check(
        "on open(url) { emit(url‸) }",
        Some("0:8 url"),
        &["0:8 url", "0:20 url"],
    );
    check(
        "state a = 1\nVStack { let a = a‸ + 1 Text(a) }",
        Some("0:6 a"),
        &["0:6 a", "1:17 a"],
    );
    check(
        "state size = 1\ncomponent Row(size = size‸) { Text(size) }",
        Some("0:6 size"),
        &["0:6 size", "1:21 size"],
    );
    check(
        "func grid(n) = n\nVStack { let grid = grid‸(1); Text(grid) }",
        Some("0:5 grid"),
        &["0:5 grid", "1:20 grid"],
    );
    check(
        "state i = [1]\nList { for row, i in i‸ key i { Text(i) }.rowHeight(i[0]) }",
        Some("0:6 i"),
        &["0:6 i", "1:21 i", "1:51 i"],
    );
    check(
        "state row = 1\nList { for row in [1]\n key row { Text(row) }.rowHeight(row‸) }",
        Some("1:11 row"),
        &["1:11 row", "2:5 row", "2:16 row", "2:33 row"],
    );
    check(
        "VStack { ForEach row in [1] { Text(row‸) } }",
        Some("0:17 row"),
        &["0:17 row", "0:35 row"],
    );
    check(
        "title \"Page\"\nmeta title = 1\nrequires title\nstate ti‸tle = \"Tea\"",
        Some("3:6 title"),
        &["2:9 title", "3:6 title"],
    );
    check(
        "state key = 1\nfor a in [1] key a { Text(key‸) }",
        Some("0:6 key"),
        &["0:6 key", "1:26 key"],
    );
    check(
        "state on = 1\non open(x) { on = x }\nText(on‸)",
        Some("0:6 on"),
        &["0:6 on", "1:13 on", "2:5 on"],
    );
    check(
        "import a from \"./a.loom\"\nstate from = 1\nstate copy = from‸\nstate b = 2",
        Some("1:6 from"),
        &["1:6 from", "2:13 from"],
    );
    check(
        "import time\nstate time = 1 from time.now()\nText(time‸)",
        Some("1:6 time"),
        &["1:6 time", "2:5 time"],
    );
    check(
        "import text\nstate text = \"a\"\nText(text.clusters(text‸))",
        Some("1:6 text"),
        &["1:6 text", "2:19 text"],
    );
    check(
        "state count = 1\nText(count([1]) + count‸)",
        Some("0:6 count"),
        &["0:6 count", "1:18 count"],
    );
    check(
        "func title() = 1\nstate title = title()\nText(title‸)",
        Some("1:6 title"),
        &["1:6 title", "2:5 title"],
    );
    check(
        "state row = 1\nRows { slot row(r) { Text(row‸) } }",
        Some("0:6 row"),
        &["0:6 row", "1:26 row"],
    );
    check(
        "Rows { slot row(r) { slot row(r‸) { } } }",
        Some("0:16 r"),
        &["0:16 r", "0:30 r"],
    );
    check(
        "type Ticket { id: string }\nenum Choice { none, picked(Ticket‸) }",
        Some("0:5 Ticket"),
        &["0:5 Ticket", "1:27 Ticket"],
    );
    check(
        "import people from \"./people.loom\"\nstate people = 1\nText(people‸)",
        Some("1:6 people"),
        &["1:6 people", "2:5 people"],
    );
    check(
        "state id = 1\nText([id: id‸].id)",
        Some("0:6 id"),
        &["0:6 id", "1:10 id"],
    );
    check(
        "import time\nstate entry = 5\non load() { for entry in await(timeout: 2) time.sleep(entry) { emit(\"x\", entry‸) } }",
        Some("2:16 entry"),
        &["2:16 entry", "2:73 entry"],
    );
    check(
        "import time\nstate delay = 5\non load() { let delay = await(timeout: 2) time.sleep(delay‸) emit(\"x\", delay) }",
        Some("1:6 delay"),
        &["1:6 delay", "2:53 delay"],
    );
    check(
        "state model = 1\nVStack { for row in model. { Text(row‸) } }",
        Some("1:13 row"),
        &["1:13 row", "1:34 row"],
    );
    check(
        "state row = 1\nVStack { for row in [1] key { Text(row‸) } }",
        Some("1:13 row"),
        &["1:13 row", "1:35 row"],
    );
    check(
        "component Grid(items) { for i in items { slot cell(i) } }\nGrid(items: [1]) { slot cell(entry) { Text(str(entry‸)) } }",
        Some("1:29 entry"),
        &["1:29 entry", "1:47 entry"],
    );
    check(
        "component tiles(items) { for i in items { slot cell(i) } }\ntiles(items: [1]) { slot cell(entry) { Text(str(entry‸)) } }",
        Some("1:30 entry"),
        &["1:30 entry", "1:48 entry"],
    );
    check(
        "component Row(state) { for x in state‸ key x.id { Text(x.name) } }",
        Some("0:14 state"),
        &["0:14 state", "0:32 state"],
    );
    check(
        "func wide(n) = n\nVStack { let size = wide(1\nText(size‸) }",
        Some("1:13 size"),
        &["1:13 size", "2:5 size"],
    );
    check(
        "state id = 1\nfunc wide(n) { wide(n }\non open(id) { emit(\"x\", id‸) }",
        Some("2:8 id"),
        &["2:8 id", "2:24 id"],
    );
    check(
        "func apply(value, format: fn) = for‸mat(value)",
        Some("0:18 format"),
        &["0:18 format", "0:32 format"],
    );
    check(
        "func grid(n) = n\nVStack { let grid = n => n + 1; Text(grid‸(1)) }",
        Some("1:13 grid"),
        &["1:13 grid", "1:37 grid"],
    );
    check(
        "func label(n) {\n    let x = str(n)\n    \"\\(x‸) items\"\n}",
        Some("1:8 x"),
        &["1:8 x", "2:7 x"],
    );
    check(
        "func twice(n) {\n    let x = n + 1\n    (x‸ + n) * 2\n}",
        Some("1:8 x"),
        &["1:8 x", "2:5 x"],
    );
}

#[test]
fn names_in_broken_and_random_text_stay_in_the_source() {
    let mut state = 1542u64;
    let mut next = |limit: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize % limit
    };
    let pieces = [
        "component",
        "func",
        "state",
        "let",
        "for",
        "in",
        "on",
        "type",
        "enum",
        "import",
        "from",
        "slot",
        "catch",
        "a",
        "b",
        "Row",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        "<",
        ">",
        "=",
        "=>",
        ",",
        ":",
        ".",
        "$",
        "\"",
        "\\(",
        "🙂",
        "\n",
        "1",
        "/*",
        "*/",
        "//",
        "\"x\"",
    ];
    for _ in 0..20000 {
        let s = (0..next(24))
            .map(|_| pieces[next(pieces.len())])
            .collect::<Vec<_>>()
            .join(" ");
        let count = s.encode_utf16().count();
        let names = Names::new(&s);
        for r in &names.references {
            assert!(r.range.end <= count, "{s}");
            if let Some(d) = names.resolve(r) {
                assert_eq!(d.name, r.name)
            }
        }
        for d in &names.declarations {
            assert!(d.range.end <= count && d.extent.end <= count, "{s}");
            assert!(
                names
                    .references
                    .iter()
                    .any(|r| r.range == d.range && names.resolve(r) == Some(d)),
                "{} in {s}",
                d.name
            );
        }
    }
}
