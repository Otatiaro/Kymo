#!/usr/bin/env python3
"""Runs Kymo's checks: the commands of the CI, the same on a developer's machine.

    check.py                    the default parts
    check.py PART...            these parts
    check.py --list             the parts, and which are the default ones
    check.py --fetch [PART...]  only fetches the sources the parts take, at their pinned commits
    check.py --pin NAME         prints a pinned version

A part whose tool or source is missing, or of another version, fails and names
it. The run ends with one line per part, passed, failed or not run; its exit
status is 0 when every part run passed, 1 when one failed, 2 for a wrong
command line.

Tools are taken from the PATH, but for GCC, from ARM_GCC_ROOT when it is set,
LLVM, from LLVM_ROOT, and the Zephyr SDK, from ZEPHYR_SDK_INSTALL_DIR. It
builds in build/check, the host in host/target, where Cargo does. No part
opens a probe: the board tests are run by hand (target/opsy/tests/board).
"""

import argparse
import functools
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

# Every version the checks are pinned to, but Rust's (rust-toolchain.toml).
PINS = {
    "gcc": "16.2.0-1",  # a release of Otatiaro/arm-none-eabi-toolchain
    "llvm": "23",  # Clang and ld.lld: the major apt.llvm.org serves
    "clang-tidy": "23.1.4",  # PyPI
    "west": "1.5.0",  # PyPI
    "zephyr-sdk": "1.0.1",
    "cargo-audit": "0.23.0",
    "opsy": "1c948012b70667ab8fd5ce6535b9110513a611e9",
    "freertos": "89592801dd8b73329a7583719b7e3567b50910e5",  # V11.3.3
    "zephyr": "41d10b59730406bbab4ca9f1fbbe9e96aafb4966",  # v4.5.0
}

ROOT = Path(__file__).resolve().parent
BUILD = ROOT / "build" / "check"

# Where each source is unless an option says otherwise, and where it is fetched from.
SOURCES = {
    "opsy": (ROOT / "build/sources/opsy", "https://github.com/Otatiaro/OpSy"),
    "freertos": (ROOT / "build/sources/freertos", "https://github.com/FreeRTOS/FreeRTOS-Kernel"),
    "zephyr": (ROOT / "build/sources/west/zephyr", "https://github.com/zephyrproject-rtos/zephyr"),
}
ZEPHYR_MODULES = ("cmsis", "cmsis_6", "hal_stm32")  # the ones the boards build with

# The Zephyr boards under QEMU: the board, its QEMU machine.
ZEPHYR_BOARDS = {"m3": ("mps2/an385", "mps2-an385"), "m33": ("mps2/an521/cpu0", "mps2-an521")}


class Failed(Exception):
    """A part that does not pass, and why."""


def run(*command, capture=False, cwd=ROOT):
    """Runs a command, shown first; gives what it printed with @p capture."""
    command = [str(word) for word in command]
    print("$ " + subprocess.list2cmdline(command))
    done = subprocess.run(command, cwd=cwd, stdout=subprocess.PIPE if capture else None, text=True, encoding="utf-8")
    if done.returncode != 0:
        print(done.stdout or "", end="")
        raise Failed(f"exit status {done.returncode}: {subprocess.list2cmdline(command)[:150]}")
    return done.stdout


# -- Tools and sources --------------------------------------------------------


def tool(name, *directories):
    """The path of a tool on the PATH or, when given, in @p directories alone, put on the PATH for what calls it."""
    if directories:
        os.environ["PATH"] = os.pathsep.join([*map(str, directories), os.environ["PATH"]])
    found = shutil.which(name, path=os.pathsep.join(map(str, directories)) if directories else None)
    if not found:
        raise Failed(f"{name} not found " + (f"in {directories[0]}" if directories else "on the PATH"))
    return found


def versioned(name, path, pattern, wanted, hint):
    """Refuses a tool whose --version does not give the pinned version."""
    said = subprocess.run([path, "--version"], capture_output=True, text=True).stdout
    found = re.search(pattern, said)
    if not found or found[1] != wanted:
        raise Failed(f"{name} is {found[1] if found else 'of an unknown version'}, not {wanted} ({path}): {hint}")


@functools.cache
def gcc():
    """The Arm GNU toolchain's root, its version checked; the toolchain files take ARM_GCC_ROOT."""
    root = os.environ.get("ARM_GCC_ROOT")
    path = tool("arm-none-eabi-gcc", *([Path(root) / "bin"] if root else []))
    versioned("arm-none-eabi-gcc", path, r"\) (\d+\.\d+\.\d+)", PINS["gcc"].split("-")[0],
              "set ARM_GCC_ROOT to a release of github.com/Otatiaro/arm-none-eabi-toolchain")
    os.environ["ARM_GCC_ROOT"] = str(Path(path).parents[1])
    return os.environ["ARM_GCC_ROOT"]


@functools.cache
def qemu():
    windows = [Path("C:/Program Files/qemu")] if os.name == "nt" and not shutil.which("qemu-system-arm") else []
    return tool("qemu-system-arm", *windows)


@functools.cache
def clang_tidy():
    path = tool("clang-tidy")
    versioned("clang-tidy", path, r"version (\S+)", PINS["clang-tidy"],
              f"pip install clang-tidy=={PINS['clang-tidy']}")
    return path


@functools.cache
def host():
    """The host of this tree, built: what the target's tests run."""
    cargo("build", "--release")
    return ROOT / "host/target/release" / ("kymo.exe" if os.name == "nt" else "kymo")


@functools.cache
def source(name):
    """The directory of a source, which must be at its pinned commit, unchanged."""
    directory = SOURCES[name][0]
    git = lambda *words: subprocess.run([tool("git"), "-C", str(directory), *words], capture_output=True, text=True)
    if not directory.is_dir():
        raise Failed(f"{name}'s sources not found in {directory}: check.py --fetch, or --{name} DIR")
    head = git("rev-parse", "HEAD").stdout.strip()
    if head != PINS[name]:
        raise Failed(f"{directory} is at {head or 'no commit'}, not at {name}'s pinned {PINS[name]}")
    if git("diff", "--quiet", "HEAD").returncode != 0:
        raise Failed(f"{name}'s sources in {directory} are changed")
    return directory


def fetch(name):
    directory, url = SOURCES[name]
    git = lambda *words: run(tool("git"), "-C", directory, *words)
    directory.mkdir(parents=True, exist_ok=True)
    git("init", "--quiet")
    git("config", "core.autocrlf", "false")
    git("config", "core.longpaths", "true")
    git("fetch", "--quiet", "--depth", "1", url, PINS[name])
    git("checkout", "--quiet", "--detach", "FETCH_HEAD")
    if name == "zephyr":
        west = (sys.executable, "-m", "west")
        if not (directory.parent / ".west").is_dir():
            run(*west, "init", "-l", directory)
        run(*west, "update", "--narrow", "-o=--depth=1", *ZEPHYR_MODULES, cwd=directory)


def ready(*sources):
    """What the adapters' and the target's tests need: everything missing is named before anything is built."""
    gcc(), qemu()
    for name in sources:
        source(name)
    host()


# -- Builds -------------------------------------------------------------------


def cargo(command, *arguments):
    run(tool("cargo"), command, "--locked", "--manifest-path", "host/Cargo.toml", *arguments)


def configure(name, directory, *options, toolchain="arm-none-eabi"):
    """Configures a CMake project in build/check/<name>, which it gives."""
    gcc()
    tool("ninja")
    if os.name == "nt":  # ar opens no path past 260 characters: short object directories, from CMake 4.2
        options = ("-DCMAKE_INTERMEDIATE_DIR_STRATEGY=SHORT", *options)
    run(tool("cmake"), "-S", directory, "-B", BUILD / name, "-G", "Ninja", "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON",
        f"-DCMAKE_TOOLCHAIN_FILE={(ROOT / 'target/cmake' / toolchain).as_posix()}.cmake",
        f"-DPython3_EXECUTABLE={Path(sys.executable).as_posix()}", *options)
    return BUILD / name


def build(tree, *arguments):
    run(tool("cmake"), "--build", tree, *arguments)


def ctest(tree, *arguments):
    # A test runs QEMU and the host, against the clock for some: a few at a time.
    run(tool("ctest"), "--test-dir", tree, "--output-on-failure", "--no-tests=error",
        "-j", max(1, (os.cpu_count() or 1) // 4), *arguments)


def configure_target(standard):
    return configure(f"cxx{standard}", "target/tests", f"-DCMAKE_CXX_STANDARD={standard}")


def configure_opsy(core, optimisation="-Os;-DNDEBUG"):
    return configure(f"opsy-{core}{optimisation[:3]}", "target/opsy/tests", f"-DKYMO_OPSY_DIR={source('opsy').as_posix()}",
                     f"-DOPSY_TARGET={core}", f"-DOPSY_OPTIMISATION={optimisation}")


def configure_freertos():
    return configure("freertos", "target/freertos/tests", f"-DKYMO_FREERTOS_DIR={source('freertos').as_posix()}",
                     f"-DKYMO_OPSY_DIR={source('opsy').as_posix()}")


def tidy_files(tree, *arguments):
    run(sys.executable, "target/tidy.py", "--clang-tidy", clang_tidy(), "--build", tree, *arguments)


# -- Parts --------------------------------------------------------------------


def check_host():
    cargo("build", "--release", "--workspace")
    cargo("test", "--release", "--workspace")
    cargo("clippy", "--workspace", "--all-targets", "--", "-D", "warnings")
    run(tool("cargo"), "fmt", "--check", "--all", "--manifest-path", "host/Cargo.toml")
    tree = run(tool("cargo"), "tree", "--locked", "--manifest-path", "host/Cargo.toml", "-p", "kymo", "-e", "normal",
               "--prefix", "none", capture=True)
    graphics = re.findall(r"^(?:egui|eframe|wgpu|winit) .*", tree, re.MULTILINE)
    if graphics:
        raise Failed(f"the kymo binary depends on a graphics crate: {', '.join(sorted(set(graphics)))}")


def check_target(standard):
    ready()
    tree = configure_target(standard)
    build(tree)
    ctest(tree)


def check_clang():
    root = os.environ.get("LLVM_ROOT")
    directories = [Path(root) / "bin"] if root else []
    versioned("clang", tool("clang", *directories), r"version (\d+)", PINS["llvm"], "set LLVM_ROOT to that release")
    tool("ld.lld", *directories)
    ready()
    tree = configure("clang", "target/tests", toolchain="arm-none-eabi-clang")
    cores = ("cortex-m33", "cortex-m4", "cortex-m7")
    images = [f"{image}-{core}-{level}" for core in cores for image in ("cost", "cost-baseline") for level in ("Os", "O2")]
    images += [f"durations-{core}-{level}" for core in cores for level in ("Og", "Os", "Os-lto")]
    build(tree, "--target", *images)
    ctest(tree, "-R", "^(cost|durations|no-text)-")


def check_tidy():
    clang_tidy()
    tidy_files(configure_target(17), "--headers", "target/include")
    tidy_files(configure_opsy("m33"), "--headers", "target/opsy/include", "target/opsy/tests/ring_check.cpp")
    tidy_files(configure_freertos(), "--headers", "target/freertos/include", "target/freertos/kymo_freertos.cpp",
               *(f"target/freertos/tests/{unit}.cpp" for unit in ("application", "bench/bench", "fault/fault")))


def check_opsy(core):
    ready("opsy")
    for optimisation in ("-Os;-DNDEBUG", "-Og"):  # what ships, the debug build
        tree = configure_opsy(core, optimisation)
        build(tree)
        ctest(tree)


def check_freertos():
    ready("freertos", "opsy")
    tree = configure_freertos()
    build(tree)
    ctest(tree)
    # The README's recipe, built as an application takes Kymo: its event's text must read.
    example = configure("example", "examples/freertos-cmake", f"-DKYMO_FREERTOS_DIR={source('freertos').as_posix()}")
    build(example)
    if "text pressure {kpa} kPa" not in run(host(), "events", example / "example.elf", capture=True):
        raise Failed("the example's event does not read its text")


def build_zephyr(name, board, directory, *options):
    """Builds a Zephyr application as `west build` does, in build/check/<name>."""
    os.environ["ZEPHYR_BASE"] = str(source("zephyr"))
    tool("ninja")
    run(tool("cmake"), "-S", directory, "-B", BUILD / name, "-G", "Ninja", f"-DBOARD={board}",
        f"-DUSER_CACHE_DIR={(BUILD / 'zephyr-cache').as_posix()}",
        f"-DPython3_EXECUTABLE={Path(sys.executable).as_posix()}", *options)
    build(BUILD / name)
    return BUILD / name


def trace_zephyr(name, core):
    """The adapter's test application, recorded by the host with its trace checked."""
    board, machine = ZEPHYR_BOARDS[core]
    tree = build_zephyr(name, board, "target/zephyr/tests")
    run(sys.executable, "target/zephyr/tests/trace/trace.py", "--qemu", qemu(), "--machine", machine,
        "--image", tree / "zephyr/zephyr.elf", "--host", host())
    return tree


def west():
    if subprocess.run([sys.executable, "-c", "import west"], stderr=subprocess.DEVNULL).returncode != 0:
        raise Failed(f"west not found in {sys.executable}: pip install west=={PINS['west']}, "
                     "and the Zephyr sources' scripts/requirements-base.txt")


def check_zephyr(core):
    if " " in gcc():
        raise Failed(f"Zephyr takes no GCC in a path with a space: set ARM_GCC_ROOT to a short path of {gcc()}")
    os.environ.update(ZEPHYR_TOOLCHAIN_VARIANT="gnuarmemb", GNUARMEMB_TOOLCHAIN_PATH=Path(gcc()).as_posix())
    west(), clang_tidy(), ready("zephyr", "opsy")
    board, machine = ZEPHYR_BOARDS[core]
    tree = trace_zephyr(f"zephyr-{core}", core)
    tidy_files(tree, "--headers", "target/zephyr/include", "target/zephyr/kymo_zephyr.cpp",
               "target/zephyr/tests/application.cpp")

    bench, traced = "target/zephyr/tests/bench", "-DEXTRA_CONF_FILE=traced.conf"
    plain_tree = build_zephyr(f"zephyr-{core}-plain", board, bench)
    traced_tree = build_zephyr(f"zephyr-{core}-traced", board, bench, traced)
    tidy_files(traced_tree, f"{bench}/bench.cpp")
    run(sys.executable, "target/tests/overhead.py", "--profile", source("opsy") / "tests/qemu/bench/profile.py",
        "--machine", machine, "--plain", plain_tree / "zephyr/zephyr.elf",
        "--traced", traced_tree / "zephyr/zephyr.elf", "--expected", f"{bench}/overhead-{core}.json")
    if core == "m33":  # the bench of the NUCLEO-H563ZI, built only: it needs the board to run
        build_zephyr("zephyr-h563", "nucleo_h563zi", bench)
        build_zephyr("zephyr-h563-traced", "nucleo_h563zi", bench, traced)


def check_zephyr_sdk():
    sdk = Path(os.environ.get("ZEPHYR_SDK_INSTALL_DIR", "ZEPHYR_SDK_INSTALL_DIR, which is not set"))
    version = sdk / "sdk_version"
    if not version.is_file() or version.read_text().strip() != PINS["zephyr-sdk"]:
        raise Failed(f"no Zephyr SDK {PINS['zephyr-sdk']} in {sdk}")
    os.environ["ZEPHYR_TOOLCHAIN_VARIANT"] = "zephyr"
    west(), qemu(), source("zephyr"), host()
    for core in ZEPHYR_BOARDS:
        trace_zephyr(f"zephyr-sdk-{core}", core)


def check_format():
    compiler = tool("g++")
    BUILD.mkdir(parents=True, exist_ok=True)
    run(compiler, "-std=c++20", "-O1", "host/src/format/reference.cpp", "-o", BUILD / "reference")
    (BUILD / "reference.txt").write_text(run(BUILD / "reference", capture=True), encoding="utf-8", newline="\n")
    run(sys.executable, "host/src/format/compare.py", "host/src/format/reference.txt", BUILD / "reference.txt",
        "host/src/format/libstdc++.txt")


def check_audit():
    versioned("cargo-audit", tool("cargo-audit"), r"(\d+\.\d+\.\d+)", PINS["cargo-audit"],
              f"cargo install --locked cargo-audit --version {PINS['cargo-audit']}")
    run(tool("cargo"), "audit", "--file", "host/Cargo.lock", "--db", BUILD / "advisory-db")


# Each part: whether it is a default one, the sources it takes, what it checks, how.
PARTS = {
    "host": (True, (), "kymo and kymo-ui: build, tests, lints, format", check_host),
    "target": (True, (), "the target tests under QEMU, as C++17", lambda: check_target(17)),
    "cxx20": (True, (), "the target tests under QEMU, as C++20", lambda: check_target(20)),
    "opsy-m33": (True, ("opsy",), "the OpSy adapter on the Cortex-M33", lambda: check_opsy("m33")),
    "opsy-m4": (True, ("opsy",), "the OpSy adapter on the Cortex-M4", lambda: check_opsy("m4")),
    "freertos": (True, ("freertos", "opsy"), "the FreeRTOS adapter, and its example", check_freertos),
    "tidy": (False, ("opsy", "freertos"), "clang-tidy over the target code", check_tidy),
    "clang": (False, (), "the costs and durations built by Clang", check_clang),
    "zephyr-m3": (False, ("zephyr", "opsy"), "the Zephyr adapter on the Cortex-M3", lambda: check_zephyr("m3")),
    "zephyr-m33": (False, ("zephyr", "opsy"), "the Zephyr adapter on the Cortex-M33", lambda: check_zephyr("m33")),
    "zephyr-sdk": (False, ("zephyr",), "the Zephyr adapter built by Zephyr's SDK", check_zephyr_sdk),
    "format": (False, (), "the std::format reference against libstdc++ (g++)", check_format),
    "audit": (False, (), "the host's dependencies against RustSec, online", check_audit),
}


def main():
    sys.stdout.reconfigure(line_buffering=True, errors="replace")  # in order with the output of the commands
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("parts", nargs="*", metavar="PART", help="the parts to run; see --list")
    parser.add_argument("--list", action="store_true", help="list the parts")
    parser.add_argument("--fetch", action="store_true", help="fetch the parts' sources into build/sources, run nothing")
    parser.add_argument("--pin", choices=PINS, help="print a pinned version")
    for name, (directory, _) in SOURCES.items():
        parser.add_argument(f"--{name}", type=Path, metavar="DIR",
                            help=f"its sources (default: {directory.relative_to(ROOT).as_posix()})")
    options = parser.parse_args()
    unknown = [part for part in options.parts if part not in PARTS]
    if unknown:
        parser.error(f"no part {', '.join(unknown)}: {', '.join(PARTS)}")
    given = {name: getattr(options, name) for name in SOURCES if getattr(options, name)}
    if options.fetch and given:
        parser.error("--fetch fetches into build/sources: not with a source's directory")

    if options.pin:
        print(PINS[options.pin])
        return 0
    if options.list:
        for name, (default, _, what, _) in PARTS.items():
            print(f"{name:12}{'default  ' if default else '         '}{what}")
        return 0
    wanted = options.parts or [name for name, part in PARTS.items() if part[0]]
    if options.fetch:
        try:
            for name in SOURCES:
                if any(name in PARTS[part][1] for part in wanted):
                    fetch(name)
        except Failed as failure:
            sys.exit(f"check.py: {failure}")
        return 0
    for name, directory in given.items():
        SOURCES[name] = (directory.resolve(), SOURCES[name][1])

    results = {}
    for name in PARTS:
        if name not in wanted:
            continue
        print(f"\n== {name}: {PARTS[name][2]}")
        start = time.monotonic()
        try:
            PARTS[name][3]()
            verdict, why = "passed", ""
        except (Failed, OSError) as failure:
            verdict, why = "failed", str(failure)
            print(f"{name}: {why}")
        results[name] = (verdict, f"{time.monotonic() - start:5.0f} s  {why}")

    failed = [name for name, (verdict, _) in results.items() if verdict == "failed"]
    print(f"\n== {'FAILED: ' + ', '.join(failed) if failed else 'passed'}")
    for name in PARTS:
        verdict, detail = results.get(name, ("not run", ""))
        print(f"{verdict:9}{name:12}{detail}".rstrip())
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
