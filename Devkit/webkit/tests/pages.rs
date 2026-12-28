#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    fs::{self, Permissions},
    io::{Read, Write},
    net::TcpListener,
    os::{
        fd::OwnedFd,
        unix::{fs::PermissionsExt, net::UnixStream},
    },
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

struct Engine {
    child: Child,
    stream: UnixStream,
    seen: Vec<Value>,
    size: (u32, u32),
    pixels: Vec<u8>,
    refused: &'static str,
}

const PAGE: &str = "<title>First</title><body style='margin:0;background:#fff'><button style='position:absolute;left:0;top:0;width:100px;height:40px' onclick=\"this.style.background='#f00';window.webkit.messageHandlers.app.postMessage({said:'click',count:3})\">b</button>\
<input style='position:absolute;left:0;top:50px;width:150px;height:30px' oninput=\"window.webkit.messageHandlers.app.postMessage({typed:this.value})\">\
<a href='app://site/second' style='position:absolute;left:0;top:100px;width:100px;height:40px;background:#0f0'>next</a>\
<div style='position:absolute;top:1000px'>low</div>\
<iframe sandbox='allow-scripts' style='display:none' src='app://site/frame'></iframe>";

const FORM: &str = "<body style='margin:0;font:16px monospace;background:#123'>\
<select style='position:absolute;left:10px;top:5px;width:100px;height:30px' onchange=\"window.webkit.messageHandlers.app.postMessage({chosen:this.value})\"><option>One<optgroup label=More><option disabled>Two<option value=3>Three</optgroup></select>\
<input id=line style='position:absolute;left:10px;top:50px;width:150px;height:30px;padding:0 4px;border:1px solid;font:inherit;background:#fff;color:#f00' oninput=\"window.webkit.messageHandlers.app.postMessage({typed:this.value,kind:event.inputType})\">\
<textarea id=text style='position:absolute;left:10px;top:90px;width:100px;height:60px;padding:0;border:0;font:inherit;line-height:20px'>one two three four</textarea>\
<div id=rich contenteditable style='position:absolute;left:120px;top:90px;width:70px;line-height:20px'>ab</div>\
<input id=pass type=password style='position:absolute;left:0;top:200px'>\
<iframe id=inner src='app://site/form-frame' style='position:absolute;left:30px;top:300px;border:0'></iframe>";

const CLIPBOARD: &str = "<body style='margin:0'><script>const tell = body => window.webkit.messageHandlers.app.postMessage(body)</script>\
<button style='position:absolute;left:0;top:0;width:100px;height:40px' onclick=\"navigator.clipboard.readText().then(read => tell({read}), error => tell({read: error.name}))\">paste</button>\
<button style='position:absolute;left:0;top:40px;width:100px;height:40px' onclick=\"navigator.clipboard.writeText('address').then(() => tell('written'))\">copy</button>\
<input id=old value=older style='position:absolute;left:0;top:120px'>\
<button style='position:absolute;left:0;top:80px;width:100px;height:40px' onclick=\"old.select(); document.execCommand('copy'); tell('written')\">old</button>";

const MENUS: &str = "<body style='margin:0'><style>body > * {position:absolute;left:0;height:20px;width:100px;margin:0;padding:0;border:0}</style>\
<a href='second' style='top:0'>link link link</a><input id=line value='one two' style='top:30px'><input id=secret type=password value='secret' style='top:60px'>\
<div style='top:90px'>plain words</div><input id=own value='own menu' style='top:120px' oncontextmenu='event.preventDefault(); window.asked = true'>";

impl Engine {
    fn start(mut open: Value) -> Self {
        let (stream, other) = UnixStream::pair().unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_loom-webkit")).stdin(Stdio::from(OwnedFd::from(other))).stdout(Stdio::null()).spawn().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut engine = Self { child, stream, seen: Vec::new(), size: (0, 0), pixels: Vec::new(), refused: "refused" };
        engine.until("ready");
        for (name, value) in [("do", json!("open")), ("message", json!("app")), ("store", json!("private")), ("schemes", json!(["app"]))] {
            if open[name].is_null() {
                open[name] = value;
            }
        }
        engine.send(open);
        engine.send(json!({"do": "size", "width": 200, "height": 160, "scale": 1}));
        engine
    }

    fn send(&mut self, mut command: Value) {
        command["page"] = 1.into();
        let text = command.to_string();
        self.stream.write_all(&(text.len() as u32).to_le_bytes()).unwrap();
        self.stream.write_all(text.as_bytes()).unwrap();
    }

    fn next(&mut self) -> Option<Value> {
        let mut head = [0; 5];
        self.stream.read_exact(&mut head).expect("the engine is silent");
        let mut body = vec![0; u32::from_le_bytes(head[..4].try_into().unwrap()) as usize];
        self.stream.read_exact(&mut body).unwrap();
        if head[4] == 1 {
            return Some(serde_json::from_slice(&body).unwrap());
        }
        let head: Vec<usize> = body[..28].chunks(4).map(|part| u32::from_le_bytes(part.try_into().unwrap()) as usize).collect();
        let [_, width, height, left, top, across, down] = head[..] else { unreachable!() };
        if self.size != (width as u32, height as u32) {
            self.size = (width as u32, height as u32);
            self.pixels = vec![0; width * height * 4];
        }
        for row in 0..down {
            let to = ((top + row) * width + left) * 4;
            self.pixels[to..to + across * 4].copy_from_slice(&body[28 + row * across * 4..][..across * 4]);
        }
        self.send(json!({"do": "shown"}));
        None
    }

    fn until(&mut self, event: &str) -> Value {
        self.wait(|seen| seen["event"] == event)
    }

    fn wait(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let Some(event) = self.next() else { continue };
            if event["event"] == "decide" {
                let allowed = !event["url"].as_str().unwrap().contains(self.refused);
                self.send(json!({"do": "answer", "question": event["question"], "value": allowed}));
            }
            if event["event"] == "resource" {
                let url = event["url"].as_str().unwrap();
                let frame = url.strip_prefix("app://site/frame-").map(|kind| format!("<body style='margin:0'><iframe src='go-{kind}' style='border:0'></iframe>"));
                let asks = url.split_once("/asks-").and_then(|(_, how)| how.split_once('-')).map(|(kind, how)| {
                    let act = match how {
                        "script" => "location.href = to",
                        "link" => "document.links[0].click()",
                        "loose" => "Object.assign(document.createElement('a'), {href: to}).click()",
                        "event" => "Object.assign(document.createElement('a'), {href: to}).dispatchEvent(new MouseEvent('click'))",
                        "form" => "document.forms[0].submit()",
                        "blank" => "document.forms[1].submit()",
                        "window" => "window.open(to)",
                        _ => "0",
                    };
                    format!("<body style='margin:0'><a href='{kind}://x' style='position:absolute;width:100px;height:40px'>a</a><form action='{kind}://x'></form><form action='{kind}://x' target=_blank></form>\
<script>const to = '{kind}://x'; setTimeout(() => {act}, 50); setTimeout(() => window.webkit.messageHandlers.app.postMessage('over'), 400)</script>")
                });
                let shows = url.strip_prefix("app://site/shows-").map(|how| format!("<iframe src='app://advert/asks-{how}' style='position:absolute;left:0;top:0;border:0'></iframe>"));
                let body = match url {
                    "app://site/first" => PAGE,
                    "app://site/look" => "<style>body{background:#fff}@media(prefers-color-scheme:dark){body{background:#123}}</style><body><script>const look = matchMedia('(prefers-color-scheme:dark)'), seen = [look.matches]; look.onchange = () => seen.push(look.matches)</script>",
                    "app://site/form" => FORM,
                    "app://site/clipboard" | "app://other/clipboard" => CLIPBOARD,
                    "app://site/form-frame" => "<body style='margin:0'><input style='position:absolute;left:20px;top:10px;width:80px;height:20px;padding:0;border:0'>",
                    "app://site/second" => "<title>Second</title>two",
                    "app://site/go-link" => "<body style='margin:0'><a href='second' style='position:absolute;width:100px;height:40px'>a</a>",
                    "app://site/go-script" => "<body style='margin:0'><button style='position:absolute;width:100px;height:40px' onclick=\"location.href='second'\">b</button>",
                    "app://site/go-later" => "<body style='margin:0'><button style='position:absolute;width:100px;height:40px' onclick=\"setTimeout(() => location.href = 'second', 100)\">b</button>",
                    "app://site/go-get" => "<body style='margin:0'><form action=second><button style='position:absolute;width:100px;height:40px'>b</button></form>",
                    "app://site/go-post" => "<body style='margin:0'><form action=second method=post><button style='position:absolute;width:100px;height:40px'>b</button></form>",
                    "app://site/menus" => MENUS,
                    "app://site/frame" => "<script>window.webkit.messageHandlers.app.postMessage({from:'frame'})</script>",
                    _ => frame.as_deref().or(asks.as_deref()).or(shows.as_deref()).unwrap_or_default(),
                };
                let answer = json!({"status": 200, "headers": {"Content-Type": "text/html"}, "body": glib::base64_encode(body.as_bytes()).as_str()});
                self.send(json!({"do": "answer", "question": event["question"], "value": answer}));
            }
            self.seen.push(event.clone());
            if wanted(&event) {
                return event;
            }
        }
    }

    fn load(&mut self, url: &str) {
        self.send(json!({"do": "load", "url": url}));
        self.until("finished");
    }

    fn order(&mut self) -> Vec<String> {
        let kept = ["address", "decide", "started", "redirected", "committed", "finished", "failed", "window"];
        self.seen.drain(..).filter_map(|event| event["event"].as_str().map(str::to_owned)).filter(|event| kept.contains(&event.as_str())).collect()
    }

    fn click(&mut self, x: u32, y: u32) {
        self.press(x, y, 1);
    }

    fn press(&mut self, x: u32, y: u32, button: u32) {
        self.send(json!({"do": "pointer", "kind": 0, "x": x, "y": y}));
        for kind in [1, 2] {
            self.send(json!({"do": "pointer", "kind": kind, "x": x, "y": y, "button": button, "clicks": 1}));
        }
    }

    fn commands(&mut self, x: u32, y: u32) -> Vec<(String, bool)> {
        self.press(x, y, 3);
        let offered = self.wait(|event| event["event"] == "options");
        offered["entries"].as_array().unwrap().iter().map(|entry| (entry["command"].as_str().unwrap().to_owned(), entry["enabled"] == true)).collect()
    }

    fn call(&mut self, function: &str, arguments: Value, isolated: bool) -> Value {
        self.send(json!({"do": "call", "function": function, "arguments": arguments, "isolated": isolated, "call": 7}));
        self.wait(|event| event["event"] == "answer" && event["call"] == 7)
    }

    fn field(&mut self, focus: &str) -> Value {
        self.send(json!({"do": "run", "script": focus, "call": 8}));
        self.wait(|event| event["event"] == "field" && event["field"].is_object())["field"].clone()
    }

    fn color(&mut self, x: usize, y: usize, wanted: [u8; 3]) {
        for _ in 0..200 {
            let at = (y * self.size.0 as usize + x) * 4;
            if self.pixels.get(at..at + 3) == Some(&wanted) {
                return;
            }
            self.next();
        }
        panic!("the color did not change");
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        let _ = self.child.wait();
    }
}

#[test]
fn a_page_is_drawn_and_takes_clicks_the_wheel_and_text() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/first");
    engine.color(180, 20, [255, 255, 255]);
    engine.color(90, 130, [0, 255, 0]);
    engine.send(json!({"do": "focus", "value": true}));
    engine.click(50, 20);
    let message = engine.wait(|event| event["event"] == "message" && event["body"]["said"] == "click");
    assert_eq!((&message["main"], &message["origin"], &message["body"]["count"]), (&json!(true), &json!("app://site"), &json!(3)));
    engine.color(5, 10, [0, 0, 255]);
    engine.click(50, 65);
    engine.wait(|event| event["event"] == "cursor" && event["shape"] == "text");
    let focused = engine.call("while (document.activeElement.tagName !== 'INPUT') await new Promise(requestAnimationFrame); await new Promise(done => setTimeout(done, 100)); return true", json!({}), false);
    assert_eq!(focused["value"], true);
    for text in ["h", "ж", "!"] {
        for down in [true, false] {
            engine.send(json!({"do": "key", "key": text, "text": text, "down": down}));
        }
    }
    engine.wait(|event| event["body"]["typed"] == "hж!");
    engine.send(json!({"do": "key", "key": "backspace", "down": true}));
    engine.wait(|event| event["body"]["typed"] == "hж");
    engine.send(json!({"do": "wheel", "x": 180, "y": 80, "dx": 0, "dy": 2}));
    let moved = engine.call("while (!window.scrollY) await new Promise(requestAnimationFrame); return true", json!({}), false);
    assert_eq!(moved["value"], true);
}

#[test]
fn a_page_has_the_look_of_the_app_and_follows_it() {
    let mut engine = Engine::start(json!({}));
    for (step, (is_dark, color)) in [(true, [0x33, 0x22, 0x11]), (false, [255, 255, 255]), (true, [0x33, 0x22, 0x11])].into_iter().enumerate() {
        engine.send(json!({"do": "size", "width": 200, "height": 160, "scale": 1, "dark": is_dark}));
        if step == 0 {
            engine.load("app://site/look");
        }
        engine.color(100, 80, color);
    }
    assert_eq!(engine.call("return seen", json!({}), false)["value"], json!([true, false, true]));
}

#[test]
fn a_frame_in_a_sandbox_has_no_origin() {
    let mut engine = Engine::start(json!({}));
    engine.send(json!({"do": "load", "url": "app://site/first"}));
    let message = engine.wait(|event| event["body"]["from"] == "frame");
    assert_eq!((&message["main"], &message["origin"]), (&json!(false), &Value::Null));
}

#[test]
fn only_the_user_can_open_the_folder_of_the_pages() {
    let folder = std::env::temp_dir().join(format!("loom-pages-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
    let mut engine = Engine::start(json!({"folder": folder, "store": "shared"}));
    engine.load("app://site/second");
    let modes = [folder.clone(), folder.join("shared")].map(|path| fs::metadata(path).unwrap().permissions().mode() & 0o777);
    drop(engine);
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(modes, [0o700; 2]);
}

#[test]
fn loads_links_and_history_come_in_order() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/first");
    let order = engine.order();
    assert_eq!(order.first().map(String::as_str), Some("address"), "{order:?}");
    engine.click(50, 120);
    engine.until("finished");
    let link = engine.seen.iter().find(|event| event["event"] == "decide").unwrap();
    assert_eq!((&link["link"], &link["window"], &link["url"]), (&json!(true), &json!(false), &json!("app://site/second")));
    let order = engine.order();
    let at = |name: &str| order.iter().position(|event| event == name).unwrap();
    assert!(at("decide") < at("started") && at("started") < at("committed") && at("committed") < at("finished"), "{order:?}");
    engine.send(json!({"do": "back"}));
    engine.until("finished");
    let history = engine.seen.iter().rfind(|event| event["event"] == "history").unwrap().clone();
    assert_eq!((history["back"].as_array().unwrap().len(), history["forward"].as_array().unwrap().len()), (0, 1));
    engine.send(json!({"do": "go", "item": history["forward"][0]}));
    engine.wait(|event| event["event"] == "address" && event["url"] == "app://site/second");
}

#[test]
fn only_a_clicked_link_is_a_link() {
    let mut engine = Engine::start(json!({}));
    engine.refused = "second";
    for (kind, link) in [("link", true), ("script", false), ("later", false), ("get", false), ("post", false)] {
        for page in [format!("app://site/go-{kind}"), format!("app://site/frame-{kind}")] {
            engine.load(&page);
            engine.click(50, 20);
            let asked = engine.wait(|event| event["event"] == "decide" && event["url"].as_str().unwrap().contains("second"));
            assert_eq!(asked["link"], link, "{page}");
        }
    }
}

#[test]
fn a_right_click_offers_what_can_be_done_with_the_text_or_the_link() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/menus");
    engine.send(json!({"do": "focus", "value": true}));
    let entry = |command: &str, enabled: bool| (command.to_owned(), enabled);
    let fresh = [entry("cut", false), entry("copy", false), entry("paste", true), entry("selectAll", true)];
    let selected = [entry("cut", true), entry("copy", true), entry("paste", true), entry("selectAll", true)];
    assert_eq!(engine.commands(50, 10), [entry("copyLink", true)]);
    engine.send(json!({"do": "choose", "index": 0}));
    assert_eq!(engine.wait(|event| event["event"] == "copied")["text"], "app://site/second");
    assert_eq!(engine.commands(50, 40), fresh);
    engine.send(json!({"do": "choose", "index": 3}));
    assert_eq!(engine.commands(5, 40), selected);
    engine.send(json!({"do": "choose", "index": 0}));
    assert_eq!(engine.wait(|event| event["event"] == "copied")["text"], "one two");
    assert_eq!(engine.commands(50, 40), fresh);
    engine.send(json!({"do": "choose", "index": 2, "text": "pasted"}));
    engine.send(json!({"do": "choose", "index": 2, "text": "again"}));
    let line = engine.call("while (line.value !== 'pasted') await new Promise(requestAnimationFrame); await new Promise(done => setTimeout(done, 100)); return line.value", json!({}), false);
    assert_eq!(line["value"], "pasted");
    engine.call("secret.select()", json!({}), false);
    assert_eq!(engine.commands(50, 70), fresh);
    engine.send(json!({"do": "choose"}));
    assert_eq!(engine.commands(50, 100), []);
    engine.call("own.select()", json!({}), false);
    engine.seen.clear();
    engine.press(50, 130, 3);
    engine.call("while (!window.asked) await new Promise(requestAnimationFrame); await new Promise(done => setTimeout(done, 300))", json!({}), false);
    assert!(engine.seen.iter().all(|event| event["event"] != "options" || event["entries"] == json!([])), "{:?}", engine.seen);
}

#[test]
fn refused_pages_leave_the_old_address() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/first");
    engine.order();
    engine.send(json!({"do": "load", "url": "app://site/refused"}));
    engine.until("decide");
    let address = engine.wait(|event| event["event"] == "address" && event["url"] == "app://site/first");
    assert!(address["url"].is_string());
}

#[test]
fn scripts_return_values_and_errors() {
    let mut engine = Engine::start(json!({"scripts": [{"source": "window.early = document.title", "end": false, "main": true}, {"source": "window.late = document.title", "end": true, "main": true}]}));
    engine.load("app://site/second");
    assert_eq!(engine.call("return [a + b, window.early, window.late]", json!({"a": 1, "b": 2}), false)["value"], json!([3, "", "Second"]));
    assert_eq!(engine.call("return typeof window.late", json!({}), true)["value"], "undefined");
    assert_eq!(engine.call("return undefined", json!({}), false)["value"], Value::Null);
    assert!(engine.call("throw new Error('no')", json!({}), false)["error"].as_str().unwrap().contains("no"));
    engine.send(json!({"do": "run", "script": "({a: [1, 'x']})", "call": 8}));
    assert_eq!(engine.until("answer")["value"], json!({"a": [1, "x"]}));
    for (text, found) in [("tw", true), ("zebra", false)] {
        engine.send(json!({"do": "find", "text": text, "call": 9}));
        assert_eq!(engine.wait(|event| event["event"] == "answer" && event["call"] == 9)["value"], found);
    }
}

#[test]
fn a_page_tells_when_an_element_fills_the_screen() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/second");
    engine.send(json!({"do": "focus", "value": true}));
    for leaves in [json!({"do": "key", "key": "escape", "down": true}), json!({"do": "load", "url": "app://site/first"})] {
        engine.call("while (document.fullscreenElement) await new Promise(requestAnimationFrame); await document.body.requestFullscreen()", json!({}), false);
        engine.send(leaves);
        engine.wait(|event| event["event"] == "fullscreen" && event["value"] == false);
    }
    let told: Vec<bool> = engine.seen.iter().filter(|event| event["event"] == "fullscreen").map(|event| event["value"] == true).collect();
    assert_eq!(told, [true, false, true, false]);
}

#[test]
fn a_page_loads_its_sounds_and_films() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/second");
    let loads = "for (const kind of ['audio', 'video']) await new Promise(done => Object.assign(document.createElement(kind), { onloadstart: done, src: 'data:,' })); return true";
    assert_eq!(engine.call(loads, json!({}), false)["value"], true);
}

#[test]
fn dialogs_and_windows_are_asked_for() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/second");
    engine.send(json!({"do": "run", "script": "window.sure = confirm('Sure?')", "call": 1}));
    let asked = engine.until("confirm");
    assert_eq!(asked["text"], "Sure?");
    engine.send(json!({"do": "answer", "question": asked["question"], "value": true}));
    assert_eq!(engine.until("answer")["value"], true);
    engine.send(json!({"do": "run", "script": "prompt('x') === null", "call": 2}));
    assert_eq!(engine.until("answer")["value"], true);
    engine.send(json!({"do": "run", "script": "window.open('app://site/other') === null", "call": 3}));
    assert_eq!(engine.until("window")["url"], "app://site/other");
}

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            thread::spawn(move || {
                let mut request = [0; 4096];
                let count = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..count]).into_owned();
                let (status, headers) = match request.split(' ').nth(1) {
                    Some("/moved") => ("302 Found", "Location: /page\r\n"),
                    Some("/lost") => ("302 Found", "Location: /refused\r\n"),
                    Some("/app") => ("302 Found", "Location: tg://x\r\n"),
                    Some("/file") => ("200 OK", "Content-Type: application/zip\r\n"),
                    Some("/slow") => {
                        thread::sleep(Duration::from_secs(30));
                        ("200 OK", "")
                    }
                    _ => ("200 OK", "Content-Type: text/html\r\n"),
                };
                let _ = write!(stream, "HTTP/1.1 {status}\r\n{headers}Content-Length: 2\r\nConnection: close\r\n\r\nhi");
            });
        }
    });
    port
}

#[test]
fn only_the_first_page_is_told_where_it_stands() {
    let url = format!("http://127.0.0.1:{}/page", serve());
    let mut engine = Engine::start(json!({}));
    for (referrer, seen) in [(json!("https://film.test"), "https://film.test"), (json!(""), ""), (Value::Null, "")] {
        engine.send(json!({"do": "load", "url": url, "referrer": referrer}));
        engine.until("finished");
        assert_eq!(engine.call("return document.referrer", json!({}), false)["value"], seen);
        engine.send(json!({"do": "run", "script": "location.href = '/next'", "call": 1}));
        engine.until("finished");
        assert_eq!(engine.call("return document.referrer", json!({}), false)["value"], url.as_str());
    }
}

fn leaves(event: &Value) -> bool {
    let address = event["url"].as_str().unwrap_or_default();
    address.contains("://x") && (event["event"] == "window" || event["event"] == "decide" && (event["link"] == true || address.starts_with("tg:")))
}

#[test]
fn a_frame_opens_nothing_outside_the_page_by_itself() {
    let mut engine = Engine::start(json!({}));
    engine.refused = "://x";
    let opened = |engine: &mut Engine| engine.seen.drain(..).any(|event| leaves(&event));
    for by_key in [false, true] {
        engine.send(json!({"do": "load", "url": "app://site/shows-https-nothing"}));
        engine.wait(|event| event["body"] == "over");
        if by_key {
            engine.send(json!({"do": "focus", "value": true}));
            for key in ["tab", "enter"] {
                for down in [true, false] {
                    engine.send(json!({"do": "key", "key": key, "down": down}));
                }
            }
        } else {
            engine.click(50, 20);
        }
        engine.wait(leaves);
        engine.seen.clear();
    }
    for kind in ["tg", "https"] {
        for how in ["script", "link", "loose", "event", "form", "blank", "window"] {
            for page in ["asks", "shows"] {
                engine.refused = if how == "blank" { "refused" } else { "://x" };
                engine.send(json!({"do": "load", "url": format!("app://site/{page}-{kind}-{how}")}));
                engine.wait(|event| event["body"] == "over");
                assert_eq!(opened(&mut engine), page == "asks" && (kind == "tg" || !["script", "form"].contains(&how)), "{page}-{kind}-{how}");
            }
        }
    }
    let port = serve();
    engine.load(&format!("http://127.0.0.1:{port}/page"));
    let frame = "document.body.append(Object.assign(document.createElement('iframe'), {src})); await new Promise(done => setTimeout(done, 400))";
    engine.call(frame, json!({"src": format!("http://localhost:{port}/app")}), false);
    assert!(!opened(&mut engine), "a frame that is sent on");
    engine.send(json!({"do": "run", "script": "location.href = '/app'", "call": 1}));
    engine.until("failed");
    assert!(opened(&mut engine), "a page that is sent on");
}

#[test]
fn redirects_downloads_and_stops_end_as_on_the_mac() {
    let port = serve();
    let site = |path: &str| format!("http://127.0.0.1:{port}/{path}");
    let mut engine = Engine::start(json!({}));
    engine.load(&site("moved"));
    let order = engine.order();
    assert!(order.iter().any(|event| event == "redirected"), "{order:?}");
    for (path, reason) in [("lost", "interrupted"), ("file", "interrupted")] {
        engine.send(json!({"do": "load", "url": site(path)}));
        let failed = engine.until("failed");
        assert_eq!((&failed["reason"], &failed["committed"]), (&json!(reason), &json!(false)), "{path}");
    }
    engine.send(json!({"do": "load", "url": site("slow")}));
    engine.until("started");
    engine.send(json!({"do": "stop"}));
    assert_eq!(engine.until("failed")["reason"], "cancelled");
    engine.send(json!({"do": "load", "url": "http://nowhere.invalid/"}));
    assert_eq!(engine.until("failed")["reason"], "hostNotFound");
    engine.send(json!({"do": "load", "url": "file:///nowhere"}));
    assert_eq!(engine.until("failed")["reason"], "fileNotFound");
}

fn boxes(helper: u32) -> Vec<(String, bool)> {
    let processes: Vec<(u32, u32, String)> = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| {
            let id = entry.ok()?.file_name().to_str()?.parse().ok()?;
            let status = std::fs::read_to_string(format!("/proc/{id}/status")).ok()?;
            let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name)).map(|value| value.trim().to_owned());
            Some((id, field("PPid:")?.parse().ok()?, field("Name:")?))
        })
        .collect();
    let mut family = vec![helper];
    let mut seen = 0;
    while seen < family.len() {
        let current = family[seen];
        family.extend(processes.iter().filter(|(_, parent, _)| *parent == current).map(|(id, ..)| *id));
        seen += 1;
    }
    let depth = |id: u32| std::fs::read_to_string(format!("/proc/{id}/status")).ok().and_then(|status| status.lines().find_map(|line| line.strip_prefix("NSpid:").map(|ids| ids.split_whitespace().count())));
    processes.iter().filter(|(id, ..)| family.contains(id)).map(|(id, _, name)| (name.clone(), depth(*id) > depth(helper))).collect()
}

#[test]
fn every_page_runs_in_the_sandbox() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/first");
    let boxes = boxes(engine.child.id());
    let pages: Vec<_> = boxes.iter().filter(|(name, _)| name.starts_with("WebKitWebProces")).collect();
    assert!(!pages.is_empty() && pages.iter().all(|(_, is_boxed)| *is_boxed), "{boxes:?}");
}

#[test]
fn without_the_sandbox_no_page_opens() {
    for (name, value) in [("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS", "1"), ("PATH", "/nowhere")] {
        let (mut stream, other) = UnixStream::pair().unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_loom-webkit")).env(name, value).stdin(Stdio::from(OwnedFd::from(other))).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut told = Vec::new();
        stream.read_to_end(&mut told).unwrap();
        assert!(told.is_empty(), "{name}");
        assert!(!child.wait().unwrap().success(), "{name}");
    }
}

#[test]
fn a_page_pastes_only_after_the_person_agrees() {
    let mut other = Engine::start(json!({}));
    other.load("app://other/clipboard");
    other.click(50, 60);
    other.wait(|event| event["body"] == "written");
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/clipboard");
    for (answer, read) in [(json!(false), "NotAllowedError"), (json!("address"), "address"), (json!(false), "NotAllowedError")] {
        engine.click(50, 20);
        let asked = engine.until("paste");
        engine.send(json!({"do": "answer", "question": asked["question"], "value": answer}));
        assert_eq!(engine.wait(|event| event["body"]["read"].is_string())["body"]["read"], read);
    }
}

#[test]
fn a_page_under_wayland_copies_through_the_app() {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/clipboard");
    engine.send(json!({"do": "run", "script": "dispatchEvent(new CustomEvent('loom-copy', { detail: 'forged' }))", "call": 1}));
    engine.until("answer");
    for (y, text) in [(60, "address"), (100, "older")] {
        engine.click(50, y);
        assert_eq!(engine.until("copied")["text"], text);
    }
    engine.click(50, 20);
    engine.until("paste");
}

#[test]
fn a_page_does_not_copy_or_clear_an_existing_clipboard_without_selection() {
    let mut other = Engine::start(json!({}));
    other.load("app://other/clipboard");
    other.click(50, 60);
    other.wait(|event| event["body"] == "written");

    let mut engine = Engine::start(json!({}));
    engine.load("app://site/clipboard");
    engine.send(json!({"do": "copy", "cuts": false}));
    engine.call("document.title", json!({}), false);
    assert!(!engine.seen.iter().any(|event| event["event"] == "copied"));

    engine.click(50, 20);
    let asked = engine.until("paste");
    engine.send(json!({"do": "answer", "question": asked["question"], "value": true}));
    assert_eq!(engine.wait(|event| event["body"]["read"].is_string())["body"]["read"], "address");
}

#[test]
fn a_list_offers_its_entries_and_takes_a_choice() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/form");
    engine.send(json!({"do": "focus", "value": true}));
    for index in [json!(null), json!(3)] {
        engine.click(50, 20);
        let offered = engine.wait(|event| event["event"] == "options" && event["entries"] != json!([]));
        let entry = |title: &str, enabled: bool, header: bool, checked: bool| json!({"title": title, "enabled": enabled, "header": header, "checked": checked});
        assert_eq!(offered["entries"], json!([entry("One", true, false, true), entry("More", false, true, false), entry("Two", false, false, false), entry("Three", true, false, false)]));
        assert_eq!([&offered["x"], &offered["y"], &offered["width"], &offered["height"]], [10, 5, 100, 30]);
        engine.send(json!({"do": "choose", "index": index}));
    }
    engine.wait(|event| event["body"]["chosen"] == "3");
    assert!(!engine.seen.iter().any(|event| event["body"]["chosen"] == "One"));
}

#[test]
fn a_page_tells_where_text_is_typed_and_takes_composed_text() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/form");
    engine.send(json!({"do": "focus", "value": true}));
    let near = |field: &Value, x: f64, y: f64| (field["x"].as_f64().unwrap() - x).abs() < 2.0 && (field["y"].as_f64().unwrap() - y).abs() < 6.0;
    let empty = engine.field("line.focus()");
    assert!(near(&empty, 15.0, 56.0), "{empty}");
    assert_eq!((&empty["color"], &empty["fill"], &empty["size"], &empty["secret"]), (&json!("rgb(255, 0, 0)"), &json!("rgb(255, 255, 255)"), &json!(16), &json!(false)));
    engine.send(json!({"do": "commit", "text": "日本"}));
    engine.wait(|event| event["body"]["typed"] == "日本");
    let after = engine.wait(|event| event["event"] == "field" && event["field"]["x"].as_f64().is_some_and(|x| x > 30.0))["field"].clone();
    assert!(near(&after, 47.0, 56.0), "{after}");
    let wrapped = engine.field("text.focus(); text.setSelectionRange(8, 8)");
    assert!(near(&wrapped, 10.0, 110.0), "{wrapped}");
    let rich = engine.field("rich.focus(); getSelection().collapse(rich.firstChild, 2)");
    assert!(rich["x"].as_f64().unwrap() > 130.0 && near(&rich, rich["x"].as_f64().unwrap(), 90.0), "{rich}");
    assert_eq!(engine.field("pass.focus()")["secret"], true);
    let inner = engine.field("inner.focus(); inner.contentDocument.querySelector('input').focus()");
    assert!(near(&inner, 50.0, 310.0), "{inner}");
    engine.send(json!({"do": "run", "script": "document.activeElement.blur()", "call": 9}));
    engine.wait(|event| event["event"] == "field" && event["field"].is_null());
}

#[test]
fn typing_can_be_undone_and_done_again_unless_the_page_does_it_itself() {
    let mut engine = Engine::start(json!({}));
    engine.load("app://site/form");
    engine.send(json!({"do": "focus", "value": true}));
    engine.field("line.focus()");
    let press = |engine: &mut Engine, key: &str, modifiers: u32| {
        for down in [true, false] {
            engine.send(json!({"do": "key", "key": key, "text": if modifiers == 0 { key } else { "" }, "modifiers": modifiers, "down": down}));
        }
    };
    let undone = |typed: &str| json!({"typed": typed, "kind": "historyUndo"});
    let redone = |typed: &str| json!({"typed": typed, "kind": "historyRedo"});
    press(&mut engine, "a", 0);
    press(&mut engine, "b", 0);
    engine.wait(|event| event["body"]["typed"] == "ab");
    engine.send(json!({"do": "insert", "text": " cd"}));
    engine.wait(|event| event["body"]["typed"] == "ab cd");
    press(&mut engine, "z", 2);
    let back = engine.wait(|event| event["body"]["kind"] == "historyUndo")["body"]["typed"].as_str().unwrap().to_owned();
    assert!(back.len() < 5, "{back}");
    press(&mut engine, "z", 3);
    engine.wait(|event| event["body"] == redone("ab cd"));
    press(&mut engine, "z", 2);
    engine.wait(|event| event["body"] == undone(&back));
    press(&mut engine, "y", 2);
    engine.wait(|event| event["body"] == redone("ab cd"));
    engine.call("window.own = []; line.addEventListener('keydown', event => { own.push(event.key); event.preventDefault() })", json!({}), false);
    press(&mut engine, "z", 2);
    press(&mut engine, "y", 2);
    let kept = engine.call("while (own.length < 2) await new Promise(requestAnimationFrame); await new Promise(done => setTimeout(done, 200)); return [own.join(), line.value]", json!({}), false);
    assert_eq!(kept["value"], json!(["z,y", "ab cd"]));
}
