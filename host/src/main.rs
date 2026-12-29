//! Kymo command line.

use kymo::model::{Element, Trace, cycles_at};
use kymo::target::{self, Backend, Connection, Result};
use kymo::{capture, check, decode, events, meaning, record, snapshot, stats, swo};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
usage: kymo --help | --version
       kymo events <elf> [--svd <file>]
       kymo decode <ring or capture> [--elf <file or URL>] [--channel <ring>] [--clock <Hz>] [--meaning] [--svd <file>]
       kymo record --probe <probe-rs|jlink|stlink|qemu> --elf <file> [options]
       kymo snapshot (--probe <...> [--probe-id <id>] [--chip <name>] [--speed <kHz>] | --copy <ring>)
                     --elf <file> --out <capture> [--elf-ref <file or URL>] [--channel <ring>] [--clock <Hz>]
       kymo stats <capture> [--elf <file or URL>] [--from <s>] [--to <s>] [--clock <Hz>] [--svd <file>] [--worst <n>] [--json]
       kymo check <capture> <rules.json> [--elf <file or URL>] [--from <s>] [--to <s>] [--clock <Hz>] [--svd <file>]
       kymo mcp

A capture holds the ELF of the image it was recorded from, or names it
(record --elf-ref); --elf reads it with another. A copy of a ring needs
--elf. An ELF named by an http(s) URL is fetched.

events: lists the event types of an image, read from its ELF: each type id,
the type it stands for, its size, and each field's offset, size and type.
Then the device interrupts its DWARF, or else the SVD file --svd gives,
names: `interrupt <exception> <name>` (see decode).

decode: lists the events a copy of a trace ring holds, oldest first; the
copy is the bytes of a kymo::ring object, dumped from a stopped target
running the image. Given a capture made by kymo record --out, prints what
kymo record printed while making it, but for the seconds: they are
recomputed over the whole capture. With --meaning, prints instead the
kernel's spans in a capture of an image built with a Kymo kernel adapter
(OpSy's, FreeRTOS's or Zephyr's): a line each for a task on the core
(`run`, the idle task as `task=idle`), a handler running (`interrupt`, `depth` handlers below it, `unknown` from a loss to the next
task switch), a mutex held (`hold`) or waited for (`wait`), from one event
index to another; `lost` for an edge hidden by a loss, `to=open` for a span
still open at the end. Then a line for each task_ready, `wake at=<index>`,
with its reason and its cause: the context it is emitted in, the innermost
handler open but the kernel's (`handler:<name>`) or else the task on the core
(`task:<name>`, `task:idle`); `elapsed` for a delay that ran out, in SysTick;
`unknown` from a loss to the next task switch. A handler not traced by the
adapter hides in the task it interrupts. Then a line for each time a task is
ready and not on the core (`ready`): from its task_ready to its first run,
then each time it is preempted, to the end of its activation. Then a line
`fault at=<index>` for each hardware fault (kymo::fault): where it came
(`task=<name>`, `task=idle`, `handler=<name>`, `exception=<number>` for an
exception the adapter does not trace, `context=unknown`); the bits set in
CFSR and HFSR; the fault address MMFAR or BFAR holds when valid; pc and lr
with their function and source line; the stack the frame is on and its
address; `frame=untrusted` when stacking it faulted, `frame=outside-stack`
when it is outside the task's stack; and `probable-callers=[...]`, the first
three return addresses above the frame that follow a call to the level below
in the ELF's code: an old one left in the stack can pass. Then a line
`contradiction <index>` for each event against the order the adapter's
events keep.

A handler is named `<handler> (<interrupt>)`, once for each interrupt it
runs for. The interrupt is named by the image's IRQn_Type enumeration, from
its DWARF (SvdGenerator's or a vendor's CMSIS header), else by the SVD file
--svd gives, else IRQ<n>; the core's exceptions by the architecture.

The ring of a copy is the image's only kymo::ring object, or the one
--channel names by its qualified name when the image has several:
app::trace_ring, or app::box.events for a member of a static object. A
capture names the ring it was recorded from.

Each event line reads: index, cycles (the cycle counter timestamp extended
to 64 bits), seconds since the first event (- without a frequency), type,
fields. The frequency is --clock's, or the one recorded, or else measured
from the host time of the probe's passes once the events span a second.

record: prints the events of a running target as it writes them, drained
from its trace ring through the probe, and the indexes lost when the ring
overtook the probe; stops on Enter, after --duration, or once the target is
reset, what it had written and was not read yet reported lost, with the exit
status 5. Exits with 0 otherwise, 1 on an error, 2 on a command line it cannot
parse. A line \"suspect <from> <to> <n>\" reports n writes overrun: interrupted
for a full ring lap while its write index went from <from> to <to>, they may
have written into events the probe read: events recorded near it may be wrong.

record options:
  --channel <ring>   the kymo::ring object to drain, as for decode
  --swo-only         read SWO alone, not the ring: the DWT's tick, which a
                     kymo::dwt session's ticks() sets, dates the stream, and
                     the host time of each read places it across losses
  --probe-id <id>    probe-rs: VID:PID[:SERIAL]; jlink, stlink: serial number;
                     qemu: <host>:<port>, QEMU's monitor started with
                     -qmp tcp:<host>:<port>,server=on,wait=off
  --chip <name>      target name for probe-rs and J-Link (e.g. STM32H563ZITx)
  --speed <kHz>      debug clock, or the closest the probe supports
                     below it (default 24000)
  --duration <seconds>  stop after this long, counted once the preparation is
                     over: SWO set up, target first read, capture file created
  --out <file>       also keep the recording in this capture file, with the
                     ELF --elf gives in it
  --elf-ref <file or URL>
                     name the image's ELF in the capture rather than keep it
                     there: a file, kept as an absolute path, or an http(s)
                     URL
  --clock <Hz>       the cycle counter's frequency, kept in the capture;
                     without it, measured
  --quiet            print no event, loss or suspect line, only the record and
                     end lines: the capture --out writes, which it needs,
                     holds them

snapshot: what the ring holds now, as a capture --out writes: read through
the probe from a target stopped, crashed or frozen (kymo::freeze()), or from
--copy, a copy of the ring dumped from one. decode --meaning, stats, check
and mcp read it as a recording of the ring's last lap. Read from a target
that still runs, an event the ring went past while the probe read it is
lost, as is every index of the last lap no event holds.

stats: the kernel's statistics over a capture of an image built with a Kymo
kernel adapter, or over its range from --from to --to seconds after its
first event.
For each task, of each activation, from its task_ready to the event that
makes it not ready: wake latency (in total, by wake reason, and by cause as
decode --meaning names it: handler:<name>, task:<name>, elapsed, unknown), time
preempted by tasks and by handlers, net and gross execution, response time;
and the period, from a task_ready to the next. For each handler: gross and
net duration, period. For each mutex: holds and waits, by task and in total.
For each type of the application's durations, its subject the event type it
is of: each duration, from its begin to its end.
A line each: the count, the min, the percentiles 50, 90 and 99 by nearest
rank, the max, the mean; the jitter of a period, max - min; the share of the
time known that a net execution takes, the time known being when the task on
the core is: a loss hides it until the next task_started or enter_idle. An
instance that touches a loss or
covers an overrun write is excluded and counted: the high values are then a
lower bound, marked >=. One cut by the range, or open at the end, is counted
as cut. --json prints the same, with each histogram and the --worst
instances (default 10), as host/schema/stats.schema.json describes. Exits
with 0 when the statistics are printed, losses or not; 1 on a capture or an
image it cannot read; 2 on a command line it cannot parse, for any command.

check: judges rules on the statistics stats gives, over the same range. The
rules file is JSON, its shape in host/schema/check.schema.json: each rule
bounds a statistic (min, p50, p90, p99, max, mean, jitter, count, share) of
a group (subject, metric, detail, kind) with min and max, as a duration with
its unit (50us, 2ms, 300cycles), a percentage or a count; or holds it within
a regression (10%, 2us) of the same statistic in the baseline, a kymo stats
--json the file names; or bounds the losses, suspects, contradictions or
hardware faults of the range. Excluded instances make each statistic an interval: a rule passes
when all of it keeps to the rule, fails when none does, and is unknown
otherwise. A group absent from the range fails. A line each, then a total.
Exits with 0 when every rule passes; 3 when one fails; 4 when none fails
and one is unknown; 1 on an input it cannot read or a rule it cannot judge.

mcp: serves an agent the captures it names, as a Model Context Protocol
server on stdin and stdout: the tools summary, find, events, stats and
check give what decode, stats --json and check print, over a range or
around an event, a filter leaving out events; show opens kymo-ui at an
instant or a range, to show the person what was found.
";

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(if error.is::<Usage>() { 2 } else { 1 })
        }
    }
}

/// A command line that does not parse.
#[derive(Debug)]
struct Usage(String);

impl std::fmt::Display for Usage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Usage {}

fn usage(message: impl Into<String>) -> Box<dyn std::error::Error> {
    Box::new(Usage(message.into()))
}

/// The value of `option`, parsed.
fn parsed<T: std::str::FromStr>(option: &str, value: Option<String>) -> Result<T> {
    let value = value.ok_or_else(|| usage(format!("{option} needs a value")))?;
    value
        .parse()
        .map_err(|_| usage(format!("{option}: cannot read {value}")))
}

/// The ELF, range, clock and SVD options of stats and check.
#[derive(Clone, Default)]
struct Window {
    elf: Option<String>,
    clock: Option<u64>,
    from: Option<f64>,
    to: Option<f64>,
    svd: Option<PathBuf>,
}

impl Window {
    /// Takes `option` and its value if it is one of the window's.
    fn take(&mut self, option: &str, arguments: &mut impl Iterator<Item = String>) -> Result<bool> {
        match option {
            "--elf" => self.elf = Some(parsed(option, arguments.next())?),
            "--from" => self.from = Some(parsed(option, arguments.next())?),
            "--to" => self.to = Some(parsed(option, arguments.next())?),
            "--clock" => self.clock = Some(parsed(option, arguments.next())?),
            "--svd" => self.svd = Some(parsed(option, arguments.next())?),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// The options record and snapshot share: the probe, the image, and the
/// capture they write.
struct Capturing {
    backend: Option<Backend>,
    probe: Option<String>,
    chip: Option<String>,
    speed_khz: u32,
    elf: Option<PathBuf>,
    elf_ref: Option<String>,
    out: Option<PathBuf>,
    clock: Option<u64>,
    channel: Option<String>,
}

impl Default for Capturing {
    fn default() -> Self {
        Self {
            backend: None,
            probe: None,
            chip: None,
            speed_khz: 24_000,
            elf: None,
            elf_ref: None,
            out: None,
            clock: None,
            channel: None,
        }
    }
}

impl Capturing {
    /// Takes `option` and its value if it is one of these.
    fn take(&mut self, option: &str, arguments: &mut impl Iterator<Item = String>) -> Result<bool> {
        const OPTIONS: [&str; 9] = [
            "--probe",
            "--probe-id",
            "--chip",
            "--speed",
            "--elf",
            "--elf-ref",
            "--out",
            "--clock",
            "--channel",
        ];
        if !OPTIONS.contains(&option) {
            return Ok(false);
        }
        let value = arguments.next();
        match option {
            "--probe" => {
                let name: String = parsed(option, value)?;
                self.backend = Some(Backend::parse(&name).ok_or_else(|| usage(format!("unknown probe {name}")))?);
            }
            "--probe-id" => self.probe = Some(parsed(option, value)?),
            "--chip" => self.chip = Some(parsed(option, value)?),
            "--speed" => self.speed_khz = parsed(option, value)?,
            "--elf" => self.elf = Some(parsed(option, value)?),
            "--elf-ref" => self.elf_ref = Some(parsed(option, value)?),
            "--out" => self.out = Some(parsed(option, value)?),
            "--clock" => self.clock = Some(parsed(option, value)?),
            _ => self.channel = Some(parsed(option, value)?),
        }
        Ok(true)
    }

    /// The probe's connection, when --probe names one.
    fn connection(&self) -> Option<Connection> {
        self.backend.map(|backend| Connection {
            backend,
            probe: self.probe.clone(),
            chip: self.chip.clone(),
            speed_khz: self.speed_khz,
        })
    }

    /// The image's ELF, which --elf names.
    fn elf_path(&self) -> Result<&Path> {
        self.elf.as_deref().ok_or_else(|| usage("--elf names the image's ELF"))
    }

    /// The ELF as the capture keeps it: the file --elf names, or the place
    /// --elf-ref gives.
    fn kept_elf(&self) -> Result<capture::Elf> {
        Ok(match &self.elf_ref {
            Some(place) => capture::Elf::Reference(capture::reference(place)?),
            None => {
                let path = self.elf_path()?;
                capture::Elf::Embedded(std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?)
            }
        })
    }
}

/// The kernel's statistics of the capture `copy`.
fn stats(copy: &str, mut arguments: impl Iterator<Item = String>) -> Result<()> {
    let mut window = Window::default();
    let mut worst = 10;
    let mut json = false;
    while let Some(option) = arguments.next() {
        if window.take(&option, &mut arguments)? {
            continue;
        }
        match option.as_str() {
            "--json" => json = true,
            "--worst" => worst = parsed(&option, arguments.next())?,
            _ => return Err(usage(format!("unknown option {option}\n\n{USAGE}"))),
        }
    }
    let report = report(copy, &window, worst)?;
    if json {
        println!("{}", stats::json(&report));
    } else {
        for line in stats::text(&report) {
            println!("{line}");
        }
    }
    Ok(())
}

/// `kymo snapshot`: the ring of a target, or of a copy of it, as a capture.
fn snapshot(mut arguments: impl Iterator<Item = String>) -> Result<()> {
    let mut capturing = Capturing::default();
    let mut copy = None;
    while let Some(option) = arguments.next() {
        if capturing.take(&option, &mut arguments)? {
            continue;
        }
        match option.as_str() {
            "--copy" => copy = Some(parsed::<PathBuf>(&option, arguments.next())?),
            _ => return Err(usage(format!("unknown option {option}\n\n{USAGE}"))),
        }
    }
    let out = capturing
        .out
        .clone()
        .ok_or_else(|| usage("snapshot writes a capture: give --out"))?;
    let clock = capturing.clock;
    let catalogue = catalogue(capturing.elf_path()?, None)?;
    let ring = catalogue.ring(capturing.channel.as_deref())?;
    let (bytes, after) = match (copy, capturing.connection()) {
        (Some(copy), None) => {
            let bytes = std::fs::read(&copy).map_err(|error| format!("{}: {error}", copy.display()))?;
            let after = snapshot::counters(&bytes)
                .ok_or_else(|| format!("{}: not a copy of {}", copy.display(), ring.name()))?;
            (bytes, after)
        }
        (None, Some(connection)) => snapshot::read(target::open(&connection)?.as_mut(), ring)?,
        _ => {
            return Err(usage(
                "snapshot reads a target through --probe, or a copy of its ring with --copy",
            ));
        }
    };
    if after.write_index == 0 {
        eprintln!(
            "warning: the ring's write index reads 0: nothing written yet, or a part whose core sleeps \
             in WFI reads as zeros to the probe"
        );
    }
    if clock.is_none() {
        eprintln!(
            "warning: without --clock, a snapshot has no host time to measure the frequency by: \
             its seconds are not known, and two events more than half a turn of the cycle counter \
             apart are dated as if less"
        );
    }
    let taken = snapshot::of_copy(&catalogue, ring, &bytes, after)?;
    snapshot::write(&taken, ring, &out, capturing.kept_elf()?, clock)?;
    let (events, lost) = taken.items.iter().fold((0, 0), |(events, lost), item| match item {
        snapshot::Item::Event(..) => (events + 1, lost),
        snapshot::Item::Lost { from, to } => (events, lost + to.wrapping_sub(*from)),
        snapshot::Item::Suspect { writers, .. } => {
            eprintln!("warning: {writers} writers lapped while the probe read the ring: events near them may be wrong");
            (events, lost)
        }
    });
    eprintln!(
        "{events} events, {lost} slots lost, indexes {} to {}, in {}",
        taken.first,
        taken.next,
        out.display()
    );
    Ok(())
}

/// The rules of the file `rules` judged on the capture `copy`: the exit code
/// says how they stand.
fn check(copy: &str, rules: &str, mut arguments: impl Iterator<Item = String>) -> Result<ExitCode> {
    let mut window = Window::default();
    while let Some(option) = arguments.next() {
        if !window.take(&option, &mut arguments)? {
            return Err(usage(format!("unknown option {option}\n\n{USAGE}")));
        }
    }
    let text = std::fs::read_to_string(rules).map_err(|error| format!("{rules}: {error}"))?;
    let (rules_read, baseline) = check::load(&text, rules, Path::new(rules).parent().unwrap_or(Path::new("")))?;
    let report = report(copy, &window, 1)?;
    let verdicts =
        check::judge(&report, &rules_read, baseline.as_ref()).map_err(|error| format!("{rules}: {error}"))?;
    for verdict in &verdicts {
        println!("{}", verdict.line);
    }
    println!("{}", check::summary(&verdicts));
    Ok(ExitCode::from(check::code(&verdicts)))
}

/// The statistics of the capture `copy`, over the window.
fn report(copy: &str, window: &Window, worst: usize) -> Result<stats::Report> {
    let Window {
        elf,
        clock,
        from,
        to,
        svd,
    } = window;
    let (clock, from, to) = (*clock, *from, *to);
    let bytes = std::fs::read(copy).map_err(|error| format!("{copy}: {error}"))?;
    if !capture::is_capture(&bytes) {
        return Err(format!("{copy} is not a capture of kymo record").into());
    }
    let catalogue = catalogue_of(copy, &bytes, elf.as_deref(), svd.as_deref())?;
    let trace = Trace::read(&catalogue, &bytes, clock)?;
    if let Some(watched) = &trace.watched {
        eprintln!("{}", swo::summary(watched));
    }
    let origin = trace.elements.iter().find_map(|element| match element {
        Element::Event { cycles, .. } => Some(*cycles),
        _ => None,
    });
    let cycles = |seconds: Option<f64>| -> Result<Option<i64>> {
        let Some(seconds) = seconds else {
            return Ok(None);
        };
        let hz = trace
            .frequency
            .ok_or("--from and --to are in seconds: give the capture's frequency with --clock")?;
        Ok(Some(cycles_at(origin.unwrap_or(0), seconds, hz)?))
    };
    let range = stats::Range {
        from: cycles(from)?,
        to: cycles(to)?,
    };
    let report = stats::of_trace(&catalogue, &trace, range, worst)?;
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(report)
}

/// The catalogue of the image at `path`, its warnings printed, the
/// interrupts its DWARF does not name named by the SVD file `svd`.
fn catalogue(path: &Path, svd: Option<&Path>) -> Result<events::Catalogue> {
    warned(events::read_with_svd(path, svd)?)
}

/// The catalogue to read `bytes`, the capture or copy of the ring `copy`,
/// with: of the ELF `elf` when given, else of the one the capture holds or
/// names (see `catalogue`).
fn catalogue_of(copy: &str, bytes: &[u8], elf: Option<&str>, svd: Option<&Path>) -> Result<events::Catalogue> {
    let (image, name) = capture::elf(copy, bytes, elf)?;
    warned(events::parse_with_svd(&image, &name, svd)?)
}

/// `catalogue`, its warnings printed.
fn warned(catalogue: events::Catalogue) -> Result<events::Catalogue> {
    for warning in &catalogue.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(catalogue)
}

fn run() -> Result<ExitCode> {
    // Asked for first, or last after a command (`kymo record --help`), the
    // help and the version are what is printed, on the standard output; not
    // as the value of an option.
    let given: Vec<String> = std::env::args().skip(1).collect();
    let asked = given
        .first()
        .into_iter()
        .chain(given.last().filter(|_| given.len() > 1));
    for argument in asked {
        match argument.as_str() {
            "--help" | "-h" | "help" if argument != "help" || given.len() == 1 => {
                print!("{USAGE}");
                return Ok(ExitCode::SUCCESS);
            }
            "--version" | "-V" => {
                println!(
                    "kymo {} (capture format {})",
                    env!("CARGO_PKG_VERSION"),
                    capture::VERSION
                );
                return Ok(ExitCode::SUCCESS);
            }
            _ => {}
        }
    }
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next();
    match command.as_deref() {
        Some("record") => {}
        Some("check") => {
            let (Some(copy), Some(rules)) = (arguments.next(), arguments.next()) else {
                return Err(usage(USAGE));
            };
            return check(&copy, &rules, arguments);
        }
        Some("events") => {
            let elf = PathBuf::from(arguments.next().ok_or_else(|| usage(USAGE))?);
            let svd = match (arguments.next().as_deref(), arguments.next()) {
                (None, _) => None,
                (Some("--svd"), value) => Some(parsed::<PathBuf>("--svd", value)?),
                _ => return Err(usage(USAGE)),
            };
            if arguments.next().is_some() {
                return Err(usage(USAGE));
            }
            let catalogue = catalogue(&elf, svd.as_deref())?;
            events::print(&catalogue);
            // A text that does not suit its fields: the image is refused here,
            // where it is checked, and read by the other commands.
            if let Some(refused) = catalogue.refused_texts().next() {
                return Err(refused.clone().into());
            }
            return Ok(ExitCode::SUCCESS);
        }
        Some("decode") => {
            let Some(copy) = arguments.next() else {
                return Err(usage(USAGE));
            };
            let mut elf = None;
            let mut channel = None;
            let mut clock = None;
            let mut spans = false;
            let mut svd = None;
            while let Some(option) = arguments.next() {
                if option == "--meaning" {
                    spans = true;
                    continue;
                }
                let value = arguments.next();
                match option.as_str() {
                    "--elf" => elf = Some(parsed::<String>(&option, value)?),
                    "--channel" => channel = Some(parsed::<String>(&option, value)?),
                    "--clock" => clock = Some(parsed(&option, value)?),
                    "--svd" => svd = Some(parsed::<PathBuf>(&option, value)?),
                    _ => return Err(usage(format!("unknown option {option}\n\n{USAGE}"))),
                }
            }
            let bytes = std::fs::read(&copy).map_err(|error| format!("{copy}: {error}"))?;
            let catalogue = catalogue_of(&copy, &bytes, elf.as_deref(), svd.as_deref())?;
            if capture::is_capture(&bytes) {
                if channel.is_some() {
                    return Err("--channel names the ring of a copy; a capture names its own".into());
                }
                if spans {
                    let trace = Trace::read(&catalogue, &bytes, clock)?;
                    let kernel = meaning::Meaning::of_trace(&catalogue, &trace)?;
                    for warning in kernel.warnings() {
                        eprintln!("warning: {warning}");
                    }
                    for line in meaning::lines(&trace, &kernel) {
                        println!("{line}");
                    }
                } else {
                    record::print_capture(&catalogue, &bytes, clock)?;
                }
                return Ok(ExitCode::SUCCESS);
            }
            if spans {
                return Err("--meaning reads a capture, not a copy of a ring".into());
            }
            let ring = catalogue.ring(channel.as_deref())?;
            let (write_index, decoded) = decode::decode(&catalogue, ring, &bytes)?;
            decode::print(&catalogue, write_index, &decoded, clock);
            return Ok(ExitCode::SUCCESS);
        }
        Some("mcp") => {
            if arguments.next().is_some() {
                return Err(usage(USAGE));
            }
            if let Err(error) = kymo::power::unthrottle() {
                eprintln!("warning: could not leave power throttling: {error}");
            }
            kymo::mcp::serve(std::io::stdin().lock(), std::io::stdout().lock())?;
            return Ok(ExitCode::SUCCESS);
        }
        Some("stats") => {
            let Some(copy) = arguments.next() else {
                return Err(usage(USAGE));
            };
            stats(&copy, arguments)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some("snapshot") => {
            snapshot(arguments)?;
            return Ok(ExitCode::SUCCESS);
        }
        _ => return Err(usage(USAGE)),
    }
    let mut capturing = Capturing::default();
    let mut duration = None;
    let mut swo_only = false;
    let mut quiet = false;
    while let Some(option) = arguments.next() {
        if capturing.take(&option, &mut arguments)? {
            continue;
        }
        match option.as_str() {
            "--swo-only" => swo_only = true,
            "--quiet" => quiet = true,
            "--duration" => {
                let seconds: f64 = parsed(&option, arguments.next())?;
                duration = Some(
                    Duration::try_from_secs_f64(seconds)
                        .ok()
                        .filter(|duration| !duration.is_zero())
                        .ok_or_else(|| usage(format!("--duration: {seconds} is not a length of time")))?,
                );
            }
            _ => return Err(usage(format!("unknown option {option}\n\n{USAGE}"))),
        }
    }
    let connection = capturing.connection().ok_or_else(|| usage(USAGE))?;
    let clock = capturing.clock;
    let catalogue = catalogue(capturing.elf_path()?, None)?;
    if swo_only && capturing.channel.is_some() {
        return Err(usage("--channel names the ring to drain; --swo-only drains none"));
    }
    let ring = (!swo_only)
        .then(|| catalogue.ring(capturing.channel.as_deref()))
        .transpose()?;
    let out = match (&capturing.out, &capturing.elf_ref) {
        (None, None) => None,
        (None, Some(_)) => return Err(usage("--elf-ref names the ELF in the capture --out writes")),
        (Some(out), _) => Some((out.clone(), capturing.kept_elf()?)),
    };
    if quiet && out.is_none() {
        return Err(usage(
            "--quiet prints no event: give --out, the capture that keeps them",
        ));
    }
    let mut target = target::open(&connection)?;
    let reset = match ring {
        Some(ring) => record::run(target.as_mut(), &catalogue, ring, duration, out, clock, quiet)?,
        None => {
            record::run_swo(target.as_mut(), &catalogue, duration, out, clock)?;
            false
        }
    };
    // A recording a reset cut short is no recording of the time asked for: a
    // CI that checks it learns so.
    Ok(if reset {
        ExitCode::from(RESET)
    } else {
        ExitCode::SUCCESS
    })
}

/// The exit status of a recording that ended on a reset of the target.
const RESET: u8 = 5;
