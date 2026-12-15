// SPDX-License-Identifier: AGPL-3.0-or-later
//! Widgets a plugin ships as `.slint` files (RFC 0051), compiled at run time by slint-interpreter and drawn inside the
//! shell's own compiled tree, through Slint's experimental ComponentContainer (slint/widgets/on/slot.slint) fed by a
//! ComponentFactory whose instances the interpreter makes with `create_embedded` (step 1, #621).
//!
//! The runtime (step 4, #624): the contract of widget API version 1 (`@oscairn/widget-1.slint`; in: values, texts,
//! steps, waiting, data, focused, the size; out: set, begin, end, select; adjust and activate for stops), the host's
//! own file loader (the widget's folder and the library only), the cache of compiled definitions, the limits (the
//! owner's, 2026-12-15) and the fallback. A widget is compiled when the shell is idle, never when its page opens: the
//! page draws the fallback until it is ready. The parameter page (src/params.rs) makes each focus stop a tile, so the
//! cursor, the dial, the screen knobs and the accessible nodes are the grid's own.
//!
//! The probe runs when OSCAIRN_WIDGET_PROBE names a set, or a file `widget-probe` in the config folder holds one
//! (a device's start script passes no environment of its own): `all` measures, in order, the memory, the compile
//! times, 32 cached definitions, the draws (bursts the KMS backend's frame statistics report, SLINT_KMS_FRAME_STATS,
//! which the probe turns on) and the repeaters. Every line it writes starts with "widget-probe:".

use crate::plugin_layout::Stop;
use crate::{Shell, WidgetProbe};
use slint::{ComponentFactory, ComponentHandle, Model, ModelRc, VecModel};
use slint_interpreter::{Compiler, ComponentDefinition, ComponentInstance, DiagnosticLevel, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// `@oscairn/widget-1.slint`, served from memory: the contract's names with fixed tokens.
const LIBRARY: &str = include_str!("../slint/widgets/widget-1.slint");
const LIBRARY_DIR: &str = "/oscairn-library";
/// The sample widget: RFC 0051's ADSR sketch (a path, four handles, a text).
pub const ADSR: &str = include_str!("../tests/fixtures/widgets/adsr.slint");

/// Runs a future that never waits (the loader below answers at once) to its end.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// The widget API versions this host draws; a widget written for another shows its fallback.
pub const API: std::ops::RangeInclusive<u32> = 1..=1;
/// The largest widget file, and any file it imports (the owner, 2026-12-15: a 64 KiB widget took 0.73 s to compile on
/// the FANTOM).
pub const MOST_BYTES: u64 = 16 * 1024;
/// The slowest frame a widget may take at the size it is drawn (Part Edit's pane): the 30-a-second cap.
pub const MOST_FRAME: Duration = Duration::from_millis(33);
/// The most elements a widget's instance may have, repeated ones counted (about 2.6 KiB each).
pub const MOST_ELEMENTS: usize = 1_000;
/// Compiled definitions kept (about 1.3 MB each on the FANTOM).
pub const CACHED: usize = 8;
/// How often the idle queue compiles its next widget.
const IDLE: Duration = Duration::from_millis(100);

/// Reads a file the loader may serve: at most `MOST_BYTES`.
fn read_limited(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)?.take(MOST_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MOST_BYTES {
        return Err(std::io::Error::other(format!("larger than {MOST_BYTES} bytes")));
    }
    Ok(text)
}

/// A compiler whose imports reach only the host's library and, when given, the widget's own folder (canonical): the
/// default loader reads any path (RFC 0051, Security).
fn compiler(folder: Option<PathBuf>) -> Compiler {
    let mut compiler = Compiler::default();
    compiler.set_library_paths(HashMap::from([("oscairn".to_string(), PathBuf::from(LIBRARY_DIR))]));
    compiler.set_file_loader(move |path| {
        let found = if path == Path::new(LIBRARY_DIR).join("widget-1.slint") {
            Ok(LIBRARY.to_string())
        } else {
            match (&folder, path.canonicalize()) {
                (Some(folder), Ok(p)) if p.starts_with(folder) => read_limited(&p),
                _ => Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "outside the widget's folder")),
            }
        };
        Box::pin(std::future::ready(Some(found)))
    });
    compiler
}

fn definition(result: slint_interpreter::CompilationResult, name: Option<&str>) -> Result<ComponentDefinition, String> {
    let errors: Vec<String> = result.diagnostics().filter(|d| d.level() == DiagnosticLevel::Error).map(|d| d.to_string()).collect();
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    match name {
        Some(name) => result.component(name).ok_or_else(|| format!("no exported component {name}")),
        None => result.components().next().ok_or_else(|| "no exported component".into()),
    }
}

/// Compiles a widget's source (the step 1 probe's way: its first component, no Theme of the host's).
pub fn compile(source: &str, folder: Option<PathBuf>) -> Result<ComponentDefinition, String> {
    definition(block_on(compiler(folder).build_from_source(source.to_string(), PathBuf::from("widget.slint"))), None)
}

/// Compiles `component` of the widget file `file` in `folder`: through a host file of its own that exports the
/// component and the library's `Theme`, so the host can keep each instance's `Theme` current (an instance's globals
/// are its own, and only an exported global can be set).
pub fn compile_widget(folder: &Path, file: &str, component: &str) -> Result<ComponentDefinition, String> {
    let folder = folder.canonicalize().map_err(|e| format!("the widget's folder: {e}"))?;
    let quoted = |s: &str| s.chars().all(|c| c.is_alphanumeric() || "-_./".contains(c));
    if !quoted(file) || !component.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return Err("a widget's file or component name has characters it may not".into());
    }
    let host = format!("export {{ Theme }} from \"@oscairn/widget-1.slint\";\nexport {{ {component} }} from \"{file}\";\n");
    let result = block_on(compiler(Some(folder.clone())).build_from_source(host, folder.join("oscairn-widget-host.slint")));
    // The diagnostics name files from the widget's folder, not the place it is installed in.
    definition(result, Some(component)).map_err(|e| e.replace(&format!("{}{}", folder.display(), std::path::MAIN_SEPARATOR), ""))
}

/// A widget file read for a page: what identifies its compiled definition, and where it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub plugin: String,
    pub version: String,
    /// The file (relative to the plugin's `Layouts/` folder) and a digest of its contents (SipHash: the plugin, its
    /// version and the file name are in the key too, so a collision could only swap a plugin's own files).
    pub file: String,
    pub digest: u64,
    pub component: String,
    /// The host's own build: its version and its commit.
    pub build: (&'static str, &'static str),
}

/// A compiled widget that kept within the limits, and its stops.
pub struct Ready {
    pub key: Key,
    pub definition: ComponentDefinition,
    pub stops: Vec<Stop>,
}

/// What a page draws for a widget now.
pub enum Look {
    Ready(Rc<Ready>),
    /// Not compiled yet: its fallback is drawn, and `want` queues it.
    Waiting(Key, PathBuf),
    /// Its fallback, for the session, and why.
    Fallback(String),
}

struct Job {
    key: Key,
    folder: PathBuf,
    /// The size it is drawn at, in physical pixels, and the window's scale.
    size: (u32, u32),
    scale: f32,
    params: usize,
}

#[derive(Default)]
struct Runtime {
    /// The compiled definitions, the most recently used last.
    cache: Vec<(Key, Rc<Ready>)>,
    failed: HashMap<Key, String>,
    queue: std::collections::VecDeque<Job>,
    /// Counts what the runtime finished (a compile, a refusal): a page whose widgets were waiting lays out again.
    epoch: u64,
    ui: Option<slint::Weak<Shell>>,
    /// The instances drawn, whose `Theme` follows the host's.
    lives: Vec<std::rc::Weak<RefCell<Option<ComponentInstance>>>>,
}

thread_local! {
    // The compiler's definitions cannot leave the UI thread: the runtime is the UI thread's.
    static RUNTIME: RefCell<Runtime> = RefCell::default();
    static TIMER: slint::Timer = slint::Timer::default();
}

const BUILD: (&str, &str) = (env!("CARGO_PKG_VERSION"), match option_env!("OSCAIRN_SOURCE_COMMIT") {
    Some(c) => c,
    None => "",
});

/// What `widget` of a plugin's layout draws now. Reads the file (at most `MOST_BYTES`); compiles nothing.
pub fn look(plugin: &str, version: &str, layouts: Option<&Path>, widget: &crate::plugin_layout::Widget) -> Look {
    if !API.contains(&widget.api) {
        return Look::Fallback(format!("widget API version {} is not supported", widget.api));
    }
    let Some(folder) = layouts else { return Look::Fallback("the plugin's folder is not known".into()) };
    let text = match read_limited(&folder.join(&widget.source)) {
        Ok(t) => t,
        Err(e) => return Look::Fallback(format!("{}: {e}", widget.source)),
    };
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    text.hash(&mut h);
    let key = Key { plugin: plugin.into(), version: version.into(), file: widget.source.clone(), digest: h.finish(), component: widget.component.clone(), build: BUILD };
    RUNTIME.with(|r| {
        let mut r = r.borrow_mut();
        if let Some(why) = r.failed.get(&key) {
            return Look::Fallback(why.clone());
        }
        match r.cache.iter().position(|(k, _)| *k == key) {
            Some(at) => {
                let hit = r.cache.remove(at);
                let ready = hit.1.clone();
                r.cache.push(hit);
                Look::Ready(ready)
            }
            None => Look::Waiting(key, folder.to_path_buf()),
        }
    })
}

/// Queues a waiting widget for the idle compile, at the size it will be drawn (logical pixels; the window's scale
/// makes them physical) with `params` bound parameters.
pub fn want(ui: &Shell, key: Key, folder: PathBuf, size: (f32, f32), params: usize) {
    let scale = ui.window().scale_factor();
    let size = (((size.0 * scale).round() as u32).max(1), ((size.1 * scale).round() as u32).max(1));
    RUNTIME.with(|r| {
        let mut r = r.borrow_mut();
        r.ui = Some(ui.as_weak());
        if !r.queue.iter().any(|j| j.key == key) {
            r.queue.push_back(Job { key, folder, size, scale, params });
        }
    });
    TIMER.with(|t| {
        if !t.running() {
            t.start(slint::TimerMode::Repeated, IDLE, || {
                if !idle() {
                    TIMER.with(|t| t.stop());
                }
            });
        }
    });
}

/// What the runtime has finished so far (see `Runtime::epoch`).
pub fn epoch() -> u64 {
    RUNTIME.with(|r| r.borrow().epoch)
}

/// The idle step: compiles the next queued widget and tries it at its size; a page showing it lays out again.
/// Whether there was one.
pub fn idle() -> bool {
    let Some(job) = RUNTIME.with(|r| r.borrow_mut().queue.pop_front()) else { return false };
    let done = RUNTIME.with(|r| r.borrow().cache.iter().any(|(k, _)| *k == job.key) || r.borrow().failed.contains_key(&job.key));
    if !done {
        let outcome = compile_widget(&job.folder, &job.key.file, &job.key.component).and_then(|definition| {
            let stops = trial(&definition, &job)?;
            Ok(Rc::new(Ready { key: job.key.clone(), definition, stops }))
        });
        RUNTIME.with(|r| {
            let mut r = r.borrow_mut();
            match outcome {
                Ok(ready) => {
                    r.cache.push((job.key, ready));
                    if r.cache.len() > CACHED {
                        r.cache.remove(0);
                        trim();
                    }
                }
                Err(why) => {
                    r.failed.insert(job.key, why);
                }
            }
            r.epoch += 1;
        });
    }
    if let Some(ui) = RUNTIME.with(|r| r.borrow().ui.clone()).and_then(|w| w.upgrade()) {
        ui.global::<crate::GridState>().invoke_resized();
    }
    true
}

/// A definition dropped from the cache frees its memory (measured, RFC 0051 Device cost); glibc keeps the freed pages
/// in its heap until asked to return them.
fn trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// The widget drawn alone, at its size, in a window of its own: its elements counted and its frames timed with every
/// value changing (each frame repaints all it binds). Its stops, or why it shows its fallback.
fn trial(definition: &ComponentDefinition, job: &Job) -> Result<Vec<Stop>, String> {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel};
    use slint::platform::WindowAdapter;
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.window().dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: job.scale });
    window.set_size(slint::PhysicalSize::new(job.size.0, job.size.1));
    let instance = definition.create_with_existing_window(window.window()).map_err(|e| format!("no instance: {e}"))?;
    let contract = Contract::new(definition, job.params);
    contract.bind(&instance, None);
    instance.show().map_err(|e| format!("not shown: {e}"))?;
    let mut buffer = vec![Rgb565Pixel::default(); job.size.0 as usize * job.size.1 as usize];
    let mut frame = || {
        let t = Instant::now();
        window.draw_if_needed(|r| {
            r.render(&mut buffer, job.size.0 as usize);
        });
        t.elapsed()
    };
    frame();
    let n = elements(window.window());
    if n > MOST_ELEMENTS {
        return Err(format!("{n} elements, more than {MOST_ELEMENTS}"));
    }
    let mut slowest = Duration::ZERO;
    for f in 0..4 {
        let v: Vec<f64> = (0..job.params).map(|i| 0.5 + 0.45 * ((f * 7 + i) as f64).sin()).collect();
        contract.update(&instance, &v, &[], &[], &[], -1);
        slowest = slowest.max(frame());
    }
    if slowest > MOST_FRAME {
        return Err(format!("a frame took {:.1} ms at {}x{}, more than {} ms", ms(slowest), job.size.0, job.size.1, MOST_FRAME.as_millis()));
    }
    let _ = instance.hide();
    stops(&instance, job.params)
}

/// The elements of the window's item tree, repeated ones counted: past `MOST_ELEMENTS` the count stops.
fn elements(window: &slint::Window) -> usize {
    use i_slint_core::item_tree::ItemRc;
    let Some(root) = i_slint_core::window::WindowInner::from_pub(window).try_component() else { return 0 };
    let mut stack = vec![ItemRc::new_root(root)];
    let mut n = 0;
    while let Some(item) = stack.pop() {
        n += 1;
        if n > MOST_ELEMENTS {
            break;
        }
        stack.extend(item.first_child());
        stack.extend(item.next_sibling());
    }
    n
}

/// The widget's `stops`, checked: each inside the widget, labeled, naming a bound parameter. None listed: the whole
/// widget is one stop on its first parameter (RFC 0051, Focus stops); none with no parameters either.
fn stops(instance: &ComponentInstance, params: usize) -> Result<Vec<Stop>, String> {
    let listed = match instance.get_property("stops") {
        Ok(Value::Model(m)) => m.iter().collect::<Vec<_>>(),
        _ => vec![],
    };
    if listed.is_empty() {
        return Ok(if params > 0 { vec![Stop { x: 0., y: 0., w: 1., h: 1., label: String::new(), adjust: false, index: 0 }] } else { vec![] });
    }
    listed
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let Value::Struct(s) = v else { return Err(format!("stop {k} is not a Stop")) };
            let num = |f: &str| match s.get_field(f) {
                Some(Value::Number(n)) => Ok(*n as f32),
                _ => Err(format!("stop {k} has no {f}")),
            };
            let text = |f: &str| match s.get_field(f) {
                Some(Value::String(t)) => t.to_string(),
                _ => String::new(),
            };
            let stop = Stop { x: num("x")?, y: num("y")?, w: num("w")?, h: num("h")?, label: text("label"), adjust: text("kind") == "adjust", index: num("index")?.max(0.) as usize };
            if stop.x < 0. || stop.y < 0. || stop.w <= 0. || stop.h <= 0. || stop.x + stop.w > 1.001 || stop.y + stop.h > 1.001 {
                return Err(format!("stop {k} is not inside the widget"));
            }
            if stop.label.is_empty() {
                return Err(format!("stop {k} has no label"));
            }
            if stop.index >= params.max(1) || (!stop.adjust && params == 0) {
                return Err(format!("stop {k} names no bound parameter"));
            }
            if !stop.adjust && text("kind") != "value" {
                return Err(format!("stop {k}'s kind is not value or adjust"));
            }
            Ok(stop)
        })
        .collect()
}

/// What a widget asks of the host (its `set`, `begin`, `end` and `select`), by bound parameter or stop.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Set(usize, f64),
    Begin(usize),
    End(usize),
    Select(usize),
}

/// The contract's inputs as models the host changes in place, and the names the widget declares (only those are set).
struct Contract {
    declared: Vec<String>,
    values: Rc<VecModel<Value>>,
    texts: Rc<VecModel<Value>>,
    steps: Rc<VecModel<Value>>,
    waiting: Rc<VecModel<Value>>,
    data: Rc<VecModel<Value>>,
}

fn model(m: &Rc<VecModel<Value>>) -> Value {
    Value::Model(ModelRc::from(m.clone() as Rc<dyn Model<Data = Value>>))
}

/// A model's rows made `to`, each changed only where it differs (a row that is the same costs no repaint).
fn put(m: &VecModel<Value>, to: Vec<Value>) {
    if m.row_count() != to.len() {
        m.set_vec(to);
        return;
    }
    for (i, v) in to.into_iter().enumerate() {
        if m.row_data(i).as_ref() != Some(&v) {
            m.set_row_data(i, v);
        }
    }
}

impl Contract {
    fn new(definition: &ComponentDefinition, params: usize) -> Contract {
        let declared = definition.properties().map(|(n, _)| n).chain(definition.callbacks()).map(|n| n.replace('_', "-")).collect();
        let filled = |v: Value| Rc::new(VecModel::from(vec![v; params]));
        Contract {
            declared,
            values: filled(Value::Number(0.)),
            texts: filled(Value::String("".into())),
            steps: filled(Value::Number(0.)),
            waiting: filled(Value::Number(-1.)),
            data: Rc::new(VecModel::default()),
        }
    }

    fn has(&self, name: &str) -> bool {
        self.declared.iter().any(|d| d == name)
    }

    /// The inputs bound to a new instance, its `Theme` the host's (the library's own without a window).
    fn bind(&self, instance: &ComponentInstance, ui: Option<&Shell>) {
        for (name, m) in [("values", &self.values), ("texts", &self.texts), ("steps", &self.steps), ("waiting", &self.waiting), ("data", &self.data)] {
            if self.has(name) {
                let _ = instance.set_property(name, model(m));
            }
        }
        if self.has("focused") {
            let _ = instance.set_property("focused", Value::Number(-1.));
        }
        if let Some(ui) = ui {
            theme(instance, ui);
        }
    }

    fn update(&self, instance: &ComponentInstance, values: &[f64], texts: &[String], steps: &[i32], waiting: &[f64], focused: i32) {
        put(&self.values, values.iter().map(|v| Value::Number(*v)).collect());
        if !texts.is_empty() {
            put(&self.texts, texts.iter().map(|t| Value::String(t.as_str().into())).collect());
        }
        if !steps.is_empty() {
            put(&self.steps, steps.iter().map(|s| Value::Number(*s as f64)).collect());
        }
        if !waiting.is_empty() {
            put(&self.waiting, waiting.iter().map(|w| Value::Number(*w)).collect());
        }
        if self.has("focused") && instance.get_property("focused").ok() != Some(Value::Number(focused as f64)) {
            let _ = instance.set_property("focused", Value::Number(focused as f64));
        }
    }
}

/// The host's theme into an instance's `Theme` (the library's names; RFC 0051, Theming).
fn theme(instance: &ComponentInstance, ui: &Shell) {
    let t = ui.global::<crate::Theme>();
    let color = |c: slint::Color| Value::Brush(slint::Brush::SolidColor(c));
    let length = |l: f32| Value::Number(l as f64);
    let operators: Vec<Value> = t.get_operators().iter().map(color).collect();
    let set: [(&str, Value); 23] = [
        ("background", color(t.get_background())),
        ("surface", color(t.get_surface())),
        ("raised", color(t.get_raised())),
        ("border", color(t.get_border())),
        ("ink", color(t.get_text())),
        ("muted", color(t.get_muted())),
        ("accent", color(t.get_accent())),
        ("on-accent", color(t.get_on_accent())),
        ("focus", color(t.get_focus())),
        ("positive", color(t.get_positive())),
        ("danger", color(t.get_danger())),
        ("operators", Value::Model(ModelRc::new(VecModel::from(operators)))),
        ("stroke", length(t.get_cursor_width())),
        ("hair", length(t.get_hair())),
        ("radius", length(t.get_radius())),
        ("small", length(t.get_small())),
        ("body", length(t.get_body())),
        ("title", length(t.get_title())),
        ("gap", length(t.get_gap())),
        ("pad", length(t.get_pad())),
        ("font-scale", Value::Number(t.get_font_scale() as f64)),
        ("spacing", Value::Number(t.get_spacing() as f64)),
        ("dark", Value::Bool(t.get_dark())),
    ];
    for (name, value) in set {
        if instance.get_global_property("Theme", name).ok().as_ref() != Some(&value) {
            let _ = instance.set_global_property("Theme", name, value);
        }
    }
}

/// The host's theme changed: every widget drawn takes it.
pub fn retheme(ui: &Shell) {
    let lives: Vec<_> = RUNTIME.with(|r| {
        let mut r = r.borrow_mut();
        r.lives.retain(|l| l.strong_count() > 0);
        r.lives.iter().filter_map(|l| l.upgrade()).collect()
    });
    for live in lives {
        if let Some(instance) = live.borrow().as_ref() {
            theme(instance, ui);
        }
    }
}

/// A widget drawn on a page: the factory its place in the grid makes it with, its inputs, and what it asked.
pub struct Live {
    pub key: Key,
    pub factory: ComponentFactory,
    contract: Rc<Contract>,
    instance: Rc<RefCell<Option<ComponentInstance>>>,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Live {
    pub fn new(ui: &Shell, key: Key, ready: &Ready, params: usize) -> Live {
        let contract = Rc::new(Contract::new(&ready.definition, params));
        let instance: Rc<RefCell<Option<ComponentInstance>>> = Rc::new(RefCell::new(None));
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        RUNTIME.with(|r| {
            let mut r = r.borrow_mut();
            r.lives.retain(|l| l.strong_count() > 0);
            r.lives.push(Rc::downgrade(&instance));
        });
        let (definition, c, made, asked, weak) = (ready.definition.clone(), contract.clone(), instance.clone(), events.clone(), ui.as_weak());
        let factory = ComponentFactory::new(move |ctx| {
            let widget = definition.create_embedded(ctx).ok()?;
            let ui = weak.upgrade()?;
            c.bind(&widget, Some(&ui));
            // What the widget asks is kept and handed to the page after the event that caused it (the page may be the
            // one calling the widget, in `adjust` or `activate`).
            let index = |v: &Value| match v {
                Value::Number(n) if *n >= 0. => Some(*n as usize),
                _ => None,
            };
            for name in ["set", "begin", "end", "select"] {
                if !c.has(name) {
                    continue;
                }
                let (asked, weak) = (asked.clone(), weak.clone());
                let _ = widget.set_callback(name, move |args| {
                    let event = match (name, args.first().and_then(index), args.get(1)) {
                        ("set", Some(i), Some(Value::Number(v))) => Some(Event::Set(i, v.clamp(0., 1.))),
                        ("begin", Some(i), _) => Some(Event::Begin(i)),
                        ("end", Some(i), _) => Some(Event::End(i)),
                        ("select", Some(i), _) => Some(Event::Select(i)),
                        _ => None,
                    };
                    if let Some(e) = event {
                        asked.borrow_mut().push(e);
                        let weak = weak.clone();
                        slint::Timer::single_shot(Duration::ZERO, move || {
                            if let Some(ui) = weak.upgrade() {
                                ui.global::<crate::GridState>().invoke_widget_input();
                            }
                        });
                    }
                    Value::Void
                });
            }
            *made.borrow_mut() = Some(widget.clone_strong());
            Some(widget)
        });
        Live { key, factory, contract, instance, events }
    }

    /// The inputs now: each bound parameter's value (0 to 1), text, step count and waiting control (-1 none), and the
    /// stop the cursor is on (-1 none).
    pub fn update(&self, values: &[f64], texts: &[String], steps: &[i32], waiting: &[f64], focused: i32) {
        if let Some(instance) = self.instance.borrow().as_ref() {
            self.contract.update(instance, values, texts, steps, waiting, focused);
        } else {
            put(&self.contract.values, values.iter().map(|v| Value::Number(*v)).collect());
        }
    }

    /// A knob turned `delta` on an `adjust` stop: the widget decides.
    pub fn adjust(&self, stop: usize, delta: i32) {
        self.call("adjust", &[Value::Number(stop as f64), Value::Number(delta as f64)]);
    }

    /// A press on a stop.
    pub fn activate(&self, stop: usize) {
        self.call("activate", &[Value::Number(stop as f64)]);
    }

    fn call(&self, name: &str, args: &[Value]) {
        if let (true, Some(instance)) = (self.contract.has(name), self.instance.borrow().as_ref()) {
            let _ = instance.invoke(name, args);
        }
    }

    /// What the widget asked since the last time.
    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut self.events.borrow_mut())
    }

    #[cfg(test)]
    pub fn instance(&self) -> Option<ComponentInstance> {
        self.instance.borrow().as_ref().map(|i| i.clone_strong())
    }
}

#[cfg(test)]
pub fn reset() {
    RUNTIME.with(|r| *r.borrow_mut() = Runtime::default());
    TIMER.with(|t| t.stop());
}

#[cfg(test)]
pub fn cached() -> Vec<Key> {
    RUNTIME.with(|r| r.borrow().cache.iter().map(|(k, _)| k.clone()).collect())
}


/// A widget shown in the shell's slot: its bound values, which the host changes, and the instance while it is shown.
pub struct Shown {
    pub values: Rc<VecModel<Value>>,
    #[cfg_attr(not(test), allow(dead_code))] // the tests ask whether the slot made one
    pub instance: Rc<RefCell<Option<ComponentInstance>>>,
}

/// Shows `definition` in the shell's slot at `place` (1 Part Edit's pane, 2 the whole page), with `count` values.
pub fn show(ui: &Shell, definition: ComponentDefinition, place: i32, count: usize) -> Shown {
    let values = Rc::new(VecModel::from(vec![Value::Number(0.5); count]));
    let instance = Rc::new(RefCell::new(None));
    let (model, made) = (values.clone(), instance.clone());
    let factory = ComponentFactory::new(move |ctx| {
        let t = Instant::now();
        let widget = definition.create_embedded(ctx).map_err(|e| eprintln!("widget-probe: no instance: {e}")).ok()?;
        let _ = widget.set_property("values", Value::Model(ModelRc::from(model.clone() as Rc<dyn Model<Data = Value>>)));
        let texts: Vec<Value> = ["12 ms", "340 ms", "-6.0 dB", "1.2 s"].iter().map(|t| Value::String((*t).into())).collect();
        let _ = widget.set_property("texts", Value::Model(ModelRc::new(VecModel::from(texts))));
        let _ = widget.set_property("focused", Value::Number(1.));
        eprintln!("widget-probe: instance ms={:.3}", ms(t.elapsed()));
        *made.borrow_mut() = Some(widget.clone_strong());
        Some(widget)
    });
    let probe = ui.global::<WidgetProbe>();
    probe.set_place(0); // a new factory in a slot that stays would not be asked for an instance
    probe.set_factory(factory);
    probe.set_place(place);
    Shown { values, instance }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

/// The resident size in KiB, from /proc on Linux and proc_pid_rusage on macOS (0 elsewhere): a measurement only.
fn resident_kib() -> u64 {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        return status.lines().find_map(|l| l.strip_prefix("VmRSS:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok()).unwrap_or(0);
    }
    #[cfg(target_os = "macos")]
    {
        let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        if unsafe { libc::proc_pid_rusage(std::process::id() as i32, libc::RUSAGE_INFO_V2, &mut info as *mut _ as *mut libc::rusage_info_t) } == 0 {
            return info.ri_resident_size / 1024;
        }
    }
    0
}

/// A widget of at least `bytes` of source: rows of a rectangle, a path and a text, each bound to a value.
pub fn stress(bytes: usize) -> String {
    let mut s = String::from("import { OscairnWidget, Theme } from \"@oscairn/widget-1.slint\";\nexport component Stress inherits OscairnWidget {\n    in property <[float]> values;\n");
    let mut i = 0;
    while s.len() < bytes {
        let (x, y) = (i % 16, (i / 16) % 16);
        s += &format!(
            "    Rectangle {{ x: parent.width * {x} / 16; y: parent.height * {y} / 16; width: parent.width / 16; height: parent.height / 16; border-width: 1px; border-color: Theme.muted;\n        \
             Rectangle {{ y: parent.height * (1 - root.values[{v}]); height: parent.height * root.values[{v}]; background: Theme.accent.with-alpha(0.3); }}\n        \
             Path {{ stroke: Theme.accent; stroke-width: 1px; viewbox-width: 100; viewbox-height: 100; MoveTo {{ x: 0; y: 100; }} LineTo {{ x: 50; y: 100 - root.values[{v}] * 100; }} LineTo {{ x: 100; y: 100; }} }}\n        \
             Text {{ text: \"{i}\"; color: Theme.ink; font-size: Theme.small; }}\n    }}\n",
            v = i % 4
        );
        i += 1;
    }
    s + "}\n"
}

/// A widget whose repeater makes `n` rectangles.
pub fn repeater(n: usize) -> String {
    format!(
        "import {{ OscairnWidget, Theme }} from \"@oscairn/widget-1.slint\";\nexport component Many inherits OscairnWidget {{\n    \
         for i in {n}: Rectangle {{ x: mod(i, 100) * parent.width / 100; y: floor(i / 100) * 2px; width: 2px; height: 2px; background: Theme.accent; }}\n}}\n"
    )
}

/// The set asked for: the environment's, else the config folder's `widget-probe` file.
pub fn asked() -> Option<String> {
    std::env::var("OSCAIRN_WIDGET_PROBE")
        .ok()
        .or_else(|| std::fs::read_to_string(crate::settings::config_dir()?.join("widget-probe")).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn timed(source: &str) -> (Result<ComponentDefinition, String>, f64) {
    let t = Instant::now();
    let d = compile(source, None);
    (d, ms(t.elapsed()))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The probe's steps, each run after the one before ends, on the UI thread (the compiler's definitions cannot leave it).
pub fn probe(ui: &Shell, set: &str) -> slint::Timer {
    eprintln!("widget-probe: set {set}, resident KiB before any widget={}", resident_kib());
    let ui = ui.as_weak();
    let step = Rc::new(std::cell::Cell::new(0usize));
    type State = (Vec<ComponentDefinition>, Option<Shown>, Instant);
    let state: Rc<RefCell<State>> = Rc::new(RefCell::new((Vec::new(), None, Instant::now())));
    let timer = slint::Timer::default();
    // One step per tick; a draw step keeps ticking until its burst is done.
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(ui) = ui.upgrade() else { return };
        let mut s = state.borrow_mut();
        let n = step.get();
        // Steps: 0 wait for the shell to settle; 1 compiles; 2-7 draw bursts (pane, page; sample then stress); 8+ repeaters.
        let draws: [(&str, i32); 4] = [("adsr", 1), ("adsr", 2), ("stress", 1), ("stress", 2)];
        let repeats = [100usize, 1_000, 10_000]; // 2.6 KiB each on the Mac: no more on the unit
        match n {
            0 => {
                if s.2.elapsed() < Duration::from_secs(10) {
                    return;
                }
                eprintln!("widget-probe: resident KiB after the shell settled={}", resident_kib());
            }
            1 => {
                let (first, cold) = timed(ADSR);
                let first = first.unwrap_or_else(|e| panic!("the sample widget: {e}"));
                eprintln!("widget-probe: sample {} bytes compile cold ms={cold:.2}, resident KiB={}", ADSR.len(), resident_kib());
                let warm: Vec<f64> = (0..30).map(|_| timed(ADSR).1).collect();
                eprintln!("widget-probe: sample compile warm ms median={:.2} min={:.2} max={:.2}", median(warm.clone()), warm.iter().cloned().fold(f64::MAX, f64::min), warm.iter().cloned().fold(0., f64::max));
                s.0.push(first);
                // 32 cached: distinct sources, as 32 plugins' widgets would be.
                for i in 1..32 {
                    s.0.push(compile(&ADSR.replace("Adsr inherits", &format!("Adsr{i} inherits")), None).unwrap());
                }
                eprintln!("widget-probe: 32 sample definitions cached, resident KiB={}", resident_kib());
                let big = stress(64 * 1024);
                let (d, cold) = timed(&big);
                let d = d.unwrap_or_else(|e| panic!("the stress widget: {e}"));
                let warm: Vec<f64> = (0..5).map(|_| timed(&big).1).collect();
                eprintln!("widget-probe: stress {} bytes compile first ms={cold:.2} warm median ms={:.2}, resident KiB={}", big.len(), median(warm), resident_kib());
                s.0.push(d);
            }
            2..=9 => {
                // Even steps show a widget and animate it for 5 s; odd steps leave 3 s still, so the frame statistics end a burst.
                let (name, place) = draws[(n - 2) / 2];
                if n.is_multiple_of(2) {
                    if s.1.is_none() {
                        let definition = if name == "adsr" { s.0[0].clone() } else { s.0[32].clone() };
                        eprintln!("widget-probe: draw {name} at {} start", if place == 1 { "pane" } else { "page" });
                        s.1 = Some(show(&ui, definition, place, 4));
                        s.2 = Instant::now();
                    }
                    let t = s.2.elapsed().as_secs_f32();
                    if t < 5. {
                        let shown = s.1.as_ref().unwrap();
                        for i in 0..4 {
                            shown.values.set_row_data(i, Value::Number((0.5 + 0.45 * (t * 2. + i as f32).sin()) as f64));
                        }
                        return;
                    }
                    eprintln!("widget-probe: draw {name} at {} end", if place == 1 { "pane" } else { "page" });
                    s.2 = Instant::now();
                } else {
                    if s.2.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    s.1 = None;
                    ui.global::<WidgetProbe>().set_place(0);
                }
            }
            _ if n - 10 < repeats.len() * 2 => {
                let r = repeats[(n - 10) / 2];
                if n.is_multiple_of(2) {
                    let before = resident_kib();
                    let (d, c) = timed(&repeater(r));
                    match d {
                        Ok(d) => {
                            eprintln!("widget-probe: repeater {r} compile ms={c:.2}");
                            s.1 = Some(show(&ui, d, 2, 0));
                            s.2 = Instant::now();
                            eprintln!("widget-probe: repeater {r} shown, resident KiB before={before}");
                        }
                        Err(e) => eprintln!("widget-probe: repeater {r} refused: {e}"),
                    }
                } else {
                    if s.2.elapsed() < Duration::from_secs(3) {
                        return;
                    }
                    eprintln!("widget-probe: repeater {r} resident KiB after its frames={}", resident_kib());
                    s.1 = None;
                    ui.global::<WidgetProbe>().set_place(0);
                }
            }
            _ => {
                if n == 10 + repeats.len() * 2 {
                    s.0.clear();
                    eprintln!("widget-probe: done; definitions dropped, resident KiB={}", resident_kib());
                }
                step.set(n + 1);
                return;
            }
        }
        step.set(n + 1);
    });
    timer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Screen;

    /// The embedding works at this Slint version: a widget compiled here is drawn inside the shell's compiled tree.
    /// It fails when a Slint upgrade changes ComponentContainer, ComponentFactory or create_embedded.
    #[test]
    fn a_runtime_widget_draws_in_the_shell() {
        let mut s = Screen::new();
        s.frame();
        let before = s.pixels.clone();
        let shown = show(&s.ui, compile(ADSR, None).unwrap(), 2, 4);
        s.frame();
        assert!(shown.instance.borrow().is_some(), "the slot asked the factory for an instance");
        assert_ne!(before, s.pixels, "the widget drew");
        let drawn = s.pixels.clone();
        shown.values.set_row_data(2, Value::Number(0.9));
        assert!(s.frame().is_some(), "a value the host changes redraws the widget");
        assert_ne!(drawn, s.pixels);
    }

    /// Imports reach the host's library only: no other path is read (the default loader reads any).
    #[test]
    fn a_widget_reads_no_file_outside_its_folder() {
        let e = compile("import { X } from \"/etc/passwd\";\nexport component W inherits Rectangle {}\n", None).err().expect("refused");
        assert!(e.contains("outside the widget's folder"), "{e}");
    }

    /// Whether dropping compiled definitions frees their memory: resident size and the allocator's bytes in use, before,
    /// with 32 cached and after dropping them, over cycles (#624). `cargo test --release --features widgets
    /// drop_frees -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn drop_frees() {
        #[cfg(target_os = "macos")]
        fn in_use() -> u64 {
            let mut s: libc::malloc_statistics_t = unsafe { std::mem::zeroed() };
            unsafe { libc::malloc_zone_statistics(std::ptr::null_mut(), &mut s) };
            s.size_in_use as u64 / 1024
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        fn in_use() -> u64 {
            (unsafe { libc::mallinfo2() }.uordblks / 1024) as u64
        }
        let _s = Screen::new();
        compile(ADSR, None).unwrap();
        println!("start: resident {} KiB, in use {} KiB", resident_kib(), in_use());
        for cycle in 0..6 {
            let cached: Vec<ComponentDefinition> = (0..32).map(|i| compile(&ADSR.replace("Adsr inherits", &format!("Adsr{cycle}x{i} inherits")), None).unwrap()).collect();
            let (r, u) = (resident_kib(), in_use());
            drop(cached);
            println!("cycle {cycle}: 32 cached resident {r} KiB in use {u} KiB; dropped resident {} KiB in use {} KiB", resident_kib(), in_use());
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            unsafe { libc::malloc_trim(0) };
            println!("after malloc_trim: resident {} KiB, in use {} KiB", resident_kib(), in_use());
        }
    }

    /// The numbers of RFC 0051's Device cost on this computer: `cargo test --release --features widgets measure -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure() {
        let mut s = Screen::new();
        s.set_scale(1.55);
        s.frame();
        let before = resident_kib();
        let first = compile(ADSR, None).unwrap();
        let one = resident_kib();
        let cached: Vec<ComponentDefinition> = (1..32).map(|i| compile(&ADSR.replace("Adsr inherits", &format!("Adsr{i} inherits")), None).unwrap()).collect();
        println!("resident KiB: before a widget {before}, after a compile {one}, with 32 cached {}", resident_kib());
        drop((first, cached));
        let big = stress(64 * 1024);
        for (name, source) in [("sample", ADSR.to_string()), ("stress", big)] {
            let (d, cold) = timed(&source);
            let d = d.unwrap();
            let warm = median((0..10).map(|_| timed(&source).1).collect());
            for place in [1, 2] {
                let shown = show(&s.ui, d.clone(), place, 4);
                let t = Instant::now();
                s.frame();
                let first = ms(t.elapsed());
                let mut frames: Vec<f64> = (0..200)
                    .map(|f| {
                        for i in 0..4 {
                            shown.values.set_row_data(i, Value::Number(0.5 + 0.45 * ((f + i) as f64 * 0.1).sin()));
                        }
                        let t = Instant::now();
                        s.frame();
                        ms(t.elapsed())
                    })
                    .collect();
                frames.sort_by(f64::total_cmp);
                println!(
                    "{name} {} bytes: compile cold {cold:.2} ms warm {warm:.2} ms; at {}: first frame {first:.2} ms, frames p50 {:.3} p90 {:.3} max {:.3} ms, painted {} px",
                    source.len(),
                    if place == 1 { "pane" } else { "page" },
                    frames[100],
                    frames[180],
                    frames[199],
                    s.painted
                );
                s.ui.global::<WidgetProbe>().set_place(0);
                s.frame();
            }
        }
        for n in [100, 1_000, 10_000, 50_000, 200_000] {
            let rss = resident_kib();
            let (d, c) = timed(&repeater(n));
            let t = Instant::now();
            let shown = show(&s.ui, d.unwrap(), 2, 0);
            s.frame();
            println!("repeater {n}: compile {c:.2} ms, instance and first frame {:.1} ms, resident +{} KiB", ms(t.elapsed()), resident_kib().saturating_sub(rss));
            drop(shown);
            s.ui.global::<WidgetProbe>().set_place(0);
            s.frame();
        }
    }
}
