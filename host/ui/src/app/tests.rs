use super::*;
use kymo::capture::{Header, Writer};
use kymo::events::Ring;
use std::collections::{BTreeMap, HashMap};

/// A catalogue of one ring, `os`, whatever the ELF.
fn parse(_: &[u8], _: &str, _: Option<&Path>) -> Result<Catalogue> {
    Ok(Catalogue {
        events: BTreeMap::new(),
        rings: vec![Ring {
            name: "os".to_owned(),
            address: 0x2000_0000,
            slots: 16,
            size: 16 * 32 + 16,
            write_index_offset: 0,
            lapped_offset: 4,
            slots_offset: 16,
        }],
        symbols: Default::default(),
        interrupts: Default::default(),
        lines: Default::default(),
        code: Default::default(),
        warnings: Vec::new(),
    })
}

/// A directory of its own for the test `name`.
fn directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("kymo-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

/// A capture of no event at `path`, its ELF `elf`.
fn capture(path: &Path, elf: Elf) {
    let header = Header {
        first: 0,
        clock: None,
        channel: Some("os".to_owned()),
        elf,
    };
    Writer::create(path, &header).unwrap().finish().unwrap();
}

fn app() -> App {
    App::new(Options::default(), parse)
}

/// Drops `paths` on the window of `app`.
fn drop_on(app: &mut App, paths: &[&Path]) {
    app.dropped(paths.iter().map(|path| path.to_path_buf()).collect(), None);
}

/// `path` as the window names a file.
fn at(path: &Path) -> String {
    path.display().to_string()
}

fn shown(app: &App) -> String {
    match &app.shown {
        Shown::Nothing => "nothing".to_owned(),
        Shown::Timeline(timeline) => format!("timeline of {}", timeline.capture()),
        Shown::Waiting(waiting) => format!("{} waits: {}", waiting.capture, waiting.why),
    }
}

#[test]
fn a_capture_dropped_or_at_an_url_shows_as_one_opened_from_the_command_line() {
    let directory = directory("drop");
    let path = directory.join("run.kcap");
    capture(&path, Elf::Embedded(b"elf".to_vec()));
    let mut opened = app();
    opened.open(&at(&path), None, None).unwrap();
    assert_eq!(shown(&opened), "timeline of run.kcap");

    let mut dropped = app();
    drop_on(&mut dropped, &[&path]);
    let server = kymo::served::serve(vec![("/captures/run.kcap".into(), std::fs::read(&path).unwrap())]);
    let mut fetched = app();
    fetched
        .open(&format!("{server}/captures/run.kcap"), None, None)
        .unwrap();
    for other in [&dropped, &fetched] {
        assert_eq!(shown(other), shown(&opened));
        assert_eq!(other.title(), opened.title());
        assert_eq!(other.error, None);
    }
}

/// Loading on a thread of its own, the capture shows once read, as one
/// opened at once does; an error shows the same.
#[test]
fn a_capture_loaded_on_a_thread_shows_once_read() {
    let directory = directory("thread");
    let path = directory.join("run.kcap");
    capture(&path, Elf::Embedded(b"elf".to_vec()));
    let other = directory.join("notes.txt");
    std::fs::write(&other, b"not a capture").unwrap();
    let mut app = App::new(
        Options {
            background: true,
            ..Options::default()
        },
        parse,
    );
    let settle = |app: &mut App| {
        let began = Instant::now();
        while app.loading.is_some() {
            assert!(began.elapsed().as_secs() < 10, "still loading");
            app.poll(None);
            std::thread::yield_now();
        }
    };
    app.open_later(&at(&path), None, None).unwrap();
    assert!(app.loading.is_some());
    settle(&mut app);
    assert_eq!(shown(&app), "timeline of run.kcap");
    assert_eq!(app.error, None);
    app.open_later(&at(&other), None, None).unwrap();
    settle(&mut app);
    assert_eq!(shown(&app), "timeline of run.kcap");
    assert_eq!(app.error, Some(format!("{} is not a Kymo capture", at(&other))));
}

/// Holds `slow_parse` until set.
static GATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `parse`, once `GATE` lets it through.
fn slow_parse(elf: &[u8], name: &str, svd: Option<&Path>) -> Result<Catalogue> {
    while !GATE.load(std::sync::atomic::Ordering::Relaxed) {
        std::thread::yield_now();
    }
    parse(elf, name, svd)
}

/// A capture opened while another loads takes its place: the first is
/// cancelled, and the curves asked for it are let go with it; a loading
/// cancelled leaves what was shown, without an error.
#[test]
fn a_loading_replaced_or_cancelled_gives_nothing() {
    let directory = directory("replaced");
    let [first, second] = ["first.kcap", "second.kcap"].map(|name| {
        let path = directory.join(name);
        capture(&path, Elf::Embedded(b"elf".to_vec()));
        path
    });
    let mut app = App::new(
        Options {
            background: true,
            ..Options::default()
        },
        slow_parse,
    );
    app.open_later(&at(&first), None, None).unwrap();
    app.choose(&["a.curve".to_owned()]).unwrap();
    app.open_later(&at(&second), None, None).unwrap();
    assert!(app.values.is_empty(), "the curves asked for the first let go");
    GATE.store(true, std::sync::atomic::Ordering::Relaxed);
    let began = Instant::now();
    while app.loading.is_some() {
        assert!(began.elapsed().as_secs() < 10, "still loading");
        app.poll(None);
        std::thread::yield_now();
    }
    assert_eq!(shown(&app), "timeline of second.kcap");
    assert_eq!(app.error, None);
    app.open_later(&at(&first), None, None).unwrap();
    app.cancel();
    assert!(app.loading.is_none());
    assert_eq!(shown(&app), "timeline of second.kcap");
    assert_eq!(app.error, None);
}

/// Esc over the loading cancels it, as its button does; another key not.
#[test]
fn esc_cancels_the_loading() {
    let (_done, receiver) = mpsc::channel();
    let loading = Loading {
        place: "run.kcap".to_owned(),
        step: Arc::new(Mutex::new("decoding the trace")),
        cancelled: Arc::new(AtomicBool::new(false)),
        began: Instant::now(),
        done: receiver,
    };
    let pressed = |key: egui::Key| {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut cancelled = false;
        let mut output = ctx.run_ui(input, |ui| cancelled = progress(ui.ctx(), &loading));
        output.textures_delta.clear();
        cancelled
    };
    assert!(pressed(egui::Key::Escape));
    assert!(!pressed(egui::Key::A));
}

/// A reading cancelled stops at its next step, in error.
#[test]
fn a_reading_cancelled_stops_at_its_next_step() {
    let reader = app().reader();
    assert!(reader.step("one").is_ok());
    reader.cancelled.store(true, Ordering::Relaxed);
    assert_eq!(reader.step("two").unwrap_err().to_string(), CANCELLED);
}

/// Curves asked for a capture waiting for its ELF wait with it, and show
/// once the ELF is given.
#[test]
fn the_curves_wait_with_a_capture_for_its_elf() {
    let directory = directory("curves");
    let path = directory.join("run.kcap");
    let elf = directory.join("app.elf");
    capture(&path, Elf::Reference(at(&elf)));
    let mut app = App::new(
        Options {
            background: true,
            ..Options::default()
        },
        parse,
    );
    let settle = |app: &mut App| {
        let began = Instant::now();
        while app.loading.is_some() {
            assert!(began.elapsed().as_secs() < 10, "still loading");
            app.poll(None);
            std::thread::yield_now();
        }
    };
    app.open_later(&at(&path), None, None).unwrap();
    app.choose(&["a.curve".to_owned()]).unwrap();
    settle(&mut app);
    assert!(shown(&app).contains("waits"), "{}", shown(&app));
    assert_eq!(app.values, ["a.curve"]);
    std::fs::write(&elf, b"elf").unwrap();
    app.give(&at(&elf), None).unwrap();
    settle(&mut app);
    assert_eq!(shown(&app), "timeline of run.kcap");
    // The catalogue has no curve: the error names it.
    assert!(
        app.error.as_deref().is_some_and(|error| error.contains("a.curve")),
        "{:?}",
        app.error
    );
}

/// Curves asked for a capture that fails to load leave its error shown.
#[test]
fn a_failed_loading_keeps_its_error_over_the_curves() {
    let directory = directory("failed");
    let other = directory.join("notes.txt");
    std::fs::write(&other, b"not a capture").unwrap();
    let mut app = App::new(
        Options {
            background: true,
            ..Options::default()
        },
        parse,
    );
    app.open_later(&at(&other), None, None).unwrap();
    app.choose(&["a.curve".to_owned()]).unwrap();
    let began = Instant::now();
    while app.loading.is_some() {
        assert!(began.elapsed().as_secs() < 10, "still loading");
        app.poll(None);
        std::thread::yield_now();
    }
    assert_eq!(app.error, Some(format!("{} is not a Kymo capture", at(&other))));
}

#[test]
fn a_capture_whose_elf_is_missing_waits_for_it_dropped() {
    let directory = directory("missing");
    let path = directory.join("run.kcap");
    let elf = directory.join("gone.elf");
    capture(&path, Elf::Reference(at(&elf)));
    let mut app = app();
    drop_on(&mut app, &[&path]);
    let waits = shown(&app);
    assert!(
        waits.starts_with(&format!("{} waits: {}", at(&path), at(&elf))),
        "{waits}"
    );
    // The ELF dropped is read: the capture shows.
    std::fs::write(&elf, b"elf").unwrap();
    drop_on(&mut app, &[&elf]);
    assert_eq!(shown(&app), "timeline of run.kcap");
}

#[test]
fn an_elf_at_an_url_is_fetched_else_waited_for() {
    let directory = directory("url");
    let server = kymo::served::serve(vec![("/app.elf".into(), b"elf".to_vec())]);
    let found = directory.join("found.kcap");
    capture(&found, Elf::Reference(format!("{server}/app.elf")));
    let mut app = app();
    app.open(&at(&found), None, None).unwrap();
    assert_eq!(shown(&app), "timeline of found.kcap");

    let gone = format!("{server}/gone.elf");
    let path = directory.join("run.kcap");
    capture(&path, Elf::Reference(gone.clone()));
    app.open(&at(&path), None, None).unwrap();
    let waits = shown(&app);
    assert!(
        waits.starts_with(&format!("{} waits: {gone}", at(&path))) && waits.contains("404"),
        "{waits}"
    );
    // Its URL given, the ELF is fetched.
    app.give(&format!("{server}/app.elf"), None).unwrap();
    assert_eq!(shown(&app), "timeline of run.kcap");
    // So is the one --elf gives.
    app.open(&at(&path), Some(&format!("{server}/app.elf")), None).unwrap();
    assert_eq!(shown(&app), "timeline of run.kcap");
}

#[test]
fn an_error_leaves_the_timeline_shown() {
    let directory = directory("error");
    let path = directory.join("run.kcap");
    capture(&path, Elf::Embedded(b"elf".to_vec()));
    let other = directory.join("notes.txt");
    std::fs::write(&other, b"not a capture").unwrap();
    let mut app = app();
    app.open(&at(&path), None, None).unwrap();
    drop_on(&mut app, &[&other]);
    assert_eq!(shown(&app), "timeline of run.kcap");
    assert_eq!(app.error, Some(format!("{} is not a Kymo capture", at(&other))));
}

#[derive(Default)]
struct Saved(HashMap<String, String>);

impl eframe::Storage for Saved {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

#[test]
fn the_recent_captures_are_kept_for_the_next_runs_the_latest_first() {
    let directory = directory("recent");
    let paths: Vec<_> = (0..RECENT)
        .map(|n| {
            let path = directory.join(format!("{n}.kcap"));
            capture(&path, Elf::Embedded(b"elf".to_vec()));
            at(&path)
        })
        .collect();
    let server = kymo::served::serve(vec![("/8.kcap".into(), std::fs::read(&paths[0]).unwrap())]);
    let url = format!("{server}/8.kcap");
    let mut app = app();
    for place in paths.iter().chain([&url]) {
        app.open(place, None, None).unwrap();
    }
    // Opened again, a capture comes first, once.
    app.open(&paths[3], None, None).unwrap();
    let mut saved = Saved::default();
    eframe::App::save(&mut app, &mut saved);
    let mut next = self::app();
    next.restore(|key| eframe::Storage::get_string(&saved, key));
    let names: Vec<_> = next.recent.iter().map(|place| last(place)).collect();
    assert_eq!(
        names,
        [
            "3.kcap", "8.kcap", "7.kcap", "6.kcap", "5.kcap", "4.kcap", "2.kcap", "1.kcap"
        ]
    );
    // An URL is kept as it is, a file by its absolute path.
    assert_eq!(next.recent[1], url);
    assert!(Path::new(&next.recent[0]).is_absolute());
}

#[test]
fn the_last_part_of_a_place_names_it() {
    assert_eq!(last("http://host:8080/builds/42/run.kcap"), "run.kcap");
    assert_eq!(last("https://host/builds/run.kcap/"), "run.kcap");
    assert_eq!(last(r"D:\captures\run.kcap"), "run.kcap");
    assert_eq!(last("/captures/run.kcap"), "run.kcap");
}
