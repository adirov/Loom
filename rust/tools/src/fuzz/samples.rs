
pub const PLUGIN: &str = r###"import time
type Entry { name: string, created: string }
enum Row { empty, entry(Entry) }
func apply(value, transform: fn) = transform(value)
func identity<T>(value: T) -> T = value
state input = "{\"name\":\"hello\",\"created\":\"2026-11-24T12:00:00Z\"}"
state row: Row = .empty
on reload() {
    let inputRow = jsonDecode(input, Entry)
    if inputRow != nil { row = Row.entry(inputRow ?? ["name": "", "created": ""]) }
}
on run() { try { await race(time.sleep(0), time.sleep(1)) } catch {} }
VStack {
    let label = value => identity(value)
    Text(match(row, Row.entry, entry => apply(entry.name, label), "Empty"))
    Text(dateFormat(dateParse(jsonDecode(input, Entry)?.created), "UTC"))
}"###;

pub const SAMPLES: [&str; 3] = [
    include_str!("samples/fuzz-0.loom.txt"),
    include_str!("samples/fuzz-1.loom.txt"),
    include_str!("samples/fuzz-2.loom.txt"),
];
