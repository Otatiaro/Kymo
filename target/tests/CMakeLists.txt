cmake_minimum_required(VERSION 3.25)

# Target-side tests that need only the toolchain. Configure with it, then run
# them with ctest:
#   cmake -S target/tests -B build/tests -G Ninja \
#         -DCMAKE_TOOLCHAIN_FILE=$PWD/target/cmake/arm-none-eabi.cmake
#   cmake --build build/tests && ctest --test-dir build/tests
project(kymo_tests CXX C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

enable_testing()

get_filename_component(bin "${CMAKE_CXX_COMPILER}" DIRECTORY)
find_program(KYMO_READELF arm-none-eabi-readelf HINTS "${bin}" REQUIRED)
find_program(KYMO_NM arm-none-eabi-nm HINTS "${bin}" REQUIRED)
find_program(KYMO_SIZE arm-none-eabi-size HINTS "${bin}" REQUIRED)

# The cores every test runs on.
set(KYMO_CPUS cortex-m33 cortex-m4 cortex-m7)

# Type ids, at each optimisation level and with link-time optimisation: two
# translation units sharing a type, linked with --gc-sections and no linker
# script, where any linker warning fails the build.
foreach(cpu ${KYMO_CPUS})
	foreach(variant Og Os O2 Os-lto)
		set(target type-id-${cpu}-${variant})
		string(REPLACE "-lto" "" level ${variant})
		set(options -mcpu=${cpu} -mthumb -${level})
		if(variant MATCHES "lto")
			list(APPEND options -flto)
		endif()
		add_executable(${target} type_id/first.cpp type_id/second.cpp)
		set_target_properties(${target} PROPERTIES SUFFIX ".elf")
		target_include_directories(${target} PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../include)
		target_compile_options(${target} PRIVATE ${options}
			-g -Wall -Wextra -Werror
			-ffunction-sections -fdata-sections
			-fno-exceptions -fno-rtti -fno-threadsafe-statics)
		target_link_options(${target} PRIVATE ${options}
			-nostdlib -Wl,--gc-sections -Wl,--fatal-warnings -Wl,-e,test_entry)
		add_test(NAME ${target}
			COMMAND ${CMAKE_COMMAND} -DELF=$<TARGET_FILE:${target}>
				-DREADELF=${KYMO_READELF} -DNM=${KYMO_NM}
				-P ${CMAKE_CURRENT_SOURCE_DIR}/type_id/check.cmake)
	endforeach()
endforeach()

# Images run under QEMU. Without QEMU or Python the tests are still
# registered, and fail saying what is missing.
find_program(KYMO_QEMU qemu-system-arm HINTS "C:/Program Files/qemu")
find_package(Python3 COMPONENTS Interpreter)

add_test(NAME register-access COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/register_access.py)

set(friends ${CMAKE_CURRENT_SOURCE_DIR}/friends/check.py)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${friends})
if(Python3_EXECUTABLE)
	execute_process(COMMAND ${Python3_EXECUTABLE} ${friends} --list OUTPUT_VARIABLE forgeries
		OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY)
	add_test(NAME friend-coverage COMMAND ${Python3_EXECUTABLE} ${friends})
else()
	add_test(NAME friend-coverage COMMAND ${CMAKE_COMMAND} -E echo "missing: Python")
	set_tests_properties(friend-coverage PROPERTIES WILL_FAIL TRUE)
endif()
foreach(pair IN LISTS forgeries)
	string(REPLACE ":" ";" pair "${pair}")
	list(GET pair 0 header)
	list(GET pair 1 variant)
	string(TOLOWER "${variant}" suffix)
	string(REPLACE "_" "-" suffix "${suffix}")
	add_test(NAME friend-forged-${suffix}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include "-DKYMO_HEADER=<kymo/${header}.hpp>"
			-D${variant} ${CMAKE_CURRENT_SOURCE_DIR}/friends/forged.cpp)
	if(variant MATCHES "_INSPECTOR$|^TRACE$")
		set(diagnostic "is private within this context")
	else()
		set(diagnostic "redefinition of")
	endif()
	set_tests_properties(friend-forged-${suffix} PROPERTIES PASS_REGULAR_EXPRESSION "${diagnostic}")
endforeach()

set(missing "")
foreach(tool KYMO_QEMU Python3_EXECUTABLE)
	if(NOT ${tool})
		list(APPEND missing ${tool})
	endif()
endforeach()

# Each instruction takes 2^shift ns of virtual time. An instruction must last
# longer than a SysTick tick for an interrupt to land on every instruction
# (qemu/preempt.hpp). The images check it: at shift 6, four of the six already
# miss the first instruction of the called function; 7 is the lowest that holds.
set(KYMO_ICOUNT_SHIFT 7 CACHE STRING "QEMU -icount shift for the preemption tests")

# The QEMU machine and linker script of each core.
set(machine_cortex-m33 mps2-an505)
set(script_cortex-m33 ${CMAKE_CURRENT_SOURCE_DIR}/qemu/armv8m.ld)
set(machine_cortex-m4 mps2-an386)
set(script_cortex-m4 ${CMAKE_CURRENT_SOURCE_DIR}/qemu/armv7m.ld)
set(machine_cortex-m7 mps2-an500)
set(script_cortex-m7 ${CMAKE_CURRENT_SOURCE_DIR}/qemu/armv7m.ld)

# An image for QEMU, at an optimisation level, with link-time optimisation
# when it ends in -lto (Os-lto), linked by the machine's script or a board's:
#   kymo_qemu_image(<name> <cpu> <level> SOURCES <files> [DEFINITIONS <defs>] [SCRIPT <ld>])
function(kymo_qemu_image name cpu level)
	cmake_parse_arguments(PARSE_ARGV 3 arg "" "SCRIPT" "SOURCES;DEFINITIONS")
	set(lto "")
	if(level MATCHES "-lto$")
		string(REPLACE "-lto" "" level ${level})
		set(lto -${level} -flto)
	endif()
	set(script ${script_${cpu}})
	if(arg_SCRIPT)
		set(script ${arg_SCRIPT})
	endif()
	add_executable(${name} ${arg_SOURCES} qemu/startup.cpp)
	set_target_properties(${name} PROPERTIES SUFFIX ".elf"
		LINK_DEPENDS "${script};${CMAKE_CURRENT_SOURCE_DIR}/qemu/sections.ld")
	target_include_directories(${name} PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/include)
	target_compile_definitions(${name} PRIVATE ${arg_DEFINITIONS})
	if(COMMAND kymo_clang_headers)
		kymo_clang_headers(${cpu} headers)
		target_compile_options(${name} PRIVATE ${headers})
	endif()
	target_compile_options(${name} PRIVATE -mcpu=${cpu} -mthumb -${level}
		-g -Wall -Wextra -Werror
		-ffunction-sections -fdata-sections
		$<$<COMPILE_LANGUAGE:CXX>:-fno-exceptions -fno-rtti -fno-threadsafe-statics> ${lto})
	target_link_options(${name} PRIVATE -mcpu=${cpu} -mthumb ${lto}
		-nostdlib -nostartfiles -Wl,--gc-sections
		-L${CMAKE_CURRENT_SOURCE_DIR}/qemu -T ${script})
endfunction()

# A test that runs a Python script, or fails saying what is missing:
#   kymo_qemu_command(<name> <script> <arguments>...)
function(kymo_qemu_command name)
	if(missing)
		add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: ${missing}")
		set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
	else()
		add_test(NAME ${name} COMMAND ${Python3_EXECUTABLE} ${ARGN})
	endif()
endfunction()

# An image that reports its own verdict, run under QEMU:
#   kymo_qemu_test(<name> <cpu> <level> SOURCES <files> [DEFINITIONS <defs>] [ICOUNT])
function(kymo_qemu_test name cpu level)
	cmake_parse_arguments(PARSE_ARGV 3 arg "ICOUNT" "" "SOURCES;DEFINITIONS")
	kymo_qemu_image(${name} ${cpu} ${level} SOURCES ${arg_SOURCES} DEFINITIONS ${arg_DEFINITIONS})
	set(icount "")
	if(arg_ICOUNT)
		set(icount --icount-shift ${KYMO_ICOUNT_SHIFT})
	endif()
	kymo_qemu_command(${name} ${CMAKE_CURRENT_SOURCE_DIR}/run_qemu.py
		--qemu ${KYMO_QEMU} --machine ${machine_${cpu}} --image $<TARGET_FILE:${name}> ${icount})
endfunction()

# The README's packet channel and its routing, each the code block that opens
# with its first line, copied as it is into the build (readme/), which
# packets/packets.cpp includes: the README shows the code the test runs.
set(readme ${CMAKE_CURRENT_SOURCE_DIR}/../../README.md)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${readme})
file(READ ${readme} readme_text)
string(REPLACE "\r\n" "\n" readme_text "${readme_text}\n")
function(kymo_readme_block first_line file)
	set(fence "```cpp\n")
	string(FIND "${readme_text}" "${fence}${first_line}" start)
	if(start EQUAL -1)
		message(FATAL_ERROR "README.md: no cpp block opening with \"${first_line}\"")
	endif()
	string(LENGTH "${fence}" length)
	math(EXPR start "${start} + ${length}")
	string(SUBSTRING "${readme_text}" ${start} -1 block)
	# The first fence after the opening one closes the block: a bare one.
	string(FIND "${block}" "\n```" end)
	set(closing "")
	if(NOT end EQUAL -1)
		string(SUBSTRING "${block}" ${end} 5 closing)
	endif()
	if(NOT closing STREQUAL "\n```\n")
		message(FATAL_ERROR "README.md: the cpp block opening with \"${first_line}\" is not closed")
	endif()
	string(SUBSTRING "${block}" 0 ${end} block)
	file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/readme/${file} "${block}\n")
endfunction()
kymo_readme_block("/// Each event as one packet:" uart_channel.hpp)
kymo_readme_block("/// Each family to its channel:" uart_routing.hpp)

# Only these units inspect private state. In particular packets.cpp, which
# compiles the README examples, keeps the application's access checks.
set_property(SOURCE
	channels/channels.cpp control/control.cpp decode/decode.cpp durations/durations.cpp dwt/dwt.cpp dwt/second_start.cpp
	emit/empty.cpp emit/lap.cpp emit/padding.cpp emit/preemption.cpp packets/inspect.cpp
	qemu/startup.cpp record/lap.cpp record/record.cpp text/text.cpp values/values.cpp
	APPEND PROPERTY COMPILE_OPTIONS -fno-access-control)
# Counts the register accesses, inlined ones too (access_counter.hpp).
set_property(SOURCE dwt/second_start.cpp APPEND PROPERTY COMPILE_OPTIONS -finstrument-functions)

foreach(cpu ${KYMO_CPUS})
	foreach(level Og Os O2)
		# Lock-free writes: an interrupt that emits, at every instruction of an emit.
		kymo_qemu_test(emit-preemption-${cpu}-${level} ${cpu} ${level} ICOUNT
			SOURCES emit/preemption.cpp qemu/preempt.cpp)
		# A writer preempted for a full lap: what the host takes as intact is,
		# and the writer counts itself lapped.
		kymo_qemu_test(emit-lap-${cpu}-${level} ${cpu} ${level} ICOUNT
			SOURCES emit/lap.cpp qemu/preempt.cpp)
		# An empty event, in each form, copies no byte of the stack into its
		# slot: the key of a keyed one alone.
		kymo_qemu_test(emit-empty-${cpu}-${level} ${cpu} ${level} SOURCES emit/empty.cpp)
		# A keyed begin copies no byte of the stack into its slot: the padding
		# after its key or its event is written as zeros.
		kymo_qemu_test(emit-padding-${cpu}-${level} ${cpu} ${level} SOURCES emit/padding.cpp)
		# The control word: value from reset, filter by family, freeze, and
		# enable() and disable() interrupted at every instruction.
		kymo_qemu_test(control-${cpu}-${level} ${cpu} ${level} ICOUNT
			SOURCES control/control.cpp qemu/preempt.cpp)
		# The DWT data trace: the comparator chosen against real chips' registers,
		# whatever the order of anchor() and watch() (at compile time); start()
		# returning what configure returns, and anchor() and watch() refusing under QEMU,
		# which models no comparator.
		kymo_qemu_test(dwt-${cpu}-${level} ${cpu} ${level} SOURCES dwt/dwt.cpp)
		# A second start(): false, its configure not called, no register accessed.
		kymo_qemu_test(dwt-second-start-${cpu}-${level} ${cpu} ${level} SOURCES dwt/second_start.cpp)
	endforeach()
	# A channel that is not a ring, the README's uart_channel, beside a ring
	# in one image: each event its packet, byte for byte, in its family's
	# channel, and none once its family is disabled.
	kymo_qemu_test(packets-${cpu}-Os ${cpu} Os SOURCES packets/packets.cpp packets/inspect.cpp)
	target_include_directories(packets-${cpu}-Os PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/readme)
endforeach()

# What the host reads from an image, checked against the image itself. Needs
# the host, built from host/ (cargo build --release):
# - layout: the event layouts from the DWARF (kymo events) against what the
#   compiler laid out;
# - decode: a copy of the ring (kymo decode) against the events written to it;
# - record: what the host records of a running image through QEMU's monitor
#   (kymo record), against the values each event carries;
# - symbols: pointer fields named from the ELF by kymo record, against the
#   functions and objects the image points at;
# - text: events whose types declare a text, written by kymo decode with their
#   fields' values (std::format's specifications), against what the image
#   says; text-bad, a text naming a field its event lacks, refused;
# - durations: begins and ends paired by kymo decode, stats and check, against
#   the durations the image measures;
# - values: the numeric fields of application events read as curves by kymo
#   stats and check, against the values the image emits.
find_program(KYMO_HOST kymo HINTS ${CMAKE_CURRENT_SOURCE_DIR}/../../host/target/release)
foreach(test layout decode record symbols text text-bad durations values)
	string(REGEX REPLACE "-bad$" "" source ${test})
	set(definitions "")
	set(option "")
	if(test STREQUAL text-bad)
		set(definitions KYMO_TEST_BAD_TEXT)
		set(option --bad)
	endif()
	foreach(cpu ${KYMO_CPUS})
		foreach(level Og Os Os-lto)
			set(name ${test}-${cpu}-${level})
			kymo_qemu_image(${name} ${cpu} ${level} SOURCES ${source}/${source}.cpp DEFINITIONS ${definitions})
			if(KYMO_HOST)
				kymo_qemu_command(${name}
					${CMAKE_CURRENT_SOURCE_DIR}/${source}/${source}.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
					--image $<TARGET_FILE:${name}> --host ${KYMO_HOST} ${option})
			else()
				add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST")
				set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
			endif()
		endforeach()
	endforeach()
endforeach()

# - no-text: the texts of the durations image, an application that only emits
#   its events, are in its DWARF, never in what the target loads
#   (objcopy -O binary). The text image prints its texts, so holds them.
foreach(cpu ${KYMO_CPUS})
	foreach(level Og Os Os-lto)
		set(name no-text-${cpu}-${level})
		if(KYMO_HOST AND Python3_EXECUTABLE)
			add_test(NAME ${name} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/no_text.py
				--host ${KYMO_HOST} --objcopy ${CMAKE_OBJCOPY} --image $<TARGET_FILE:durations-${cpu}-${level}>)
		else()
			add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST or Python")
			set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
		endif()
	endforeach()
endforeach()

# - interrupts: the device interrupts named from the DWARF's IRQn_Type, in
#   SvdGenerator's convention, in a vendor's CMSIS one, or in both (none
#   named, a warning); then with an SVD file naming those the DWARF does not.
#   kymo events reads the image, which does not run.
foreach(convention svdgenerator cmsis both)
	set(sources interrupts/interrupts.cpp)
	set(definitions "")
	if(NOT convention STREQUAL cmsis)
		list(APPEND definitions KYMO_TEST_SVDGENERATOR)
	endif()
	if(NOT convention STREQUAL svdgenerator)
		list(APPEND sources interrupts/cmsis.c)
		list(APPEND definitions KYMO_TEST_CMSIS)
	endif()
	foreach(cpu ${KYMO_CPUS})
		foreach(level Og Os Os-lto)
			set(image interrupts-${convention}-${cpu}-${level})
			kymo_qemu_image(${image} ${cpu} ${level} SOURCES ${sources} DEFINITIONS ${definitions})
			foreach(svd none device)
				set(name ${image})
				set(option "")
				if(svd STREQUAL device)
					set(name ${image}-svd)
					set(option --svd ${CMAKE_CURRENT_SOURCE_DIR}/interrupts/device.svd)
				endif()
				if(KYMO_HOST AND Python3_EXECUTABLE)
					add_test(NAME ${name} COMMAND ${Python3_EXECUTABLE}
						${CMAKE_CURRENT_SOURCE_DIR}/interrupts/interrupts.py --host ${KYMO_HOST}
						--image $<TARGET_FILE:${image}> --convention ${convention} ${option})
				else()
					add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST or Python")
					set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
				endif()
			endforeach()
		endforeach()
	endforeach()
endforeach()

# - members: the data members of a static object, watched by the DWT, named
#   `object.member` and read as their types from the DWARF by kymo stats, on
#   captures of SWO alone written with the image's ELF. The image does not run.
foreach(cpu ${KYMO_CPUS})
	foreach(level Og Os Os-lto)
		set(name members-${cpu}-${level})
		kymo_qemu_image(${name} ${cpu} ${level} SOURCES members/members.cpp)
		if(KYMO_HOST AND Python3_EXECUTABLE)
			add_test(NAME ${name} COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/members/members.py
				--host ${KYMO_HOST} --nm ${KYMO_NM} --image $<TARGET_FILE:${name}>)
		else()
			add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST or Python")
			set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
		endif()
	endforeach()
endforeach()

# - record-killed: the host killed while it records, amid the traffic or
#   once the target is stopped, its capture read back up to where it was cut.
foreach(cpu ${KYMO_CPUS})
	kymo_qemu_image(record-killed-${cpu}-Os ${cpu} Os SOURCES record/record.cpp)
	foreach(when running paused)
		set(name record-killed-${when}-${cpu}-Os)
		if(KYMO_HOST)
			kymo_qemu_command(${name}
				${CMAKE_CURRENT_SOURCE_DIR}/record/record.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
				--image $<TARGET_FILE:record-killed-${cpu}-Os> --host ${KYMO_HOST} --killed ${when})
		else()
			add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST")
			set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
		endif()
	endforeach()
endforeach()

# - board-h743: the record image on a NUCLEO-H743ZI (Cortex-M7), both caches
#   on and the ring in cached SRAM, recorded through probe-rs and checked as
#   record does (board/board.py). Built always, so that its board code keeps
#   compiling; recorded with -DKYMO_BOARD_H743=<VID:PID:SERIAL of its ST-Link>.
#   Out of the CI: it needs the board.
kymo_qemu_image(record-h743-Os cortex-m7 Os SOURCES record/record.cpp board/h743.cpp
	SCRIPT ${CMAKE_CURRENT_SOURCE_DIR}/board/h743.ld)
set(KYMO_BOARD_H743 "" CACHE STRING "probe-rs VID:PID:SERIAL of the NUCLEO-H743ZI's ST-Link, to record board/")
if(KYMO_BOARD_H743)
	find_program(KYMO_PROBE_RS probe-rs REQUIRED)
	add_test(NAME board-h743
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/board.py
			--image $<TARGET_FILE:record-h743-Os> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_BOARD_H743})
	set_tests_properties(board-h743 PROPERTIES TIMEOUT 180)
endif()

# - channels: two rings in one image, each event in the ring of its family,
#   each ring read by its name; without a name, the host lists both. An event
#   reaches the channel that channel() names at compile time, not the one it
#   would return at run time.
foreach(cpu ${KYMO_CPUS})
	set(name channels-${cpu}-Os)
	kymo_qemu_image(${name} ${cpu} Os SOURCES channels/channels.cpp)
	if(KYMO_HOST)
		kymo_qemu_command(${name}
			${CMAKE_CURRENT_SOURCE_DIR}/channels/channels.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
			--image $<TARGET_FILE:${name}> --host ${KYMO_HOST})
	else()
		add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST")
		set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
	endif()
endforeach()

# A family with no route does not compile once one of its events is emitted;
# with its route, the same source compiles.
foreach(variant routed unrouted)
	set(definitions "")
	if(variant STREQUAL routed)
		set(definitions -DKYMO_TEST_ROUTED)
	endif()
	add_test(NAME channels-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-Wall -Wextra -Werror ${definitions}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/channels/unrouted.cpp)
endforeach()
set_tests_properties(channels-unrouted PROPERTIES
	PASS_REGULAR_EXPRESSION "error: [^\n]*on<kymo::family::scheduling>")

# A channel, ring or not, receives a kymo::record from the tracer alone,
# checked the same for every channel: the use the README shows, a channel
# passing its record to the ring while it writes, compiles, and so does a
# channel that is a member of a static object (clean); each
# misuse, with the error it must give, does not: a record made outside the
# tracer (forged), a record kept past write() (replayed), a payload written
# as another type to a channel that is not a ring (mismatched), an event not
# copied byte for byte (not-copyable), a channel to the contract before
# kymo::record (old-channel), a channel whose write() takes anything, which
# would send the record in place of the event (generic-channel), an event
# larger than its ring (too-large), a channel() the compiler cannot evaluate:
# not constexpr (not-constexpr), returning what a pointer designates at run
# time (pointed) or a static variable of its own (static-local), a pointer to
# the record's bytes (kept-bytes) or to the record (kept-address), a payload
# copied past the end of its buffer (too-small, past-end), to elements wider
# than a byte (wide-buffer), to const ones (const-buffer) or through a view,
# whose number of elements its type does not give (view-buffer).
set(channel_misuse_errors
	clean ""
	forged "error: [^\n]*record[^\n]* is private within this context"
	replayed "error: no matching function for call to 'std::optional<kymo::record<[^\n]*>::emplace\\("
	mismatched "error: static assertion failed: a payload is written as its own type, or as begin_of it"
	not-copyable "error: static assertion failed: an event is copied byte for byte"
	old-channel "error: no matching function for call to[^\n]*write\\(kymo::record<"
	generic-channel "error: static assertion failed: a channel's write takes a kymo::record, never the bare event"
	too-large "error: static assertion failed: the event does not fit in the ring"
	not-constexpr "error: static assertion failed: a family's channel is a static object, which a constexpr channel\\(\\) returns"
	pointed "error: static assertion failed: a family's channel is a static object, which a constexpr channel\\(\\) returns"
	static-local "error: static assertion failed: a family's channel is a static object, which a constexpr channel\\(\\) returns"
	kept-bytes "error: [^\n]*bytes[^\n]* is private within this context"
	kept-address "error: use of deleted function[^\n]*operator&"
	too-small "error: static assertion failed: the payload does not fit in the buffer"
	past-end "error: static assertion failed: the payload does not fit in the buffer"
	wide-buffer "error: static assertion failed: a payload is copied to an array of std::byte, std::uint8_t or char, not const"
	const-buffer "error: static assertion failed: a payload is copied to an array of std::byte, std::uint8_t or char, not const"
	view-buffer "error: no matching function for call to '[^\n]*copy_to\\(")
while(channel_misuse_errors)
	list(POP_FRONT channel_misuse_errors variant expected)
	string(TOUPPER "${variant}" macro)
	string(REPLACE "-" "_" macro "${macro}")
	add_test(NAME channel-misuse-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-Wall -Wextra -Werror -DKYMO_TEST_VARIANT_${macro}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/channel/misuse.cpp)
	if(expected)
		set_tests_properties(channel-misuse-${variant} PROPERTIES PASS_REGULAR_EXPRESSION "${expected}")
	endif()
endwhile()

# The DWT is configured through the session start() passes, once, and only as
# its checks allow: the use the README shows compiles (started); each misuse,
# with the error it must give, does not. retune() keeps start()'s baud rate
# (retune-baud); a member is watched in a static object only (member-*); the
# state and the writes to the hardware are the session's alone (*-written).
set(dwt_session_errors
	started ""
	forged "error: [^\n]*session[^\n]* is private within this context"
	static-call "error: cannot call member function[^\n]*without object"
	started-written "error: [^\n]*started[^\n]* is private within this context"
	no-configuration "error: no matching function for call to 'start<"
	generic "static assertion failed: start<TraceClock>\\(configure\\): configure is a function or a lambda bool\\(kymo::dwt::session<Baud>\\)"
	discarded "error: ignoring return value[^\n]*start"
	unchecked "error: ignoring return value[^\n]*watch"
	local "error: [^\n]*local[^\n]*(static storage duration|not a constant expression)"
	local-ring "error: [^\n]*ring[^\n]*(static storage duration|not a constant expression)"
	not-a-ring "static assertion failed: anchor<&ring>\\(\\) takes a kymo::ring"
	wide "static assertion failed: a comparator watches 1, 2 or 4 bytes"
	tick-period "static assertion failed: a tick period is 64 or 1024 cycles times 1 to 16"
	baud-zero "static assertion failed: the baud rate is not zero"
	swapped "static assertion failed: the baud rate is at most the trace clock"
	inexact "static assertion failed: the TPIU divides the trace clock by a whole number"
	too-slow "static assertion failed: the TPIU divides the trace clock by 8192 at most"
	retune-inexact "static assertion failed: the TPIU divides the trace clock by a whole number"
	retune-unchecked "error: ignoring return value[^\n]*retune"
	retune-baud "error: no matching function for call to '[^\n]*retune<16000000, 4000000>\\(\\)"
	member-local "error: [^\n]*local[^\n]*(static storage duration|not a constant expression)"
	member-wide "static assertion failed: a comparator watches 1, 2 or 4 bytes"
	member-other "static assertion failed: watch<&object, &Type::member>\\(\\) takes a data member of the object's type"
	member-packed "static assertion failed: a comparator watches an address aligned on its size: not a member of a packed type"
	baud-written "error: [^\n]*swo_baud[^\n]* is private within this context"
	control-written "error: [^\n]*word[^\n]* is private within this context"
	prescaler-written "error: [^\n]*set_prescaler[^\n]* is private within this context"
	comparator-written "error: [^\n]*set_comparator[^\n]* is private within this context"
	word-written "error: lvalue required as left operand of assignment"
	function-written "error: lvalue required as left operand of assignment")
while(dwt_session_errors)
	list(POP_FRONT dwt_session_errors variant expected)
	string(TOUPPER "${variant}" macro)
	string(REPLACE "-" "_" macro "${macro}")
	add_test(NAME dwt-session-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-Wall -Wextra -Werror -DKYMO_TEST_VARIANT_${macro}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/dwt/session.cpp)
	if(expected)
		set_tests_properties(dwt-session-${variant} PROPERTIES PASS_REGULAR_EXPRESSION "${expected}")
	endif()
endwhile()

# On a core without the DWT's data trace, a Cortex-M23, kymo.hpp compiles as
# long as start() is not called (without-start); start(), which it brings
# (start), and dwt.hpp (header) do not compile.
foreach(variant without-start start header)
	string(TOUPPER "${variant}" macro)
	string(REPLACE "-" "_" macro "${macro}")
	add_test(NAME dwt-core-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m23 -mthumb -fsyntax-only
			-Wall -Wextra -Werror -DKYMO_TEST_VARIANT_${macro}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/dwt/core.cpp)
	if(NOT variant STREQUAL without-start)
		set_tests_properties(dwt-core-${variant} PROPERTIES PASS_REGULAR_EXPRESSION
			"static assertion failed: kymo/dwt.hpp needs ARMv7-M or ARMv8-M Mainline: the DWT data trace")
	endif()
endforeach()

# The fault capture the adapters share, and the check of their events'
# padding: their use compiles (clean); each misuse, with the error it must
# give, does not: the event dropped (discarded), the frame and EXC_RETURN
# swapped (swapped), a size for the task's stack (raw-stack), its base and
# size swapped (stack-swapped), the capture before the adapters shared it
# (old-api, old-stack-top), the body the two captures share called on its own
# (body), an event with padding (padded).
set(fault_misuse_errors
	clean ""
	discarded "error: ignoring return value[^\n]*capture_fault"
	swapped "error: invalid conversion from 'uint32_t'[^\n]* to 'const void\\*'"
	raw-stack "error: no matching function for call to 'capture_fault\\("
	stack-swapped "error: invalid conversion from 'unsigned int' to 'const void\\*'"
	old-api "error: 'fault_returns' is not a member of 'kymo'"
	old-stack-top "error: 'main_stack_top' is not a member of 'kymo'"
	body "error: [^\n]*capture[^\n]* is private within this context"
	padded "error: static assertion failed: an adapter's event has no padding")
while(fault_misuse_errors)
	list(POP_FRONT fault_misuse_errors variant expected)
	string(TOUPPER "${variant}" macro)
	string(REPLACE "-" "_" macro "${macro}")
	add_test(NAME fault-misuse-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-Wall -Wextra -Werror -DKYMO_TEST_VARIANT_${macro}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include ${CMAKE_CURRENT_SOURCE_DIR}/fault/misuse.cpp)
	if(expected)
		set_tests_properties(fault-misuse-${variant} PROPERTIES PASS_REGULAR_EXPRESSION "${expected}")
	endif()
endwhile()

# enable<F>() and disable<F>() take the family as a template argument: every
# family of the enumeration compiles (clean); a value outside it does not,
# past the end or far past it, where the shift would leave the word
# (*-outside, *-next), nor does the family as an ordinary argument
# (*-argument), which would let such a value through.
# Emitting an event checks its kymo_family against the same bounds.
set(control_misuse_errors
	clean ""
	enable-outside "error: static assertion failed: not a kymo::family"
	disable-outside "error: static assertion failed: not a kymo::family"
	enable-next "error: static assertion failed: not a kymo::family"
	event-outside "error: static assertion failed: not a kymo::family"
	event-next "error: static assertion failed: not a kymo::family"
	enable-argument "error: no matching function for call to 'enable\\(kymo::family\\)'"
	disable-argument "error: no matching function for call to 'disable\\(kymo::family\\)'")
while(control_misuse_errors)
	list(POP_FRONT control_misuse_errors variant expected)
	string(TOUPPER "${variant}" macro)
	string(REPLACE "-" "_" macro "${macro}")
	add_test(NAME control-misuse-${variant}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=cortex-m4 -mthumb -fsyntax-only
			-Wall -Wextra -Werror -DKYMO_TEST_VARIANT_${macro}
			-I ${CMAKE_CURRENT_SOURCE_DIR}/../include -I ${CMAKE_CURRENT_SOURCE_DIR}/include
			${CMAKE_CURRENT_SOURCE_DIR}/control/misuse.cpp)
	if(expected)
		set_tests_properties(control-misuse-${variant} PROPERTIES PASS_REGULAR_EXPRESSION "${expected}")
	endif()
endwhile()

# A fault with no current task (OpSy before its first task) reads no word of
# the stack: the frame alone, where a stack of unknown bounds is searched.
foreach(cpu ${KYMO_CPUS})
	foreach(level Og Os O2)
		kymo_qemu_test(fault-no-task-${cpu}-${level} ${cpu} ${level} SOURCES fault/no_task.cpp)
	endforeach()
endforeach()

# - record-member: rings that are members of static objects, private,
#   inherited or nested, each named and recorded by the host as record does.
set_property(SOURCE record/member.cpp APPEND PROPERTY COMPILE_OPTIONS -fno-access-control)
foreach(cpu ${KYMO_CPUS})
	foreach(level Og Os Os-lto)
		set(name record-member-${cpu}-${level})
		kymo_qemu_image(${name} ${cpu} ${level} SOURCES record/member.cpp record/member_unit.cpp)
		if(KYMO_HOST)
			kymo_qemu_command(${name}
				${CMAKE_CURRENT_SOURCE_DIR}/record/record.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
				--image $<TARGET_FILE:${name}> --host ${KYMO_HOST}
				--channels app::heir.events app::nest.inner.events app::own.events)
		else()
			add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST")
			set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
		endif()
	endforeach()
endforeach()

# - record-lap: writers held for more than a lap while the host records,
#   which follows (it reads each held writer before the lap) or falls behind
#   (the lap comes between two of its reads).
foreach(cpu ${KYMO_CPUS})
	foreach(lap follows behind)
		if(lap STREQUAL follows)
			set(hold_pause 1000000)
		else()
			set(hold_pause 0)
		endif()
		set(name record-lap-${lap}-${cpu}-Os)
		kymo_qemu_image(${name} ${cpu} Os SOURCES record/lap.cpp qemu/preempt.cpp
			DEFINITIONS KYMO_TEST_HOLD_PAUSE=${hold_pause})
		if(KYMO_HOST)
			kymo_qemu_command(${name}
				${CMAKE_CURRENT_SOURCE_DIR}/record/record.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
				--image $<TARGET_FILE:${name}> --host ${KYMO_HOST} --lap ${lap} --icount-shift ${KYMO_ICOUNT_SHIFT})
			# Whether the host follows depends on how fast it reads: alone,
			# not slowed down by tests run alongside.
			set_tests_properties(${name} PROPERTIES RUN_SERIAL ON)
		else()
			add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} -E echo "missing: KYMO_HOST")
			set_tests_properties(${name} PROPERTIES WILL_FAIL ON)
		endif()
	endforeach()
endforeach()

# What an emit costs, in instructions executed under QEMU, held against the
# record of each CPU and level (cost/cost-<cpu>-<level>.json), the disabled
# path included. QEMU counts instructions; cycles are measured on hardware.
# The builds that ship: -Os and -O2, not the debug build. Clang's builds
# (cmake/arm-none-eabi-clang.cmake) have no record: they hold the
# application's events at the cost of the plain emit, nothing more.
foreach(cpu ${KYMO_CPUS})
	foreach(level Os O2)
		set(record --expected ${CMAKE_CURRENT_SOURCE_DIR}/cost/cost-${cpu}-${level}.json)
		if(CMAKE_CXX_COMPILER_ID STREQUAL "Clang")
			set(record "")
		endif()
		kymo_qemu_image(cost-${cpu}-${level} ${cpu} ${level} SOURCES cost/cost.cpp)
		kymo_qemu_image(cost-baseline-${cpu}-${level} ${cpu} ${level} SOURCES cost/cost.cpp
			DEFINITIONS KYMO_COST_BASELINE)
		kymo_qemu_command(cost-${cpu}-${level}
			${CMAKE_CURRENT_SOURCE_DIR}/cost.py --qemu ${KYMO_QEMU} --machine ${machine_${cpu}}
			--nm ${KYMO_NM} --size ${KYMO_SIZE}
			--image $<TARGET_FILE:cost-${cpu}-${level}>
			--baseline $<TARGET_FILE:cost-baseline-${cpu}-${level}>
			${record})
	endforeach()
endforeach()
