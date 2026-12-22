//! The timeline: one row per event type of the catalogue, time across. A row
//! draws at most one shape per pixel column, however many events fall in it,
//! so a frame costs the same at any zoom (ADR-055). Losses and suspect lines
//! are bands across the rows, between the events recorded before and after
//! them.
//!
//! An image with a kernel adapter shows its meaning instead: a row per task,
//! the idle task, each interrupt handler and each mutex, drawn as spans; its
//! events are in the event list below. The lines stretch to fill the height
//! the bottom panel leaves; past it, they scroll under the CPU's line.

mod bookmarks;
mod draw;
mod export;
mod history;
mod hover;
mod inertia;
mod jump;
mod list;
mod load;
mod measure;
mod rows;
mod status;
mod times;
mod toolbar;
mod tree;
mod view;
mod words;

pub(crate) use status::counted;
pub(crate) use times::grouped;
pub(crate) use toolbar::theme_menu;
pub(crate) use view::View;

use crate::durations::Durations;
use crate::filter::Filter;
use crate::levels::Levels;
use crate::listing::{Entry, Events};
use crate::meaning::Meaning;
use crate::names;
use crate::panel::{Found, Panel};
use crate::values::Values;
use eframe::egui;
use kymo::events::{Catalogue, Kind};
pub(crate) use kymo::mcp::Instant;
use kymo::model::Trace;
use kymo::stats;
use kymo::target::Result;
use list::Tab;
use load::{Binning, Mode, Statistic};
use measure::Measure;
use rows::{Mark, Row};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use view::{clamped, whole, widest};
use words::Words;

/// The width of the column of row names at first, and the narrowest and
/// widest it is dragged to.
const LABELS: f32 = 260.0;
const LABELS_RANGE: std::ops::RangeInclusive<f32> = 120.0..=640.0;
const RULER: f32 = 22.0;
/// The height of a line, in pixels; of a task's, and of the CPU's load.
const ROW: f32 = 22.0;
const TASK: f32 = 30.0;
const CPU: f32 = 60.0;
/// The height of a curve's line, room for its steps between its bounds.
const VALUE: f32 = 56.0;
/// The height a line of durations takes for each lane past its first: a
/// lane's bar and the gap above it.
const LANE: f32 = 16.0;
/// The gap between two lanes' bars, in pixels.
const GAP: f32 = 2.0;
/// The bottom panel's height at first, a share of the window's.
const BOTTOM: f32 = 1.0 / 3.0;
/// The least height the bottom panel leaves the timeline, while the window
/// is tall enough for both.
const TIMELINE: f32 = 260.0;
/// The narrowest view, in cycles.
const NARROWEST: f64 = 100.0;
/// How near the pointer, in pixels, an event or a mark is hovered.
const HOVER: f32 = 4.0;
/// The ruler's spacing between ticks, in pixels, at least.
const TICK: f64 = 130.0;

/// How many events a run's hover shows, the switch that ends it last.
const SWITCH: usize = 4;

pub(crate) struct Timeline {
    /// The capture's file name.
    capture: String,
    catalogue: &'static Catalogue,
    /// Shared with the thread that exports the lines listed.
    trace: Arc<Trace<'static>>,
    /// The event types of the catalogue, a row each, in its order.
    ids: Vec<u16>,
    rows: Vec<Row>,
    /// The short names of what the image names, shared with the thread
    /// that exports the lines.
    short: Arc<names::Short>,
    /// The kernel's meaning, when the image has an adapter.
    meaning: Option<Meaning>,
    /// The application's durations, when the image has a begin.
    durations: Option<Durations>,
    /// The application's values, when the image declares a curve.
    values: Option<Values>,
    /// The losses and suspect lines between two events.
    marks: Vec<Mark>,
    /// The losses and suspect lines after the last event, which the next
    /// event closes.
    pending: Vec<usize>,
    /// The cycles of the last event, in the trace's order.
    before: Option<i64>,
    /// The cycles of the first event, which the view counts from.
    origin: Option<i64>,
    /// The earliest and latest event, in cycles.
    bounds: Option<(i64, i64)>,
    /// The view: its left edge and its width, in cycles from the origin.
    start: f64,
    span: f64,
    /// The status line's counts, kept as elements are added.
    events: usize,
    losses: usize,
    lost: u64,
    suspects: u64,
    /// Milliseconds the last frame took to lay the timeline out.
    painted: f64,
    measure: Option<Measure>,
    /// The statistics of the kernel's instances, with its meaning.
    panel: Option<Panel>,
    /// The range selected, in cycles, and where a selection being dragged
    /// started.
    selection: Option<(i64, i64)>,
    anchor: Option<i64>,
    /// The instance picked in the panel: its start and end, in cycles.
    picked: Option<(i64, i64)>,
    /// Whether the last frame moved the view or the selection.
    moving: bool,
    /// How the kernel's rows are drawn.
    mode: Mode,
    /// How the load view bins time.
    binning: Binning,
    /// The event list's lines, the range it shows, the element clicked in
    /// it and the one to scroll to.
    list: Events,
    listed: Option<(i64, i64)>,
    chosen: Option<usize>,
    reveal: Option<usize>,
    /// The bottom panel's tab.
    tab: Tab,
    /// The namespace filter, whether its panel is open, the namespaces it
    /// reads, and the event list's lines it keeps.
    filter: Filter,
    filtering: bool,
    spaces: Spaces,
    kept: Option<Kept>,
    /// The text filter of the event list, and when it was last typed in
    /// while its words wait to be read.
    words: Words,
    typed: Option<std::time::Instant>,
    /// Whether the next frame asks where to export the lines listed; the
    /// lines being written on a thread of their own, and what the last
    /// writing gave: a word on it, or why it failed.
    exporting: bool,
    writing: Option<export::Writing>,
    written: Option<std::result::Result<String, String>>,
    /// Whether the timeline reads its keys this frame, and whether a text
    /// field or a menu had the keyboard when the last one ended.
    keyboard: bool,
    typing: bool,
    /// The headings of the column of names folded, by section and path.
    folded: BTreeSet<String>,
    /// The lines last laid out.
    laid: rows::Cache,
    /// The last jump's target, in cycles, and the view it left: its start
    /// and width.
    jumped: Option<(i64, f64, f64)>,
    /// Whether the list of shortcuts shows.
    shortcuts: bool,
    /// The view let go during a drag, while it glides.
    glide: Option<inertia::Glide>,
    /// The views left behind, to go back to.
    history: history::History,
    /// The first line shown under those pinned at the top, and how many
    /// lines the last frame showed: a page.
    scroll: usize,
    page: usize,
    /// The width of the column of row names, as dragged.
    labels: f32,
    /// Whether the subjects' lines without a span in the capture show.
    quiet: bool,
    /// What was under the pointer when the timeline was last clicked, kept
    /// in a window until closed.
    pinned: Option<hover::Hover>,
    /// What the last click replaced in the window, back if it was the first
    /// of a double click.
    unpinned: Option<Option<hover::Hover>>,
    /// The wheel over the names, in lines, not yet scrolled: a part of one.
    wheel: f32,
    /// Where the scroll bar's thumb was grabbed, below its top, while it is
    /// dragged.
    grip: Option<f32>,
    /// The instants the user named, by time.
    bookmarks: Vec<bookmarks::Bookmark>,
    /// The fingerprint of the capture's content, which its bookmarks are
    /// kept by.
    fingerprint: u64,
}

/// The namespaces the filter reads (names.rs).
#[derive(Default)]
struct Spaces {
    /// Each subject's, by kind as `Meaning::names` orders them.
    subjects: [Vec<String>; 3],
    /// Each subject's by its address, none at address 0.
    at: HashMap<u64, String>,
    /// Each row's type's, and where its pointers are in its payload: offset
    /// and size.
    types: Vec<String>,
    pointers: Vec<Vec<(usize, usize)>>,
    /// Each type of duration's, by its line.
    durations: Vec<String>,
    /// Each curve's event's, by its place in `Values::curves`.
    values: Vec<String>,
}

/// The event list's lines the filters keep, of a range, at a generation of
/// the namespace filter and a text of the text filter.
struct Kept {
    range: (i64, i64),
    generation: u64,
    words: String,
    entries: Vec<Entry>,
}

impl Timeline {
    pub(crate) fn new(
        capture: String,
        catalogue: &'static Catalogue,
        trace: Trace<'static>,
        measure: bool,
    ) -> Result<Self> {
        let meaning = Meaning::new(catalogue, trace.first)?;
        let mut timeline = Self {
            capture,
            meaning,
            durations: Durations::new(catalogue, trace.first),
            values: Values::new(catalogue, trace.watched.as_ref()),
            catalogue,
            trace: Arc::new(trace),
            ids: catalogue.events.keys().copied().collect(),
            // Named once every name of the image is known, below.
            rows: catalogue
                .events
                .values()
                .map(|event| Row {
                    name: event.name.clone(),
                    levels: Levels::default(),
                    elements: Vec::new(),
                })
                .collect(),
            short: Arc::default(),
            marks: Vec::new(),
            pending: Vec::new(),
            before: None,
            origin: None,
            bounds: None,
            start: 0.0,
            span: 0.0,
            events: 0,
            losses: 0,
            lost: 0,
            suspects: 0,
            painted: 0.0,
            measure: measure.then(Measure::default),
            panel: None,
            selection: None,
            anchor: None,
            picked: None,
            moving: false,
            mode: Mode::Auto,
            binning: Binning::default(),
            list: Events::default(),
            listed: None,
            chosen: None,
            reveal: None,
            tab: Tab::Events,
            filter: Filter::default(),
            filtering: false,
            spaces: Spaces::default(),
            kept: None,
            words: Words::default(),
            typed: None,
            exporting: false,
            writing: None,
            written: None,
            keyboard: true,
            typing: false,
            folded: BTreeSet::new(),
            laid: Default::default(),
            jumped: None,
            shortcuts: false,
            glide: None,
            history: history::History::default(),
            scroll: 0,
            page: 0,
            labels: LABELS,
            quiet: false,
            pinned: None,
            unpinned: None,
            wheel: 0.0,
            grip: None,
            bookmarks: Vec::new(),
            fingerprint: 0,
        };
        timeline.add(0);
        timeline.exceptions();
        timeline.name();
        timeline.panel = timeline.meaning.as_ref().map(|meaning| {
            let (instances, full) = meaning.shorten(kymo::meaning::instances(&meaning.kernel));
            Panel::named(instances, full)
        });
        timeline.spaces = Spaces::of(catalogue, timeline.meaning.as_ref(), timeline.durations.as_ref());
        if let Some(values) = &timeline.values {
            timeline.spaces.values = values
                .curves
                .iter()
                .map(|curve| names::namespace(&curve.subject))
                .collect();
        }
        let spaces = &timeline.spaces;
        timeline.filter = Filter::new(
            spaces
                .types
                .iter()
                .chain(spaces.subjects.iter().flatten())
                .chain(&spaces.durations)
                .chain(&spaces.values)
                .map(String::as_str),
        );
        timeline.whole();
        Ok(timeline)
    }

    /// Restores the namespaces unticked, those this image has, the headings
    /// folded, the curves chosen, those this image has, how the kernel's
    /// rows are drawn (the mode, the statistic and the width of a bin),
    /// whether the lines without activity show, the bottom panel's tab, the
    /// width of the column of names, and this capture's bookmarks, from
    /// what saved gives by key; a value that does not read, or out of its
    /// bounds, is left or brought within them.
    pub(crate) fn restore(&mut self, saved: impl Fn(&str) -> Option<String>) {
        if let Some(filter) = saved(FILTER) {
            self.filter.restore(&filter);
        }
        if let Some(folded) = saved(FOLDED) {
            self.folded = folded.lines().map(str::to_owned).collect();
        }
        if let (Some(chosen), Some(values)) = (saved(CHOSEN), &mut self.values) {
            values.restore(&chosen);
        }
        if let Some(mode) = saved(MODE).and_then(|name| Mode::ALL.into_iter().find(|mode| mode.name() == name)) {
            self.mode = mode;
        }
        let statistic = saved(STATISTIC).and_then(|name| Statistic::ALL.into_iter().find(|s| s.name() == name));
        if let Some(statistic) = statistic {
            self.binning.statistic = statistic;
        }
        if let Some(pixels) = saved(PIXELS).and_then(|pixels| pixels.parse().ok()) {
            self.binning.pixels = u32::clamp(pixels, 1, 256);
        }
        if let Some(tab) = saved(TAB).and_then(|name| Tab::ALL.into_iter().find(|tab| tab.name() == name)) {
            self.tab = tab;
        }
        if let Some(width) = saved(NAMES).and_then(|width| width.parse::<f32>().ok()) {
            self.labels = width.clamp(*LABELS_RANGE.start(), *LABELS_RANGE.end());
        }
        if let Some(quiet) = saved(QUIET) {
            self.quiet = quiet == "shown";
        }
        if let Some(bookmarks) = saved(&bookmarks::key(&self.capture, self.fingerprint)) {
            self.bookmarks = bookmarks::restored(&bookmarks);
        }
    }

    /// Shows the curves `names`, as `event.field` or a variable, each in full
    /// or by its last scopes when only one curve ends so; an error names the
    /// first the image does not declare, or the curves an ambiguous one fits.
    pub(crate) fn choose(&mut self, names: &[String]) -> Result<()> {
        for name in names {
            let found = self
                .values
                .as_ref()
                .map_or(Err(Vec::new()), |values| values.designated(name));
            match (found, &mut self.values) {
                (Ok(curve), Some(values)) => {
                    values.chosen.insert(curve);
                }
                (Err(fits), _) if fits.len() > 1 => {
                    return Err(format!("the curve {name} is ambiguous, write it in full: {}", fits.join(", ")).into());
                }
                _ => {
                    return Err(format!(
                        "the capture has no curve {name}: a numeric field of an application event, as event.field, \
                         or a variable the DWT watched"
                    )
                    .into());
                }
            }
        }
        Ok(())
    }

    /// Names what the window shows by its short name, once every name of
    /// the image is known: its symbols and event types, the kernel's
    /// subjects, the durations and the curves; the event types, the
    /// subjects and the durations named again so.
    fn name(&mut self) {
        let mut symbols: Vec<String> = Vec::new();
        if let Some(meaning) = &self.meaning {
            symbols.extend(meaning.subject_names().map(str::to_owned));
        }
        if let Some(values) = &self.values {
            symbols.extend(values.curves.iter().map(|curve| curve.subject.clone()));
        }
        let types = self
            .durations
            .iter()
            .flat_map(|durations| durations.types.iter().cloned());
        let short = names::Short::of_catalogue(self.catalogue, symbols, types);
        let types: Vec<&str> = self
            .catalogue
            .events
            .values()
            .map(|event| event.name.as_str())
            .collect();
        for (row, name) in self.rows.iter_mut().zip(names::types(&types, &short)) {
            row.name = name;
        }
        if let Some(meaning) = &mut self.meaning {
            meaning.name(&short);
        }
        if let Some(durations) = &mut self.durations {
            let types: Vec<&str> = durations.types.iter().map(String::as_str).collect();
            durations.names = names::types(&types, &short);
        }
        self.short = Arc::new(short);
    }

    fn origin(&self) -> i64 {
        self.origin.unwrap_or_default()
    }

    /// The earliest and latest event, in cycles from the origin.
    fn first(&self) -> f64 {
        self.bounds.map_or(0.0, |(lowest, _)| (lowest - self.origin()) as f64)
    }

    fn last(&self) -> f64 {
        self.bounds.map_or(0.0, |(_, highest)| (highest - self.origin()) as f64)
    }
    /// Shows the whole capture.
    fn whole(&mut self) {
        (self.start, self.span) = whole(self.first(), self.last());
    }

    /// Zooms by `factor` about the point `at` of the view's width, 0 to 1.
    fn zoom(&mut self, at: f64, factor: f64) {
        let pivot = self.start + at * self.span;
        self.span = (self.span * factor).clamp(NARROWEST, widest(self.first(), self.last()));
        self.start = pivot - at * self.span;
    }

    /// The view as it stands, across the data of `area`.
    fn view(&self, area: egui::Rect) -> View {
        View {
            origin: self.origin(),
            start: self.start,
            span: self.span,
            left: area.left(),
            width: f64::from(area.width().max(1.0)),
        }
    }

    fn clamp(&mut self) {
        self.start = clamped(self.start, self.span, self.first(), self.last());
    }

    /// Scrolls the lines under those pinned by `by` lines, down when
    /// positive; the next frame keeps the last line in sight.
    fn scroll_lines(&mut self, by: isize) {
        self.scroll = self.scroll.saturating_add_signed(by);
    }

    fn frequency(&self) -> Option<f64> {
        self.trace.frequency
    }
}

impl Spaces {
    fn of(catalogue: &Catalogue, meaning: Option<&Meaning>, durations: Option<&Durations>) -> Self {
        let mut spaces = Self::default();
        if let Some(durations) = durations {
            spaces.durations = durations.types.iter().map(|of| names::namespace(of)).collect();
        }
        for event in catalogue.events.values() {
            spaces.types.push(names::namespace(&event.name));
            let pointer = |field: &&kymo::events::Field| {
                matches!(field.ty.kind, Kind::Pointer(_)) && field.ty.size.is_some_and(|size| (1..=8).contains(&size))
            };
            let pointers = event.fields.iter().filter(pointer);
            let pointers = pointers.map(|field| (field.offset as usize, field.ty.size.unwrap_or_default() as usize));
            spaces.pointers.push(pointers.collect());
        }
        if let Some(meaning) = meaning {
            let kernel = &meaning.kernel;
            let lists = [&kernel.tasks.list, &kernel.handlers.list, &kernel.mutexes.list];
            for (spaces_of, list) in spaces.subjects.iter_mut().zip(lists) {
                for subject in list {
                    let space = names::namespace(&subject.name);
                    if subject.address != 0 {
                        spaces.at.insert(subject.address, space.clone());
                    }
                    spaces_of.push(space);
                }
            }
        }
        spaces
    }
}

/// The key the namespaces unticked are saved under.
const FILTER: &str = "namespaces unticked";
/// The key the headings folded are saved under.
const FOLDED: &str = "namespaces folded";
/// The key the curves chosen are saved under.
const CHOSEN: &str = "values chosen";
/// The keys how the kernel's rows are drawn is saved under: the mode, the
/// statistic of a bin and its width; and the bottom panel's tab.
const MODE: &str = "rows drawn";
const STATISTIC: &str = "bin statistic";
const PIXELS: &str = "bin pixels";
const TAB: &str = "bottom tab";
/// The key the width of the column of row names is saved under.
const NAMES: &str = "names width";
/// The key whether the lines without activity show is saved under.
const QUIET: &str = "lines without activity";

impl Timeline {
    /// The capture's file name.
    pub(crate) fn capture(&self) -> &str {
        &self.capture
    }

    /// Tells the capture by `bytes`, its content, for what is kept by
    /// capture.
    pub(crate) fn identify(&mut self, bytes: &[u8]) {
        self.fingerprint = crate::palette::fnv1a(bytes);
    }

    /// Saves what `restore` reads: the namespaces unticked, the headings
    /// folded, with an image that declares curves the curves chosen, how
    /// the kernel's rows are drawn, whether the lines without activity
    /// show, the bottom panel's tab, the width of the column of names, and
    /// this capture's bookmarks, their key removed when it has none.
    pub(crate) fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(FILTER, self.filter.saved());
        storage.set_string(FOLDED, self.folded.iter().cloned().collect::<Vec<_>>().join("\n"));
        if let Some(values) = &self.values {
            storage.set_string(CHOSEN, values.saved());
        }
        storage.set_string(MODE, self.mode.name().to_owned());
        storage.set_string(STATISTIC, self.binning.statistic.name().to_owned());
        storage.set_string(PIXELS, self.binning.pixels.to_string());
        storage.set_string(TAB, self.tab.name().to_owned());
        storage.set_string(NAMES, self.labels.to_string());
        let quiet = if self.quiet { "shown" } else { "hidden" };
        storage.set_string(QUIET, quiet.to_owned());
        // None kept, none written: a key a capture never opened again.
        let key = bookmarks::key(&self.capture, self.fingerprint);
        match self.bookmarks.is_empty() {
            true => storage.remove_string(&key),
            false => storage.set_string(&key, bookmarks::saved(&self.bookmarks)),
        }
    }

    /// The timeline in `ui`, the window's controls `files` draws first in
    /// its toolbar; its keys read only when `keyboard`, none while a
    /// capture loads over it.
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        frame: &mut eframe::Frame,
        files: &mut dyn FnMut(&mut egui::Ui),
        keyboard: bool,
    ) {
        if self.measure.is_some() {
            self.measure_frame(ui.ctx(), frame.info().cpu_usage.unwrap_or_default());
        }
        self.keyboard = keyboard;
        // The export's dialog at the head of a frame, as the window's own
        // dialogs: none opens in the middle of one.
        if std::mem::take(&mut self.exporting)
            && let Some((from, to)) = self.listed
        {
            self.export(from, to, ui.ctx());
        }
        let panel = egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(8, 6));
        egui::Panel::top("toolbar")
            .frame(panel)
            .show(ui, |ui| self.toolbar(ui, files));
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| self.status(ui));
        });
        if self.filtering {
            egui::Panel::left("namespaces")
                .resizable(true)
                .default_size(220.0)
                .show(ui, |ui| self.filter.show(ui));
        }
        // A third of the window at first, never so tall that the timeline
        // shows less than its CPU's line and a few others; the timeline's
        // lines fill the rest.
        let height = ui.available_height();
        egui::Panel::bottom("lower")
            .resizable(true)
            .default_size(height * BOTTOM)
            .max_size((height - TIMELINE).max(height * BOTTOM))
            .show(ui, |ui| self.bottom(ui));
        egui::CentralPanel::default().show(ui, |ui| self.timeline(ui));
        self.show_shortcuts(ui.ctx());
        self.show_pinned(ui.ctx());
        self.history
            .settle((self.start, self.span), self.moving || self.glide.is_some());
        // Whether a text field or a menu has the keyboard as this frame
        // ends: Esc leaving one in the next frame is theirs, egui having
        // already let the field go when the frame starts.
        let ctx = ui.ctx();
        self.typing = ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx);
        // The panel came before the view moved: it shows the new range next frame.
        if self.behind() {
            ui.ctx().request_repaint();
        }
    }
}

/// Where the timeline opens, as the command line asks: on an instant, at a
/// zoom, or framing a range; a note bookmarked there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Goto {
    pub place: Place,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    /// An instant at the middle of the view, `zoom` seconds wide.
    At { at: Instant, zoom: Option<f64> },
    /// A range selected and framed.
    Range { from: Instant, to: Instant },
}

/// How wide a view an instant opens on, without a zoom: a millisecond, or
/// as many cycles without a frequency as a millisecond at 100 MHz.
const AT: (f64, f64) = (1e-3, 1e5);

impl Timeline {
    /// The cycles of `instant`: an event's index, the event's; a time since
    /// the first event, with the frequency.
    fn cycles_of(&self, instant: Instant) -> Result<i64> {
        match instant {
            Instant::Index(index) => self
                .trace
                .elements
                .iter()
                .find_map(|element| match element {
                    kymo::model::Element::Event { event, cycles, .. } if event.index == index => Some(*cycles),
                    _ => None,
                })
                .ok_or_else(|| format!("the capture has no event #{index}").into()),
            Instant::Seconds(seconds) => {
                let hz = self
                    .frequency()
                    .ok_or("a time needs the capture's frequency: give --clock, or an event's index (#1234)")?;
                Ok(self.origin() + (seconds * hz).round() as i64)
            }
        }
    }

    /// Opens the view where `goto` says: an instant at its middle, marked,
    /// the view as wide as its zoom; or a range selected and framed. Its
    /// note bookmarks the instant, or the range's start.
    pub(crate) fn go(&mut self, goto: &Goto) -> Result<()> {
        let at = match goto.place {
            Place::At { at, zoom } => {
                let at = self.cycles_of(at)?;
                let span = match (zoom, self.frequency()) {
                    (Some(zoom), Some(hz)) => zoom * hz,
                    (Some(_), None) => return Err("--zoom needs the capture's frequency: give --clock".into()),
                    (None, Some(hz)) => AT.0 * hz,
                    (None, None) => AT.1,
                };
                let span = span.clamp(NARROWEST, widest(self.first(), self.last()));
                (self.start, self.span) = view::centred((at - self.origin()) as f64, span, self.first(), self.last());
                self.picked = Some((at, at));
                at
            }
            Place::Range { from, to } => {
                let (from, to) = (self.cycles_of(from)?, self.cycles_of(to)?);
                if to <= from {
                    return Err("--to comes after --from".into());
                }
                self.selection = Some((from, to));
                self.frame(from, to);
                from
            }
        };
        if let Some(note) = &goto.note {
            self.bookmark(at);
            if let Some(bookmark) = self.bookmarks.iter_mut().rev().find(|bookmark| bookmark.cycles == at) {
                bookmark.name.clone_from(note);
            }
        }
        Ok(())
    }

    /// The range the statistics are of: the selection, or else the view.
    fn range(&self) -> stats::Range {
        let (from, to) = self.selection.unwrap_or_else(|| {
            let origin = self.origin() as f64;
            (
                (origin + self.start).round() as i64,
                (origin + self.start + self.span).round() as i64,
            )
        });
        stats::Range {
            from: Some(from),
            to: Some(to),
        }
    }

    /// The panel, of the range the view had when it last stood still: over
    /// the whole capture, a report costs more than a frame of the timeline.
    fn statistics(&mut self, ui: &mut egui::Ui) {
        let (Some(mut panel), Some(meaning)) = (self.panel.take(), &self.meaning) else {
            return;
        };
        let range = self.range();
        if !self.moving || panel.range().is_none() {
            let faults: Vec<usize> = meaning
                .kernel
                .faults
                .iter()
                .map(|faulted| faulted.edge.element)
                .collect();
            let found = Found {
                contradictions: &meaning.kernel.contradictions,
                faults: &faults,
                known: &meaning.load.cpu.known,
            };
            panel.report(&self.trace, found, range);
        }
        let shown = panel.range().expect("a report computed");
        let (from, to) = (shown.from.unwrap_or_default(), shown.to.unwrap_or_default());
        let title = self.range_title(from, to);
        let faults: Vec<String> = meaning
            .kernel
            .faults
            .iter()
            .filter(|faulted| (from..to).contains(&faulted.edge.cycles))
            .map(|faulted| {
                let time = self.time((faulted.edge.cycles - self.origin()) as f64);
                format!("fault at {time}: {}", meaning.kernel.describe_fault(faulted))
            })
            .collect();
        let picked = panel.show(ui, &title, &faults, &|kind, name| self.subject_shown(kind, name));
        self.panel = Some(panel);
        if let Some(instance) = picked {
            self.go_to(instance.from.cycles, instance.to.cycles);
        }
    }

    /// Whether the filter shows the subject of `kind`, as
    /// `kymo::meaning::instances` names the kinds, named `name` in full; one
    /// of another kind, or unknown, it does.
    fn subject_shown(&self, kind: &str, name: &str) -> bool {
        let Some(meaning) = &self.meaning else {
            return true;
        };
        let kernel = &meaning.kernel;
        let (n, list) = match kind {
            "task" => (0, &kernel.tasks.list),
            "handler" => (1, &kernel.handlers.list),
            "mutex" => (2, &kernel.mutexes.list),
            _ => return true,
        };
        list.iter()
            .position(|subject| subject.name == name)
            .and_then(|at| self.spaces.subjects[n].get(at))
            .is_none_or(|space| self.filter.shown(space))
    }

    /// Centres the view on `from` to `to`, a third of its width, and frames
    /// it.
    fn go_to(&mut self, from: i64, to: i64) {
        let width = (to - from) as f64;
        self.span = (width * 3.0).clamp(NARROWEST, widest(self.first(), self.last()));
        self.start = (from - self.origin()) as f64 + width / 2.0 - self.span / 2.0;
        self.clamp();
        self.picked = Some((from, to));
    }
}

#[cfg(test)]
mod tests;
