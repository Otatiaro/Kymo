//! The catalogue of event types, read from the target's ELF: each type id the
//! linker assigned, the type it stands for, and that type's layout from the
//! DWARF; and every trace ring, each static object of type
//! `kymo::ring<Slots, Clock>`, a variable or a data member of one, its layout
//! checked against wire.rs.
//! Nothing about an event is known to the host in advance.
//!
//! A type id is the offset of a symbol `kymo::detail::type_key<Event>::name.kymo_id`
//! in `.kymo.ids` (target/include/kymo/type_id.hpp). The DWARF has no trace of
//! the key, so the type is found by name: the symbol is demangled, and the
//! structure of the same qualified name is looked up in the debug info.

use crate::code::Code;
use crate::interrupts::Interrupts;
use crate::lines::Lines;
use crate::symbols::{Numeric, Symbols};
use crate::target::Result;
use crate::text::{self, Text};
use crate::values::Reading;
use crate::wire;
use gimli::{AttributeValue, DebugInfoOffset, DwAte, EndianSlice, Operation, RunTimeEndian, UnitOffset};
use object::{Object, ObjectSection, ObjectSymbol};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const ID_SUFFIX: &str = ".kymo_id";
const KEY_PREFIX: &str = "kymo::detail::type_key<";
/// What it was up to Kymo 0.3.
const OLD_KEY_PREFIX: &str = "kymo::anchor<";
const KEY_SUFFIX: &str = ">::name";
const RING_PREFIX: &str = "kymo::ring<";

/// A type as the DWARF describes it: how it reads in C++, its size when it
/// has one, and what its bytes hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Type {
    pub name: String,
    pub size: Option<u32>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An integer, a character, a boolean or a floating-point number.
    Base(DwAte),
    /// An enumeration: its enumerators, by value.
    Enum(Vec<(i64, String)>),
    Pointer(Pointee),
    /// An array, by the length of each dimension.
    Array(Box<Type>, Vec<u32>),
    /// A `std::chrono::duration`, or a `time_point` by its duration since its
    /// clock's epoch: the count's type, and the seconds one count lasts as a
    /// ratio, numerator then denominator.
    Duration(Box<Type>, u64, u64),
    /// A structure, a class or a union: its data members.
    Record(Vec<Field>),
    /// No value to read: void, a function, or the structure behind a pointer.
    Opaque,
}

/// What a pointer points at, qualifiers and typedefs set aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pointee {
    Function,
    /// A structure, a class or a union, by qualified name.
    Record(String),
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub offset: u32,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: u16,
    pub name: String,
    pub size: u32,
    pub fields: Vec<Field>,
    /// The text the type declares, `kymo_text` (text.rs).
    pub text: Option<Text>,
}

/// The member of a duration's begin that holds the event it is of.
const DURATION_EVENT: &str = "event";
/// The member of a keyed duration's begin and end that holds its key.
pub(crate) const DURATION_KEY: &str = "kymo_key";

/// An edge of a duration: an event of type `kymo::begin_of<Event>`,
/// `kymo::end_of<Event>`, or their keyed variants (target/include/kymo/kymo.hpp).
/// A begin's fields are its key, if any, then those of the event it is of,
/// and its text that event's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Duration {
    /// The qualified name of the event the duration is of.
    pub of: String,
    pub begins: bool,
    pub(crate) keyed: bool,
}

impl Duration {
    /// The duration an event type named `name` is an edge of, if it is one.
    pub fn of(name: &str) -> Option<Self> {
        const EDGES: [(&str, bool, bool); 4] = [
            ("kymo::begin_of<", true, false),
            ("kymo::end_of<", false, false),
            ("kymo::keyed_begin_of<", true, true),
            ("kymo::keyed_end_of<", false, true),
        ];
        EDGES.iter().find_map(|&(prefix, begins, keyed)| {
            let of = name.strip_prefix(prefix)?.strip_suffix('>')?.trim_end();
            Some(Self {
                of: of.to_owned(),
                begins,
                keyed,
            })
        })
    }
}

/// A static object of type `kymo::ring<Slots, Clock>`, a variable, `app::ring`,
/// or a member of one, `app::box.events`, its clock whatever it is, laid out as
/// wire.rs says: a power of two of slots, at least two, whole in 32-bit
/// addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ring {
    name: String,
    address: u32,
    slots: u32,
}

impl Ring {
    pub fn new(name: String, address: u64, slots: u32) -> Result<Self> {
        if slots < 2 || !slots.is_power_of_two() {
            return Err(format!("{name}: a ring of {slots} slots, not a power of two from 2 up").into());
        }
        // An address past 32 bits is refused below.
        let ring = Self {
            name,
            address: u32::try_from(address).unwrap_or(u32::MAX),
            slots,
        };
        if address.saturating_add(ring.size()) > 1 << 32 {
            return Err(format!(
                "{}: a ring of {slots} slots at {address:#x} goes past 32-bit addresses",
                ring.name
            )
            .into());
        }
        Ok(ring)
    }

    /// The object's qualified name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn address(&self) -> u32 {
        self.address
    }

    pub fn slots(&self) -> u32 {
        self.slots
    }
}

pub struct Catalogue {
    /// Every event type of the image, by id.
    pub events: BTreeMap<u16, Event>,
    /// The trace rings of the image, by name.
    pub rings: Vec<Ring>,
    /// The functions and static objects pointer fields are named by.
    pub symbols: Symbols,
    /// The device interrupts the DWARF names (interrupts.rs).
    pub interrupts: Interrupts,
    /// The source line of each code address.
    pub lines: Lines,
    /// The image's code.
    pub code: Code,
    /// What the image seems to lack, for the user to read: it decodes all the same.
    pub warnings: Vec<String>,
}

/// The enumeration of IRQ numbers, SvdGenerator's and CMSIS's (interrupts.rs).
const IRQN_TYPE: &str = "IRQn_Type";

/// The namespace of the OpSy adapter's events (target/opsy).
const OPSY_ADAPTER: &str = "kymo::opsy::";

/// The warning for an image that runs OpSy and traces none of its events.
const OPSY_UNHOOKED: &str = "the image runs OpSy without Kymo's hooks, so no kernel event is traced: \
                             declare `class hooks : public kymo::opsy::hooks<trace> {};` in namespace opsy, \
                             in an opsy_hooks.hpp on the include path (target/opsy/include/kymo/opsy/hooks.hpp)";

/// Whether the image holds code of OpSy's: a symbol in namespace `opsy`.
fn runs_opsy(file: &object::File) -> bool {
    file.symbols().any(|symbol| {
        symbol
            .name()
            .is_ok_and(|name| name.starts_with("_ZN4opsy") || name.starts_with("_ZNK4opsy"))
    })
}

/// The catalogue of the image at `path`, the interrupts its DWARF does not
/// name named by the SVD file `svd`.
pub fn read_with_svd(path: &Path, svd: Option<&Path>) -> Result<Catalogue> {
    let data = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    parse_with_svd(&data, &path.display().to_string(), svd)
}

/// The catalogue of the image `data`, called `name` in errors, the
/// interrupts its DWARF does not name named by the SVD file `svd`.
pub fn parse_with_svd(data: &[u8], name: &str, svd: Option<&Path>) -> Result<Catalogue> {
    let mut catalogue = parse(data, name)?;
    if let Some(svd) = svd {
        catalogue.interrupts = catalogue.interrupts.or(&Interrupts::from_svd(svd)?);
    }
    Ok(catalogue)
}

/// The catalogue of the image `data`, called `image` in errors.
pub fn parse(data: &[u8], image: &str) -> Result<Catalogue> {
    let file = object::File::parse(data).map_err(|error| format!("{image}: {error}"))?;
    let ids = type_ids(&file)?;
    let mut warnings = Vec::new();
    if runs_opsy(&file) && !ids.values().any(|name| name.starts_with(OPSY_ADAPTER)) {
        warnings.push(OPSY_UNHOOKED.to_owned());
    }
    if ids.is_empty() {
        let hints = warnings
            .iter()
            .map(|warning| format!("; {warning}"))
            .collect::<String>();
        return Err(format!("{image}: no event type ids (.kymo.ids){hints}").into());
    }
    let durations: Vec<Duration> = ids.values().filter_map(|name| Duration::of(name)).collect();
    let wanted = ids
        .values()
        .map(String::as_str)
        .chain(durations.iter().map(|duration| duration.of.as_str()))
        .collect();
    let debug = debug_info(&file, wanted)?;
    let layout = |name: &str, id: u16| {
        debug.layouts.get(name).cloned().ok_or_else(|| {
            format!(
                "{name} (id {id}): no structure of that name in the DWARF \
                 (an image built without -g, or a class template, whose arguments \
                 the DWARF spells its own way)"
            )
        })
    };
    let mut refused = Vec::new();
    let events = ids
        .into_iter()
        .map(|(id, name)| {
            let (size, mut fields, mut template) = layout(&name, id)?;
            if let Some(duration) = Duration::of(&name)
                && duration.begins
            {
                // The fields of the event the duration is of, where they lie
                // in the begin, after its key; and that event's text.
                let event = fields
                    .iter()
                    .find(|field| field.name == DURATION_EVENT)
                    .map(|field| field.offset)
                    .ok_or_else(|| format!("{name}: no member {DURATION_EVENT}"))?;
                let (_, inner, text) = layout(&duration.of, id)?;
                fields.retain(|field| field.name != DURATION_EVENT);
                for field in inner {
                    let offset = event
                        .checked_add(field.offset)
                        .ok_or_else(|| format!("{name}: {} lies past 32 bits", field.name))?;
                    fields.push(Field { offset, ..field });
                }
                template = text;
            }
            // A text that does not suit the fields is warned of, and the event
            // written by its fields: the image stays readable, and `kymo
            // events` refuses it (refused_texts).
            let text = match template.map(|template| Text::parse(&template, &fields)).transpose() {
                Ok(text) => text,
                Err(error) => {
                    refused.push(format!("{name}: {}: {error}", text::MEMBER));
                    None
                }
            };
            Ok((
                id,
                Event {
                    id,
                    name,
                    size,
                    fields,
                    text,
                },
            ))
        })
        .collect::<Result<_>>()?;
    warnings.extend(refused);
    let interrupts = match debug.irq_enumerations.as_slice() {
        [enumerators] => Interrupts::from_enumerators(enumerators),
        [] => Interrupts::default(),
        _ => {
            warnings.push(format!(
                "the DWARF has {} different {IRQN_TYPE}: none names the interrupts",
                debug.irq_enumerations.len()
            ));
            Interrupts::default()
        }
    };
    Ok(Catalogue {
        events,
        rings: debug.rings,
        symbols: Symbols::read(&file, &debug.bases, debug.numbers),
        interrupts,
        lines: debug.lines,
        code: Code::read(&file),
        warnings,
    })
}

impl Catalogue {
    /// The warnings of texts that do not suit their events' fields: those
    /// events are written by their fields, and `kymo events` refuses the image.
    pub fn refused_texts(&self) -> impl Iterator<Item = &String> {
        let member = format!(": {}: ", text::MEMBER);
        self.warnings.iter().filter(move |warning| warning.contains(&member))
    }

    /// The ring named `channel`, or else the image's only ring.
    pub fn ring(&self, channel: Option<&str>) -> Result<&Ring> {
        let names = || {
            self.rings
                .iter()
                .map(|ring| ring.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (channel, self.rings.as_slice()) {
            (_, []) => Err("the image has no kymo::ring".into()),
            (None, [ring]) => Ok(ring),
            (None, _) => Err(format!("the image has several rings, choose one with --channel: {}", names()).into()),
            (Some(channel), rings) => rings
                .iter()
                .find(|ring| ring.name == channel)
                .ok_or_else(|| format!("the image has no ring {channel}; its rings: {}", names()).into()),
        }
    }
}

/// The qualified name of the type behind each id.
fn type_ids(file: &object::File) -> Result<BTreeMap<u16, String>> {
    let Some(section) = file.section_by_name(".kymo.ids") else {
        return Ok(BTreeMap::new());
    };
    let index = section.index();
    let mut ids = BTreeMap::new();
    for symbol in file.symbols() {
        if symbol.section_index() != Some(index) {
            continue;
        }
        let Some(mangled) = symbol.name()?.strip_suffix(ID_SUFFIX) else {
            continue;
        };
        let demangled = cpp_demangle::Symbol::new(mangled)
            .map_err(|error| format!("{mangled}: {error}"))?
            .demangle()
            .map_err(|error| format!("{mangled}: {error}"))?;
        let name = keyed_type(&demangled)?;
        let id = u16::try_from(symbol.address() - section.address())?;
        if let Some(other) = ids.insert(id, name.to_owned()) {
            return Err(format!("id {id} names both {other} and {name}").into());
        }
    }
    Ok(ids)
}

/// The type a demangled id symbol names.
fn keyed_type(demangled: &str) -> Result<&str> {
    // The demangler closes a template within a template with "> >", as the
    // DWARF does, leaving a space before the key's ">".
    let name = demangled
        .strip_prefix(KEY_PREFIX)
        .and_then(|rest| rest.strip_suffix(KEY_SUFFIX))
        .map(str::trim_end);
    match name {
        Some(name) => Ok(name),
        None if demangled.starts_with(OLD_KEY_PREFIX) => {
            Err("the image was built with Kymo 0.3 or earlier: read it, or its capture, with kymo 0.3.0".into())
        }
        None => Err(format!("{demangled}: not a kymo::detail::type_key").into()),
    }
}

type Slice<'a> = EndianSlice<'a, RunTimeEndian>;
/// A structure's size, its data members, and the text it declares.
type Layout = (u32, Vec<Field>, Option<String>);

type Unit<'a> = gimli::Unit<Slice<'a>>;
type Names = HashMap<DebugInfoOffset, String>;

struct DebugInfo {
    layouts: BTreeMap<String, Layout>,
    rings: Vec<Ring>,
    /// The base class subobjects of each static object, by address.
    bases: BTreeMap<u64, Vec<(u64, String)>>,
    /// Each static variable of a numeric type, and each numeric data member
    /// of a static object, by address.
    numbers: BTreeMap<u64, Numeric>,
    /// The enumerators of each different `IRQn_Type`.
    irq_enumerations: Vec<Vec<(i64, String)>>,
    lines: Lines,
}

/// The layout of each structure named in `wanted`, the same in every unit
/// that defines it, the rings, and the base classes of static objects.
fn debug_info(file: &object::File, wanted: Vec<&str>) -> Result<DebugInfo> {
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let sections = gimli::DwarfSections::load(|id| -> Result<Cow<[u8]>> {
        Ok(match file.section_by_name(id.name()) {
            Some(section) => section.uncompressed_data()?,
            None => Cow::Borrowed(&[]),
        })
    })?;
    let dwarf = sections.borrow(|section| EndianSlice::new(section, endian));

    let mut units = Vec::new();
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        units.push(dwarf.unit(header)?);
    }

    // Every structure, class and union by qualified name, the units that
    // define each, every static variable by address, and every variable by
    // qualified name.
    let mut names = Names::new();
    let mut definitions: BTreeMap<String, Vec<DebugInfoOffset>> = BTreeMap::new();
    let mut variables = Vec::new();
    let mut variable_names = Names::new();
    let mut irq_enumerations: Vec<Vec<(i64, String)>> = Vec::new();
    for unit in &units {
        let mut scope: Vec<(isize, String)> = Vec::new();
        let mut entries = unit.entries();
        while let Some(entry) = entries.next_dfs()? {
            let depth = entry.depth();
            while scope.last().is_some_and(|(level, _)| *level >= depth) {
                scope.pop();
            }
            let tag = entry.tag();
            if matches!(tag, gimli::DW_TAG_enumeration_type | gimli::DW_TAG_typedef)
                && entry.attr(gimli::DW_AT_declaration).is_none()
                && let Some(value) = entry.attr_value(gimli::DW_AT_name)
                && dwarf.attr_string(unit, value)?.slice() == IRQN_TYPE.as_bytes()
                && let Kind::Enum(enumerators) = describe(&dwarf, unit, &Names::new(), entry.offset(), true)?.kind
                && !irq_enumerations.contains(&enumerators)
            {
                irq_enumerations.push(enumerators);
            }
            let scoping = matches!(
                tag,
                gimli::DW_TAG_namespace
                    | gimli::DW_TAG_structure_type
                    | gimli::DW_TAG_class_type
                    | gimli::DW_TAG_union_type
            );
            if !scoping && tag != gimli::DW_TAG_variable {
                continue;
            }
            let global = global(unit, entry.offset())?;
            let name = match entry.attr_value(gimli::DW_AT_name) {
                Some(value) => Some(dwarf.attr_string(unit, value)?.to_string_lossy().into_owned()),
                None if tag == gimli::DW_TAG_namespace => Some("(anonymous namespace)".to_owned()),
                None => None,
            };
            let qualified = name.as_ref().map(|name| {
                scope
                    .iter()
                    .map(|(_, part)| part.as_str())
                    .chain([name.as_str()])
                    .collect::<Vec<_>>()
                    .join("::")
            });
            if tag == gimli::DW_TAG_variable {
                if let Some(address) = static_address(&dwarf, unit, entry)? {
                    variables.push((address, global));
                }
                if let Some(qualified) = qualified {
                    variable_names.insert(global, qualified);
                }
                continue;
            }
            let (Some(name), Some(qualified)) = (name, qualified) else {
                continue;
            };
            scope.push((depth, name));
            if tag == gimli::DW_TAG_namespace {
                continue;
            }
            if entry.attr(gimli::DW_AT_declaration).is_none() {
                definitions.entry(qualified.clone()).or_default().push(global);
            }
            names.insert(global, qualified);
        }
    }

    let mut layouts: BTreeMap<String, Layout> = BTreeMap::new();
    for name in wanted {
        for &die in definitions.get(name).into_iter().flatten() {
            let (unit, offset) = locate(&units, die)?;
            if !matches!(
                unit.entry(offset)?.tag(),
                gimli::DW_TAG_structure_type | gimli::DW_TAG_class_type
            ) {
                continue;
            }
            let layout = record(&dwarf, unit, &names, offset)?;
            match layouts.get(name) {
                Some(previous) if *previous != layout => {
                    return Err(format!("{name} has two layouts in the DWARF").into());
                }
                Some(_) => {}
                None => {
                    layouts.insert(name.to_owned(), layout);
                }
            }
        }
    }

    let at_zero: Vec<&str> = file
        .symbols()
        .filter(|symbol| symbol.kind() == object::SymbolKind::Data && symbol.address() == 0)
        .filter_map(|symbol| symbol.name().ok())
        .collect();
    let mut bases = BTreeMap::new();
    let mut numbers = BTreeMap::new();
    let mut rings: Vec<Ring> = Vec::new();
    for (address, variable) in variables {
        // The linker moves to 0 the variables it removes (--gc-sections),
        // where memory may start: one that is there has its symbol.
        if address == 0
            && !variable_name(&units, &variable_names, variable)?
                .is_some_and(|name| at_zero.iter().any(|symbol| is_symbol_of(symbol, &name)))
        {
            continue;
        }
        let Some(ty) = variable_type(&units, variable)? else {
            continue;
        };
        let ty = strip(&units, ty)?;
        if let Some(name) = names.get(&ty) {
            let mut found = Vec::new();
            base_classes(&units, &names, &definitions, name, 0, &mut found)?;
            if !found.is_empty() {
                bases.insert(address, found);
            }
        }
        for (offset, path, part) in parts_of(&dwarf, &units, &names, &definitions, ty)? {
            let at = address + offset;
            match part {
                Part::Number(reading) => {
                    let member = (!path.is_empty()).then_some((address, path));
                    numbers.entry(at).or_insert(Numeric { reading, member });
                }
                // An object is described by each unit that defines it.
                Part::Ring(_) if rings.iter().any(|ring| u64::from(ring.address) == at) => {}
                Part::Ring(ty) => {
                    let object = variable_name(&units, &variable_names, variable)?
                        .ok_or_else(|| format!("a kymo::ring at {at:#x} in an object without a name"))?;
                    let (unit, offset) = locate(&units, ty)?;
                    rings.push(ring_layout(&dwarf, unit, offset, joined(object, &path), at)?);
                }
            }
        }
    }
    rings.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(DebugInfo {
        layouts,
        rings,
        bases,
        numbers,
        irq_enumerations,
        lines: Lines::read(&dwarf, &units)?,
    })
}

fn global(unit: &Unit, offset: UnitOffset) -> Result<DebugInfoOffset> {
    offset
        .to_debug_info_offset(&unit.header)
        .ok_or_else(|| "a DWARF entry outside .debug_info".into())
}

/// The unit that holds the entry at `offset`, and its offset in that unit.
fn locate<'a, 'b>(units: &'b [Unit<'a>], offset: DebugInfoOffset) -> Result<(&'b Unit<'a>, UnitOffset)> {
    units
        .iter()
        .find_map(|unit| offset.to_unit_offset(&unit.header).map(|local| (unit, local)))
        .ok_or_else(|| format!("no DWARF unit holds the entry at {:#x}", offset.0).into())
}

/// The entry an attribute refers to, in its own unit or in another.
fn reference(unit: &Unit, value: AttributeValue<Slice>) -> Result<Option<DebugInfoOffset>> {
    Ok(match value {
        AttributeValue::UnitRef(offset) => Some(global(unit, offset)?),
        AttributeValue::DebugInfoRef(offset) => Some(offset),
        _ => None,
    })
}

/// The address of a variable that has one fixed address: a static object.
fn static_address(
    dwarf: &gimli::Dwarf<Slice>,
    unit: &Unit,
    entry: &gimli::DebuggingInformationEntry<Slice>,
) -> Result<Option<u64>> {
    let Some(AttributeValue::Exprloc(expression)) = entry.attr_value(gimli::DW_AT_location) else {
        return Ok(None);
    };
    let mut operations = expression.operations(unit.encoding());
    Ok(match (operations.next()?, operations.next()?) {
        (Some(Operation::Address { address }), None) => Some(address),
        (Some(Operation::AddressIndex { index }), None) => Some(dwarf.address(unit, index)?),
        _ => None,
    })
}

/// The type of the variable at `offset`. A variable defined apart from its
/// declaration, or emitted again by link-time optimisation, carries no type
/// but refers to the entry that has it.
fn variable_type(units: &[Unit], mut offset: DebugInfoOffset) -> Result<Option<DebugInfoOffset>> {
    for _ in 0..8 {
        let (unit, local) = locate(units, offset)?;
        let entry = unit.entry(local)?;
        if let Some(value) = entry.attr_value(gimli::DW_AT_type) {
            return reference(unit, value);
        }
        let origin = entry
            .attr_value(gimli::DW_AT_abstract_origin)
            .or_else(|| entry.attr_value(gimli::DW_AT_specification));
        match origin {
            Some(value) => match reference(unit, value)? {
                Some(next) => offset = next,
                None => return Ok(None),
            },
            None => return Ok(None),
        }
    }
    Ok(None)
}

/// The qualified name of the variable at `offset`, given by the entry that
/// declares it when the one that defines it has none.
fn variable_name(units: &[Unit], variable_names: &Names, mut offset: DebugInfoOffset) -> Result<Option<String>> {
    for _ in 0..8 {
        if let Some(name) = variable_names.get(&offset) {
            return Ok(Some(name.clone()));
        }
        let (unit, local) = locate(units, offset)?;
        let entry = unit.entry(local)?;
        let origin = entry
            .attr_value(gimli::DW_AT_abstract_origin)
            .or_else(|| entry.attr_value(gimli::DW_AT_specification));
        match origin.map(|value| reference(unit, value)).transpose()?.flatten() {
            Some(next) => offset = next,
            None => return Ok(None),
        }
    }
    Ok(None)
}

/// Whether `symbol` is that of the variable `name`, qualified: its own name,
/// mangled after its length, or as it is outside a namespace, before the
/// suffix the compiler may add (`.lto_priv.0`).
fn is_symbol_of(symbol: &str, name: &str) -> bool {
    let own = name.rsplit("::").next().unwrap_or(name);
    symbol.split('.').next() == Some(own) || symbol.contains(&format!("{}{own}", own.len()))
}

/// The type at `offset` with its qualifiers and typedefs removed.
fn strip(units: &[Unit], mut offset: DebugInfoOffset) -> Result<DebugInfoOffset> {
    loop {
        let (unit, local) = locate(units, offset)?;
        let entry = unit.entry(local)?;
        if !matches!(
            entry.tag(),
            gimli::DW_TAG_typedef | gimli::DW_TAG_const_type | gimli::DW_TAG_volatile_type
        ) {
            return Ok(offset);
        }
        match entry.attr_value(gimli::DW_AT_type) {
            Some(value) => match reference(unit, value)? {
                Some(next) => offset = next,
                None => return Ok(offset),
            },
            None => return Ok(offset),
        }
    }
}

/// The base classes of the class `name`, by offset from `at` and qualified
/// name, bases of bases included, as one definition of the class gives them.
fn base_classes(
    units: &[Unit],
    names: &Names,
    definitions: &BTreeMap<String, Vec<DebugInfoOffset>>,
    name: &str,
    at: u64,
    found: &mut Vec<(u64, String)>,
) -> Result<()> {
    let Some(&definition) = definitions.get(name).and_then(|list| list.first()) else {
        return Ok(());
    };
    let (unit, local) = locate(units, definition)?;
    let mut tree = unit.entries_tree(Some(local))?;
    let mut children = tree.root()?.children();
    let mut direct = Vec::new();
    while let Some(child) = children.next()? {
        let entry = child.entry();
        if entry.tag() != gimli::DW_TAG_inheritance {
            continue;
        }
        // A virtual base has no fixed offset.
        let Some(offset) = entry
            .attr_value(gimli::DW_AT_data_member_location)
            .map_or(Some(0), |value| value.udata_value())
        else {
            continue;
        };
        let Some(base) = entry.attr_value(gimli::DW_AT_type) else {
            continue;
        };
        if let Some(base) = reference(unit, base)? {
            direct.push((at + offset, base));
        }
    }
    for (offset, base) in direct {
        let Some(base) = names.get(&strip(units, base)?) else {
            continue;
        };
        found.push((offset, base.clone()));
        base_classes(units, names, definitions, base, offset, found)?;
    }
    Ok(())
}

/// What the host reads in a static object: a number, which a comparator may
/// watch, or a ring, by its type.
enum Part {
    Number(Reading),
    Ring(DebugInfoOffset),
}

/// The numbers and the rings in an object of the type `ty`, qualifiers and
/// typedefs removed: each by its offset and its path, `inner.member`, empty
/// for the object itself. A base class's members are the object's. Arrays,
/// unions, bit-fields and virtual bases are left out, and what a ring holds is
/// its own.
fn parts_of(
    dwarf: &gimli::Dwarf<Slice>,
    units: &[Unit],
    names: &Names,
    definitions: &BTreeMap<String, Vec<DebugInfoOffset>>,
    ty: DebugInfoOffset,
) -> Result<Vec<(u64, String, Part)>> {
    // A type declared here is defined elsewhere, under the same name.
    let (unit, local) = locate(units, ty)?;
    let ty = match unit.entry(local)?.attr(gimli::DW_AT_declaration) {
        Some(_) => match names.get(&ty).and_then(|name| definitions.get(name)?.first()) {
            Some(&definition) => definition,
            None => return Ok(Vec::new()),
        },
        None => ty,
    };
    let (unit, local) = locate(units, ty)?;
    match unit.entry(local)?.tag() {
        gimli::DW_TAG_base_type => {
            let reading = Reading::of(&describe(dwarf, unit, names, local, true)?);
            let number = reading.map(|reading| (0, String::new(), Part::Number(reading)));
            return Ok(number.into_iter().collect());
        }
        gimli::DW_TAG_structure_type | gimli::DW_TAG_class_type => {}
        _ => return Ok(Vec::new()),
    }
    if names.get(&ty).is_some_and(|name| name.starts_with(RING_PREFIX)) {
        return Ok(vec![(0, String::new(), Part::Ring(ty))]);
    }
    let mut found = Vec::new();
    let mut tree = unit.entries_tree(Some(local))?;
    let mut children = tree.root()?.children();
    while let Some(child) = children.next()? {
        let entry = child.entry();
        let member = match entry.tag() {
            gimli::DW_TAG_inheritance => String::new(),
            gimli::DW_TAG_member
                if entry.attr(gimli::DW_AT_declaration).is_none() && entry.attr(gimli::DW_AT_bit_size).is_none() =>
            {
                let Some(name) = entry.attr_value(gimli::DW_AT_name) else {
                    continue;
                };
                dwarf.attr_string(unit, name)?.to_string_lossy().into_owned()
            }
            _ => continue,
        };
        // A virtual base, or a member at no fixed offset, is left out.
        let offset = entry
            .attr_value(gimli::DW_AT_data_member_location)
            .map_or(Some(0), |value| value.udata_value());
        let (Some(offset), Some(ty)) = (offset, entry.attr_value(gimli::DW_AT_type)) else {
            continue;
        };
        if let Some(ty) = reference(unit, ty)? {
            let ty = strip(units, ty)?;
            for (at, path, part) in parts_of(dwarf, units, names, definitions, ty)? {
                found.push((offset + at, joined(member.clone(), &path), part));
            }
        }
    }
    Ok(found)
}

/// `object.path`, or the one that is not empty.
fn joined(object: String, path: &str) -> String {
    match (object.is_empty(), path.is_empty()) {
        (true, _) => path.to_owned(),
        (_, true) => object,
        _ => format!("{object}.{path}"),
    }
}

/// The ring `name` at `address`, of the type `kymo::ring<Slots, Clock>` at
/// `offset`: `Slots` read by its name, the clock left aside.
fn ring_layout(
    dwarf: &gimli::Dwarf<Slice>,
    unit: &gimli::Unit<Slice>,
    offset: UnitOffset,
    name: String,
    address: u64,
) -> Result<Ring> {
    let entry = unit.entry(offset)?;
    let size = entry
        .attr_value(gimli::DW_AT_byte_size)
        .and_then(|value| value.udata_value())
        .ok_or_else(|| format!("{name}: its type has no size"))?;
    let mut parameters = BTreeMap::new();
    let mut members = BTreeMap::new();
    let mut tree = unit.entries_tree(Some(offset))?;
    let mut children = tree.root()?.children();
    while let Some(child) = children.next()? {
        let entry = child.entry();
        let Some(name) = entry.attr_value(gimli::DW_AT_name) else {
            continue;
        };
        let name = dwarf.attr_string(unit, name)?.to_string_lossy().into_owned();
        match entry.tag() {
            gimli::DW_TAG_template_value_parameter => {
                if let Some(value) = entry
                    .attr_value(gimli::DW_AT_const_value)
                    .and_then(|value| value.udata_value())
                {
                    parameters.insert(name, value);
                }
            }
            gimli::DW_TAG_member => {
                if let Some(value) = entry
                    .attr_value(gimli::DW_AT_data_member_location)
                    .and_then(|value| value.udata_value())
                {
                    members.insert(name, value);
                }
            }
            _ => {}
        }
    }
    let get = |map: &BTreeMap<String, u64>, wanted: &str| {
        map.get(wanted)
            .copied()
            .ok_or_else(|| format!("{name}: no {wanted} in the DWARF"))
    };
    let slots = u32::try_from(get(&parameters, "Slots")?)?;
    let offsets = [
        get(&members, "write_index")?,
        get(&members, "lapped")?,
        get(&members, "slots")?,
    ];
    let ring = Ring::new(name, address, slots)?;
    check_layout(&ring, offsets, size)?;
    Ok(ring)
}

/// Refuses `ring` if the DWARF does not lay it out as wire.rs says: `offsets`
/// are those of its write index, count of writers lapped and slots.
fn check_layout(ring: &Ring, offsets: [u64; 3], size: u64) -> Result<()> {
    let expected = [wire::WRITE_INDEX_OFFSET, wire::LAPPED_OFFSET, wire::SLOTS_OFFSET].map(u64::from);
    if offsets != expected || size != ring.size() {
        return Err(format!(
            "{}: write_index, lapped and slots at {offsets:?} in {size} bytes, \
             this kymo reads them at {expected:?} in {}",
            ring.name,
            ring.size()
        )
        .into());
    }
    Ok(())
}

/// A size, an offset or a length the DWARF gives: the target's addresses are
/// 32 bits, and so are these.
fn word(value: u64) -> Result<u32> {
    u32::try_from(value).map_err(|_| format!("{value:#x} in the DWARF: past 32 bits").into())
}

/// The length of the array dimension whose last index is `upper`: GCC gives
/// a pointed-to array of no element an `upper` of -1, unsigned in 32 bits.
fn length(upper: u64) -> Result<u32> {
    Ok(word(upper)?.wrapping_add(1))
}

/// The size, the data members and the text of the structure at `offset`.
fn record(dwarf: &gimli::Dwarf<Slice>, unit: &Unit, names: &Names, offset: UnitOffset) -> Result<Layout> {
    let entry = unit.entry(offset)?;
    let size = entry
        .attr_value(gimli::DW_AT_byte_size)
        .and_then(|value| value.udata_value())
        .ok_or("a structure without a size")?;
    let size = word(size)?;
    let mut fields = Vec::new();
    let mut template = None;
    let mut tree = unit.entries_tree(Some(offset))?;
    let mut children = tree.root()?.children();
    while let Some(child) = children.next()? {
        let member = child.entry();
        let is_member = member.tag() == gimli::DW_TAG_member;
        if !is_member && member.tag() != gimli::DW_TAG_variable {
            continue;
        }
        let name = match member.attr_value(gimli::DW_AT_name) {
            Some(value) => dwarf.attr_string(unit, value)?.to_string_lossy().into_owned(),
            None => String::new(),
        };
        // Static members: DW_TAG_variable in DWARF 5, declared members before.
        if !is_member || member.attr(gimli::DW_AT_declaration).is_some() {
            if name == text::MEMBER {
                template = Some(constant_text(member)?);
            }
            continue;
        }
        if member.attr(gimli::DW_AT_bit_size).is_some() {
            return Err(format!("{name}: bit-fields are not supported").into());
        }
        let offset = match member.attr_value(gimli::DW_AT_data_member_location) {
            Some(value) => word(
                value
                    .udata_value()
                    .ok_or_else(|| format!("{name}: offset is not a constant"))?,
            )?,
            None => 0,
        };
        let type_offset = type_of(member)?.ok_or_else(|| format!("{name}: no type"))?;
        let ty = describe(dwarf, unit, names, type_offset, false)?;
        if ty.size.is_none() {
            return Err(format!("{name}: {} has no size", ty.name).into());
        }
        fields.push(Field { name, offset, ty });
    }
    Ok((size, fields, template))
}

/// The value of a `static constexpr char` array member, up to its NUL.
fn constant_text(member: &gimli::DebuggingInformationEntry<Slice>) -> Result<String> {
    let bytes = match member.attr_value(gimli::DW_AT_const_value) {
        Some(AttributeValue::Block(block)) => block.slice(),
        Some(AttributeValue::String(string)) => string.slice(),
        _ => return Err(format!("{}: no value in the DWARF: declare it static constexpr", text::MEMBER).into()),
    };
    let bytes = bytes.split(|&byte| byte == 0).next().unwrap_or_default();
    Ok(std::str::from_utf8(bytes)
        .map_err(|_| format!("{}: not UTF-8", text::MEMBER))?
        .to_owned())
}

fn type_of(entry: &gimli::DebuggingInformationEntry<Slice>) -> Result<Option<UnitOffset>> {
    match entry.attr_value(gimli::DW_AT_type) {
        Some(AttributeValue::UnitRef(offset)) => Ok(Some(offset)),
        Some(_) => Err("a type outside its unit".into()),
        None => Ok(None),
    }
}

fn void() -> Type {
    Type {
        name: "void".to_owned(),
        size: None,
        kind: Kind::Opaque,
    }
}

/// The type at `offset`. Behind a pointer (`shallow`), a structure is named
/// but not opened: it may point back to itself.
fn describe(
    dwarf: &gimli::Dwarf<Slice>,
    unit: &Unit,
    names: &Names,
    offset: UnitOffset,
    shallow: bool,
) -> Result<Type> {
    let entry = unit.entry(offset)?;
    let name = match entry.attr_value(gimli::DW_AT_name) {
        Some(value) => Some(dwarf.attr_string(unit, value)?.to_string_lossy().into_owned()),
        None => None,
    };
    let own_size = entry
        .attr_value(gimli::DW_AT_byte_size)
        .and_then(|value| value.udata_value())
        .map(word)
        .transpose()?;
    let inner = type_of(&entry)?;
    let address_size = u32::from(unit.encoding().address_size);
    let unnamed = || name.clone().unwrap_or_else(|| "<unnamed>".to_owned());
    Ok(match entry.tag() {
        gimli::DW_TAG_const_type | gimli::DW_TAG_volatile_type => {
            let qualifier = if entry.tag() == gimli::DW_TAG_const_type {
                "const"
            } else {
                "volatile"
            };
            let inner = match inner {
                Some(inner) => describe(dwarf, unit, names, inner, shallow)?,
                None => void(),
            };
            Type {
                name: format!("{} {qualifier}", inner.name),
                ..inner
            }
        }
        gimli::DW_TAG_typedef => {
            let inner = describe(dwarf, unit, names, inner.ok_or("a typedef of nothing")?, shallow)?;
            Type {
                name: name.unwrap_or_default(),
                ..inner
            }
        }
        gimli::DW_TAG_pointer_type | gimli::DW_TAG_reference_type | gimli::DW_TAG_rvalue_reference_type => {
            let (pointee, target) = match inner {
                Some(inner) => (
                    describe(dwarf, unit, names, inner, true)?.name,
                    pointee(unit, names, inner)?,
                ),
                None => ("void".to_owned(), Pointee::Other),
            };
            let sigil = match entry.tag() {
                gimli::DW_TAG_pointer_type => "*",
                gimli::DW_TAG_reference_type => "&",
                _ => "&&",
            };
            Type {
                name: format!("{pointee}{sigil}"),
                size: Some(own_size.unwrap_or(address_size)),
                kind: Kind::Pointer(target),
            }
        }
        gimli::DW_TAG_subroutine_type => Type {
            name: "function".to_owned(),
            size: None,
            kind: Kind::Opaque,
        },
        gimli::DW_TAG_array_type => {
            let element = describe(dwarf, unit, names, inner.ok_or("an array of nothing")?, shallow)?;
            let mut lengths = Vec::new();
            let mut known = true;
            let mut tree = unit.entries_tree(Some(offset))?;
            let mut children = tree.root()?.children();
            while let Some(child) = children.next()? {
                let range = child.entry();
                match (
                    range
                        .attr_value(gimli::DW_AT_count)
                        .and_then(|value| value.udata_value()),
                    range
                        .attr_value(gimli::DW_AT_upper_bound)
                        .and_then(|value| value.udata_value()),
                ) {
                    (Some(count), _) => lengths.push(word(count)?),
                    (None, Some(upper)) => lengths.push(length(upper)?),
                    (None, None) => {
                        known = false;
                        lengths.push(0);
                    }
                }
            }
            let dimensions: String = lengths
                .iter()
                .map(|length| if known { format!("[{length}]") } else { "[]".to_owned() })
                .collect();
            let size = element
                .size
                .filter(|_| known)
                .map(|size| {
                    word(
                        lengths
                            .iter()
                            .fold(u64::from(size), |size, &length| size.saturating_mul(u64::from(length))),
                    )
                })
                .transpose()?;
            let kind = if known {
                Kind::Array(Box::new(element.clone()), lengths)
            } else {
                Kind::Opaque
            };
            Type {
                name: format!("{}{dimensions}", element.name),
                size,
                kind,
            }
        }
        gimli::DW_TAG_base_type => {
            let encoding = match entry.attr_value(gimli::DW_AT_encoding) {
                Some(AttributeValue::Encoding(encoding)) => encoding,
                _ => return Err(format!("{}: a base type without an encoding", unnamed()).into()),
            };
            Type {
                name: unnamed(),
                size: own_size,
                kind: Kind::Base(encoding),
            }
        }
        gimli::DW_TAG_enumeration_type => {
            let mut enumerators = Vec::new();
            let mut tree = unit.entries_tree(Some(offset))?;
            let mut children = tree.root()?.children();
            while let Some(child) = children.next()? {
                let enumerator = child.entry();
                if enumerator.tag() != gimli::DW_TAG_enumerator {
                    continue;
                }
                let value = enumerator.attr_value(gimli::DW_AT_const_value);
                let value = value.as_ref().and_then(AttributeValue::sdata_value).or_else(|| {
                    value
                        .as_ref()
                        .and_then(AttributeValue::udata_value)
                        .map(|value| value as i64)
                });
                let label = enumerator.attr_value(gimli::DW_AT_name);
                if let (Some(value), Some(label)) = (value, label) {
                    enumerators.push((value, dwarf.attr_string(unit, label)?.to_string_lossy().into_owned()));
                }
            }
            Type {
                name: unnamed(),
                size: own_size,
                kind: Kind::Enum(enumerators),
            }
        }
        gimli::DW_TAG_structure_type | gimli::DW_TAG_class_type | gimli::DW_TAG_union_type => {
            if shallow || entry.attr(gimli::DW_AT_declaration).is_some() {
                Type {
                    name: unnamed(),
                    size: own_size,
                    kind: Kind::Opaque,
                }
            } else {
                let (size, fields, _) = record(dwarf, unit, names, offset)?;
                let qualified = names.get(&global(unit, offset)?);
                match standard_array(qualified, size, &fields).or_else(|| standard_chrono(qualified, size, &fields)) {
                    Some(kind) => Type {
                        name: qualified.cloned().unwrap_or_else(unnamed),
                        size: Some(size),
                        kind,
                    },
                    None => Type {
                        name: unnamed(),
                        size: Some(size),
                        kind: Kind::Record(fields),
                    },
                }
            }
        }
        _ => Type {
            name: unnamed(),
            size: own_size,
            kind: Kind::Opaque,
        },
    })
}

/// The array a `std::array` of `size` bytes holds, when `fields` are those of
/// one: a single member, `_M_elems` (libstdc++) or `__elems_` (libc++), a C
/// array that fills it. An empty `std::array` holds no C array and stays a
/// structure.
fn standard_array(qualified: Option<&String>, size: u32, fields: &[Field]) -> Option<Kind> {
    if !standard(qualified?)?.starts_with("array<") {
        return None;
    }
    match only_member(size, fields, &["_M_elems", "__elems_"])? {
        kind @ Kind::Array(..) => Some(kind.clone()),
        _ => None,
    }
}

/// The duration a `std::chrono::duration` or `time_point` of `size` bytes
/// reads as, when `fields` are those of one: a single member that fills it,
/// the count, `__r` (libstdc++) or `__rep_` (libc++), an integer; the
/// duration of a time point, `__d` or `__d_`. The period is read from the
/// duration's name, `ratio<1, 1000>` and the like.
fn standard_chrono(qualified: Option<&String>, size: u32, fields: &[Field]) -> Option<Kind> {
    let name = standard(qualified?)?.strip_prefix("chrono::")?;
    if name.starts_with("duration<") {
        let rep = match only_member(size, fields, &["__r", "__rep_"])? {
            Kind::Base(encoding) if *encoding != gimli::DW_ATE_float => &fields[0].ty,
            _ => return None,
        };
        let (num, den) = ratio(name)?;
        Some(Kind::Duration(Box::new(rep.clone()), num, den))
    } else if name.starts_with("time_point<") {
        match only_member(size, fields, &["__d", "__d_"])? {
            kind @ Kind::Duration(..) => Some(kind.clone()),
            _ => None,
        }
    } else {
        None
    }
}

/// The period of a duration named `name`: the first `ratio<num, den>` in it,
/// the literal suffixes a compiler may print (`1000L`) left out.
fn ratio(name: &str) -> Option<(u64, u64)> {
    let (_, args) = name.split_once("ratio<")?;
    let args = &args[..args.find('>')?];
    let number = |text: &str| text.trim().trim_end_matches(['u', 'U', 'l', 'L']).parse::<u64>().ok();
    let (num, den) = match args.split_once(',') {
        Some((num, den)) => (number(num)?, number(den)?),
        None => (number(args)?, 1),
    };
    (num > 0 && den > 0).then_some((num, den))
}

/// A name in namespace `std`, that namespace and libc++'s inline one
/// (`std::__1::array`) left out.
fn standard(qualified: &str) -> Option<&str> {
    let name = qualified.strip_prefix("std::")?;
    Some(match name.split_once("::") {
        Some((inline, rest)) if inline.starts_with("__") => rest,
        _ => name,
    })
}

/// The kind of the single member of a structure of `size` bytes, when it
/// fills it and has one of the `names`.
fn only_member<'a>(size: u32, fields: &'a [Field], names: &[&str]) -> Option<&'a Kind> {
    let [field] = fields else {
        return None;
    };
    let filled = field.offset == 0 && field.ty.size == Some(size);
    (filled && names.contains(&field.name.as_str())).then_some(&field.ty.kind)
}

/// What the type at `offset`, the target of a pointer, is.
fn pointee(unit: &Unit, names: &Names, mut offset: UnitOffset) -> Result<Pointee> {
    loop {
        let entry = unit.entry(offset)?;
        match entry.tag() {
            gimli::DW_TAG_typedef | gimli::DW_TAG_const_type | gimli::DW_TAG_volatile_type => match type_of(&entry)? {
                Some(inner) => offset = inner,
                None => return Ok(Pointee::Other),
            },
            gimli::DW_TAG_subroutine_type => return Ok(Pointee::Function),
            gimli::DW_TAG_structure_type | gimli::DW_TAG_class_type | gimli::DW_TAG_union_type => {
                return Ok(names
                    .get(&global(unit, offset)?)
                    .map_or(Pointee::Other, |name| Pointee::Record(name.clone())));
            }
            _ => return Ok(Pointee::Other),
        }
    }
}

/// The catalogue as `kymo events` prints it: one line per event, then one
/// indented line per field.
pub fn print(catalogue: &Catalogue) {
    for event in catalogue.events.values() {
        println!("event {} {} {}", event.id, event.name, event.size);
        for field in &event.fields {
            let size = field.ty.size.unwrap_or_default();
            println!("  field {} {} {} {}", field.name, field.offset, size, field.ty.name);
        }
        if let Some(text) = &event.text {
            println!("  text {}", text.template);
        }
    }
    for (exception, name) in catalogue.interrupts.iter() {
        println!("interrupt {exception} {name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, ty: Type) -> Field {
        Field {
            name: name.to_owned(),
            offset: 0,
            ty,
        }
    }

    fn base(encoding: gimli::DwAte, size: u32) -> Type {
        Type {
            name: "long long int".to_owned(),
            size: Some(size),
            kind: Kind::Base(encoding),
        }
    }

    #[test]
    fn a_ring_has_a_power_of_two_of_slots_whole_in_32_bit_addresses() {
        let ring = |address, slots| Ring::new("app::ring".to_owned(), address, slots);
        for slots in [0, 1, 3] {
            let refused = ring(0x2000_0000, slots).unwrap_err().to_string();
            assert!(
                refused.contains(&format!("app::ring: a ring of {slots} slots")),
                "{refused}"
            );
        }
        // Two slots after the counters: 40 bytes.
        let last = (1 << 32) - 40;
        assert_eq!(ring(last, 2).unwrap().slots(), 2);
        // The last ring's slots take 2^32 bytes: 0 if counted in 32 bits.
        for (address, slots) in [(last + 4, 2), (1 << 32, 2), (u64::MAX, 2), (0, 1 << 28)] {
            let refused = ring(address, slots).unwrap_err().to_string();
            assert!(refused.contains("past 32-bit addresses"), "{refused}");
        }
    }

    #[test]
    fn a_ring_laid_out_otherwise_is_refused() {
        let ring = Ring::new("app::ring".to_owned(), 0x2000_0000, 2).unwrap();
        assert!(check_layout(&ring, [0, 4, 8], 40).is_ok());
        for (offsets, size) in [([4, 0, 8], 40), ([4, 8, 12], 44), ([0, 4, 16], 48), ([0, 4, 8], 56)] {
            let refused = check_layout(&ring, offsets, size).unwrap_err().to_string();
            assert!(
                refused.contains(&format!(
                    "app::ring: write_index, lapped and slots at {offsets:?} in {size}"
                )),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_variable_is_known_by_its_symbol() {
        for (symbol, name) in [
            ("_ZN3app4ringE", "app::ring"),
            ("_ZN12_GLOBAL__N_14ringE", "(anonymous namespace)::ring"),
            ("_ZZ10test_entryvE4ring.lto_priv.0", "ring"),
            ("ring", "ring"),
            ("ring.0", "ring"),
        ] {
            assert!(is_symbol_of(symbol, name), "{symbol}");
        }
        assert!(!is_symbol_of("ring_vectors", "app::ring"));
        assert!(!is_symbol_of("_ZN3app8own_ringE", "app::ring"));
    }

    #[test]
    fn an_array_bounded_by_minus_one_has_no_element() {
        assert_eq!(length(7).unwrap(), 8);
        assert_eq!(length(0xffff_ffff).unwrap(), 0);
        assert!(length(1 << 32).is_err());
    }

    #[test]
    fn an_image_of_kymo_0_3_is_named_as_such() {
        let of = |symbol| keyed_type(symbol).map_err(|error| error.to_string());
        assert_eq!(of("kymo::detail::type_key<batch>::name"), Ok("batch"));
        assert_eq!(
            of("kymo::detail::type_key<kymo::begin_of<batch> >::name"),
            Ok("kymo::begin_of<batch>")
        );
        assert!(
            of("kymo::anchor<batch>::name")
                .unwrap_err()
                .contains("Kymo 0.3 or earlier")
        );
        assert!(
            of("other<batch>::name")
                .unwrap_err()
                .contains("not a kymo::detail::type_key")
        );
    }

    #[test]
    fn a_period_reads_from_the_ratio_in_the_name() {
        let periods = [
            "duration<long long int, std::ratio<1, 1000> >",
            "duration<long long, std::__1::ratio<1L, 1000000000L> >",
            "duration<int, std::ratio<60> >",
            "duration<int, std::ratio<0, 1> >",
            "duration<int, long>",
        ]
        .map(ratio);
        assert_eq!(
            periods,
            [Some((1, 1_000)), Some((1, 1_000_000_000)), Some((60, 1)), None, None]
        );
    }

    #[test]
    fn a_duration_and_a_time_point_read_as_a_count() {
        let count = base(gimli::DW_ATE_signed, 8);
        let name = |name: &str| Some(name.to_owned());
        let duration = standard_chrono(
            name("std::chrono::duration<long long int, std::ratio<1, 1000> >").as_ref(),
            8,
            &[field("__r", count.clone())],
        );
        assert_eq!(duration, Some(Kind::Duration(Box::new(count.clone()), 1, 1_000)));
        let ty = Type {
            name: "duration".to_owned(),
            size: Some(8),
            kind: duration.unwrap(),
        };
        let point = standard_chrono(
            name("std::__1::chrono::time_point<clock, duration>").as_ref(),
            8,
            &[field("__d_", ty.clone())],
        );
        assert_eq!(point, Some(ty.kind));
        // Not a duration's layout: read as a structure.
        let float = base(gimli::DW_ATE_float, 8);
        let other = [
            (
                "std::chrono::duration<double, std::ratio<1, 1> >",
                8,
                field("__r", float),
            ),
            (
                "std::chrono::duration<long long int, std::ratio<1, 1> >",
                16,
                field("__r", count.clone()),
            ),
            (
                "std::chrono::duration<long long int, std::ratio<1, 1> >",
                8,
                field("ticks", count.clone()),
            ),
            (
                "app::duration<long long int, std::ratio<1, 1> >",
                8,
                field("__r", count),
            ),
        ];
        for (qualified, size, member) in other {
            assert_eq!(
                standard_chrono(name(qualified).as_ref(), size, &[member]),
                None,
                "{qualified}"
            );
        }
    }
}
