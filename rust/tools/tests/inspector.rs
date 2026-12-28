#![forbid(unsafe_code)]
#![cfg(unix)]

use loom_tools::{
    Record, Value, json,
    check::Environment,
    inspector::{Command, Request, Server, generate_token, matches_token},
    protocol::Fields,
    runner::drive::inspector::Host,
};
use std::{
    fs,
    io::{Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

fn folder(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("loom-inspector-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn send(socket: &str, line: &str) -> String {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(line.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

/// The same checks as `testRejectedPathLeavesExistingFilesAlone` in Swift.
#[test]
fn a_rejected_path_leaves_existing_files_alone() {
    let directory = folder("rejected");
    let socket = directory.join("test.sock");
    let info = directory.join("info.json");
    let bytes = [1u8, 2, 3];
    fs::write(&socket, bytes).unwrap();
    fs::write(&info, bytes).unwrap();
    for suffix in ["\0suffix".to_string(), "a".repeat(120)] {
        let path = format!("{}{suffix}", socket.display());
        let error = Server::start(&path, &info, None, false).err().unwrap();
        assert_eq!(error.code, "path_too_long");
        assert_eq!(error.message, path);
        assert_eq!(fs::read(&socket).unwrap(), bytes);
        assert_eq!(fs::read(&info).unwrap(), bytes);
    }
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn the_socket_and_the_info_file_are_private() {
    let directory = folder("private");
    let socket = directory.join("run").join("inspector.sock");
    let info = directory.join("state").join("inspector.json");
    let server = Server::start(socket.to_str().unwrap(), &info, Some("token".into()), false).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&socket), 0o600);
    assert_eq!(mode(socket.parent().unwrap()), 0o700);
    assert_eq!(mode(&info), 0o600);
    assert_eq!(mode(info.parent().unwrap()), 0o700);
    let body = fs::read_to_string(&info).unwrap();
    let text = socket.to_str().unwrap().replace('/', "\\/");
    assert_eq!(
        body,
        format!(
            "{{\"pid\":{},\"socket\":\"{text}\",\"token\":\"token\",\"version\":1}}",
            std::process::id()
        )
    );
    assert_eq!(fs::read_dir(info.parent().unwrap()).unwrap().count(), 1);
    drop(server);
    assert!(!socket.exists() && !info.exists());
    let _ = fs::remove_dir_all(directory);
}

#[test]
fn tokens_are_random_hex_and_compare_whole() {
    let (a, b) = (generate_token(), generate_token());
    assert_eq!(a.len(), 64);
    assert!(a.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
    assert_ne!(a, b);
    assert!(matches_token(&a, &a));
    assert!(!matches_token(&a, &b));
    assert!(!matches_token("", ""));
    assert!(!matches_token(&a[..63], &a));
}

#[test]
fn requests_are_checked_in_the_order_of_swift() {
    let parse = |text: &str, input| Request::parse(text.as_bytes(), "t", input).map(|r| r.command.name());
    let code = |text: &str, input| parse(text, input).unwrap_err().code;
    assert_eq!(code("", false), "malformed");
    assert_eq!(code("[]", false), "malformed");
    assert_eq!(code("{\"cmd\":\"ping\"", false), "malformed");
    assert_eq!(code("{\"cmd\":\"ping\"}", false), "unauthorized");
    assert_eq!(code("{\"token\":1,\"cmd\":\"ping\"}", false), "unauthorized");
    assert_eq!(code("{\"token\":\"x\",\"cmd\":\"ping\"}", false), "unauthorized");
    assert_eq!(code("{\"token\":\"t\"}", false), "malformed");
    assert_eq!(code("{\"token\":\"t\",\"cmd\":3}", false), "malformed");
    assert_eq!(code("{\"token\":\"t\",\"cmd\":\"nope\"}", false), "unknown_command");
    for name in ["click", "key", "type", "scroll", "fling"] {
        let text = format!("{{\"token\":\"t\",\"cmd\":\"{name}\"}}");
        assert_eq!(code(&text, false), "input_disabled");
        assert_eq!(parse(&text, true).unwrap(), name);
    }
    assert_eq!(parse("\u{feff}{\"token\":\"t\",\"cmd\":\"ping\"}\n", false).unwrap(), "ping");
    let big = format!("{{\"token\":\"t\",\"cmd\":\"ping\",\"pad\":\"{}\"}}", "a".repeat(Request::MAX_SIZE));
    assert_eq!(code(&big, false), "malformed");
    assert_eq!(Command::ALL.len(), 20);
    for command in Command::ALL {
        assert_eq!(Command::from_name(command.name()), Some(command));
    }
}

#[test]
fn arguments_are_read_as_swift_reads_them() {
    let request = |text: &str| Request::parse(text.as_bytes(), "t", true).unwrap();
    let r = request(
        r#"{"token":"t","cmd":"click","a":"x","b":"","c":7,"d":1.5,"e":true,"f":"12","g":"2.5","h":[1,2.5],"i":[1],"j":["1",2],"k":"true","l":0}"#,
    );
    assert_eq!(r.string("a").as_deref(), Some("x"));
    assert_eq!(r.string("b"), None);
    assert_eq!(r.string("c").as_deref(), Some("7"));
    assert_eq!(r.string("d").as_deref(), Some("1.5"));
    assert_eq!(r.string("e").as_deref(), Some("1"));
    assert_eq!(r.int("f"), Some(12));
    assert_eq!(r.int("d"), Some(1));
    assert_eq!(r.int("a"), None);
    assert_eq!(r.double("g"), Some(2.5));
    assert_eq!(r.point("h"), Some((1., 2.5)));
    assert_eq!(r.point("i"), None);
    assert_eq!(r.point("j"), None);
    assert!(r.bool("k") && r.bool("e") && !r.bool("l") && !r.bool("a"));
    assert!(r.args.get("token").is_none() && r.args.get("cmd").is_none());
}

const MAIN: &str = r#"meta width = 300
meta height = 400
state count = 0
state name = ""
VStack(spacing: 0) {
    Button("Add") { count = count + 1 }.id("add")
    Text("Count " + str(count)).id("label")
    TextField("Name", text: $name).id("field")
    Text("Hello " + name).id("greeting")
    Scroll {
        VStack(spacing: 0) {
            Rect().width(200).height(100).id("one")
            Rect().width(200).height(100).id("two")
            Rect().width(200).height(100).id("three")
            Rect().width(200).height(100).id("four")
            Rect().width(200).height(100).id("five")
            Rect().width(200).height(100).id("six")
        }
    }.id("list").frame(width: 300, height: 200)
}
"#;

const PAGE: &str = r#"meta width = 200
meta height = 100
Text("Second page").id("second")
"#;

struct Session {
    socket: String,
    token: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), String>>>,
    directory: PathBuf,
    pub main: PathBuf,
    pub page: PathBuf,
}

impl Session {
    fn start(name: &str, input: bool) -> Self {
        Self::start_with(name, MAIN, input)
    }

    fn start_with(name: &str, source: &str, input: bool) -> Self {
        let directory = folder(name);
        let main = directory.join("main.loom");
        let page = directory.join("page.loom");
        fs::write(&main, source).unwrap();
        fs::write(&page, PAGE).unwrap();
        let info = directory.join("info.json");
        let socket = directory.join("s").join("inspector.sock");
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (stop, info, main, socket) = (stop.clone(), info.clone(), main.clone(), socket.clone());
            std::thread::spawn(move || {
                let server = Server::start(socket.to_str().unwrap(), &info, Some("secret".into()), input)
                    .map_err(|e| e.to_string())?;
                let env = Environment::default();
                let mut host = Host::new(&server, &stop, &env, None, Record::empty());
                host.run(&main, "main", "default")
            })
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        while !info.exists() {
            assert!(Instant::now() < deadline, "the server did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let text = fs::read_to_string(&info).unwrap();
        let info = json::parse(&text).unwrap();
        Self {
            socket: info.string("socket").unwrap().into(),
            token: info.string("token").unwrap().into(),
            stop,
            thread: Some(thread),
            directory,
            main,
            page,
        }
    }

    fn call(&self, command: &str, args: &str) -> Value {
        let text = send(
            &self.socket,
            &format!("{{\"token\":\"{}\",\"cmd\":\"{command}\"{}{args}}}\n", self.token, if args.is_empty() { "" } else { "," }),
        );
        assert!(text.ends_with('\n') && !text[..text.len() - 1].contains('\n'), "{text}");
        json::parse(&text).unwrap_or_else(|| panic!("not JSON: {text}"))
    }

    fn ok(&self, command: &str, args: &str) -> Value {
        let reply = self.call(command, args);
        assert!(reply.field("ok").is_truthy(), "{command} {args}: {}", loom_tools::protocol::encode(&reply));
        reply
    }

    fn error(&self, command: &str, args: &str) -> (String, String) {
        let reply = self.call(command, args);
        assert!(!reply.field("ok").is_truthy(), "{command} {args} did not fail");
        (reply.string("error").unwrap().into(), reply.string("message").unwrap().into())
    }

    fn text_shown(&self, text: &str) -> bool {
        self.call("wait", &format!("\"text\":\"{text}\",\"timeout\":0")).field("ok").is_truthy()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn failures_are_the_same_text_as_in_swift() {
    let s = Session::start("failures", false);
    let reply = |line: &str| send(&s.socket, line);
    assert_eq!(
        reply("not json\n"),
        "{\"error\":\"malformed\",\"message\":\"The request is not a JSON object with a string \\\"cmd\\\".\",\"ok\":false}\n"
    );
    assert_eq!(
        reply("{\"cmd\":\"ping\"}\n"),
        "{\"error\":\"unauthorized\",\"message\":\"Missing or wrong token.\",\"ok\":false}\n"
    );
    let token = &s.token;
    assert_eq!(
        reply(&format!("{{\"token\":\"{token}\",\"cmd\":\"explode\"}}\n")),
        "{\"error\":\"unknown_command\",\"message\":\"Unknown command \\\"explode\\\".\",\"ok\":false}\n"
    );
    assert_eq!(
        reply(&format!("{{\"token\":\"{token}\",\"cmd\":\"click\",\"id\":\"add\"}}\n")),
        "{\"error\":\"input_disabled\",\"message\":\"Input commands are off. Enable Developer > Dev Inspector > Allow Input.\",\"ok\":false}\n"
    );
    assert_eq!(
        reply(&format!("{{\"token\":\"{token}\",\"cmd\":\"ping\"}}")).as_str(),
        format!("{{\"input\":false,\"ok\":true,\"pid\":{}}}\n", std::process::id())
    );
    assert_eq!(reply(""), reply("\n"));
}

#[test]
fn a_silent_client_holds_up_nobody() {
    let s = Session::start("silent", false);
    let _quiet = UnixStream::connect(&s.socket).unwrap();
    assert!(s.ok("ping", "").field("pid").as_double().is_some());
}

#[test]
fn windows_and_screens_describe_the_open_screen() {
    let s = Session::start("windows", true);
    let windows = s.ok("windows", "");
    let window = &windows.field("windows").as_list().unwrap()[0];
    assert_eq!(window.integer("id"), Some(1));
    assert_eq!(window.string("title"), Some("main"));
    assert_eq!(window.string("class"), Some("LoomScreen"));
    assert_eq!(window.field("frame").as_list().unwrap().len(), 4);
    assert_eq!(window.field("content").as_list().unwrap()[2].as_double(), Some(300.));
    assert!(window.field("key").is_truthy() && window.field("main").is_truthy());
    let screens = s.ok("screens", "");
    let loom = &screens.field("loom").as_list().unwrap()[0];
    assert_eq!(loom.string("screen"), Some("main"));
    assert_eq!(loom.field("skin").string("status"), Some("inactive"));
    assert_eq!(screens.field("navigation").integer("depth"), Some(1));
    assert!(screens.field("modals").as_list().unwrap().is_empty());
    assert!(!screens.field("hiddenChatOnScreen").is_truthy());
}

#[test]
fn input_reaches_the_screen_as_a_person_would_give_it() {
    let s = Session::start("input", true);
    assert!(s.text_shown("Count 0"));
    s.ok("click", "\"id\":\"add\"");
    assert!(s.text_shown("Count 1"));
    s.ok("click", "\"id\":\"add\",\"count\":3");
    assert!(s.text_shown("Count 4"));
    s.ok("click", "\"point\":[149,70]");
    assert!(s.text_shown("Count 5"));
    s.ok("click", "\"point\":[2,2]");
    assert!(s.text_shown("Count 5"));
    // type goes to the focused field
    s.ok("click", "\"id\":\"field\"");
    s.ok("type", "\"text\":\"Ada\"");
    assert!(s.text_shown("Hello Ada"));
    s.ok("key", "\"key\":\"escape\"");
    s.ok("key", "\"key\":\"cmd+shift+k\"");
}

#[test]
fn argument_mistakes_have_the_codes_of_swift() {
    let s = Session::start("arguments", true);
    let code = |c: &str, a: &str| s.error(c, a);
    assert_eq!(code("key", ""), ("bad_argument".into(), "Missing or invalid \"key\".".into()));
    assert_eq!(code("key", "\"key\":\"nonsense\""), ("bad_argument".into(), "Missing or invalid \"key\".".into()));
    assert_eq!(code("key", "\"key\":\"cmd+\"").0, "bad_argument");
    assert_eq!(code("type", "\"text\":\"\""), ("bad_argument".into(), "Missing or invalid \"text\".".into()));
    assert_eq!(code("click", ""), ("bad_argument".into(), "Missing or invalid \"id, axid or point\".".into()));
    assert_eq!(code("click", "\"id\":\"absent\""), ("not_found".into(), "Element absent not found.".into()));
    assert_eq!(code("click", "\"axid\":\"native\""), ("not_found".into(), "View native not found.".into()));
    assert_eq!(code("click", "\"id\":\"add\",\"window\":9"), ("not_found".into(), "Window 9 not found.".into()));
    assert_eq!(code("scroll", ""), ("bad_argument".into(), "Missing or invalid \"id, axid or point\".".into()));
    assert_eq!(code("fling", "\"direction\":\"left\""), ("bad_argument".into(), "Missing or invalid \"direction\".".into()));
    assert_eq!(code("wait", ""), ("bad_argument".into(), "Missing or invalid \"id or text\".".into()));
    assert_eq!(code("wait", "\"id\":\"absent\",\"timeout\":0.2"), ("timeout".into(), "Nothing matched before the timeout.".into()));
    assert_eq!(code("open", ""), ("bad_argument".into(), "Missing or invalid \"route\".".into()));
    assert_eq!(code("open", "\"route\":\"/nowhere/absent.loom\""), ("not_found".into(), "Screen /nowhere/absent.loom not found.".into()));
    assert_eq!(code("close", ""), ("not_found".into(), "A modal not found.".into()));
    assert_eq!(code("back", "\"window\":2"), ("not_found".into(), "Window 2 not found.".into()));
    assert_eq!(code("step", "\"direction\":\"sideways\"").0, "disabled");
    assert_eq!(code("step", "").0, "disabled");
    for name in ["shot", "record_start", "record_stop", "replay", "mock", "stubs"] {
        assert_eq!(code(name, "").0, "unsupported");
    }
    s.ok("scroll", "\"point\":[5,5],\"dy\":-40");
    s.ok("fling", "\"point\":[5,5],\"velocity\":1000");
}

#[test]
fn wait_finds_what_is_there_and_what_comes_later() {
    let s = Session::start("wait", true);
    assert_eq!(s.ok("wait", "\"id\":\"label\"").field("found"), &Value::Bool(true));
    assert_eq!(s.ok("wait", "\"text\":\"Count 0\",\"id\":\"label\"").field("found"), &Value::Bool(true));
    // below the viewport of the list
    assert_eq!(s.error("wait", "\"id\":\"six\",\"timeout\":0").0, "timeout");
    s.ok("scroll", "\"id\":\"list\",\"dy\":-400");
    assert_eq!(s.ok("wait", "\"id\":\"six\"").field("found"), &Value::Bool(true));
    assert_eq!(s.error("wait", "\"id\":\"one\",\"timeout\":0").0, "timeout");
    s.ok("scroll", "\"id\":\"list\",\"dy\":400");
    assert_eq!(s.ok("wait", "\"id\":\"one\"").field("found"), &Value::Bool(true));
}

#[test]
fn a_fling_moves_a_list_with_a_finger_and_a_glide() {
    let s = Session::start("fling", true);
    let reply = s.ok("fling", "\"id\":\"list\",\"direction\":\"down\",\"velocity\":6000,\"sample\":true");
    assert!(reply.field("distance").as_double().unwrap() < -1000.);
    assert_eq!(reply.field("interrupted"), &Value::Bool(false));
    assert_eq!(reply.integer("events"), Some(reply.field("log").as_list().unwrap().len() as i64));
    let log = reply.field("log").as_list().unwrap();
    assert_eq!(log[0].as_list().unwrap()[3].as_double(), Some(128.));
    assert_eq!(log.last().unwrap().as_list().unwrap()[4].as_double(), Some(3.));
    let sum = log.iter().map(|e| e.as_list().unwrap()[2].as_double().unwrap()).sum::<f64>();
    assert_eq!(sum, reply.field("distance").as_double().unwrap());
    assert_eq!(reply.field("viewport").as_list().unwrap().len(), 4);
    // the list reached its end, so the last row is there
    assert_eq!(s.ok("wait", "\"id\":\"six\"").field("found"), &Value::Bool(true));
    let up = s.ok("fling", "\"id\":\"list\",\"velocity\":6000");
    assert!(up.field("distance").as_double().unwrap() > 1000.);
    assert_eq!(s.ok("wait", "\"id\":\"one\"").field("found"), &Value::Bool(true));
}

#[test]
fn screens_open_and_close_as_a_stack() {
    let s = Session::start("stack", true);
    let page = s.page.to_str().unwrap().to_string();
    s.ok("open", &format!("\"route\":\"{page}\""));
    assert_eq!(s.ok("windows", "").field("windows").as_list().unwrap()[0].string("title"), Some(page.as_str()));
    assert_eq!(s.ok("wait", "\"id\":\"second\"").field("found"), &Value::Bool(true));
    assert_eq!(s.ok("screens", "").field("navigation").integer("depth"), Some(2));
    assert_eq!(s.error("close", "").0, "not_found");
    s.ok("open", &format!("\"route\":\"{page}\",\"presentation\":\"modal\""));
    let screens = s.ok("screens", "");
    assert_eq!(screens.field("modals").as_list().unwrap().len(), 1);
    assert_eq!(screens.field("navigation").integer("depth"), Some(2));
    assert_eq!(screens.field("loom").as_list().unwrap().len(), 2);
    s.ok("close", "");
    assert_eq!(s.ok("screens", "").field("modals").as_list().unwrap().len(), 0);
    s.ok("back", "");
    assert_eq!(s.ok("screens", "").field("navigation").integer("depth"), Some(1));
    assert_eq!(s.ok("wait", "\"id\":\"add\"").field("found"), &Value::Bool(true));
    // the root has nothing to go back to
    s.ok("back", "");
    assert_eq!(s.ok("screens", "").field("navigation").integer("depth"), Some(1));
    assert_eq!(s.error("open", "\"route\":\"x\",\"presentation\":\"sheet\"").0, "bad_argument");
    assert!(s.main.exists());
}

#[test]
fn tree_returns_window_and_loom_elements_with_filters_and_flags() {
    let s = Session::start("tree", true);
    let reply = s.ok("tree", "");
    assert!(!reply.contains("views"));
    let window = reply.field("window");
    assert_eq!(window.integer("id"), Some(1));
    assert_eq!(window.string("title"), Some("main"));
    let loom = reply.field("loom").as_list().unwrap();
    assert_eq!(loom.len(), 1);
    let entry = &loom[0];
    assert_eq!(entry.string("screen"), Some("main"));
    assert!(entry.string("title").is_some());
    let bounds = entry.field("frame").as_list().unwrap();
    assert_eq!(bounds.len(), 4);
    assert_eq!(bounds[0].as_double(), Some(0.));
    assert_eq!(bounds[1].as_double(), Some(0.));
    assert_eq!(bounds[2].as_double(), Some(300.));
    assert_eq!(bounds[3].as_double(), Some(400.));
    let elements = entry.field("elements").as_list().unwrap();
    fn by_id<'a>(list: &'a [Value], id: &str) -> Option<&'a Value> {
        list.iter().find(|e| e.string("id") == Some(id))
    }
    let add = by_id(elements, "add").unwrap();
    assert_eq!(add.field("frame").as_list().unwrap().len(), 4);
    assert_eq!(by_id(elements, "six").unwrap().field("offscreen"), &Value::Bool(true));
    assert_eq!(by_id(elements, "one").unwrap().field("offscreen"), &Value::Null);

    let shallow = s.ok("tree", "\"depth\":0");
    let shallow_elements = shallow.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    assert!(!shallow_elements.is_empty());
    assert!(shallow_elements.iter().all(|e| e.integer("depth") == Some(0)));

    let limited = s.ok("tree", "\"limit\":2");
    let limited_elements = limited.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    assert_eq!(limited_elements.len(), 2);

    let filtered = s.ok("tree", "\"element\":\"list\"");
    let filtered_elements = filtered.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    assert!(by_id(filtered_elements, "list").is_some());
    assert!(by_id(filtered_elements, "add").is_none());

    let missing_element = s.ok("tree", "\"element\":\"nope\"");
    assert!(
        missing_element.field("loom").as_list().unwrap()[0]
            .field("elements")
            .as_list()
            .unwrap()
            .is_empty()
    );

    let asked = s.ok("tree", "\"question\":\"why is this clipped\"");
    let asked_elements = asked.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    assert!(asked_elements.iter().any(|e| e.string("why").is_some()));

    let legacy = s.ok("tree", "\"legacy\":true");
    assert_eq!(legacy.field("views").as_list().unwrap().len(), 0);

    assert_eq!(
        s.error("tree", "\"window\":9"),
        ("not_found".into(), "Window 9 not found.".into())
    );

    s.ok("click", "\"id\":\"field\"");
    let focused_reply = s.ok("tree", "");
    let focused_elements = focused_reply.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    assert_eq!(
        by_id(focused_elements, "field").unwrap().field("focused"),
        &Value::Bool(true)
    );
    assert_eq!(
        by_id(focused_elements, "add").unwrap().field("focused"),
        &Value::Null
    );
}

#[test]
fn tree_marks_disabled_elements_and_redacts_secrets() {
    let source = r#"meta width = 300
meta height = 200
state phrase = "hunter2"
VStack(spacing: 4) {
    Button("Off") { phrase = "" }.disabled(true).id("off")
    TextField("Passcode", text: $phrase).secure(true).id("secret")
    Text(phrase).id("echo")
}
"#;
    let s = Session::start_with("tree-flags-secrets", source, true);
    let reply = s.ok("tree", "");
    let encoded = loom_tools::protocol::encode(&reply);
    assert!(!encoded.contains("hunter2"), "secret leaked: {encoded}");
    let elements = reply.field("loom").as_list().unwrap()[0]
        .field("elements")
        .as_list()
        .unwrap();
    let by_id = |id: &str| elements.iter().find(|e| e.string("id") == Some(id)).unwrap();
    assert_eq!(by_id("off").field("disabled"), &Value::Bool(true));
    assert_eq!(by_id("secret").field("secure"), &Value::Bool(true));
    assert_eq!(by_id("secret").string("text"), Some("<redacted>"));
    assert_eq!(by_id("echo").string("text"), Some("<redacted>"));
}
