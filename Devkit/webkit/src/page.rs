use crate::{
    input, pixels::Pixels, scripts, window,
    wire::{self, Host},
};
use glib::ControlFlow;
use gtk::{Window, prelude::*};
use javascriptcore::ValueExt;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs::{self, DirBuilder, Permissions},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use webkit2gtk::{
    BackForwardListItem, FileChooserRequest, FindOptions, LoadEvent, NavigationAction, NavigationPolicyDecision, NavigationType, NetworkError, OptionMenu, PermissionRequest, PolicyDecision, PolicyDecisionType, PolicyError,
    ResponsePolicyDecision, ScriptDialog, ScriptDialogType, URIRequest, URISchemeRequest, URISchemeResponse, UserContentInjectedFrames, UserContentManager, UserMediaPermissionRequest,
    UserScript, UserScriptInjectionTime, WebContext, WebView, WebsiteDataManager, WebsiteDataTypes, ContextMenu, ContextMenuAction, HitTestResult, AuthenticationRequestExt, BackForwardListExt, ContextMenuExt, ContextMenuItemExt, HitTestResultExt, CookieManagerExt, DownloadExt, FileChooserRequestExt, FindControllerExt, NavigationPolicyDecisionExt, OptionMenuExt, PermissionRequestExt, PolicyDecisionExt, ResponsePolicyDecisionExt, SettingsExt, URIRequestExt, URISchemeRequestExt, URISchemeResponseExt, UserContentManagerExt, UserMediaPermissionRequestExt, WebContextExt, WebViewExt, WebsiteDataManagerExt, WebsiteDataManagerExtManual, WebViewExtManual,
};

const MAX_SIDE: f64 = 8192.0;

enum Question {
    Decision(PolicyDecision),
    Dialog(ScriptDialog),
    Files(FileChooserRequest),
    Permission(PermissionRequest),
    Resource(URISchemeRequest),
}

struct Page {
    id: u32,
    host: Host,
    window: Window,
    view: WebView,
    pixels: Pixels,
    questions: RefCell<HashMap<u64, Question>>,
    asked: Cell<u64>,
    items: RefCell<HashMap<u64, BackForwardListItem>>,
    numbered: Cell<u64>,
    failed: Cell<bool>,
    searching: Cell<Option<u64>>,
    options: RefCell<Option<OptionMenu>>,
    commands: RefCell<Vec<Value>>,
    inner: Cell<Option<(f64, f64)>>,
    schemes: Vec<String>,
    wanted: RefCell<HashSet<String>>,
    clicked: Cell<bool>,
    touched: Cell<Option<Instant>>,
    starting: Cell<bool>,
}

#[derive(Default)]
struct Pages {
    open: HashMap<u32, Rc<Page>>,
    stores: HashMap<String, WebsiteDataManager>,
}

const UNBOXED: &str = "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS";

const WEB: [&str; 7] = ["about", "blob", "data", "file", "http", "https", "javascript"];

const TOUCH: Duration = Duration::from_secs(10);

const CLIPBOARD: &str = "WebKitClipboardPermissionRequest";

fn on_wayland() -> bool {
    gdk::Display::default().is_some_and(|display| display.type_().name() == "GdkWaylandDisplay")
}

fn clipboard() -> gtk::Clipboard {
    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD)
}

fn clipboard_owner() -> Option<usize> {
    gdk::selection_owner_get(&gdk::SELECTION_CLIPBOARD).map(|owner| owner.as_ptr() as usize)
}

fn boxed() -> bool {
    let quiet = |program: &str, arguments: &[&str]| Command::new(program).args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success());
    std::env::var_os(UNBOXED).is_none() && quiet("bwrap", &["--ro-bind", "/", "/", "--unshare-pid", "--proc", "/proc", "true"]) && quiet("xdg-dbus-proxy", &["--version"])
}

pub fn run() -> ExitCode {
    let Ok((host, mut stream)) = wire::connect() else {
        eprintln!("loom-webkit opens web pages for LoomDesktop, which starts it.");
        return ExitCode::from(2);
    };
    if !boxed() {
        eprintln!("loom-webkit opens no pages: the sandbox of WebKit needs bwrap and xdg-dbus-proxy, and a system that lets bwrap make user namespaces.");
        return ExitCode::FAILURE;
    }
    if gtk::init().is_err() {
        return ExitCode::FAILURE;
    }
    let pages = RefCell::new(Pages::default());
    let (send, receive) = async_channel();
    thread::spawn(move || {
        while let Ok(command) = wire::read(&mut stream) {
            if send.send(command).is_err() {
                break;
            }
            glib::MainContext::default().wakeup();
        }
        std::process::exit(0);
    });
    host.tell(&json!({"event": "ready"}));
    let context = glib::MainContext::default();
    loop {
        context.iteration(true);
        while let Ok(command) = receive.try_recv() {
            perform(&command, &pages, &host);
        }
    }
}

fn async_channel() -> (std::sync::mpsc::Sender<Value>, std::sync::mpsc::Receiver<Value>) {
    std::sync::mpsc::channel()
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or("")
}

fn perform(command: &Value, pages: &RefCell<Pages>, host: &Host) {
    let id = command["page"].as_u64().unwrap_or(0) as u32;
    match text(command, "do") {
        "open" => {
            let page = Page::open(id, command, &mut pages.borrow_mut(), host.clone());
            pages.borrow_mut().open.insert(id, page);
        }
        "close" => {
            let closed = pages.borrow_mut().open.remove(&id);
            if let Some(page) = closed {
                page.end();
            }
        }
        "quit" => std::process::exit(0),
        "clear" => clear(&store(text(command, "folder"), "shared", &mut pages.borrow_mut())),
        _ => {
            let page = pages.borrow().open.get(&id).cloned();
            if let Some(page) = page {
                page.perform(command);
            }
        }
    }
}

fn clear(store: &WebsiteDataManager) {
    store.clear(WebsiteDataTypes::MEMORY_CACHE | WebsiteDataTypes::DISK_CACHE, glib::TimeSpan(0), gio::Cancellable::NONE, |_| {});
}

fn store(folder: &str, name: &str, pages: &mut Pages) -> WebsiteDataManager {
    if name == "private" || folder.is_empty() {
        return WebsiteDataManager::new_ephemeral();
    }
    let root: PathBuf = Path::new(folder).join(name);
    pages
        .stores
        .entry(name.to_owned())
        .or_insert_with(|| {
            let _ = DirBuilder::new().recursive(true).mode(0o700).create(&root);
            let _ = fs::set_permissions(folder, Permissions::from_mode(0o700));
            let path = |kind: &str| root.join(kind).to_string_lossy().into_owned();
            let store = WebsiteDataManager::builder().base_data_directory(path("data")).base_cache_directory(path("cache")).build();
            if let Some(cookies) = store.cookie_manager() {
                cookies.set_persistent_storage(&path("cookies"), webkit2gtk::CookiePersistentStorage::Sqlite);
            }
            store
        })
        .clone()
}

fn reason(error: &glib::Error) -> &'static str {
    if error.matches(gio::IOErrorEnum::NotFound) {
        return "fileNotFound";
    }
    match (error.kind::<NetworkError>(), error.kind::<PolicyError>(), error.kind::<gio::ResolverError>()) {
        (Some(NetworkError::Cancelled), ..) => "cancelled",
        (Some(NetworkError::FileDoesNotExist), ..) => "fileNotFound",
        (_, Some(PolicyError::FrameLoadInterruptedByPolicyChange), _) => "interrupted",
        (.., Some(_)) => "hostNotFound",
        _ => "other",
    }
}

impl Page {
    fn open(id: u32, command: &Value, pages: &mut Pages, host: Host) -> Rc<Self> {
        let context = WebContext::with_website_data_manager(&store(text(command, "folder"), text(command, "store"), pages));
        context.set_sandbox_enabled(true);
        context.connect_download_started(|_, download| download.cancel());
        let content = UserContentManager::new();
        let name = text(command, "message");
        content.register_script_message_handler_in_world(name, scripts::WORLD);
        content.register_script_message_handler_in_world(scripts::CARET, scripts::WORLD);
        let everywhere = UserContentInjectedFrames::AllFrames;
        content.add_script(&UserScript::for_world(&scripts::caret_side(), everywhere, UserScriptInjectionTime::Start, scripts::WORLD, &[], &[]));
        content.add_script(&UserScript::for_world(&scripts::engine_side(name), everywhere, UserScriptInjectionTime::Start, scripts::WORLD, &[], &[]));
        content.add_script(&UserScript::new(&scripts::page_side(name), everywhere, UserScriptInjectionTime::Start, &[], &[]));
        content.register_script_message_handler_in_world(scripts::ASKS, scripts::WORLD);
        content.add_script(&UserScript::for_world(&scripts::asking_engine_side(), UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, scripts::WORLD, &[], &[]));
        content.add_script(&UserScript::new(&scripts::asking_page_side(), UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]));
        if on_wayland() {
            content.register_script_message_handler_in_world(scripts::COPY, scripts::WORLD);
            content.add_script(&UserScript::for_world(&scripts::copying_engine_side(), everywhere, UserScriptInjectionTime::Start, scripts::WORLD, &[], &[]));
            content.add_script(&UserScript::new(&scripts::copying_page_side(), everywhere, UserScriptInjectionTime::Start, &[], &[]));
        }
        for script in command["scripts"].as_array().into_iter().flatten() {
            let frames = if script["main"] == true { UserContentInjectedFrames::TopFrame } else { everywhere };
            let time = if script["end"] == true { UserScriptInjectionTime::End } else { UserScriptInjectionTime::Start };
            content.add_script(&UserScript::new(text(script, "source"), frames, time, &[], &[]));
        }
        let view = WebView::new_with_context_and_user_content_manager(&context, &content);
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_developer_extras(command["inspectable"] == true);
            settings.set_javascript_can_open_windows_automatically(true);
        }
        if command["transparent"] == true {
            view.set_background_color(&gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
        }
        let window = window::hidden();
        if let Some(visual) = GtkWindowExt::screen(&window).and_then(|screen| screen.rgba_visual()) {
            window.set_visual(Some(&visual));
        }
        window.set_app_paintable(true);
        window.add(&view);
        view.show();
        window.realize();
        let page = Rc::new(Self {
            id,
            window,
            view,
            pixels: Pixels::new(id, host.clone()),
            host,
            questions: RefCell::default(),
            asked: Cell::new(0),
            items: RefCell::default(),
            numbered: Cell::new(0),
            failed: Cell::new(false),
            searching: Cell::new(None),
            options: RefCell::default(),
            commands: RefCell::default(),
            inner: Cell::new(None),
            schemes: command["schemes"].as_array().into_iter().flatten().filter_map(Value::as_str).chain(WEB).map(str::to_owned).collect(),
            wanted: RefCell::default(),
            clicked: Cell::new(false),
            touched: Cell::new(None),
            starting: Cell::new(false),
        });
        page.listen(&context, &content, name, command);
        page
    }

    fn listen(self: &Rc<Self>, context: &WebContext, content: &UserContentManager, name: &str, command: &Value) {
        let weak = Rc::downgrade(self);
        let with = move |action: &dyn Fn(&Rc<Self>)| {
            if let Some(page) = weak.upgrade() {
                action(&page);
            }
        };
        let with = Rc::new(with);
        let view = &self.view;
        content.connect_script_message_received(Some(name), {
            let with = with.clone();
            move |_, result| {
                let sent = result.js_value().and_then(|value| serde_json::from_str::<Value>(&value.to_str()).ok());
                let Some(sent) = sent else { return };
                let body = serde_json::from_str::<Value>(text(&sent, "body")).unwrap_or(Value::Null);
                with(&|page| page.tell("message", json!({"body": body, "main": sent["main"], "origin": sent["origin"]})));
            }
        });
        content.connect_script_message_received(Some(scripts::CARET), {
            let with = with.clone();
            move |_, result| {
                let sent = result.js_value().and_then(|value| serde_json::from_str::<Value>(&value.to_str()).ok());
                if let Some(sent) = sent {
                    with(&|page| page.focused(&sent));
                }
            }
        });
        content.connect_script_message_received(Some(scripts::ASKS), {
            let with = with.clone();
            move |_, result| {
                let Some(address) = result.js_value().map(|value| value.to_str()) else { return };
                with(&|page| {
                    if address.is_empty() {
                        page.clicked.set(true);
                    } else {
                        page.wanted.borrow_mut().insert(address.to_string());
                    }
                });
            }
        });
        content.connect_script_message_received(Some(scripts::COPY), {
            let with = with.clone();
            move |_, result| {
                let Some(text) = result.js_value().map(|value| value.to_str()) else { return };
                let text = text.to_string();
                let with = with.clone();
                clipboard().request_text(move |clipboard, clipboard_text| {
                    if clipboard_text != Some(text.as_str()) {
                        return;
                    }
                    clipboard.clear();
                    with(&|page| page.tell("copied", json!({"text": text})));
                });
            }
        });
        for scheme in command["schemes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let with = with.clone();
            context.register_uri_scheme(scheme, move |request| {
                let url = request.uri().unwrap_or_default();
                with(&|page| page.ask("resource", json!({"url": url.as_str()}), Question::Resource(request.clone())));
            });
        }
        self.window.connect_damage_event({
            let with = with.clone();
            move |_, event| {
                let (x, y, width, height) = {
                    let raw = event.as_ref();
                    (raw.area.x, raw.area.y, raw.area.width, raw.area.height)
                };
                with(&|page| {
                    page.pixels.damage([x, y, x + width, y + height]);
                    let page = Rc::downgrade(page);
                    glib::idle_add_local_once(move || {
                        if let Some(page) = page.upgrade() {
                            page.pixels.send(&page.window);
                        }
                    });
                });
                false
            }
        });
        view.connect_load_changed({
            let with = with.clone();
            move |_, event| {
                with(&|page| {
                    let kind = match event {
                        LoadEvent::Started => {
                            page.failed.set(false);
                            page.starting.set(true);
                            "started"
                        }
                        LoadEvent::Redirected => "redirected",
                        LoadEvent::Committed => {
                            page.starting.set(false);
                            page.wanted.borrow_mut().clear();
                            page.touched.set(None);
                            page.history();
                            "committed"
                        }
                        LoadEvent::Finished if !page.failed.replace(false) => "finished",
                        _ => return,
                    };
                    page.tell(kind, json!({}));
                });
            }
        });
        view.connect_load_failed({
            let with = with.clone();
            move |_, event, _, error| {
                with(&|page| {
                    page.failed.set(true);
                    page.starting.set(false);
                    page.address();
                    page.tell("failed", json!({"reason": reason(error), "committed": event == LoadEvent::Committed}));
                });
                true
            }
        });
        view.connect_load_failed_with_tls_errors({
            let with = with.clone();
            move |_, _, _, _| {
                with(&|page| {
                    page.failed.set(true);
                    page.starting.set(false);
                    page.address();
                    page.tell("failed", json!({"reason": "other", "committed": false}));
                });
                true
            }
        });
        view.connect_uri_notify({
            let with = with.clone();
            move |_| {
                with(&|page| {
                    page.address();
                    page.history();
                });
            }
        });
        view.connect_title_notify({
            let with = with.clone();
            move |view| with(&|page| page.tell("title", json!({"text": view.title().unwrap_or_default().as_str()})))
        });
        view.connect_estimated_load_progress_notify({
            let with = with.clone();
            move |view| with(&|page| page.tell("progress", json!({"value": view.estimated_load_progress()})))
        });
        view.connect_decide_policy({
            let with = with.clone();
            move |_, decision, kind| {
                with(&|page| page.decide(decision, kind));
                true
            }
        });
        view.connect_create({
            let with = with.clone();
            move |_, action| {
                let url = action.request().and_then(|request| request.uri()).unwrap_or_default();
                with(&|page| {
                    if page.is_allowed(&url, &mut action.clone()) {
                        page.tell("window", json!({"url": url.as_str()}));
                    }
                });
                None
            }
        });
        view.connect_close({
            let with = with.clone();
            move |_| with(&|page| page.tell("closed", json!({})))
        });
        view.connect_web_process_terminated({
            let with = with.clone();
            move |_, _| with(&|page| page.tell("crashed", json!({})))
        });
        view.connect_script_dialog({
            let with = with.clone();
            move |_, dialog| {
                let message = dialog.message().unwrap_or_default();
                match dialog.dialog_type() {
                    ScriptDialogType::Alert => with(&|page| page.ask("alert", json!({"text": message.as_str()}), Question::Dialog(dialog.clone()))),
                    ScriptDialogType::Confirm => with(&|page| page.ask("confirm", json!({"text": message.as_str()}), Question::Dialog(dialog.clone()))),
                    ScriptDialogType::BeforeUnloadConfirm => dialog.confirm_set_confirmed(true),
                    _ => {}
                }
                true
            }
        });
        view.connect_run_file_chooser({
            let with = with.clone();
            move |_, request| {
                with(&|page| page.ask("files", json!({"multiple": request.selects_multiple()}), Question::Files(request.clone())));
                true
            }
        });
        view.connect_permission_request({
            let with = with.clone();
            move |_, request| {
                match request.downcast_ref::<UserMediaPermissionRequest>() {
                    Some(media) if media.is_for_video_device() || media.is_for_audio_device() => {
                        let kind = match (media.is_for_video_device(), media.is_for_audio_device()) {
                            (true, true) => 2,
                            (true, false) => 0,
                            _ => 1,
                        };
                        with(&|page| page.ask("capture", json!({"kind": kind}), Question::Permission(request.clone())));
                    }
                    None if request.type_().name() == CLIPBOARD => with(&|page| page.ask("paste", json!({}), Question::Permission(request.clone()))),
                    _ => request.deny(),
                }
                true
            }
        });
        view.connect_mouse_target_changed({
            let with = with.clone();
            move |_, target, _| {
                let shape = if target.context_is_link() {
                    "link"
                } else if target.context_is_editable() || target.context_is_selection() {
                    "text"
                } else {
                    ""
                };
                with(&|page| page.tell("cursor", json!({"shape": shape})));
            }
        });
        view.connect_context_menu({
            let with = with.clone();
            move |_, menu, _, target| {
                with(&|page| page.offer_commands(menu, target));
                true
            }
        });
        view.connect_show_option_menu({
            let with = with.clone();
            move |_, menu, _, area| {
                with(&|page| page.offer(menu, area));
                true
            }
        });
        view.connect_show_notification(|_, _| true);
        view.connect_local("key-press-event", true, |values| {
            let step = values[1].get::<gdk::Event>().ok()?.downcast_ref::<gdk::EventKey>().and_then(input::step);
            if let (Some(step), Ok(view)) = (step, values[0].get::<WebView>()) {
                view.execute_editing_command(step);
            }
            Some(step.is_some().to_value())
        });
        let fills = |value: bool| {
            let with = with.clone();
            move |_: &WebView| {
                with(&|page| page.tell("fullscreen", json!({"value": value})));
                true
            }
        };
        view.connect_enter_fullscreen(fills(true));
        view.connect_leave_fullscreen(fills(false));
        view.connect_authenticate(|_, request| {
            request.cancel();
            true
        });
        if let Some(find) = view.find_controller() {
            for (found, connect) in [(true, 0), (false, 1)] {
                let with = with.clone();
                let answer = move || with(&|page| page.found(found));
                if connect == 0 {
                    find.connect_found_text(move |_, _| answer());
                } else {
                    find.connect_failed_to_find_text(move |_| answer());
                }
            }
        }
    }

    fn tell(&self, event: &str, mut value: Value) {
        value["event"] = event.into();
        value["page"] = self.id.into();
        self.host.tell(&value);
    }

    fn ask(&self, event: &str, mut value: Value, question: Question) {
        let number = self.asked.get() + 1;
        self.asked.set(number);
        self.questions.borrow_mut().insert(number, question);
        value["question"] = number.into();
        self.tell(event, value);
    }

    fn focused(&self, sent: &Value) {
        let mut field = sent["field"].clone();
        if sent["main"] == true {
            self.inner.set(field["frame"].as_array().map(|corner| {
                let side = |at: usize| corner.get(at).and_then(Value::as_f64).unwrap_or(0.0);
                (side(0), side(1))
            }));
            if self.inner.get().is_some() {
                return;
            }
        } else {
            let Some((left, top)) = self.inner.get().filter(|_| field["frame"].is_null()) else { return };
            if field.is_object() {
                field["x"] = (input::number(&field, "x") + left).into();
                field["y"] = (input::number(&field, "y") + top).into();
            }
        }
        self.tell("field", json!({"field": field}));
    }

    fn offer(self: &Rc<Self>, menu: &OptionMenu, area: &gdk::Rectangle) {
        self.choose(None, "");
        let entries: Vec<Value> = (0..menu.n_items())
            .filter_map(|at| menu.item(at))
            .map(|mut item| json!({"title": item.label().unwrap_or_default().as_str(), "enabled": item.is_enabled(), "header": item.is_group_label(), "checked": item.is_selected()}))
            .collect();
        self.options.replace(Some(menu.clone()));
        let (page, offered) = (Rc::downgrade(self), menu.clone());
        menu.connect_close(move |_| {
            let Some(page) = page.upgrade() else { return };
            if page.options.borrow_mut().take_if(|shown| *shown == offered).is_some() {
                page.tell("options", json!({"entries": []}));
            }
        });
        self.tell("options", json!({"entries": entries, "x": area.x(), "y": area.y(), "width": area.width(), "height": area.height()}));
    }

    fn offer_commands(self: &Rc<Self>, menu: &ContextMenu, target: &HitTestResult) {
        self.choose(None, "");
        let link = target.link_uri().unwrap_or_default();
        let commands: Vec<Value> = menu
            .items()
            .iter()
            .filter_map(|item| {
                let command = match item.stock_action() {
                    ContextMenuAction::Cut => "cut",
                    ContextMenuAction::Copy => "copy",
                    ContextMenuAction::Paste => "paste",
                    ContextMenuAction::SelectAll => "selectAll",
                    ContextMenuAction::CopyLinkToClipboard => "copyLink",
                    _ => return None,
                };
                Some(json!({"command": command, "enabled": item.gaction().is_none_or(|action| action.is_enabled()), "link": link.as_str()}))
            })
            .collect();
        self.commands.replace(commands.clone());
        self.tell("options", json!({"entries": commands}));
    }

    fn edit(self: &Rc<Self>, command: &Value, pasted: &str) {
        match text(command, "command") {
            command @ ("cut" | "copy") => self.perform(&json!({"do": "copy", "cuts": command == "cut"})),
            "paste" => self.view.execute_editing_command_with_argument("InsertText", pasted),
            "selectAll" => self.view.execute_editing_command("SelectAll"),
            "copyLink" => self.tell("copied", json!({"text": command["link"]})),
            _ => {}
        }
    }

    fn choose(self: &Rc<Self>, index: Option<u32>, pasted: &str) {
        let commands = self.commands.take();
        if let Some(command) = index.and_then(|index| commands.get(index as usize)) {
            self.edit(command, pasted);
        }
        let Some(menu) = self.options.take() else { return };
        if let Some(index) = index.filter(|index| *index < menu.n_items()) {
            menu.activate_item(index);
        }
        menu.close();
    }

    fn address(&self) {
        self.tell("address", json!({"url": self.view.uri().unwrap_or_default().as_str()}));
    }

    fn history(&self) {
        let Some(list) = self.view.back_forward_list() else { return };
        let mut items = self.items.borrow_mut();
        let mut kept = HashMap::new();
        let mut number = |item: BackForwardListItem| {
            let known = items.iter().find(|(_, known)| **known == item).map(|(number, _)| *number);
            let number = known.unwrap_or_else(|| {
                self.numbered.set(self.numbered.get() + 1);
                self.numbered.get()
            });
            kept.insert(number, item);
            number
        };
        let mut back: Vec<u64> = list.back_list().into_iter().map(&mut number).collect();
        back.reverse();
        let forward: Vec<u64> = list.forward_list().into_iter().map(&mut number).collect();
        if let Some(item) = list.current_item() {
            number(item);
        }
        *items = kept;
        drop(items);
        self.tell("history", json!({"back": back, "forward": forward}));
    }

    fn found(&self, found: bool) {
        if let Some(call) = self.searching.take() {
            self.tell("answer", json!({"call": call, "value": found}));
        }
    }

    fn decide(&self, decision: &PolicyDecision, kind: PolicyDecisionType) {
        if let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() {
            return if response.is_mime_type_supported() { decision.use_() } else { decision.ignore() };
        }
        let action = decision.downcast_ref::<NavigationPolicyDecision>().and_then(|decision| decision.navigation_action());
        let Some(mut action) = action else { return decision.ignore() };
        let url = action.request().and_then(|request| request.uri()).unwrap_or_default();
        let is_allowed = self.is_allowed(&url, &mut action);
        if !is_allowed && !self.is_web(&url) {
            return decision.ignore();
        }
        let is_link = is_allowed && action.navigation_type() == NavigationType::LinkClicked;
        let kind = json!({"url": url.as_str(), "link": is_link, "redirect": action.is_redirect(), "window": kind == PolicyDecisionType::NewWindowAction});
        self.ask("decide", kind, Question::Decision(decision.clone()));
    }

    fn is_web(&self, url: &str) -> bool {
        let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
        self.schemes.contains(&scheme)
    }

    fn is_allowed(&self, url: &str, action: &mut NavigationAction) -> bool {
        self.is_wanted(url, action) || self.is_web(url) && self.touched.get().is_some_and(|time| time.elapsed() < TOUCH)
    }

    fn is_wanted(&self, url: &str, action: &mut NavigationAction) -> bool {
        let (is_form, wanted) = (action.navigation_type() == NavigationType::FormSubmitted, self.wanted.borrow());
        wanted.contains(url)
            || is_form && wanted.iter().any(|address| address.split('?').next() == url.split('?').next())
            || action.is_redirect() && self.starting.get()
            || self.clicked.get() && action.is_user_gesture()
    }

    fn answer(&self, command: &Value) {
        let question = command["question"].as_u64().and_then(|number| self.questions.borrow_mut().remove(&number));
        let yes = command["value"] == true;
        match question {
            Some(Question::Decision(decision)) if yes => decision.use_(),
            Some(Question::Decision(decision)) => {
                decision.ignore();
                self.address();
            }
            Some(Question::Dialog(dialog)) => {
                if dialog.dialog_type() == ScriptDialogType::Confirm {
                    dialog.confirm_set_confirmed(yes);
                }
                dialog.close();
            }
            Some(Question::Permission(request)) if yes || command["value"].is_string() => {
                if let Some(text) = command["value"].as_str().filter(|_| on_wayland()) {
                    clipboard().set_text(text);
                }
                request.allow();
            }
            Some(Question::Permission(request)) => request.deny(),
            Some(Question::Files(request)) => {
                let files: Vec<&str> = command["value"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                if files.is_empty() { request.cancel() } else { request.select_files(&files) }
            }
            Some(Question::Resource(request)) => respond(&request, &command["value"]),
            None => {}
        }
    }

    fn perform(self: &Rc<Self>, command: &Value) {
        let view = &self.view;
        match text(command, "do") {
            "load" => {
                let request = URIRequest::new(text(command, "url"));
                if let Some(headers) = request.http_headers() {
                    if command["cached"] == true {
                        headers.replace("Cache-Control", "max-stale");
                    }
                    if let Some(referrer) = command["referrer"].as_str().filter(|referrer| !referrer.is_empty()) {
                        headers.replace("Referer", referrer);
                    }
                }
                view.load_request(&request);
            }
            "reload" => view.reload(),
            "stop" => view.stop_loading(),
            "back" => view.go_back(),
            "forward" => view.go_forward(),
            "go" => {
                let item = command["item"].as_u64().and_then(|number| self.items.borrow().get(&number).cloned());
                if let Some(item) = item {
                    view.go_to_back_forward_list_item(&item);
                }
            }
            "answer" => self.answer(command),
            "run" => {
                let (page, call) = (Rc::downgrade(self), command["call"].clone());
                view.evaluate_javascript(text(command, "script"), None, None, gio::Cancellable::NONE, move |result| {
                    let value = result.ok().and_then(|value| value.to_json(0)).and_then(|json| serde_json::from_str::<Value>(&json).ok());
                    if let Some(page) = page.upgrade() {
                        page.tell("answer", json!({"call": call, "value": value}));
                    }
                });
            }
            "call" => {
                let (page, call) = (Rc::downgrade(self), command["call"].clone());
                let world = (command["isolated"] == true).then_some("loom-calls");
                let body = scripts::called(text(command, "function"), &command["arguments"]);
                view.call_async_javascript_function(&body, None, world, None, gio::Cancellable::NONE, move |result| {
                    let Some(page) = page.upgrade() else { return };
                    page.tell("answer", match result {
                        Ok(value) => json!({"call": call, "value": serde_json::from_str::<Value>(&value.to_str()).unwrap_or(Value::Null)}),
                        Err(error) => json!({"call": call, "error": error.message()}),
                    });
                });
            }
            "find" => {
                self.found(false);
                let Some(find) = view.find_controller() else { return };
                self.searching.set(command["call"].as_u64());
                let mut options = FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND;
                if command["backwards"] == true {
                    options |= FindOptions::BACKWARDS;
                }
                find.search(text(command, "text"), options.bits(), u32::MAX);
            }
            "insert" => view.execute_editing_command_with_argument("InsertText", text(command, "text")),
            "commit" => input::commit(view, text(command, "text")),
            "choose" => self.choose(command["index"].as_u64().and_then(|index| u32::try_from(index).ok()), text(command, "text")),
            "copy" => {
                let (page, owner) = (Rc::downgrade(self), clipboard_owner());
                view.execute_editing_command(if command["cuts"] == true { "Cut" } else { "Copy" });
                view.evaluate_javascript("0", Some(scripts::WORLD), None, gio::Cancellable::NONE, move |_| {
                    let Some(current) = clipboard_owner().filter(|current| Some(*current) != owner) else { return };
                    clipboard().request_text(move |clipboard, text| {
                        if clipboard_owner() != Some(current) {
                            return;
                        }
                        clipboard.clear();
                        if let (Some(page), Some(text)) = (page.upgrade(), text) {
                            page.tell("copied", json!({"text": text}));
                        }
                    });
                });
            }
            "background" => {
                let part = |at: usize| command["color"][at].as_f64().unwrap_or(1.0);
                view.set_background_color(&gdk::RGBA::new(part(0), part(1), part(2), part(3)));
            }
            "size" => {
                if let Some(is_dark) = command["dark"].as_bool() {
                    window::dress(is_dark);
                }
                let side = |name| input::number(command, name).clamp(1.0, MAX_SIDE).round() as i32;
                view.set_zoom_level(input::number(command, "scale").clamp(0.25, 8.0));
                view.set_size_request(side("width"), side("height"));
                self.window.resize(side("width"), side("height"));
                self.window.show();
            }
            "hide" => self.window.hide(),
            "shown" => {
                self.pixels.shown();
                self.pixels.send(&self.window);
            }
            "pointer" => {
                if command["kind"] == 1 {
                    self.clicked.set(false);
                    self.touched.set(Some(Instant::now()));
                }
                input::pointer(view, command);
            }
            "wheel" => input::wheel(view, command),
            "key" => {
                if command["down"] == true {
                    self.touched.set(Some(Instant::now()));
                }
                input::key(view, command);
            }
            "focus" => input::focus(view, command["value"] == true),
            _ => {}
        }
    }

    fn end(self: &Rc<Self>) {
        self.choose(None, "");
        self.view.stop_loading();
        for question in self.questions.take().into_values() {
            match question {
                Question::Decision(decision) => decision.ignore(),
                Question::Dialog(dialog) => dialog.close(),
                Question::Files(request) => request.cancel(),
                Question::Permission(request) => request.deny(),
                Question::Resource(request) => respond(&request, &Value::Null),
            }
        }
        let window = self.window.clone();
        glib::idle_add_local(move || {
            window.close();
            ControlFlow::Break
        });
    }
}

fn respond(request: &URISchemeRequest, value: &Value) {
    let Some(status) = value["status"].as_u64() else {
        return request.finish_error(&mut glib::Error::new(NetworkError::Failed, "No answer"));
    };
    let body = glib::base64_decode(text(value, "body"));
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(body.clone()));
    let response = URISchemeResponse::new(&stream, body.len() as i64);
    response.set_status(status as u32, None);
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    for (name, value) in value["headers"].as_object().into_iter().flatten() {
        if let Some(value) = value.as_str() {
            headers.append(name, value);
            if name.eq_ignore_ascii_case("content-type") {
                response.set_content_type(value);
            }
        }
    }
    response.set_http_headers(headers);
    request.finish_with_response(&response);
}
