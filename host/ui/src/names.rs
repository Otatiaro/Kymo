//! The names the window shows: a name from the image by its last scope,
//! with the scopes before it only when another name of the image ends the
//! same, the anonymous namespaces left out; the names inside a template's
//! arguments or a parameter list so too. The hover gives the name in full.
//!
//! Functions and objects are told apart among themselves, types among
//! themselves: an event type and the function that emits it may end the
//! same, and never stand in the same place.

use kymo::events::Catalogue;
use kymo::meaning::Subject;

use std::collections::{HashMap, HashSet};

const ANONYMOUS: &str = "(anonymous namespace)";

/// By a name's scopes, joined: its last ones, as few as tell it apart.
type Table = HashMap<String, String>;

/// The short name of each name an image knows: what a shorter name must not
/// be taken for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Short {
    /// Functions and objects: the subjects, the curves, the symbols a
    /// field names.
    symbols: Table,
    /// Event types, durations' types and the types in their arguments.
    types: Table,
}

impl Short {
    /// The short names of `symbols` and of `types`, each the fewest of its
    /// last scopes no other name of its kind ends with; names of the same
    /// scopes, the anonymous namespaces aside, are one.
    fn new<'a>(symbols: impl IntoIterator<Item = &'a str>, types: impl IntoIterator<Item = &'a str>) -> Self {
        let mut types: Vec<String> = types.into_iter().map(str::to_owned).collect();
        let inner: Vec<String> = types.iter().flat_map(|name| qualified(name)).collect();
        types.extend(inner);
        Self {
            symbols: table(symbols),
            types: table(types.iter().map(String::as_str)),
        }
    }

    /// The names `catalogue` knows: its functions and objects with
    /// `symbols`, its event types with `types`.
    pub(crate) fn of_catalogue(
        catalogue: &Catalogue,
        symbols: impl IntoIterator<Item = String>,
        types: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut symbols: Vec<String> = symbols.into_iter().collect();
        symbols.extend(catalogue.symbols.names().map(str::to_owned));
        let mut types: Vec<String> = types.into_iter().collect();
        types.extend(catalogue.events.values().map(|event| event.name.clone()));
        Self::new(symbols.iter().map(String::as_str), types.iter().map(String::as_str))
    }

    /// The short name of the function or object `name`: its last scopes
    /// that tell it apart, or, for a name it does not know, its scopes; the
    /// names inside it so too.
    pub(crate) fn of(&self, name: &str) -> String {
        short(&self.symbols, name)
    }

    /// The short name of the type `name`, as `of`, its arguments too.
    fn of_type(&self, name: &str) -> String {
        let name = short(&self.types, name);
        within(&self.types, &name)
    }

    /// `text` with each qualified name of a function or an object in it
    /// short, the anonymous namespaces left out: a decoded event's fields.
    pub(crate) fn text(&self, text: &str) -> String {
        within(&self.symbols, text)
    }
}

/// The short names of `names`; see [`Short::new`].
fn table<'a>(names: impl IntoIterator<Item = &'a str>) -> Table {
    let mut seen = HashSet::new();
    let scopes: Vec<Vec<&str>> = names
        .into_iter()
        .map(scopes)
        .filter(|scopes| seen.insert(scopes.join("::")))
        .collect();
    let mut kept = vec![1; scopes.len()];
    loop {
        let mut ends: HashMap<&[&str], usize> = HashMap::new();
        for (scopes, &kept) in scopes.iter().zip(&kept) {
            *ends.entry(&scopes[scopes.len() - kept..]).or_default() += 1;
        }
        let alike: Vec<usize> = (0..scopes.len())
            .filter(|&n| kept[n] < scopes[n].len() && ends[&scopes[n][scopes[n].len() - kept[n]..]] > 1)
            .collect();
        if alike.is_empty() {
            break;
        }
        for n in alike {
            kept[n] += 1;
        }
    }
    scopes
        .iter()
        .zip(&kept)
        .map(|(scopes, &kept)| (scopes.join("::"), scopes[scopes.len() - kept..].join("::")))
        .collect()
}

/// `name` short as `table` gives it, the names inside it so too.
fn short(table: &Table, name: &str) -> String {
    let joined = scopes(name).join("::");
    let short = table.get(&joined).cloned().unwrap_or(joined);
    within(table, &short)
}

/// `text` with each qualified name in it short as `table` gives it, the
/// anonymous namespaces left out.
fn within(table: &Table, text: &str) -> String {
    let text = text.replace("(anonymous namespace)::", "");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic() || c == '_') {
        out.push_str(&rest[..start]);
        let word = &rest[start..];
        let end = path_end(word);
        let path = &word[..end];
        match path.contains("::") {
            true => out.push_str(table.get(path).map_or(path, String::as_str)),
            false => out.push_str(path),
        }
        rest = &word[end..];
    }
    out.push_str(rest);
    out
}

/// Where the qualified name `text` starts with ends: identifiers joined by
/// `::`.
fn path_end(text: &str) -> usize {
    let word = |at: usize| {
        text[at..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(text.len(), |end| at + end)
    };
    let mut end = word(0);
    while text[end..].starts_with("::") && text[end + 2..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        end = word(end + 2);
    }
    end
}

/// The qualified names inside `name`'s brackets: a template's arguments, a
/// parameter list.
fn qualified(name: &str) -> Vec<String> {
    let name = name.replace("(anonymous namespace)::", "");
    let inner = name.find('<').map_or("", |open| &name[open + 1..]);
    inner
        .split([',', '<', '>', '(', ')', ' '])
        .filter(|part| part.contains("::"))
        .map(str::to_owned)
        .collect()
}

/// The names shown for each list of `subjects`, in its order, as `short`
/// gives them; names alike within a list, as statics of two translation
/// units in anonymous namespaces, take their address.
pub(crate) fn shown(subjects: &[&[Subject]], short: &Short) -> Vec<Vec<String>> {
    subjects
        .iter()
        .map(|list| {
            let names: Vec<String> = list.iter().map(|subject| short.of(&subject.name)).collect();
            let mut alike: HashMap<&str, usize> = HashMap::new();
            for name in &names {
                *alike.entry(name).or_default() += 1;
            }
            names
                .iter()
                .zip(*list)
                .map(|(name, subject)| match alike[name.as_str()] {
                    1 => name.clone(),
                    _ => format!("{name} @0x{:08x}", subject.address),
                })
                .collect()
        })
        .collect()
}

/// The names shown for event `types`, in their order, as `short` gives them.
pub(crate) fn types(types: &[&str], short: &Short) -> Vec<String> {
    types.iter().map(|name| short.of_type(name)).collect()
}

/// The indices of `subjects` grouped by namespace: namespaces compared scope
/// by scope, the anonymous ones left out, a namespace's own members before
/// its nested namespaces'; within one, by name, then by address.
pub(crate) fn by_namespace(subjects: &[Subject]) -> Vec<usize> {
    let scopes: Vec<Vec<&str>> = subjects.iter().map(|subject| scopes(&subject.name)).collect();
    let mut order: Vec<usize> = (0..subjects.len()).collect();
    order.sort_by(|&a, &b| {
        let (a_scopes, b_scopes) = (&scopes[a], &scopes[b]);
        let (a_space, a_name) = a_scopes.split_at(a_scopes.len() - 1);
        let (b_space, b_name) = b_scopes.split_at(b_scopes.len() - 1);
        a_space
            .cmp(b_space)
            .then_with(|| a_name.cmp(b_name))
            .then_with(|| subjects[a].address.cmp(&subjects[b].address))
    });
    order
}

/// The namespace of a qualified `name`: its scopes but the last, the
/// anonymous namespaces left out, joined by `::`; empty for the global
/// namespace. A handler's interrupt, after its name, is part of the last.
pub(crate) fn namespace(name: &str) -> String {
    let scopes = scopes(name);
    scopes[..scopes.len() - 1].join("::")
}

/// The scopes of a qualified `name`, the anonymous namespaces left out: a
/// `::` inside template arguments or a parameter list separates none. An
/// exception SWO traces, named by its interrupt then its handler in
/// parentheses, `IRQ45 (app::timer_isr)`, has its handler's scopes, the
/// interrupt in the name in full.
pub(crate) fn scopes(name: &str) -> Vec<&str> {
    if let Some(handler) = handler(name)
        && depth_zero(handler).any(|n| handler[n..].starts_with("::"))
    {
        return scopes(handler);
    }
    let mut scopes = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    let bytes = name.as_bytes();
    let mut n = 0;
    while n < bytes.len() {
        match bytes[n] {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => depth -= 1,
            b':' if depth == 0 && bytes.get(n + 1) == Some(&b':') => {
                scopes.push(&name[start..n]);
                start = n + 2;
                n += 1;
            }
            _ => {}
        }
        n += 1;
    }
    scopes.push(&name[start..]);
    scopes.retain(|scope| *scope != ANONYMOUS);
    if scopes.is_empty() {
        scopes.push(name);
    }
    scopes
}

/// The handler of an exception's name, `IRQ45 (app::timer_isr)`: what the
/// parentheses that end it hold, opened outside any other; none for another
/// name.
fn handler(name: &str) -> Option<&str> {
    let inner = name.strip_suffix(')')?;
    let open = depth_zero(inner).filter(|&n| inner.as_bytes()[n] == b'(').last()?;
    // Its brackets balanced, never closing more than they opened: the one
    // opened at `open` is the one the name ends with.
    let tail = &inner[open + 1..];
    let balanced = tail.bytes().try_fold(0i32, |depth, byte| {
        let depth = match byte {
            b'<' | b'(' | b'[' => depth + 1,
            b'>' | b')' | b']' => depth - 1,
            _ => depth,
        };
        (depth >= 0).then_some(depth)
    }) == Some(0);
    (open > 0 && name.as_bytes()[open - 1] == b' ' && balanced).then_some(tail)
}

/// The places of `text` outside any bracket: `<`, `(` or `[`, each opening
/// one counted at its own depth.
fn depth_zero(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut depth = 0i32;
    text.bytes().enumerate().filter_map(move |(n, byte)| {
        let at = depth;
        match byte {
            b'<' | b'(' | b'[' => depth += 1,
            b'>' | b')' | b']' => depth -= 1,
            _ => {}
        }
        (at == 0 && !matches!(byte, b'>' | b')' | b']')).then_some(n)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An exception SWO traces is named by its handler's scopes, the
    /// anonymous namespaces left out; one whose handler has none keeps its
    /// name; a handler's own name, its interrupt after it, its scopes.
    #[test]
    fn an_exception_is_named_by_its_handler() {
        assert_eq!(
            scopes("IRQ45 (app::(anonymous namespace)::timer_isr)"),
            ["app", "timer_isr"]
        );
        assert_eq!(scopes("IRQ46 (app::nested_isr?)"), ["app", "nested_isr?"]);
        assert_eq!(scopes("PendSV (PendSV_Handler?)"), ["PendSV (PendSV_Handler?)"]);
        assert_eq!(scopes("app::timer_isr (IRQ45)"), ["app", "timer_isr (IRQ45)"]);
        assert_eq!(namespace("IRQ45 (app::(anonymous namespace)::timer_isr)"), "app");
        assert_eq!(scopes("f(a::b)"), ["f(a::b)"]);
    }

    fn subject(name: &str, address: u64) -> Subject {
        Subject {
            address,
            name: name.to_owned(),
            priority: None,
            priorities: Vec::new(),
        }
    }

    /// The names shown of `lists`, the image knowing them and `others`.
    fn names_with(lists: &[&[(&str, u64)]], others: &[&str]) -> Vec<Vec<String>> {
        let lists: Vec<Vec<Subject>> = lists
            .iter()
            .map(|list| list.iter().map(|&(name, address)| subject(name, address)).collect())
            .collect();
        let short = Short::new(
            lists
                .iter()
                .flatten()
                .map(|subject| subject.name.as_str())
                .chain(others.iter().copied()),
            [],
        );
        let slices: Vec<&[Subject]> = lists.iter().map(Vec::as_slice).collect();
        shown(&slices, &short)
    }

    fn names(lists: &[&[(&str, u64)]]) -> Vec<Vec<String>> {
        names_with(lists, &[])
    }

    fn types(names: &[&str]) -> Vec<String> {
        super::types(names, &Short::new([], names.iter().copied()))
    }

    /// A name shows its last scope, without the anonymous namespaces, across
    /// tasks, handlers and mutexes alike, whatever namespaces they share.
    #[test]
    fn a_name_shows_its_last_scope() {
        assert_eq!(
            names(&[
                &[
                    ("app::(anonymous namespace)::g_logger", 1),
                    ("app::(anonymous namespace)::g_sampler", 2)
                ],
                &[("app::(anonymous namespace)::timer_isr", 3)],
                &[("app::(anonymous namespace)::g_mutex", 4)],
            ]),
            [vec!["g_logger", "g_sampler"], vec!["timer_isr"], vec!["g_mutex"]]
        );
        assert_eq!(
            names(&[&[("app::io::uart", 1), ("app::io::spi", 2), ("app::main_task", 3)]]),
            [vec!["uart", "spi", "main_task"]]
        );
        assert_eq!(names(&[&[("app::a", 1), ("drv::b", 2)]]), [vec!["a", "b"]]);
        assert_eq!(
            names(&[&[("app::a", 1)], &[("0x20000010", 2)]]),
            [vec!["a"], vec!["0x20000010"]]
        );
    }

    /// A name another name of the image ends the same takes scopes until
    /// they differ, a symbol of the ELF as much as a subject; the same name
    /// found twice is one.
    #[test]
    fn a_name_the_image_holds_twice_takes_its_scopes() {
        assert_eq!(
            names_with(&[&[("app::sensors::g_task", 1), ("app::g_other", 2)]], &["drv::g_task"]),
            [vec!["sensors::g_task", "g_other"]]
        );
        assert_eq!(
            names_with(
                &[&[("app::(anonymous namespace)::g_tick", 1)]],
                &["app::(anonymous namespace)::g_tick"]
            ),
            [vec!["g_tick"]]
        );
    }

    /// In a decoded event's fields, each qualified name is short; so is a
    /// type in a template's arguments, the anonymous namespaces aside.
    #[test]
    fn the_names_in_a_text_are_short() {
        let short = Short::new(
            ["app::(anonymous namespace)::g_tick", "kymo::opsy::g_ready"],
            ["kymo::end_of<app::(anonymous namespace)::sampling>"],
        );
        assert_eq!(
            short.text("condition=app::(anonymous namespace)::g_tick value=0x20000010"),
            "condition=g_tick value=0x20000010"
        );
        assert_eq!(
            short.of_type("kymo::end_of<app::(anonymous namespace)::sampling>"),
            "end_of<sampling>"
        );
        assert_eq!(short.text("kymo::opsy::g_ready  drv::unknown"), "g_ready  drv::unknown");
    }

    /// An event type and the function that emits it, ending the same, are
    /// of two kinds: each keeps its short name.
    #[test]
    fn a_type_and_a_function_ending_the_same_are_short() {
        let short = Short::new(["kymo::opsy::hooks<trace>::task_ready"], ["kymo::opsy::task_ready"]);
        assert_eq!(short.of_type("kymo::opsy::task_ready"), "task_ready");
        assert_eq!(short.of("kymo::opsy::hooks<trace>::task_ready"), "task_ready");
    }

    /// A handler's interrupt, after its name, keeps the namespaces it shares
    /// with the other subjects.
    #[test]
    fn a_handler_named_with_its_interrupt_shares_the_namespaces() {
        assert_eq!(
            names(&[
                &[("app::(anonymous namespace)::g_logger", 1)],
                &[("app::(anonymous namespace)::timer_isr (IRQ45)", 2)],
            ]),
            [vec!["g_logger"], vec!["timer_isr (IRQ45)"]]
        );
    }

    /// A type shows its last component, without the anonymous namespaces.
    #[test]
    fn a_type_shows_its_last_component() {
        assert_eq!(
            types(&["kymo::opsy::task_started", "app::(anonymous namespace)::sample", "tick"]),
            ["task_started", "sample", "tick"]
        );
    }

    /// Types alike in their last component take scopes until they differ;
    /// the others keep theirs alone.
    #[test]
    fn types_alike_take_scopes_until_they_differ() {
        assert_eq!(
            types(&[
                "app::sensors::sample_ready",
                "app::comms::sample_ready",
                "kymo::opsy::task_ready"
            ]),
            ["sensors::sample_ready", "comms::sample_ready", "task_ready"]
        );
        assert_eq!(
            types(&["a::x::io::done", "b::x::io::done", "c::y::done"]),
            ["a::x::io::done", "b::x::io::done", "y::done"]
        );
    }

    /// Types alike in full, as two translation units' anonymous namespaces
    /// give, are one name: no scope tells them apart.
    #[test]
    fn types_alike_in_full_are_one_name() {
        assert_eq!(
            types(&[
                "app::(anonymous namespace)::sample",
                "app::(anonymous namespace)::sample",
                "tick"
            ]),
            ["sample", "sample", "tick"]
        );
    }

    /// A `::` inside template arguments is no scope of the type; the names
    /// inside are short too.
    #[test]
    fn template_arguments_are_no_scope_of_a_type() {
        assert_eq!(
            types(&["app::event<app::x>", "app::other", "app::x"]),
            ["event<x>", "other", "x"]
        );
    }

    /// A `::` inside template arguments or a parameter list is no namespace:
    /// a name that takes its scopes takes the template or the function whole.
    #[test]
    fn template_arguments_are_no_namespace() {
        assert_eq!(
            names_with(
                &[&[("app::pool<app::x, 4>::slot", 1), ("app::b", 2)]],
                &["app::x", "app::queue::slot"]
            ),
            [vec!["pool<x, 4>::slot", "b"]]
        );
        assert_eq!(
            names_with(&[&[("app::f(app::x)::s", 1), ("app::b", 2)]], &["app::x", "app::g::s"]),
            [vec!["f(x)::s", "b"]]
        );
        assert_eq!(names_with(&[&[("app::f(app::x)::s", 1)]], &["app::x"]), [vec!["s"]]);
    }

    /// Subjects group by namespace, a global name first, a namespace's own
    /// members before its nested namespaces', the anonymous ones left out;
    /// within one by name, then by address.
    #[test]
    fn subjects_group_by_namespace() {
        let subjects: Vec<Subject> = [
            ("drv::spi::g_bus", 1),
            ("app::(anonymous namespace)::g_tick", 2),
            ("app::sub::g_a", 3),
            ("g_global", 4),
            ("app::g_z", 0x30),
            ("drv::g_dma", 6),
            ("app::(anonymous namespace)::g_z", 0x10),
            ("app::g_b", 8),
            ("app::z_last", 9),
        ]
        .iter()
        .map(|&(name, address)| subject(name, address))
        .collect();
        let order: Vec<(&str, u64)> = by_namespace(&subjects)
            .into_iter()
            .map(|n| (subjects[n].name.as_str(), subjects[n].address))
            .collect();
        assert_eq!(
            order,
            [
                ("g_global", 4),
                ("app::g_b", 8),
                ("app::(anonymous namespace)::g_tick", 2),
                ("app::(anonymous namespace)::g_z", 0x10),
                ("app::g_z", 0x30),
                ("app::z_last", 9),
                ("app::sub::g_a", 3),
                ("drv::g_dma", 6),
                ("drv::spi::g_bus", 1),
            ]
        );
    }

    /// A namespace is the scopes but the last, without the anonymous ones;
    /// a name without one, or an address, is in the global namespace.
    #[test]
    fn a_namespace_is_the_scopes_but_the_last() {
        assert_eq!(
            namespace("app::sensors::(anonymous namespace)::g_sampler"),
            "app::sensors"
        );
        assert_eq!(namespace("app::sensors::timer_isr (IRQ45)"), "app::sensors");
        assert_eq!(namespace("app::pool<drv::x>::slot"), "app::pool<drv::x>");
        assert_eq!(namespace("(anonymous namespace)::g_x"), "");
        assert_eq!(namespace("g_console"), "");
        assert_eq!(namespace("0x20000010"), "");
    }

    /// Names alike once shortened, as statics of two translation units in
    /// anonymous namespaces, take their address.
    #[test]
    fn names_alike_take_their_address() {
        assert_eq!(
            names(&[&[
                ("app::(anonymous namespace)::g_mutex", 0x2000_0010),
                ("app::(anonymous namespace)::g_mutex", 0x2000_0400),
                ("app::g_other", 0x2000_0800),
            ]]),
            [vec!["g_mutex @0x20000010", "g_mutex @0x20000400", "g_other"]]
        );
    }
}
