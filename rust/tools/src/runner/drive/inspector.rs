//! `loom-tools inspect <screen>`: the dev inspector of the Rust engine. It keeps one
//! screen open, as `drive` does, and answers the commands of the inspector protocol on a
//! socket. What a window is on the Mac is the open screen here, a modal is a screen that
//! was opened with `"presentation": "modal"`, and the navigation is the stack of screens
//! that `open` has pushed.
//!
//! Time is the fixture clock of `drive`: `wait` and `fling` advance it by the time they
//! would take, they don't sleep.

use super::{Environment, Row, Screen, located, open, rows};
use crate::{
    Record, Value,
    arguments::{Arguments, OPTIONS},
    files,
    inspector::{Command, Error, Incoming, Server},
    runner::Fonts,
    scenario::Scenario,
};
use loom_compiler::{
    Compiled, NodeKind, PropKey, Trust,
    libraries::{Function, FunctionKind, Libraries, Library},
};
use loom_mockups::{MockupFolder, Presentation};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The id of the one window of a Rust inspector.
const WINDOW: i64 = 1;
const MAX_DEPTH: usize = 16;
const DISABLED_RECORDING: &str = "Enable local recording on an unlocked screen";

struct Entry {
    name: String,
    modal: bool,
    mockup: Option<String>,
    file: PathBuf,
    scenario: Scenario,
    recording: Option<super::record::LiveRecording>,
}

struct PreparedMockup {
    name: String,
    source: PathBuf,
    compiled: Compiled,
    libraries: Libraries,
    scenario: Scenario,
    presentation: Presentation,
}

enum Exit {
    Back,
    Reload {
        pending: Incoming,
        reloaded: usize,
        prepared: PreparedMockup,
    },
    Stop,
}

pub struct Host<'a> {
    server: &'a Server,
    stop: &'a AtomicBool,
    env: &'a Environment,
    root: Option<&'a Path>,
    setup: Record,
    allow_recording: bool,
    stack: Vec<Entry>,
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> Value {
    let clamp = |v: f64| {
        if v.is_finite() {
            (v.clamp(-1_000_000., 1_000_000.) * 10.).round() / 10.
        } else {
            0.
        }
    };
    Value::list([x, y, width, height].map(|v| Value::Double(clamp(v))).to_vec())
}

fn payload<const N: usize>(fields: [(&str, Value); N]) -> Record {
    let mut record = Record::empty();
    for (key, value) in fields {
        record.set(key, value)
    }
    record
}

fn failed(message: String) -> Error {
    Error::new("failed", message)
}

fn mock_library() -> Library {
    Library {
        name: "mock".into(),
        summary: "Fake data and harmless actions for Debug mockups. Mockups never reach the account.".into(),
        binding: None,
        functions: vec![
            Function {
                name: "mock.state".into(),
                parameters: vec!["name".into()],
                optional: 0,
                kind: FunctionKind::Pure,
                waits: false,
                return_type: None,
                refusal: None,
                sensitive: None,
                access: Trust::Untrusted,
            },
            Function {
                name: "mock.toast".into(),
                parameters: vec!["text".into()],
                optional: 0,
                kind: FunctionKind::Action,
                waits: false,
                return_type: None,
                refusal: None,
                sensitive: None,
                access: Trust::Untrusted,
            },
            Function {
                name: "mock.log".into(),
                parameters: vec!["text".into()],
                optional: 0,
                kind: FunctionKind::Action,
                waits: false,
                return_type: None,
                refusal: None,
                sensitive: None,
                access: Trust::Untrusted,
            },
            Function {
                name: "mock.close".into(),
                parameters: Vec::new(),
                optional: 0,
                kind: FunctionKind::Action,
                waits: false,
                return_type: None,
                refusal: None,
                sensitive: None,
                access: Trust::Untrusted,
            },
        ],
        modifiers: Vec::new(),
    }
}

impl<'a> Host<'a> {
    pub fn new(
        server: &'a Server,
        stop: &'a AtomicBool,
        env: &'a Environment,
        root: Option<&'a Path>,
        setup: Record,
    ) -> Self {
        Self {
            server,
            stop,
            env,
            root,
            setup,
            allow_recording: false,
            stack: Vec::new(),
        }
    }

    pub fn with_recording(mut self, enabled: bool) -> Self {
        self.allow_recording = enabled;
        self
    }

    /// Opens `file` and answers requests until the server stops.
    pub fn run(&mut self, file: &Path, name: &str, case: &str) -> Result<(), String> {
        self.level(file, name, case, false, &mut None).map(|_| ())
    }

    fn level(
        &mut self,
        file: &Path,
        name: &str,
        case: &str,
        modal: bool,
        pending: &mut Option<Incoming>,
    ) -> Result<Exit, String> {
        let env = self.env;
        let setup = self.setup.clone();
        open(file, env, case, setup, None, None, |screen, scenario| {
            self.stack.push(Entry {
                name: name.into(),
                modal,
                mockup: None,
                file: file.to_path_buf(),
                scenario: scenario.clone(),
                recording: None,
            });
            if let Some(incoming) = pending.take() {
                incoming.succeed(Record::empty())
            }
            let exit = self.serve(screen);
            self.stack.pop();
            exit
        })
    }

    fn serve(&mut self, screen: &mut Screen<'_>) -> Result<Exit, String> {
        loop {
            let Some(incoming) = self.server.next(self.stop) else {
                return Ok(Exit::Stop);
            };
            if let Some(exit) = self.handle(screen, incoming)? {
                return Ok(exit);
            }
        }
    }

    fn handle(
        &mut self,
        screen: &mut Screen<'_>,
        incoming: Incoming,
    ) -> Result<Option<Exit>, String> {
        let request = &incoming.request;
        let command = request.command;
        let mutating = matches!(
            command,
            Command::Click
                | Command::Key
                | Command::Type
                | Command::Scroll
                | Command::Fling
                | Command::Wait
        );
        let _watching = if mutating {
            self.stack
                .last()
                .and_then(|e| e.recording.as_ref())
                .filter(|r| r.is_recording())
                .map(|r| loom_runtime::journal::Tracing::start(r.inputs()))
        } else {
            None
        };
        let result = match command {
            Command::Ping => Ok(payload([
                ("pid", Value::Int(std::process::id() as i64)),
                ("input", Value::Bool(self.server.input_allowed)),
            ])),
            Command::Windows => Ok(payload([("windows", Value::list(vec![self.window(screen)]))])),
            Command::Screens => Ok(self.screens(screen)),
            Command::Back => self.target(request).map(|_| Record::empty()),
            Command::Close => self.target(request).and_then(|_| {
                if self.stack.last().is_some_and(|e| e.modal) {
                    Ok(Record::empty())
                } else {
                    Err(Error::not_found("A modal"))
                }
            }),
            Command::Tree => self.tree(screen, request),
            Command::Wait => self.wait(screen, request),
            Command::Click => self.click(screen, request),
            Command::Key => self.key(screen, request),
            Command::Type => self.type_text(screen, request),
            Command::Scroll => self.scroll(screen, request),
            Command::Fling => self.fling(screen, request),
            Command::RecordStart => {
                if !self.allow_recording {
                    Err(Error::new("disabled", DISABLED_RECORDING))
                } else {
                    self.record_start(screen, request)
                }
            }
            Command::RecordStop => {
                if !self.allow_recording {
                    Err(Error::new("disabled", DISABLED_RECORDING))
                } else {
                    self.record_stop(request)
                }
            }
            Command::Replay => {
                if !self.allow_recording {
                    Err(Error::new("disabled", DISABLED_RECORDING))
                } else {
                    self.replay(request, false)
                }
            }
            Command::Step => {
                if !self.allow_recording {
                    Err(Error::new("disabled", DISABLED_RECORDING))
                } else {
                    self.replay(request, true)
                }
            }
            Command::Shot => self.shot(screen, request),
            Command::Open => return self.open(incoming),
            Command::Mock => return self.mock(incoming),
            Command::Stubs => Err(Error::new(
                "unsupported",
                format!(
                    "\"{}\" is not served by the Rust inspector yet.",
                    command.name()
                ),
            )),
        };
        drop(_watching);
        if mutating
            && result.is_ok()
            && let Some(rec) = self
                .stack
                .last_mut()
                .and_then(|e| e.recording.as_mut())
                .filter(|r| r.is_recording())
        {
            rec.capture(screen)?;
        }
        match result {
            Err(error) => {
                incoming.fail(&error);
                Ok(None)
            }
            Ok(body) => {
                incoming.succeed(body);
                Ok((command == Command::Back && self.stack.len() > 1
                    || command == Command::Close)
                    .then_some(Exit::Back))
            }
        }
    }

    fn open(&mut self, incoming: Incoming) -> Result<Option<Exit>, String> {
        let request = &incoming.request;
        let Some(route) = request.string("route") else {
            incoming.fail(&Error::bad_argument("route"));
            return Ok(None);
        };
        let name = route.strip_prefix("screen:").unwrap_or(&route).to_string();
        let modal = match request.string("presentation").as_deref() {
            None | Some("page") => false,
            Some("modal") => true,
            Some(_) => {
                incoming.fail(&Error::bad_argument("presentation"));
                return Ok(None);
            }
        };
        let case = request.string("case").unwrap_or_else(|| "default".into());
        let Some(file) = files::screen(self.root, &name) else {
            incoming.fail(&Error::not_found(&format!("Screen {name}")));
            return Ok(None);
        };
        if self.stack.len() >= MAX_DEPTH {
            incoming.fail(&Error::new(
                "too_deep",
                format!("{MAX_DEPTH} screens are open already."),
            ));
            return Ok(None);
        }
        let mut pending = Some(incoming);
        let result = self.level(&file, &name, &case, modal, &mut pending);
        match (result, pending.take()) {
            (Ok(Exit::Stop), _) => Ok(Some(Exit::Stop)),
            (Ok(Exit::Back), _) => Ok(None),
            (Ok(Exit::Reload { .. }), _) => Ok(None),
            (Err(message), Some(incoming)) => {
                incoming.fail(&failed(message));
                Ok(None)
            }
            (Err(message), None) => Err(message),
        }
    }

    fn mock(&mut self, incoming: Incoming) -> Result<Option<Exit>, String> {
        let action = incoming
            .request
            .string("action")
            .unwrap_or_else(|| "list".into());
        match action.as_str() {
            "list" => {
                if let Some(folder) = self.root.map(MockupFolder::checkout) {
                    let mockups = folder
                        .list()
                        .into_iter()
                        .map(|m| {
                            let is_open = self
                                .stack
                                .iter()
                                .any(|e| e.mockup.as_deref() == Some(m.name.as_str()));
                            Value::Record(payload([
                                ("name", Value::string(&m.name)),
                                ("path", Value::string(&m.source.to_string_lossy())),
                                ("data", Value::Bool(m.data.is_some())),
                                ("open", Value::Bool(is_open)),
                            ]))
                        })
                        .collect();
                    incoming.succeed(payload([
                        ("mockups", Value::list(mockups)),
                        ("folder", Value::string(&folder.directory().to_string_lossy())),
                    ]));
                } else {
                    incoming.succeed(payload([
                        ("mockups", Value::list(Vec::new())),
                        ("folder", Value::string("")),
                    ]));
                }
                Ok(None)
            }
            "open" => {
                let Some(name) = incoming.request.string("name") else {
                    incoming.fail(&Error::bad_argument("name"));
                    return Ok(None);
                };
                if self.root.is_none() {
                    incoming.fail(&Error::not_found("The checkout's mockups folder"));
                    return Ok(None);
                }
                if self.stack.len() >= MAX_DEPTH {
                    let folder = self.root.map(MockupFolder::checkout).unwrap();
                    if folder.mockup(&name).is_none() {
                        incoming.fail(&Error::not_found(&format!("Mockup {name}")));
                    } else {
                        incoming.fail(&Error::new(
                            "too_deep",
                            format!("{MAX_DEPTH} screens are open already."),
                        ));
                    }
                    return Ok(None);
                }
                let flag = incoming.request.string("presentation");
                let prepared = match self.prepare_mockup(&name, flag.as_deref()) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        incoming.fail(&error);
                        return Ok(None);
                    }
                };
                let modal = prepared.presentation == Presentation::Modal;
                let reply = payload([
                    ("name", Value::string(&prepared.name)),
                    ("presentation", Value::string(prepared.presentation.raw_value())),
                ]);
                let result = self.level_mockup(prepared, modal, incoming, reply);
                match result {
                    Ok(Exit::Stop) => Ok(Some(Exit::Stop)),
                    Ok(Exit::Back) => Ok(None),
                    Ok(Exit::Reload { .. }) => Ok(None),
                    Err(message) => Err(message),
                }
            }
            "reload" => {
                let Some(name) = incoming.request.string("name") else {
                    incoming.fail(&Error::bad_argument("name"));
                    return Ok(None);
                };
                if self.root.is_none() {
                    incoming.fail(&Error::not_found("The checkout's mockups folder"));
                    return Ok(None);
                }
                let reloaded = self
                    .stack
                    .iter()
                    .filter(|e| e.mockup.as_deref() == Some(name.as_str()))
                    .count();
                if reloaded == 0 {
                    incoming.succeed(payload([
                        ("name", Value::string(&name)),
                        ("reloaded", Value::Int(0)),
                    ]));
                    return Ok(None);
                }
                let prepared = match self.prepare_mockup(&name, None) {
                    Ok(prepared) => prepared,
                    Err(error) => {
                        incoming.fail(&error);
                        return Ok(None);
                    }
                };
                if self
                    .stack
                    .last()
                    .is_some_and(|e| e.mockup.as_deref() == Some(name.as_str()))
                {
                    Ok(Some(Exit::Reload {
                        pending: incoming,
                        reloaded,
                        prepared,
                    }))
                } else {
                    incoming.succeed(payload([
                        ("name", Value::string(&name)),
                        ("reloaded", Value::Int(reloaded as i64)),
                    ]));
                    Ok(None)
                }
            }
            _ => {
                incoming.fail(&Error::bad_argument("action"));
                Ok(None)
            }
        }
    }

    fn prepare_mockup(
        &self,
        name: &str,
        presentation_flag: Option<&str>,
    ) -> Result<PreparedMockup, Error> {
        let Some(folder) = self.root.map(MockupFolder::checkout) else {
            return Err(Error::not_found("The checkout's mockups folder"));
        };
        let Some(mockup) = folder.mockup(name) else {
            return Err(Error::not_found(&format!("Mockup {name}")));
        };
        let bytes = files::bytes(&mockup.source, 1 << 20, true)
            .map_err(|e| Error::new("compile_failed", format!("{name}: {e}")))?;
        let source = String::from_utf8(bytes)
            .map_err(|_| Error::new("compile_failed", format!("{name}: invalid UTF-8")))?;
        let mut libraries = super::super::registry(&mockup.source, self.env)
            .map_err(|e| Error::new("compile_failed", format!("{name}: {e}")))?
            .into_owned();
        libraries.declare_if_absent(mock_library());
        let compiled = super::super::compiled_with(&mockup.source, &source, self.env, &libraries, true)
            .map_err(|e| Error::new("compile_failed", format!("{name}.loom:{e}")))?;
        let data_state = folder
            .state(name)
            .map_err(|e| Error::new("bad_data", e.to_string()))?;
        let presentation = Presentation::resolve(presentation_flag, &compiled.document.meta);

        let mut setup = self.setup.clone();
        let mut state = Record::empty();
        if let Some(existing) = setup.get("state").and_then(Value::as_record) {
            for (key, value) in existing.iter() {
                if compiled
                    .document
                    .state
                    .iter()
                    .any(|slot| slot.name.as_ref() == key.as_ref())
                {
                    state.set(key.as_ref(), value.clone());
                }
            }
        }
        for (key, value) in data_state.iter() {
            if compiled
                .document
                .state
                .iter()
                .any(|slot| slot.name.as_ref() == key.as_ref())
            {
                state.set(key.as_ref(), value.clone());
            }
        }
        if state.len() > 0 {
            setup.set("state", Value::Record(state));
        } else {
            setup.remove("state");
        }
        let mut libraries_map = match setup.get("libraries").and_then(Value::as_record) {
            Some(existing) => existing.clone(),
            None => Record::empty(),
        };
        let mut by_argument = Record::empty();
        by_argument.set("byArgument", Value::Record(data_state));
        libraries_map.set("mock.state", Value::Record(by_argument));
        setup.set("libraries", Value::Record(libraries_map));

        let mut scenario = Scenario::default();
        if let Some(value) = setup.get("reducedMotion") {
            scenario
                .libraries
                .insert("motion.reduced".into(), value.clone());
            setup.remove("reducedMotion");
        }
        if setup.get("actions").is_some() {
            return Err(failed("supply actions as driver steps".into()));
        }
        setup.remove("motion");
        scenario.apply(&setup).map_err(failed)?;
        scenario
            .validate(&compiled.document, &libraries)
            .map_err(failed)?;

        Ok(PreparedMockup {
            name: name.to_string(),
            source: mockup.source,
            compiled,
            libraries,
            scenario,
            presentation,
        })
    }

    fn level_mockup(
        &mut self,
        initial: PreparedMockup,
        modal: bool,
        incoming: Incoming,
        initial_reply: Record,
    ) -> Result<Exit, String> {
        let mut current = initial;
        let mut pending = Some((incoming, initial_reply));
        loop {
            let mut next_exit = None;
            let result = {
                let file = current.source.clone();
                let prepared =
                    located(&current.source, current.compiled, &current.libraries, self.env, None)?;
                let scenario = current.scenario;
                let replay_scenario = scenario.clone();
                let name = current.name;
                Screen::run(&prepared, &scenario, |screen| {
                    for action in &scenario.actions {
                        screen.action(action)?;
                    }
                    self.stack.push(Entry {
                        name: name.clone(),
                        modal,
                        mockup: Some(name),
                        file,
                        scenario: replay_scenario,
                        recording: None,
                    });
                    if let Some((incoming, reply)) = pending.take() {
                        incoming.succeed(reply);
                    }
                    let exit = self.serve(screen);
                    self.stack.pop();
                    match exit {
                        Ok(Exit::Reload {
                            pending: next_pending,
                            reloaded,
                            prepared: next_prepared,
                        }) => {
                            let reply = payload([
                                ("name", Value::string(&next_prepared.name)),
                                ("reloaded", Value::Int(reloaded as i64)),
                            ]);
                            next_exit = Some((next_prepared, next_pending, reply));
                            Ok(Exit::Back)
                        }
                        other => other,
                    }
                })
            };
            if let Some((next_prepared, next_pending, reply)) = next_exit {
                let _ = result?;
                current = next_prepared;
                pending = Some((next_pending, reply));
                continue;
            }
            return result;
        }
    }

    fn window(&self, screen: &Screen<'_>) -> Value {
        let size = screen.viewport.size;
        let area = frame(0., 0., size.width, size.height);
        let title = self.stack.last().map(|e| e.name.as_str()).unwrap_or("");
        Value::Record(payload([
            ("id", Value::Int(WINDOW)),
            ("title", Value::string(title)),
            ("class", Value::string("LoomScreen")),
            ("frame", area.clone()),
            ("content", area),
            ("key", Value::Bool(true)),
            ("main", Value::Bool(true)),
            ("scale", Value::Double(1.)),
        ]))
    }

    fn screens(&self, screen: &Screen<'_>) -> Record {
        let size = screen.viewport.size;
        let area = frame(0., 0., size.width, size.height);
        let pages = self.stack.iter().filter(|e| !e.modal).count();
        let top = self.stack.iter().rev().find(|e| !e.modal);
        let mut shown = self.stack.iter().filter(|e| e.modal).collect::<Vec<_>>();
        shown.extend(top);
        payload([
            (
                "navigation",
                Value::Record(payload([
                    ("depth", Value::Int(pages as i64)),
                    ("top", Value::string("LoomScreen")),
                ])),
            ),
            (
                "loom",
                Value::list(
                    shown
                        .iter()
                        .map(|e| {
                            Value::Record(payload([
                                ("screen", Value::string(&e.name)),
                                (
                                    "skin",
                                    Value::Record(payload([("status", Value::string("inactive"))])),
                                ),
                                ("window", Value::Int(WINDOW)),
                                ("frame", area.clone()),
                            ]))
                        })
                        .collect(),
                ),
            ),
            (
                "modals",
                Value::list(
                    self.stack
                        .iter()
                        .filter(|e| e.modal)
                        .map(|_| {
                            Value::Record(payload([
                                ("class", Value::string("LoomModal")),
                                ("window", Value::Int(WINDOW)),
                            ]))
                        })
                        .collect(),
                ),
            ),
            ("hiddenChatOnScreen", Value::Bool(false)),
        ])
    }

    /// The window a request names, or the only one there is.
    fn target(&self, request: &crate::inspector::Request) -> Result<(), Error> {
        match request.int("window") {
            Some(id) if id != WINDOW => Err(Error::not_found(&format!("Window {id}"))),
            _ => Ok(()),
        }
    }

    fn record_start(
        &mut self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        let seconds = request.int("seconds").unwrap_or(30);
        let rec = super::record::LiveRecording::start(screen, seconds)
            .map_err(|message| Error::new("recording", message))?;
        let summary = rec.summary();
        if let Some(entry) = self.stack.last_mut() {
            if let Some(previous) = entry.recording.as_mut() {
                previous.detach();
            }
            entry.recording = Some(rec);
        }
        Ok(summary)
    }

    fn record_stop(&mut self, request: &crate::inspector::Request) -> Result<Record, Error> {
        let entry = self
            .stack
            .last_mut()
            .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
        let rec = entry
            .recording
            .as_mut()
            .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
        rec.detach();
        let mut result = rec.summary();
        if request.bool("anonymize") {
            let path = rec
                .export()
                .map_err(|message| Error::new("recording", message))?;
            result.set("export", Value::string(&path));
        }
        if request.bool("discard") {
            entry.recording = None;
        }
        Ok(result)
    }

    fn replay(
        &mut self,
        request: &crate::inspector::Request,
        is_step: bool,
    ) -> Result<Record, Error> {
        let entry = self
            .stack
            .last()
            .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
        if entry.recording.is_none() {
            return Err(Error::new("recording", "Start a recording first"));
        }
        let index = if is_step {
            None
        } else {
            Some(request.int("step").unwrap_or(0))
        };
        let direction = if is_step {
            Some(request.string("direction").unwrap_or_else(|| "forward".into()))
        } else {
            None
        };
        let element = request.string("element");
        let anonymize = request.bool("anonymize");
        let file = entry.file.clone();
        let scenario = entry.scenario.clone();
        let mockup = entry.mockup.clone();
        if let Some(mock_name) = mockup.as_deref() {
            {
                let rec = self
                    .stack
                    .last()
                    .and_then(|e| e.recording.as_ref())
                    .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
                rec.replay_index(index, direction.as_deref())
                    .map_err(|message| Error::new("recording", message))?;
            }
            let prepared_mockup = self
                .prepare_mockup(mock_name, None)
                .map_err(|e| Error::new("recording", e.message))?;
            let mut prepared = located(
                &prepared_mockup.source,
                prepared_mockup.compiled,
                &prepared_mockup.libraries,
                self.env,
                None,
            )
            .map_err(|message| Error::new("recording", message))?;
            let rec = self
                .stack
                .last_mut()
                .and_then(|e| e.recording.as_mut())
                .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
            rec.replay_on(
                &mut prepared,
                &scenario,
                index,
                direction.as_deref(),
                element.as_deref(),
                anonymize,
            )
            .map_err(|message| Error::new("recording", message))
        } else {
            let rec = self
                .stack
                .last_mut()
                .and_then(|e| e.recording.as_mut())
                .ok_or_else(|| Error::new("recording", "Start a recording first"))?;
            super::record::with_page(&file, self.env, |prepared| {
                rec.replay_on(
                    prepared,
                    &scenario,
                    index,
                    direction.as_deref(),
                    element.as_deref(),
                    anonymize,
                )
            })
            .map_err(|message| Error::new("recording", message))
        }
    }

    fn shot(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let crop = if let Some(id) = request.string("id") {
            let i = element(screen, &id).ok_or_else(|| Error::not_found(&format!("Element {id}")))?;
            Some(screen.viewport.bounds(i).0)
        } else if let Some(axid) = request.string("axid") {
            return Err(Error::not_found(&format!("View {axid}")));
        } else {
            None
        };
        let (w, h, png) =
            crate::runner::shot::capture_screen(screen, 1.0, crop).map_err(|error| match error {
                crate::runner::shot::CaptureError::EmptyArea => Error::not_found("A visible area"),
                crate::runner::shot::CaptureError::Failed(message) => {
                    Error::new("capture_failed", message)
                }
            })?;
        let b64 = crate::overrides::record::base64(&png);
        Ok(payload([
            ("png", Value::string(&b64)),
            ("width", Value::Int(w as i64)),
            ("height", Value::Int(h as i64)),
            ("scale", Value::Double(1.)),
        ]))
    }

    fn tree(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let depth = request.int("depth").unwrap_or(64).clamp(0, 256) as usize;
        let limit = request.int("limit").unwrap_or(2000).clamp(1, 20000) as usize;
        let tokens = request.int("tokens").unwrap_or(8000);
        let element = request.string("element");
        let question = request.string("question");
        let query = super::Query {
            limit,
            budget: tokens.clamp(256, 64000) as usize * 3,
            element: element.as_deref(),
            question: question.as_deref(),
            detailed: true,
        };
        let rows = super::inspected_rows(screen, &query).map_err(failed)?;
        let mut first_by_id = HashMap::<String, usize>::new();
        let mut matched = 0usize;
        let max_scan = limit.max(1).saturating_mul(4);
        for idx in 0..screen.runtime.instances().len() {
            let id = string(screen, idx, PropKey::Id);
            if id.is_empty() {
                continue;
            }
            first_by_id.entry(id).or_insert(idx);
            matched += 1;
            if matched >= max_scan {
                break;
            }
        }
        let mut elements = Vec::with_capacity(rows.len());
        for row in rows {
            let Value::Record(mut fields) = row.fields else {
                continue;
            };
            if let Some(Value::Int(level)) = fields.get("depth")
                && *level > depth as i64
            {
                continue;
            }
            if let Some([x, y, w, h]) = fields.get("frame").and_then(Value::as_list)
                && let (Some(x), Some(y), Some(w), Some(h)) =
                    (x.as_double(), y.as_double(), w.as_double(), h.as_double())
            {
                fields.set("frame", frame(x, y, w, h));
            }
            if let Some(id) = fields.get("id").and_then(Value::as_str)
                && !id.is_empty()
                && let Some(&idx) = first_by_id.get(id)
            {
                if screen.flag(idx, PropKey::Disabled) {
                    fields.set("disabled", Value::Bool(true));
                }
                if screen.focused() == Some(idx) || screen.is_active(idx) {
                    fields.set("focused", Value::Bool(true));
                }
                let (_, visible) = screen.viewport.bounds(idx);
                if !visible || screen.ancestors(idx).any(|j| screen.hidden(j)) {
                    fields.set("offscreen", Value::Bool(true));
                }
            }
            elements.push(Value::Record(fields));
        }
        let size = screen.viewport.size;
        let mut loom_entry = payload([
            ("title", Value::string(&screen.doc.title)),
            ("frame", frame(0., 0., size.width, size.height)),
            ("elements", Value::list(elements)),
        ]);
        if let Some(entry) = self.stack.last() {
            loom_entry.set("screen", Value::string(&entry.name));
        }
        let mut out = payload([
            ("window", self.window(screen)),
            ("loom", Value::list(vec![Value::Record(loom_entry)])),
        ]);
        if request.bool("legacy") {
            out.set("views", Value::list(vec![]));
        }
        Ok(out)
    }

    fn wait(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        let id = request.string("id");
        let text = request.string("text");
        if id.is_none() && text.is_none() {
            return Err(Error::bad_argument("id or text"));
        }
        self.target(request)?;
        let timeout = request.double("timeout").unwrap_or(5.).clamp(0., 30.);
        let polls = (timeout * 10.).ceil() as usize;
        for poll in 0..=polls {
            if found(screen, id.as_deref(), text.as_deref()).map_err(failed)? {
                return Ok(payload([("found", Value::Bool(true))]));
            }
            if poll < polls {
                screen.advance(100.).map_err(failed)?;
            }
        }
        Err(Error::new(
            "timeout",
            "Nothing matched before the timeout.",
        ))
    }

    /// The place a request points at, in window points: an element by `id`, or `point`.
    fn place(
        &self,
        screen: &Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<(f64, f64), Error> {
        if let Some(id) = request.string("id") {
            let i = element(screen, &id).ok_or_else(|| Error::not_found(&format!("Element {id}")))?;
            let (f, _) = screen.viewport.bounds(i);
            return Ok((f.x + f.width / 2., f.y + f.height / 2.));
        }
        if let Some(axid) = request.string("axid") {
            return Err(Error::not_found(&format!("View {axid}")));
        }
        request
            .point("point")
            .ok_or_else(|| Error::bad_argument("id, axid or point"))
    }

    fn click(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let (x, y) = self.place(screen, request)?;
        let menu = request.string("button").as_deref() == Some("right");
        let count = request.int("count").unwrap_or(1).clamp(1, 3);
        for _ in 0..count {
            press(screen, x, y, menu)?;
        }
        Ok(Record::empty())
    }

    fn key(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let name = request
            .string("key")
            .ok_or_else(|| Error::bad_argument("key"))?;
        let chord = chord(&name).ok_or_else(|| Error::bad_argument("key"))?;
        // A key without a meaning for the page is posted all the same, and nothing happens.
        let _ = screen.key(&chord);
        Ok(Record::empty())
    }

    fn type_text(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let text = request
            .string("text")
            .ok_or_else(|| Error::bad_argument("text"))?;
        if let Some(i) = screen.focused()
            && [NodeKind::TextField as u8, NodeKind::SearchField as u8]
                .contains(&screen.runtime.instances()[i].kind)
        {
            let id = string(screen, i, PropKey::Id);
            screen
                .drive("type", Some(i), vec![Value::string(&id), Value::string(&text)])
                .map_err(failed)?;
        }
        Ok(Record::empty())
    }

    fn scroll(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let (x, y) = self.place(screen, request)?;
        let dy = request.double("dy").unwrap_or(0.);
        let dx = request.double("dx").unwrap_or(0.);
        if let Some(i) = scroller(screen, x, y) {
            wheel(screen, i, dx, dy).map_err(failed)?;
        }
        Ok(Record::empty())
    }

    fn fling(
        &self,
        screen: &mut Screen<'_>,
        request: &crate::inspector::Request,
    ) -> Result<Record, Error> {
        self.target(request)?;
        let (x, y) = if request.string("id").is_some()
            || request.string("axid").is_some()
            || request.point("point").is_some()
        {
            self.place(screen, request)?
        } else {
            (screen.viewport.size.width / 2., screen.viewport.size.height / 2.)
        };
        let direction = request.string("direction").unwrap_or_else(|| "up".into());
        if direction != "up" && direction != "down" {
            return Err(Error::bad_argument("direction"));
        }
        let clamped = |key: &str, fallback: f64, low: f64, high: f64| {
            request.double(key).unwrap_or(fallback).clamp(low, high)
        };
        let shape = Shape {
            velocity: clamped("velocity", 8000., 100., 60000.)
                * if direction == "up" { 1. } else { -1. },
            finger: clamped("finger", 80., 16., 1000.) / 1000.,
            hz: clamped("hz", 120., 30., 240.),
            decay_per_ms: clamped("decay", 0.9967, 0.98, 0.9999),
            stop_velocity: clamped("stop", 30., 1., 2000.),
        };
        let settle = clamped("settle", 700., 0., 5000.) / 1000.;
        let delay = clamped("delay", 0., 0., 10000.);
        let sample = request.bool("sample");
        let target = scroller(screen, x, y);
        if delay > 0. {
            screen.advance(delay).map_err(failed)?;
        }
        let steps = shape.steps();
        let mut log = Vec::new();
        let mut samples = Vec::new();
        let mut distance = 0i64;
        let mut before = 0.;
        for (n, step) in steps.iter().enumerate() {
            if n > 0 {
                screen
                    .advance((step.time - steps[n - 1].time) * 1000.)
                    .map_err(failed)?;
            }
            if let Some(i) = target
                && step.dy != 0
            {
                wheel(screen, i, 0., f64::from(step.dy)).map_err(failed)?;
            }
            distance += i64::from(step.dy);
            let time = (step.time * 10000.).round() / 10000.;
            log.push(Value::list(vec![
                Value::Double(time),
                Value::Double(time),
                Value::Int(i64::from(step.dy)),
                Value::Int(step.phase),
                Value::Int(step.momentum),
            ]));
            if sample && let Some(i) = target {
                let offset = screen.viewport.position(i);
                samples.push(Value::list(vec![
                    Value::Double(time),
                    Value::Double((offset * 10.).round() / 10.),
                    Value::Double(((offset - before) * 10.).round() / 10.),
                ]));
                before = offset;
            }
        }
        let end = steps.last().map_or(0., |s| s.time);
        if sample {
            screen.advance(settle * 1000.).map_err(failed)?;
        }
        let mut delivered = payload([
            ("window", Value::Int(WINDOW)),
            ("location", Value::list(vec![Value::Double(x), Value::Double(y)])),
        ]);
        if steps.iter().any(|s| s.momentum != 0) {
            delivered.set("momentumView", Value::string(if target.is_some() { "scroll" } else { "" }))
        }
        let mut body = payload([
            ("interrupted", Value::Bool(false)),
            ("events", Value::Int(log.len() as i64)),
            ("distance", Value::Int(distance)),
            ("start", Value::Double(0.)),
            ("end", Value::Double((end * 10000.).round() / 10000.)),
            ("maxLateMs", Value::Double(0.)),
            ("delivered", Value::Record(delivered)),
            ("log", Value::list(log)),
        ]);
        if sample {
            let view = target.map_or_else(
                || frame(0., 0., 0., 0.),
                |i| {
                    let (f, _) = screen.viewport.bounds(i);
                    frame(f.x, f.y, f.width, f.height)
                },
            );
            body.set("viewport", view);
            body.set("samples", Value::list(samples));
        }
        Ok(body)
    }
}

fn string(screen: &Screen<'_>, i: usize, key: PropKey) -> String {
    screen.property(i, key).map(|v| v.text()).unwrap_or_default()
}

/// An element by its `id`, as long as a person could see it.
fn element(screen: &Screen<'_>, id: &str) -> Option<usize> {
    let i = screen.index(id)?;
    let (_, visible) = screen.viewport.bounds(i);
    (visible && !screen.ancestors(i).any(|j| screen.hidden(j))).then_some(i)
}

fn secure(screen: &Screen<'_>, row: &Row) -> bool {
    row.fields.as_record().is_some_and(|r| {
        r.get("secure").is_some_and(Value::is_truthy)
    }) || screen.flag(row.index, PropKey::Secure)
}

fn found(screen: &mut Screen<'_>, id: Option<&str>, text: Option<&str>) -> Result<bool, String> {
    if let Some(id) = id
        && element(screen, id).is_none()
    {
        return Ok(false);
    }
    let Some(text) = text else { return Ok(true) };
    Ok(rows(screen)?.iter().any(|row| {
        let visible = row.fields.as_record().is_some_and(|r| {
            r.get("visible").is_some_and(Value::is_truthy)
        });
        visible && !secure(screen, row) && screen.text(row.index).contains(text)
    }))
}

/// The scroll view under a point, the innermost one.
fn scroller(screen: &Screen<'_>, x: f64, y: f64) -> Option<usize> {
    (0..screen.runtime.instances().len()).rev().find(|&i| {
        if !screen.viewport.scrollable(i) || screen.ancestors(i).any(|j| screen.hidden(j)) {
            return false;
        }
        let (f, visible) = screen.viewport.bounds(i);
        visible && x >= f.x && y >= f.y && x < f.x + f.width && y < f.y + f.height
    })
}

/// A wheel turn of `dy` points, positive when the content moves down and shows what is above.
fn wheel(screen: &mut Screen<'_>, i: usize, dx: f64, dy: f64) -> Result<(), String> {
    let horizontal = screen.runtime.instances()[i].kind == NodeKind::Hscroll as u8;
    let by = -(if horizontal { dx } else { dy });
    if by != 0. && screen.viewport.scroll(i, by) {
        screen.layout()?;
        screen.advance(0.)?;
    }
    Ok(())
}

/// A click at a point goes to the innermost view at that point that answers a tap.
fn press(screen: &mut Screen<'_>, x: f64, y: f64, menu: bool) -> Result<(), Error> {
    let count = screen.runtime.instances().len();
    let hit = (0..count).rev().find(|&i| {
        let (f, visible) = screen.viewport.bounds(i);
        visible
            && !screen.hidden(i)
            && x >= f.x
            && y >= f.y
            && x < f.x + f.width
            && y < f.y + f.height
    });
    let Some(hit) = hit else { return Ok(()) };
    let candidates = screen.ancestors(hit).collect::<Vec<_>>();
    let mut last = None;
    for i in candidates {
        let kind = screen.runtime.instances()[i].kind;
        if !menu
            && [NodeKind::TextField as u8, NodeKind::SearchField as u8].contains(&kind)
            && !screen.flag(i, PropKey::Disabled)
        {
            return screen.focus(i).map_err(failed);
        }
        let (f, _) = screen.viewport.bounds(i);
        let id = string(screen, i, PropKey::Id);
        let local = loom_runtime::controls::Point {
            x: x - f.x,
            y: y - f.y,
        };
        match screen.pointer(i, &id, Some(local), menu) {
            Ok(()) => return Ok(()),
            Err(message) => last = Some(message),
        }
    }
    match last {
        Some(message) if menu => Err(failed(message)),
        _ => Ok(()),
    }
}

/// The names of the keys that Swift posts, and what the engine calls them.
fn chord(name: &str) -> Option<String> {
    let parts = name.split('+').collect::<Vec<_>>();
    let key = parts.last().copied().filter(|k| !k.is_empty())?;
    let lower = key.to_lowercase();
    let known = [
        "tab", "space", "return", "enter", "escape", "esc", "delete", "backspace",
        "forwarddelete", "left", "right", "down", "up", "home", "end", "pageup", "pagedown",
    ];
    let key = if known.contains(&lower.as_str()) {
        match lower.as_str() {
            "esc" => "escape".to_string(),
            "backspace" => "delete".to_string(),
            other => other.to_string(),
        }
    } else if key.chars().count() == 1 {
        lower
    } else {
        return None;
    };
    let mut chord = Vec::new();
    for part in parts[..parts.len() - 1]
        .join("+")
        .to_lowercase()
        .split(['+', ','])
    {
        chord.push(match part {
            "cmd" | "command" => "cmd",
            "shift" => "shift",
            "ctrl" | "control" => "ctrl",
            "opt" | "option" | "alt" => "option",
            _ => continue,
        });
    }
    chord.push(&key);
    Some(chord.join("+"))
}

struct Shape {
    velocity: f64,
    finger: f64,
    hz: f64,
    decay_per_ms: f64,
    stop_velocity: f64,
}

struct Step {
    time: f64,
    dy: i32,
    phase: i64,
    momentum: i64,
}

impl Shape {
    /// The wheel events of a trackpad fling: a finger that speeds up, and a glide that
    /// decays. The same numbers as `DevInspectorFling.steps` in Swift.
    fn steps(&self) -> Vec<Step> {
        let dt = 1. / self.hz;
        let sign = if self.velocity >= 0. { 1. } else { -1. };
        let speed = self.velocity.abs();
        let mut steps = vec![Step {
            time: 0.,
            dy: 0,
            phase: 128,
            momentum: 0,
        }];
        let count = ((self.finger * self.hz).round() as usize).max(3);
        let (mut travelled, mut emitted) = (0., 0.);
        for i in 1..=count {
            travelled += speed * (0.35 + 0.65 * i as f64 / count as f64) * dt;
            let dy = (travelled - emitted).round();
            emitted += dy;
            steps.push(Step {
                time: i as f64 * dt,
                dy: (sign * dy) as i32,
                phase: if i == 1 { 1 } else { 2 },
                momentum: 0,
            });
        }
        let ended = (count + 1) as f64 * dt;
        steps.push(Step {
            time: ended,
            dy: 0,
            phase: 4,
            momentum: 0,
        });
        let k = -self.decay_per_ms.ln() * 1000.;
        let mut j = 0usize;
        let mut glided = 0.;
        while j < 20000 {
            j += 1;
            let s = j as f64 * dt;
            if speed * (-k * s).exp() < self.stop_velocity {
                break;
            }
            let dy = (speed / k * (1. - (-k * s).exp()) - glided).round();
            glided += dy;
            steps.push(Step {
                time: ended + s,
                dy: (sign * dy) as i32,
                phase: 0,
                momentum: if j == 1 { 1 } else { 2 },
            });
        }
        steps.push(Step {
            time: ended + (j + 1) as f64 * dt,
            dy: 0,
            phase: 0,
            momentum: 3,
        });
        steps
    }
}

/// `loom-tools inspect <screen>`: serves the inspector until the process is stopped.
pub fn command(args: &[String], fonts: Fonts) -> Result<String, String> {
    let mut options = OPTIONS.to_vec();
    options.extend([
        "--case", "--state", "--strings", "--data", "--size", "--socket", "--info",
    ]);
    let parsed = Arguments::parse(
        "inspect",
        args,
        &options,
        &[
            "--day",
            "--night",
            "--rtl",
            "--reduced-motion",
            "--allow-input",
            "--allow-recording",
            "--exit-on-stdin-close",
        ],
    )?;
    parsed.require("inspect", 1..=1)?;
    let config = parsed.runtime_environment()?.measured_with(fonts);
    let name = parsed.words[0];
    let file = files::screen(config.root.as_deref(), name)
        .ok_or_else(|| format!("cannot open {name}"))?;
    let setup = super::command::setup(&parsed)?;
    let (socket, info) = default_paths();
    let socket = parsed.values.get("--socket").map_or(socket, |s| s.to_string());
    let info = parsed.values.get("--info").map_or(info, PathBuf::from);
    let server = Server::start(&socket, &info, None, parsed.flags.contains("--allow-input"))
        .map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    if parsed.flags.contains("--exit-on-stdin-close") {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut sink = [0u8; 256];
            let mut input = std::io::stdin();
            while input.read(&mut sink).is_ok_and(|n| n > 0) {}
            stop.store(true, Ordering::Relaxed)
        });
    }
    println!("inspector {} {}", server.socket, server.info.display());
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let case = parsed.values.get("--case").copied().unwrap_or("default");
    Host::new(&server, &stop, &config.env, config.root.as_deref(), setup)
        .with_recording(parsed.flags.contains("--allow-recording"))
        .run(&file, name, case)?;
    Ok(String::new())
}

fn default_paths() -> (String, PathBuf) {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into());
    let socket = std::env::temp_dir().join(format!("loom-dev-{user}")).join("inspector.sock");
    let home = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("state"))
        })
        .unwrap_or_else(std::env::temp_dir);
    (
        socket.to_string_lossy().into_owned(),
        home.join("loom-dev").join("inspector.json"),
    )
}
