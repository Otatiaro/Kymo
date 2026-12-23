//! Kymo timeline: shows a capture made by `kymo record --out`, read with the
//! ELF of the image that made it.

// No console of its own on Windows (`console`); the tests keep theirs.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// Tests cast small values of their own; the build without them checks the rest.
#![cfg_attr(test, allow(clippy::cast_possible_truncation))]

mod app;
#[cfg(windows)]
mod background;
mod band;
#[cfg(windows)]
mod console;
mod durations;
mod filter;
mod icon;
mod levels;
mod listing;
mod meaning;
mod names;
mod palette;
mod panel;
mod register;
mod spans;
mod timeline;
mod values;

use app::{App, Options};
use eframe::egui;
use kymo::events;
use kymo::target::Result;
use std::path::PathBuf;
use std::process::ExitCode;
use timeline::{Goto, Instant, Place};

const USAGE: &str = "\
usage: kymo-ui [<capture>] [--elf <file or URL>] [--clock <Hz>] [--svd <file>] [--theme <theme>]
               [--value <event.field|variable>]... [--measure]
               [--at <instant> [--zoom <duration>] | --from <instant> --to <instant>]
               [--note <text>]
       kymo-ui --register | --unregister

Shows a capture made by kymo record --out, read with the ELF it holds or
names, or the one --elf gives; an http(s) URL is fetched. Without a
capture, the window offers to open one: its Open button (Ctrl+O), a
capture dropped on it, its URL pasted in the URL menu, or the list of those
opened recently, kept for the next runs; another one replaces the timeline.
A capture loads on a thread of its own, its progress shown over the
window; Cancel, Esc or another capture opened stops it at its next step.
A capture whose ELF is not found says why, and waits for the
ELF, chosen, dropped or its URL pasted. An error shows above the window,
which stays.

The timeline: one row per event type of the
image, the gaps (slots lost) marked across the rows in grey edged in red, a
red line where narrower than a pixel, and the overrun writes (a write
interrupted for a full ring lap: events recorded near it may be wrong) in
light orange. Wheel: zoom at the pointer, about a quarter a notch; + and -
zoom at the middle; drag or horizontal wheel: scroll; Home or double click:
the whole capture; Alt+Left and Alt+Right: the views left behind, and back.
Lines past the window's height scroll under the CPU's, which stays: the
wheel over the names, Page Up and Page Down, or the bar at the right. The
column of names is as wide as its edge is dragged; a name too long is cut
in its middle. A faint line follows the pointer, its time in the ruler.
Hovering an event shows its time, index and fields, a subject by the name
its row shows: three cards at most, the others counted; a click keeps them
all in a window, to copy from. M bookmarks the instant under the pointer:
named in the toolbar's Bookmarks menu, which goes to them, kept for the
next runs by capture, told by its content, and drawn in the ruler. ?
lists the shortcuts.

An image with a kernel adapter (OpSy's or FreeRTOS's) shows, instead of
the event rows (its events are in the event list), lines that fill the
height the bottom panel leaves: a row per task, by namespace, then by its
last priority, highest first, its name followed by its priority, or the
range of those it took, and the idle task, where it holds the core; a row per
interrupt handler, a nested one in the lower half, the
whole row from a loss to the next task switch, the nesting unknown; a row
per mutex, held, with its owner named where it fits, or waited for
(hatched). Handlers and mutexes follow their namespace, then their name.
A task, a handler or a mutex without a span in the capture, such as a
handler the adapter traces where SWO traces it too, has no row unless the
toolbar's Rows menu shows the lines without activity.
Hovering a span shows its start, end and duration; a task's, its priority
at the pointer, left out until an event gives it and from a loss to the
next, and the last events up to the switch that ends it. An application
event (outside kymo::) is a flag at the head of the row of the context that
emitted it: the innermost handler open but the kernel's, else the task on
the core, else the CPU's row; flags closer than their width are a thin rule
instead. Hovering a flag shows its time, index, fields and context.

An image whose events include begins (kymo::begin_of, keyed_begin_of)
shows, last, a line per type of duration, by namespace: each duration a
bar, from its begin to its end, a loss or, still open, the last event.
Durations of a type open at once each take a lane, the lowest free at
their begin; a line shows up to 4 lanes, the last holding those past it.
Hovering a duration shows its start, end and duration, and the fields of
its begin.

Each numeric field of an application event (outside kymo::) is a curve,
event.field: an integer or a floating-point number, sampled at each event.
So is each variable the DWT watched, named after it, sampled at each write
the SWO stream dates; a gap in that stream cuts its step. None shows at
first: the toolbar's Values menu ticks those shown, kept for the next
runs, and --value shows one at launch. Each takes a line, last,
by namespace: a step from each sample to the next, cut by a loss, none
where a sample is NaN; its axis runs from the lowest to the highest value
in the view, both written at its edge. Zoomed out, each pixel column spans
the step entering it and its samples, a peak of one sample included;
zoomed in, each sample is a dot. Hovering a line shows the time, the value
held, when it was sampled and, with a kernel adapter, where.

Under a task's runs, a thin grey bar marks its time ready: woken, waiting
for the core. Hovering a run or the bar shows what woke the task, why, when,
and how long it waited for its first run, with an arrow from the row of the
handler or task that woke it. A handler without Kymo's hooks is seen as the
task it interrupts.

Their first row is the CPU's load: in each bin (16 pixels wide by default,
set in the toolbar's Rows menu), the time handlers run, then tasks other
than idle, stacked, then the time unknown, around losses, in the losses'
colour; idle is the empty part above. Zoomed out, the other rows show their
load too, chosen in the Rows menu: Auto, once a row shows more than a span
per 4 pixels; Bars; or Load. A row's bar is
its share of the time known, the mean of the bin or, as chosen in the
Rows menu, the median, min or max of its sub-bins; a bin with no time known
stays empty. The handlers' bars share one scale, the highest bin of any of
them in view filling its row, so that their heights compare; the share a
full bar stands for is written on their section's title. Hovering a bin shows its share, how much
of it is known, and the longest span in it.

The toolbar gives the range shown, the selection's or else the view's,
from, to, and how long between them. Shift and drag selects a range; an
edge of the selection dragged moves it; Esc clears it.

Below, the events of the range selected or else of the view once it stands
still, by time, a line each as kymo decode prints it; a gap or an overrun
write stands after the event recorded before it, marked in its colour.
Clicking a line centres the timeline on it at the same zoom; Ctrl+C copies
it, a right click copies it or, up to 100 000 of them, every line listed
as CSV, and Export saves those as a CSV file: written on a thread of its
own, its progress in the list's header, where Cancel stops it and leaves
no file. The search (Ctrl+F) keeps,
once the typing pauses, the lines whose type or fields hold one of its
plain words, every word after +, none after -.

With a kernel adapter, a second tab shows the statistics of the kernel's
instances, as kymo stats computes them, over the same range: a row per
subject and metric, those without an instance left out unless asked,
sorted by the column clicked; the mean, the total and, for a metric that
has one, its share of the time known; the p99, the max and the total
marked \"≥\" when instances were excluded. Hovering a metric says what it
measures. Clicking a min or a max, or one of the worst instances a subject
lists when clicked, centres the timeline on that instance and frames it.
The status bar's counts of gaps, overrun writes and events against the
kernel's order, clicked, go to the next one.

The toolbar's Namespaces button opens the tree of the namespaces of the
image's subjects and event types, a box each, all ticked at first; it is
marked while one is not. Unticking a namespace unticks those nested in it,
and hides their subjects' and types' rows, the arrows to those rows, their
subjects' statistics, and the events whose type and subjects named are all
unticked; the CPU's and idle's rows stay. Its \"only\" button ticks it alone,
with its nested ones; All ticks them all. The namespaces unticked are kept
for the next runs, those of the image.

The toolbar names the capture and the range shown; its × clears the
selection, its Whole button shows the whole capture. The theme follows the
system's unless chosen in its menu; the choice is kept for the next runs,
as are the Rows menu's, the bottom panel's tab and the width of the column
of names.

  --clock <Hz>  the cycle counter's frequency, as for kymo decode
  --svd <file>  names the interrupts the image's DWARF does not, as for
                kymo decode
  --theme <theme>
                system, light or dark, as chosen in the toolbar
  --value <event.field|variable>
                shows that curve, as ticked in the Values menu; repeated,
                each one named. A name may leave out its first scopes,
                and never writes an anonymous namespace, when only one
                curve ends so
  --at <instant>
                opens the view on that instant, marked, an event's index
                (#1234) or a time since the first event (12.5ms, 300us), as
                kymo mcp writes them; a millisecond wide unless --zoom says
                how wide (2ms, 50us)
  --from <instant> --to <instant>
                selects that range and frames it
  --note <text> bookmarks the instant, or the range's start, so named
  --measure     prints the time to read the capture and build the timeline,
                shows the whole capture then the narrowest view, 300 frames
                each without vsync, prints the frame times and quits
  --register    makes this kymo-ui, where it is, the application of .kcap
                files for the user running it, with Kymo's icon on them, no
                elevation needed: on Windows, the user's file classes (a
                choice made in Windows' own dialog stays theirs); on Linux,
                under ~/.local/share, the menu entry, the type and the icons
  --unregister  undoes --register

On Windows, kymo-ui opens no console: typed in a terminal, it writes there
but the terminal does not wait for it, nor takes its exit code. A batch
file, a pipe (kymo-ui --measure | more) or Start-Process -Wait waits, and
takes the exit code.
";

fn main() -> ExitCode {
    #[cfg(windows)]
    console::attach();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut places = Vec::new();
    let mut elf = None;
    let mut clock = None;
    let mut measure = false;
    let mut theme = None;
    let mut svd = None;
    let mut values = Vec::new();
    let (mut at, mut zoom, mut from, mut to, mut note) = (None, None, None, None, None);
    let mut arguments = std::env::args().skip(1);
    // Alone, they do their work and quit, the window never opened.
    let alone: Vec<String> = std::env::args().skip(1).collect();
    match alone.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["--register"] => return register::register().map(|done| println!("{done}")),
        ["--unregister"] => return register::unregister().map(|done| println!("{done}")),
        arguments
            if arguments
                .iter()
                .any(|&argument| argument == "--register" || argument == "--unregister") =>
        {
            return Err(format!("--register and --unregister go alone\n\n{USAGE}").into());
        }
        _ => {}
    }
    while let Some(argument) = arguments.next() {
        let mut instant = |name: &str| -> Result<Instant> {
            let text = arguments
                .next()
                .ok_or(format!("{name} needs an instant: #1234 or 12.5ms"))?;
            Ok(Instant::parse(&text)?)
        };
        match argument.as_str() {
            "--at" => at = Some(instant("--at")?),
            "--from" => from = Some(instant("--from")?),
            "--to" => to = Some(instant("--to")?),
            "--zoom" => {
                zoom = Some(match instant("--zoom")? {
                    Instant::Seconds(seconds) if seconds > 0.0 => seconds,
                    _ => return Err("--zoom takes a duration with its unit: 2ms".into()),
                })
            }
            "--note" => note = Some(arguments.next().ok_or("--note needs a text")?),
            "--clock" => clock = Some(arguments.next().ok_or("--clock needs a value")?.parse()?),
            "--elf" => elf = Some(arguments.next().ok_or("--elf needs a file or an URL")?),
            "--svd" => svd = Some(PathBuf::from(arguments.next().ok_or("--svd needs a file")?)),
            "--measure" => measure = true,
            "--value" => values.push(
                arguments
                    .next()
                    .ok_or("--value needs a curve, as event.field or a variable")?,
            ),
            "--theme" => {
                theme = Some(match arguments.next().as_deref() {
                    Some("system") => egui::ThemePreference::System,
                    Some("light") => egui::ThemePreference::Light,
                    Some("dark") => egui::ThemePreference::Dark,
                    _ => return Err("--theme takes system, light or dark".into()),
                })
            }
            _ if !argument.starts_with("--") => places.push(argument),
            _ => return Err(format!("unknown option {argument}\n\n{USAGE}").into()),
        }
    }
    let capture = match places.as_slice() {
        [] if !measure && elf.is_none() => None,
        [capture] => Some(capture.clone()),
        _ => return Err(USAGE.into()),
    };
    if capture.is_none() && !values.is_empty() {
        return Err("--value needs a capture".into());
    }
    let goto = goto(at, zoom, (from, to), note)?;
    if capture.is_none() && goto.is_some() {
        return Err("--at and --from need a capture".into());
    }
    // Measured, the capture loads before the window and at once; else on a
    // thread of its own, the window drawn meanwhile.
    let options = Options {
        clock,
        svd,
        measure,
        background: !measure,
    };
    let mut app = App::new(options, events::parse_with_svd);
    // Measured, the capture opens before the window, which an error does not open.
    if measure && let Some(capture) = &capture {
        app.open(capture, elf.as_deref(), None)?;
        app.choose(&values)?;
    }
    let mut options = eframe::NativeOptions {
        viewport: icon::viewport(
            egui::ViewportBuilder::default()
                .with_inner_size([1600.0, 900.0])
                .with_title("Kymo"),
        ),
        ..Default::default()
    };
    if measure {
        options.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
        // The window measured is the size above, not the last one used.
        options.persist_window = false;
    }
    eframe::run_native(
        "kymo-ui",
        options,
        Box::new(move |context| {
            let ctx = &context.egui_ctx;
            ctx.set_fonts(fonts());
            for theme in [egui::Theme::Dark, egui::Theme::Light] {
                ctx.set_visuals_of(theme, palette::visuals(theme));
            }
            ctx.all_styles_mut(|style| {
                style.spacing.item_spacing = egui::vec2(8.0, 6.0);
                style.spacing.button_padding = egui::vec2(8.0, 3.0);
                if let Some(body) = style.text_styles.get_mut(&egui::TextStyle::Body) {
                    body.size = 13.0;
                }
            });
            if let Some(theme) = theme {
                context.egui_ctx.set_theme(theme);
            }
            #[cfg(windows)]
            {
                background::set(context, ctx.global_style().visuals.panel_fill);
                icon::set(context);
            }
            if !measure {
                // An error opening the capture shows in the window.
                if let Some(storage) = context.storage {
                    app.restore(|key| storage.get_string(key));
                }
                // The timeline restores what the last runs kept once read,
                // then shows the curves named with those.
                if let Some(capture) = &capture {
                    let result = app.open_later(capture, elf.as_deref(), None);
                    app.attempt(result);
                    let result = app.choose(&values);
                    app.attempt(result);
                    // Where it opens, once read.
                    if let Some(goto) = goto {
                        let result = app.go(goto);
                        app.attempt(result);
                    }
                }
            }
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

/// Where the timeline opens, from `--at` and its `--zoom`, or `--from` and
/// `--to`, and `--note`: none without any; an error for what goes not
/// together.
fn goto(
    at: Option<Instant>,
    zoom: Option<f64>,
    range: (Option<Instant>, Option<Instant>),
    note: Option<String>,
) -> Result<Option<Goto>> {
    let place = match (at, range) {
        (Some(_), (Some(_), _) | (_, Some(_))) => return Err("--at goes without --from and --to".into()),
        (Some(at), _) => Place::At { at, zoom },
        (None, (Some(from), Some(to))) if zoom.is_none() => Place::Range { from, to },
        (None, (Some(_), Some(_))) => return Err("--zoom goes with --at: a range sets its own".into()),
        (None, (Some(_), None) | (None, Some(_))) => return Err("--from and --to go together".into()),
        (None, (None, None)) => {
            return match (zoom, note) {
                (None, None) => Ok(None),
                _ => Err("--zoom and --note go with --at, or --note with --from and --to".into()),
            };
        }
    };
    Ok(Some(Goto { place, note }))
}

/// Inter (SIL Open Font License, `fonts/Inter-LICENSE.txt`) first for the
/// proportional text; egui's fonts after it for the glyphs it lacks, and for
/// the monospace text.
fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".to_owned(),
        egui::FontData::from_static(include_bytes!("../fonts/Inter-Regular.ttf")).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "Inter".to_owned());
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// --at takes a zoom, --from takes --to, --note either; what goes not
    /// together is an error, nothing is nowhere to go.
    #[test]
    fn where_to_open_reads_from_the_options() {
        let index = Instant::Index;
        assert_eq!(goto(None, None, (None, None), None).unwrap(), None);
        assert_eq!(
            goto(Some(index(3)), Some(0.002), (None, None), Some("x".to_owned())).unwrap(),
            Some(Goto {
                place: Place::At {
                    at: index(3),
                    zoom: Some(0.002)
                },
                note: Some("x".to_owned())
            })
        );
        assert_eq!(
            goto(None, None, (Some(index(1)), Some(index(2))), None).unwrap(),
            Some(Goto {
                place: Place::Range {
                    from: index(1),
                    to: index(2)
                },
                note: None
            })
        );
        for (at, zoom, range, note) in [
            (Some(index(1)), None, (Some(index(1)), None), None),
            (None, None, (Some(index(1)), None), None),
            (None, Some(0.1), (Some(index(1)), Some(index(2))), None),
            (None, Some(0.1), (None, None), None),
            (None, None, (None, None), Some("x".to_owned())),
        ] {
            assert!(goto(at, zoom, range, note).is_err());
        }
    }

    #[test]
    fn inter_is_first_for_proportional_text_only() {
        let fonts = fonts();
        let family = |family| &fonts.families[&family];
        assert_eq!(family(egui::FontFamily::Proportional)[0], "Inter");
        // egui's fonts follow, for the glyphs Inter lacks.
        assert!(family(egui::FontFamily::Proportional).len() > 1);
        assert!(!family(egui::FontFamily::Monospace).contains(&"Inter".to_owned()));
    }
}
