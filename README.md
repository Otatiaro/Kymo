# Kymo

An open-source flight recorder for Cortex-M real-time systems: **the target
writes, the ELF describes, the host understands.**

Kymo records what an RTOS does (which task runs and why it woke up,
interrupts, mutexes) with as little intrusion as possible, and turns the
recording into a timeline, statistics and rule checks on the host.

> **Status: early work.** The target library, the OpSy, FreeRTOS and Zephyr adapters,
> recording through a probe, decoding, statistics, rule checks and the timeline
> work; formats still change without notice.

> **Three rules every change answers to:**
>
> 1. **Keep it simple.**
> 2. **Don't repeat yourself.**
> 3. **Easy to use right, hard to use wrong.** The public interface holds what a
>    user needs, never more: state is private, calls made in the wrong order or
>    with wrong values do not compile wherever the type system can say so, and
>    integers are fixed-width types (`std::uint32_t`, `std::int16_t`…), never
>    `unsigned`, `int` or `long`.

## Principles

- **Data flows from the target to the host only.** The host reads the rings
  through the debug port and never touches the application; a channel that
  is not a ring sends its events the way the application chooses (a UART,
  for instance; see [Channels](#channels)). The one word
  meant for the host to write is the control word, which families are recorded
  (`target/include/kymo/control.hpp`); `kymo` does not write it yet, and the
  program sets it with `kymo::enable<family>()`, `kymo::disable<family>()`
  and `kymo::freeze()`. The family is a template argument: a value outside
  `kymo::family` does not compile, and the program cannot pick a family at
  run time.
- **The ELF is the static information.** Each event type is a plain
  `struct` on the target; the host reads its layout from DWARF and names
  tasks, objects and interrupts from symbols. Events carry addresses, not
  names, except where the kernel only knows a name at run time (a FreeRTOS
  task's, in `task_create`; a Zephyr thread's, in `thread_create` and
  `thread_name_set`).
- **Lock-free rings.** The application routes each event family to a
  channel. A ring, the channel the probe reads in memory, is an overwrite
  ring of fixed-size slots, reserved with `LDREX`/`STREX`; interrupts are
  never masked; losses are counted exactly, and a write overrun by a full
  ring lap is reported as suspect. Any other channel makes itself safe from
  preemption its own way.
- **The ring outlives the program.** It is plain RAM: a copy dumped from a
  stopped or crashed target decodes like a recording (`kymo snapshot`), up to
  a reset, whose start-up clears it with the rest of `.bss`.
- **Measured.** Every design choice on the target is judged by its measured
  cost in cycles, flash and RAM; the adapters' cost per kernel path is held
  against a record in CI.

## Requirements and limits

What Kymo needs, and what it does not do yet; each is checked at build time
where it can be.

- **Cores**: ARMv7-M and ARMv8-M Mainline (Cortex-M3, M4, M7, M33). Not
  ARMv6-M (Cortex-M0, M0+): an event's type id is loaded with `MOVW`.
- **Toolchains**: GCC or Clang (armclang among them), C++17 or later: the
  target tests run as C++17 and as C++20. Not IAR: the type ids are GNU inline
  assembly in COMDAT sections. The image is built with `-g`: the host reads the
  events' layouts from its DWARF.
- **One core**: the adapters trace one core; FreeRTOS SMP and Zephyr SMP are
  refused. On a dual-core part, each core is an image and a recording of its
  own.
- **Kernels**: FreeRTOS V11 or later (V11 brought the interrupt and
  scheduler-start trace points; an older kernel is refused), Zephyr, OpSy.
- **The cycle counter runs**: `kymo::enable_cycle_counter()` once, before
  the first event; without it every timestamp reads the same. Reading it
  needs privilege: an unprivileged thread (FreeRTOS-MPU, Zephyr's user mode)
  cannot emit.
- **Sleep**: on some parts (the STM32H5 measured) the probe reads the whole
  bus as zeros while the core sleeps in WFI; the host drops those reads, and
  the adapters keep the core awake while tracing (FreeRTOS with
  `configUSE_TICKLESS_IDLE 0`).
- **A probe on the debug port** while recording: SWD through probe-rs,
  SEGGER's J-Link library or ST's ST-Link library. The probe is Kymo's while
  it records: a debugger is not attached at the same time.

The checks stop a mistake, not an intent. Each of these compiles, on purpose,
and gives up what a check gave:

- specialising `kymo::tracer`: a tracer of one's own makes records and
  writes them to channels without the control word or the checks;
- specialising `kymo::dwt::session<Baud>`: a friend of the session's state,
  it reads and writes it, the guard of `start()` and what the host reads;
- specialising `kymo::dwt::start<TraceClock>(configure)`: it gives a session
  again, or none of the checks;
- a channel's generic `write()` made private, `kymo::tracer` its friend: it
  is given the record in place of the event ([Channels](#channels));
- specialising `kymo::ring`: a friend of `kymo::record`, it makes one and reads
  its bytes where they lie;
- keeping a reference to a `kymo::record`, or its `std::addressof`, past
  `write()`: undefined behaviour, which nothing detects.

The public headers grant no access to test code. Only test translation
units that use an inspector are built with `-fno-access-control`. Do not
use it in an application: it also changes which overloads the tracer sees.

## Quick start

On the target, include `target/include` (C++17 or later) and declare a tracer that
routes each event family to a channel; a ring is the channel the host drains:

```cpp
#include <kymo/kymo.hpp>

inline kymo::ring<256> os;

struct trace : kymo::tracer<trace>
{
    template<kymo::family F>
    static constexpr auto& channel(kymo::on<F>) { return os; }
};

struct sample { std::uint16_t channel; std::int32_t value; };

kymo::enable_cycle_counter();   // once, at start
trace::emit(sample{3, -42});
```

An event must have no padding: a channel copies its bytes as they are, and the
bytes the compiler leaves between fields hold whatever the stack held, which
nothing detects in general. Fill them with a field of its own, zero. The
padding a keyed begin adds around its key and the event is Kymo's: zeroed.

A ring's state is its own: the program only writes to it, through `emit`.
Its second parameter is its clock, whose static `now()` timestamps each event:
`kymo::cycle_clock`, the DWT cycle counter, by default
(`kymo::ring<256, my_clock>` for another).

The host finds a ring by its name, which `--channel` takes when the image has
several: `app::os` for a static variable, `app::box.events` for a data member
of a static object, private or inherited too, `app::box.inner.events` for a
member's. A ring in an array, a union or a virtual base is not found, as a
watched variable there is not named by its member.

An event type may declare a text, which the host writes in place of its
fields. It names each field, with `std::format`'s specifications; it is read
from the DWARF and costs the target nothing:

```cpp
struct moved
{
    mode from;
    mode to;
    float load;
    static constexpr char kymo_text[] = "{from} -> {to} at {load:.1f}%";
};
```

A field is an integer, a `bool`, a `char`, a floating-point number, an
enumeration (written by name) or a `char` array (written up to its first NUL);
`{{` and `}}` write a brace. `kymo events` refuses an image whose text names a
field the event lacks, or gives a field a specification its type does not take.
Nothing in the program reads the text: in an unnamed namespace, Clang warns
that it is unused, which `[[maybe_unused]]` silences.

The other commands read such an image with a warning, the event written by
its fields.

An event type is also a duration. `trace::begin` opens one with the event's
fields and `trace::end<Event>()` closes the last one of that type still open;
`trace::scope` closes it at the end of a block. Begin and end may come from
any context (a task, a handler, another task): the host pairs them, not the
target. Durations that overlap in any order take a key, which the event's text
names `{kymo_key}`:

```cpp
struct batch
{
    std::uint32_t id;
    static constexpr char kymo_text[] = "batch {id} in buffer {kymo_key}";
};

trace::begin(batch{7}, buffer);   // in the producer
trace::end<batch>(buffer);        // in the consumer's handler
```

`kymo stats` and `kymo check` give each type its `duration`. An end with
nothing open, a key opened twice or closed while not open is counted as a
contradiction; a duration still open when the recording ends is cut.

Each numeric field of an application event is a curve: an integer of 1, 2, 4
or 8 bytes, signed or not, or a `float` or `double`; a `bool`, a `char`, an
enumeration, an array and kymo's own events are not. Each emission is a
sample. `kymo stats` gives each curve its `value` group, named
`<event> value <field>`: the count, the NaN apart, min, percentiles, max and
mean; `kymo check` bounds them with plain numbers:

```json
{ "subject": "moved", "metric": "value", "detail": "load", "stat": "max", "max": 95.0 }
```

`kymo-ui` shows none at first: its Values menu ticks the curves to show, and
`--value <event.field>` one at launch, its name in full or by its last scopes
when only one curve ends so (`--value g_position` for
`app::(anonymous namespace)::g_position`). Each is a line under the durations, a
step from each sample to the next, cut by a loss, none where a sample is NaN,
its axis from the lowest to the highest value in the view. Zoomed out, each
pixel column spans the step entering it and its samples, so a peak of one
sample stays visible; zoomed in, each sample is a dot. Hovering shows the
value held, when it was sampled and, with an RTOS adapter, by which task or
handler.

Neither costs more than `emit`: a begin is the emit of the event's fields, a
keyed begin of the key and the fields, an end of nothing, a keyed end of the
key, to the instruction and the byte (`target/tests/cost`, in CI). A text is
never in what the target loads (`target/tests/no_text.py`), as long as the
program does not use it.

The program runs the DWT cycle counter, which timestamps the events
(`kymo::enable_cycle_counter()`). An RTOS adapter emits the kernel's events
through the same tracer:
`target/opsy/include/kymo/opsy/hooks.hpp` for OpSy,
`target/freertos/include/kymo/freertos/trace.h` for FreeRTOS,
`target/zephyr/include/kymo/zephyr/trace.h` for Zephyr; each header says how
to install it.

A CMake build takes the library and the adapters as targets, from
`target/CMakeLists.txt`, in a project that enables C++
(`project(app C CXX)`):

```cmake
add_subdirectory(<kymo>/target kymo)
target_link_libraries(app PRIVATE kymo::kymo)                  # the library; kymo::opsy for OpSy
target_link_libraries(freertos_config INTERFACE kymo::freertos) # FreeRTOSConfig.h includes its trace.h
kymo_freertos_adapter(app)                                     # the adapter's unit, in the application
```

`kymo_freertos_adapter` compiles the adapter's unit once, in the
application, with its include paths: FreeRTOS's headers, its
`FreeRTOSConfig.h` and the application's `kymo_freertos_trace.hpp`.
`examples/freertos-cmake` is a whole application built so, with
FreeRTOS-Kernel's own CMake, which CI builds; its `CMakeLists.txt` says how
to run it under QEMU and record it. For
Zephyr, the repository is a module (`zephyr/module.yml`), which a west
manifest imports, at the release whose `kymo` reads its captures: the
target and the host change their format together.

```yaml
manifest:
  projects:
    - name: kymo
      url: https://github.com/Otatiaro/Kymo
      revision: v<version>
```

then `CONFIG_KYMO=y`; or the application adds the repository's root to
`ZEPHYR_EXTRA_MODULES`. The Zephyr adapter runs the cycle counter itself.

With an RTOS adapter, `kymo-ui` shows rows for the kernel's tasks, handlers
and mutexes in place of a row per event type. An application event is then a
flag at the head of the row of the context that emitted it: the innermost
handler open, the kernel's left out, else the task on the core, else (before
the first task switch, after a loss) the CPU's row. Hovering a flag shows the
event's time, index, fields and context.

The OpSy adapter records a hardware fault as a `kymo::fault`
(`target/include/kymo/fault.hpp`): the fault status registers, the frame the
core stacked and `EXC_RETURN`, before the application's fault handler runs.
With them, the frame's address, the bounds of the stack it should be on (the
faulting task's, from `stack_base()` and `stack_size()`, or the main stack's,
from the vector table) and up to eight words above the frame that may be
return addresses, read from at most 64 words of that stack: the host makes the
first call levels from them. A frame outside its stack is recorded, its stack
not read. It does not freeze the trace: an interrupt of higher priority than the fault
still writes, and overwrites what came before. A handler that keeps the board
for the host to read calls `kymo::freeze()` first.

FreeRTOS has no fault hook: the application's fault handler calls
`kymo_freertos_fault()` with the frame and `EXC_RETURN` (`trace.h` shows the
entry stub). The bounds of a task's stack are the kernel's, unknown there: on
the process stack the 64 words are read whatever they are, so every task stack
must start at least 256 bytes before the end of its readable memory.

The Zephyr adapter records no fault yet.

On the host, take `kymo` and `kymo-ui` from a
[release](https://github.com/Otatiaro/Kymo/releases) (Windows x86-64, Linux
x86-64 and ARM64). On Debian, Ubuntu or Raspberry Pi OS, its package
installs both, kymo-ui in the desktop's applications and the probes' udev
rules, which open a probe to a user at the desk or in the `plugdev` group
with no sudo:
`sudo apt install ./kymo_<version>_<arch>.deb`. Or build them with Rust:
`cargo build --release --manifest-path host/Cargo.toml` (add `-p kymo-ui` for
the timeline). `kymo --version` gives the version and the capture format it
reads; a capture of another format is refused. `kymo-ui --register` makes
it, where it is, the application of `.kcap` files for the user, with Kymo's
icon on them, no elevation needed; on Linux, it also adds kymo-ui to the
desktop's applications (`--unregister` undoes it). Then:

```sh
kymo events app.elf                     # the event types the ELF declares
kymo record --probe probe-rs --chip STM32H563ZITx --elf app.elf --out run.kcap
kymo record ... --out run.kcap --quiet  # the same, no event line printed: for long runs and CI
kymo snapshot --probe probe-rs --chip STM32H563ZITx --elf app.elf --out crash.kcap
                                        # the ring as it stands, after a crash or kymo::freeze()
kymo snapshot --copy ring.bin --elf app.elf --out crash.kcap   # the same, from a dump of the ring
kymo decode run.kcap                    # the events, one line each, then the SWO's exceptions
kymo decode run.kcap --meaning          # the kernel's spans and wakes
kymo stats run.kcap [--json]            # latencies, durations, periods, shares, values
kymo check run.kcap rules.json          # rules on those statistics, an exit code for CI
kymo-ui [run.kcap]                      # the timeline; open, drop or paste the URL of a capture
kymo-ui run.kcap --value moved.load     # with that curve shown
kymo-ui run.kcap --at '#1234' --zoom 2ms --note "woken late"   # opened on an event
kymo-ui run.kcap --from 12ms --to 15ms  # opened on a range, selected
kymo mcp                                # an MCP server on stdio: captures read by an agent
```

`kymo mcp` serves an agent through the Model Context Protocol: each tool takes
a capture's path and answers text: `summary`, `find`, `events`, `context` (what
is open at an instant), `subject` (a task's activations, a handler's runs),
`intervals` (from an event to the next of another), `stats`, `compare` (the
statistics of two captures face to face), `check` and `fault` (a hardware fault
decoded, the state after it and the lines before it). `show` opens `kymo-ui` on
the person's screen at an instant or a range, with a note, to show them what
the agent found: the one beside `kymo`, else on the path, or the one the
`KYMO_UI` variable names.

> [!WARNING]
> A capture holds the ELF given to `record`: the program's code, its symbols,
> its debug information and the paths of its sources. Sending a capture sends
> all of it. To share one without the ELF, record it with `--elf-ref`.

The capture holds the ELF given to `record`, so it reads back on its own.
`record --elf-ref <file or URL>` names the ELF instead of holding it, and
`--elf` on the other commands reads a capture with another ELF. An ELF named by an
http(s) URL is fetched, and `kymo-ui` opens a capture from its URL too.

`record` stops on Enter, after `--duration`, or once the target is reset:
what was written before and not read yet is reported lost, and it exits
with 5, so that a CI does not take a recording cut short for a whole one.
The duration counts from the start of the recording, once the preparation
is over: SWO set up, the target read a first time, the capture file created.
A writer preempted for more than half a second in the middle of an emit,
while others publish after it, is taken for stopped and its event lost. A snapshot is
a capture of the ring's last lap, which every command reads; it has no
host time to measure the frequency by, so give it `--clock`.

`kymo --help` prints every command and option. The JSON of
`stats --json` and the rules of `check` are described by
`host/schema/stats.schema.json` and `host/schema/check.schema.json`.

## Channels

A ring is the channel the probe reads in memory; another channel may send
events elsewhere, on a UART for instance. A channel is a class with one
member, which the tracer alone calls, once per event, after the control word
and its checks:

```cpp
template<typename Type>
void write(kymo::record<Type> const& record);
```

The record gives the event's type id, `record.id()`, its size,
`kymo::record<Type>::size`, a compile-time constant (0 for an empty event, the
key alone for a keyed begin of one), and its bytes, never a pointer to them:

- `record.copy_to(buffer)` copies them into a `std::array` or a C array of
  `std::byte`, `std::uint8_t` or `char`; `record.template copy_to<6>(buffer)`
  puts the first at the buffer's element 6. A buffer they do not fit in does
  not compile.
- `record.each_byte(sink)` calls `sink` with each `std::byte`, in order: a
  channel that sends them as they come needs no buffer.

Nothing but the tracer makes a record, so an event that reaches a channel has
passed the tracer's checks, whatever the channel. A record dies when `write()`
returns: a channel that sends later keeps a copy of the bytes, and may send
several events as a group, when it decides to (buffer full, a background task,
a timer, the DMA free); Kymo adds no flush. The record
carries no timestamp: each channel reads its own clock, `kymo::cycle_clock` by
default, as a ring does. `write()` is called from any context and may be
interrupted by another `write()` to the same channel: the channel makes itself
safe from that, as a ring does without a lock. A channel has no
generic `write()`, one that takes any type: a public one does not compile,
the tracer refusing a channel it can give the bare event to; a private one
that the tracer is a friend of compiles, and is given the record in place of
the event.

This one sends each event as a packet (`target/tests/packets` compiles it
from this file and runs it):

```cpp
/// Each event as one packet: type id (2 bytes), timestamp (4), payload, little-endian, no padding.
template<typename Clock = kymo::cycle_clock>
struct uart_channel
{
    template<typename Type>
    void write(kymo::record<Type> const& record)
    {
        std::array<std::byte, 6 + kymo::record<Type>::size> packet{};
        std::uint16_t const id = record.id();
        std::uint32_t const time = Clock::now();
        std::memcpy(packet.data(), &id, sizeof id);
        std::memcpy(packet.data() + 2, &time, sizeof time);
        record.template copy_to<6>(packet);
        uart_send(packet.data(), packet.size());   // the application's: safe from any context, may group
    }
};
```

A channel may also pass its record on to a ring, `os.write(record)`, while its
own `write()` runs. The control word and the event were checked before the
channel was given the record, and are not again. Nothing checks that this ring
is a static object, as the tracer does of a channel it routes to: the host
does not find one that is not.

The tracer routes the application family to it, every other family to a ring
(the same test compiles this too):

```cpp
/// Each family to its channel: the application's to the UART, every other to a ring.
inline kymo::ring<256> os;
inline uart_channel<> serial;

struct trace : kymo::tracer<trace>
{
    static constexpr auto& channel(kymo::on<kymo::family::application>) { return serial; }
    template<kymo::family F>
    static constexpr auto& channel(kymo::on<F>) { return os; }
};
```

Each `channel()` is `constexpr` and returns a static object: the tracer
evaluates it once, at compile time, and a route chosen at run time does not
compile. To record or not at run time, enable and disable families.

The host reads rings only; reading a stream is planned.

## Variables on SWO

> [!IMPORTANT]
> The `kymo::dwt` session's `anchor()` puts a DWT comparator on the ring: the **anchor** that
> dates SWO against the ring. **Leave it as `anchor()` configured it for as long
> as the trace runs.** A debugger or a program that takes it over cuts the
> synchronisation, and no sample on SWO can be dated any more. It is the least
> capable comparator able to send data values, so that those which match a
> value or the cycle counter stay free for you.

On ARMv7-M and ARMv8-M Mainline (Cortex-M3, M4, M7, M33), `kymo/dwt.hpp` sends
each write to a watched variable on SWO, its value and a local timestamp, with
no code where it is written: the DWT watches the address. The program
configures the chip's SWO pin and trace clock, then:

```cpp
#include <kymo/dwt.hpp>

std::int32_t position;   // a static variable of 1, 2 or 4 bytes, aligned on its size
struct motor { std::int16_t current; std::uint16_t steps; } axis;   // or a member of a static object

// Trace clock and baud rate, checked at compile time: a whole divisor. The session is given once.
bool const on = kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
    return swo.anchor<&trace_ring>() && swo.watch<&position>()   // in any order
           && swo.watch<&axis, &motor::steps>()   // the object, then the member
           && swo.exceptions()   // optional: every exception
           && swo.ticks();       // optional: a tick every 16384 cycles
});
```

SWO and SWD are two interfaces, used apart or together. `start()` configures
the ITM and the TPIU (asynchronous NRZ, formatter off), then passes the session,
through which everything else is configured, to the function or lambda it is
given, a `bool(kymo::dwt::session<Baud>)`, and returns what that returns:
nothing compiles without the session. It passes it once; a later call touches
nothing, calls nothing and returns false. The session's type carries the baud
rate, which divides the trace clock exactly, by 1 to 8192, or it does not
compile. After the trace clock changes, `swo.retune<64'000'000>()`, on a copy
of the session kept for that, sets the divisor again for the same baud rate,
checked the same way. The
comparators stay, and so does the baud rate, which a host already recording
read when it started; changing the baud rate takes a restart.
`start()` needs no ring: a program with SWO alone calls the session's
`ticks()` and the host dates the stream by them (`kymo record --swo-only`).
With a ring read through SWD, `anchor()` puts the anchor on the ring's slot 0;
it returns false when no comparator is left. `watch()` takes one more
comparator each, and returns false when none is left: `watch<&variable>()` a
static variable, `watch<&object, &Type::member>()` a data member of a static
object, of 1, 2 or 4 bytes. Watching a non-static local, a wider member or
a member of a packed or unrelated type does not compile. In C++20 and later,
but not in C++17, you can watch an element of a static array with
`watch<&samples[1]>()`, and anchor a ring that is a member of a static object
with `anchor<&box.events>()`: in C++17 the host reads that ring, but no
anchor dates SWO against it. Call `anchor()` and `watch()` in any order.
They share the same comparators: `watch()` leaves the least capable one to
the anchor as long as another is free, and takes the next least capable, as
with `anchor()` called first.
A comparator keeps its function across a system reset: `start()` frees those
that send trace packets, left by the program before the reset, and leaves a
debugger's watchpoints and triggers. DWT_CTRL outlives the reset too:
`start()` turns off what it sends, the tick, the exceptions' trace, PC
sampling, the event counters and the synchronisation packets, for the program
to turn on its own. On ARMv8-M only the first four
comparators send data values; on ARMv7-M the anchor takes the last one. None
is in the path of an emit: in -Os, `start()`, `anchor()` and `watch()`, with
all they call but `configure`, take 524 bytes of flash on a Cortex-M33 and 488 on a Cortex-M4;
`anchor()` or `watch()` takes 32 bytes of stack at most with all it calls,
`start()` 24.

The session's `exceptions()` also sends every
exception's entry, exit and return on SWO, with no code in the handlers: 28
bytes of flash, no stack. The DWT traces all exceptions or none, so SWO's load
follows the program's interrupts, about 6 bytes per packet with its timestamp.
**Size the baud rate to that load**, measured on OpSy's board image
(`target/opsy/tests/board`, a 1 kHz timer with a nested interrupt, about 18
exception packets a period, 105 KB/s) through an ST-Link V3: at an 8 MHz core,
8 MBd keeps up; 4 and 2 MBd lose no packet but delay more timestamps, which
sets anchors aside, starts the coverage later and leaves a few wakes
uncertain (4 and 78 in 30 s). At 250 MHz the same program overflows the ITM at
every rate from 2.5 to 12.5 MBd, though the 160 KB/s received are an eighth of
12.5 MBd, and the ST-Link receives nothing at 25 MBd: SWO dates almost no
exception there. Without `ticks()` it still overflows, about 1 000 times a
second at 12.5 MBd. ITM_TCR's timestamp prescaler is no way out: it needs
SWOENA, which holds the timestamps' counter in reset while the line is idle,
so they no longer add up to the cycles. What keeps up at 250 MHz is a faster
link: through a J-Link Pro at 25 MBd, on an STM32H523 running the same program,
SWO overflows 22 times in 30 s without `ticks()`, and dates 519 239 exception
packets, 66 lost; with `ticks()` it overflows 527 times and loses half of
them. The J-Link Pro V4 drops its USB link at 50 MBd, and at times at 25 MBd
or below. An overflowing ITM drops packets and says so; it never stalls the
core.

The session's `ticks()` sends a tick on SWO every 16384
cycles, the longest period, which keeps the load lowest; `ticks<Cycles>()`
takes another, 64 or 1024 times 1 to 16.
The local timestamps between two ticks add up to the period, a reference that
needs neither the ring nor the debug port: the host is to date and check SWO
by the ticks alone when the probe cannot read the target. 52 bytes of flash, no
stack. A tick is about 4 bytes, so the load follows the core clock: 2 KB/s at
8 MHz, 60 KB/s at 250 MHz.

With the probe-rs or J-Link backend, `kymo record` reads the DWT's
configuration once `start()` has run, receives SWO beside the ring and keeps
both in the capture; through probe-rs it writes nothing to the target.
SEGGER's J-Link library rewrites DWT_CTRL as it connects, the exceptions'
trace and the tick off, and no command string keeps it from it:
`kymo record` then puts back `kymo::dwt::detail::session_state::ctrl_set`, DWT_CTRL as the program
left it, unless it already reads so: its only writes, and it warns when they
do not hold. On the STM32H523 measured (J-Link library V9.94), record with
`--chip Cortex-M33`: the chip's own J-Link script left DBGMCU_CR at 0 at
times, the trace clock off, and an access to the TPIU without that clock
stalled the chip's debug bus until a power cycle. The J-Link's rate must be
one it receives, within 3 %: `record` checks it against the probe's. Each
watched variable is a curve named after its symbol, a member `object.member` or
`object.inner.member`, and read as its type says: a `value` group of
`kymo stats`, which a rule of `kymo check` bounds with no `detail`. A sample
is dated from the anchor before it; a
stretch between two anchors whose SWO cycles disagree with the ring's, that
holds an overflow, or that misses an anchor is a gap: its samples are dropped,
and counted as excluded for loss. An overflow or a malformed packet loses
what it hides, not the timestamps on either side: in a stretch that holds
some, what comes before the first is dated from the anchor before, what comes
after the last from the anchor after, and only between them is a gap. That
holds unless a stretch with no loss disagrees with its anchors, a clock that
does not count the cycles, and when the two sides fit between their anchors;
else the stretch is a gap whole. The anchors agree within 16 cycles: their
dates jitter by up to 3 cycles at 8 MHz and 9 at 250 MHz, measured on
STM32H5s, and the least loss seen without an overflow is 1 428 cycles.

The exceptions SWO traces are handlers of their own in `decode --meaning`,
`stats` and `check`, one per exception, named by the interrupt and then the
handler: `TIM2 (TIM2_IRQHandler)` when the adapter traces it too,
`TIM2 (TIM2_IRQHandler?)` when only the image's vector table points to it.
Their edges are dated in cycles from SWO, `@<cycles>` in `decode --meaning`,
and nest as entries, exits and returns say; within SWO's coverage only, from
the first anchor to the last less the gaps, where a handler still open ends
lost. A ring loss hides nothing SWO dates. Where the adapter traces the same
handler, its spans that touch SWO's coverage give way to SWO's, and a warning
says the handler is traced twice, at a cost in slots and cycles. `stats`
measures that cost on SWO's handler: `adapter_entry`, from SWO's entry to
`isr_enter`, and `adapter_exit`, from `isr_exit` to SWO's exit, for each run
of the adapter held whole in a span of SWO.

Within SWO's coverage, a task woken, or an application event emitted, in a
handler the adapter does not trace is the SWO handler's: the innermost one
open at its cycles, entered after the innermost handler the adapter has open.
The kernel's handlers (SVCall and PendSV, and SysTick on OpSy) are left out,
as the adapter leaves them out: what they emit is the context's they
interrupt. A wake in the kernel's tick, FreeRTOS's or Zephyr's SysTick, is by
a delay that ran out; a fault in an exception no handler was entered for is
in the SWO's handler for it. In a cause or a context, a handler the SWO traces
is named by its interrupt alone, `handler:TIM2`, whether the adapter traces it
too or not: a cause reads the same in both configurations, and a `kymo check`
rule on it holds for both. A handler's own group in `stats` and `check` keeps
its handler's name where it is known, `TIM2 (TIM2_IRQHandler)`, so a rule on
that group depends on the configuration. Outside the coverage, before the
first anchor and in the gaps, a handler the adapter does not trace hides in
the context it interrupts. An exception packet the ITM dates by a delayed
timestamp, or by a timestamp it shares with other packets (but an exit and
the return after it, which the core sends together), came between that
timestamp and the one before (`delayed <cycles>` or `shared <cycles>` in
`kymo decode`): its handler only may run there, and what comes there is the
innermost handler's that surely runs, or else the adapter's context;
`decode --meaning` and `stats` warn of how many it leaves uncertain. The MCP
server's `context` lists the SWO's handlers open at the instant, and
`subject` finds a handler both channels trace by any of its names.

An application that calls `exceptions()` may then leave the handlers to SWO:
`kymo::disable<kymo::family::interrupts>()` after it, and the adapter's
`isr_enter` and `isr_exit` leave the ring, with the warning that a handler is
traced twice. It is the application's choice, not a default: a core without
SWO (Cortex-M0, M0+), a probe that does not receive it, a link that does not
keep up, or a handler that matters before the first anchor keeps the family.
At 250 MHz through an ST-Link V3, where SWO dates almost no exception
(above), the wakes in handlers lose their causes to the tasks they interrupt;
there, keep the family. Through a J-Link at 25 MBd without `ticks()`, 98.6 %
of the timer's wakes on the STM32H523 are the handler's, the rest outside
SWO's coverage, before the first anchor or after the last. A cause names a handler by its interrupt alone only where SWO
dates its exceptions. What it saves follows the
share of the interrupts family in the ring: on OpSy's board image
(`target/opsy/tests/board`, a 1 kHz timer with a nested interrupt, an 8 MHz
core), the ring holds 24 % fewer events, each handler runs about 65 cycles
shorter, no slot is lost either way, and the wakes keep their causes; SWO
carries the same 105 KB/s either way, its exceptions traced in both.

SWO is read on every pass, between two reads of the ring, so the ring is
drained less often: on an ST-Link V3 at 24 MHz SWD, a read takes about 160 µs.
On OpSy's board image the passes drop by 3 to 7 % with SWO, at 8 MHz as at
250 MHz, less than they vary from one run of an image to the next. A ring
that loses slots at the limit loses more with SWO.

## Layout

| Path | Content |
|---|---|
| `target/` | the target side, C++17: core and one adapter per RTOS ([OpSy](https://github.com/Otatiaro/OpSy), [FreeRTOS](https://github.com/FreeRTOS/FreeRTOS-Kernel), [Zephyr](https://github.com/zephyrproject-rtos/zephyr)), with their tests under QEMU |
| `host/` | the host side, Rust: acquisition (probe-rs, J-Link and ST-Link libraries, QEMU), model, the `kymo` CLI |
| `host/ui/` | `kymo-ui`, the timeline of a capture (egui on wgpu), apart so the CLI pulls no graphics |
| `examples/` | applications that take Kymo as one's own does: `freertos-cmake`, with FreeRTOS-Kernel's CMake |

Both sides evolve in the same commit: the event format is the contract between
them.

## Checks

`python check.py` runs what the CI runs: the host, the target tests under QEMU
as C++17 and as C++20, the OpSy and FreeRTOS adapters. It ends with one line
per part, passed, failed or not run, and exits non-zero if one failed; a
missing tool or source fails its part, by name.

```sh
python check.py --fetch      # once: OpSy's and FreeRTOS's sources, into build/sources
python check.py              # the default parts
python check.py --list       # all of them: clang-tidy, Clang, Zephyr...
python check.py target tidy  # some of them
```

It takes Python 3.10, CMake 3.30, Ninja, QEMU, Rust through rustup and, from the
PATH or `ARM_GCC_ROOT`,
[GCC 16.2.0](https://github.com/Otatiaro/arm-none-eabi-toolchain/releases);
`check.py --help` says the rest. The tests that need a board are run by hand
([OpSy's](target/opsy/tests/board/README.md)).

## Versions

Each push to `main` that changes the host or the target is released once CI
passes, and only then: a run of the workflow by hand publishes nothing. It is
released at a [SemVer](https://semver.org) version that covers both sides: the
`kymo` and `kymo-ui` command lines and exit codes, the capture format, the
JSON of `stats` and `check`, and the target's headers, adapters and event
layout. Before 1.0 none of them is promised: the minor marks a feature or a
break, 0.3.2 to 0.4.0 may break, 0.3.2 to 0.3.3 only fixes; the target and
the host are taken at the same release. A commit raises the version by a
word in its message, from the last release on: `+semver: minor` (or
`feature`) for a feature or a break, `+semver: none` (or `skip`) for no
release; with none of them, the patch. The strongest of the commits since the
last release wins (`.github/version.sh`): one plain commit among them, and
`none` holds nothing back. `+semver: major` (or `breaking`) is refused as
long as the project is in 0.x: no release until that script is edited to allow
1.0.

### Breaking in the next release

- `kymo`: a watched member of a member is a curve named `object.inner.member`,
  no longer `object+0x4`.

### Breaking in 0.4.0

- `kymo` no longer reads an image built with Kymo 0.3 or earlier, nor its captures: it
  says so. Keep kymo 0.3.0 for them.
- A channel's `write(type, timestamp, event)` is `write(kymo::record<Type> const&)`:
  the record gives the type id and the payload, and the channel reads its own
  clock ([Channels](#channels)).
- A tracer's `channel()` is `constexpr` and returns a static object: write
  `static constexpr auto& channel(kymo::on<F>) { return os; }`. A route chosen
  at run time no longer compiles.
- `kymo::enable(family)` and `kymo::disable(family)` take the family as a
  template argument: `kymo::enable<kymo::family::kernel>()`.
- `kymo::timestamp()` is `kymo::cycle_clock::now()`.
- `kymo::dwt::start({trace_clock, baud})` is `kymo::dwt::start<trace_clock>(configure)`,
  and the free functions `anchor(ring)`, `watch(variable)`, `exceptions()` and
  `ticks()` are members of the session it passes to `configure`:
  `swo.anchor<&ring>()`, `swo.watch<&variable>()`
  ([Variables on SWO](#variables-on-swo)).
- The library's state and workings are private or in `kymo::detail`: the
  control word `kymo::control`, `kymo::dwt::swo_baud` and `ctrl_set`, the
  members of `kymo::ring`, `kymo::type_id()`, `kymo::bit()`, `kymo::slot`.
- OpSy adapter: `task_added`, `task_priority_changed` and `task_ready` end
  with a `padding` field of three zero bytes, and `task_sleep` has a `padding`
  word between `task` and `until`, where the compiler left bytes of the stack:
  `kymo decode` prints these fields, zero. `kymo::opsy::exception()` is gone.
- Zephyr adapter: `thread_sleep_ticks_enter.ticks` is the kernel's
  `k_ticks_t`, a signed 64-bit count with `CONFIG_TIMEOUT_64BIT` (the
  default), no longer cut to 32 bits: a delay past 2^31 ticks reads as it is,
  and an absolute timeout as Zephyr encodes it, negative.
- FreeRTOS adapter: `task_create::name` holds `configMAX_TASK_NAME_LEN`
  characters rounded up to whole words, so that the event has no padding; the
  functions `trace.h` declares take the kernel's handles
  (`struct tskTaskControlBlock*`, `struct QueueDefinition*`...) in place of
  `void const*`.
- `kymo::fault_returns()`, `kymo::main_stack_top()`, `kymo::fault_return_count`,
  `kymo::fault_return_words` and `kymo::fault_search_words` are gone from the
  library's interface: the adapters capture a fault in `kymo::detail`.
- `kymo`: a watched member of a static object is a curve named
  `object.member`, read as its type. The member at offset 0 was named
  `object`: a `kymo check` rule on `object` no longer finds it.

## Targets and probes

Cortex-M33, Cortex-M4 and Cortex-M7; the tests run on all three under QEMU.
On a Cortex-M7 the ring needs no particular place: the debugger reads memory
through the core's AHBD port, which looks the data cache up, so the host reads
what the core wrote even while it sits in a dirty line. The record image
checks it on a NUCLEO-H743ZI, the ring in the AXI SRAM, cached write-back
(`target/tests/board`, `-DKYMO_BOARD_H743=<VID:PID:SERIAL>`), through probe-rs; J-Link
and the ST-Link library read it the same. Probes: SEGGER J-Link and
ST-Link (V2-1, V3), through probe-rs and through the vendors' own libraries
where they bring speed or features. Host: Windows and Linux, x86-64 and ARM64.

On an STM32H5, record through probe-rs, not through the ST-Link library:
STM32CubeProgrammer, attaching to an H5 even in hot-plug mode, halts the core
and disables every interrupt, so the program being recorded stops.

## Comparing kernels on a board

The cost benches of the FreeRTOS and Zephyr adapters
(`target/freertos/tests/bench`, `target/zephyr/tests/bench`) run the same
scenarios as [OpSy](https://github.com/Otatiaro/OpSy)'s bench image, under
the same names, and print the same lines: `BENCH <name> min= median= max=`.
Under QEMU every figure is 0 and the measure is the instructions OpSy's
`profile.py` counts between the markers, which the CI holds against
`overhead-*.json`. On a NUCLEO-H563ZI the markers read the cycle counter,
and the untraced images of the three kernels compare in cycles:

```sh
# FreeRTOS: check.py freertos builds it
probe-rs run --chip STM32H563ZITx build/check/freertos/freertos-bench-h563-untraced.elf
# Zephyr
west build -b nucleo_h563zi -d build/bench-h563 target/zephyr/tests/bench
probe-rs run --chip STM32H563ZITx build/bench-h563/zephyr/zephyr.elf
# OpSy: -DOPSY_BENCH_BOARD=stm32h563zi, see its tests/README.md
```

What the three share: 250 MHz, the FPU on and its context saved per task,
the instruction cache on, a 1 kHz tick without time slicing, no assertions,
one compiler (GCC 16, `-Os`). What each keeps of its own: OpSy and FreeRTOS
run from the 32 MHz HSI with flash prefetch on and a two-way cache, which
their images set; Zephyr runs as its board support sets it, from the HSE,
prefetch off, the cache direct-mapped, and the MPU guarding each thread's
stack, which it reprograms on every switch.

## License

[MIT](LICENSE). `kymo-ui` embeds the Inter font, under the SIL Open Font
License 1.1 ([`host/ui/fonts/Inter-LICENSE.txt`](host/ui/fonts/Inter-LICENSE.txt)).
The Debian package installs probe-rs's udev rules, unchanged, under the GNU
GPL v2 ([`host/assets/69-kymo-probes.rules`](host/assets/69-kymo-probes.rules)).
