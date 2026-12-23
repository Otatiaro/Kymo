cmake_minimum_required(VERSION 3.25)

# The OpSy adapter, on OpSy's own QEMU suite: the suite's images built with
# traced/opsy_hooks.hpp on their include path, so that every hook OpSy calls
# while the suite runs emits its event, through the tracer of opsy_trace.hpp. One core per build tree, like OpSy's:
#   cmake -S target/opsy/tests -B build/opsy-m33 -G Ninja \
#         -DCMAKE_TOOLCHAIN_FILE=$PWD/target/cmake/arm-none-eabi.cmake \
#         -DKYMO_OPSY_DIR=<OpSy's sources> -DOPSY_TARGET=m33 "-DOPSY_OPTIMISATION=-Os;-DNDEBUG"
#   cmake --build build/opsy-m33 && ctest --test-dir build/opsy-m33
project(kymo_opsy_tests CXX ASM)
enable_testing()
include(${CMAKE_CURRENT_SOURCE_DIR}/../../cmake/tests.cmake)

set(KYMO_OPSY_DIR "" CACHE PATH "OpSy's sources, at the commit the CI pins")
if(NOT EXISTS "${KYMO_OPSY_DIR}/hooks.hpp")
	message(FATAL_ERROR "KYMO_OPSY_DIR must name OpSy's sources (no hooks.hpp in '${KYMO_OPSY_DIR}')")
endif()

add_subdirectory(${KYMO_OPSY_DIR}/tests/qemu opsy)

set(kymo_include
	${CMAKE_CURRENT_SOURCE_DIR}/../../include
	${CMAKE_CURRENT_SOURCE_DIR}/../include
	${CMAKE_CURRENT_SOURCE_DIR}/../../tests/include
	${CMAKE_CURRENT_SOURCE_DIR})

foreach(image opsy_qemu_tests opsy_qemu_start_check opsy_qemu_before_start)
	target_include_directories(${image} PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${kymo_include})
endforeach()

# The fault image, traced: the adapter's events and the fault recording OpSy's
# test_faults.cpp checks, ahead of OpSy's own fault hooks.
target_include_directories(opsy_qemu_faults BEFORE PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/faults ${kymo_include})

# The bench, traced: its markers and the adapter's events together, ahead of
# OpSy's own bench hooks.
target_include_directories(opsy_qemu_bench BEFORE PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/bench ${kymo_include})

# An image of Kymo's own on OpSy, built as OpSy builds those of its suite:
# opsy_qemu_image(), with the variables it reads, then what OpSy's directory
# adds to its own images, debug information and the optimisation level.
# `hooks` is the directory of its opsy_hooks.hpp, "" for none:
#   kymo_opsy_image(<image> <hooks> <sources>...)
foreach(variable OPSY_CPU_FLAGS OPSY_ROOT OPSY_LINKER_SCRIPT_PATH)
	get_directory_property(${variable} DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION ${variable})
endforeach()
function(kymo_opsy_image image hooks)
	add_executable(${image} ${ARGN})
	opsy_qemu_image(${image})
	target_compile_options(${image} PRIVATE -g ${OPSY_OPTIMISATION})
	target_include_directories(${image} PRIVATE ${hooks} ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
endfunction()

# OpSy's suite with Kymo's directories on its include path and an event of
# its own, but no opsy_hooks.hpp: the program that forgot to declare its
# hooks. The host decodes it and warns (opsy_unhooked below).
get_target_property(suite_sources opsy_qemu_tests SOURCES)
kymo_opsy_image(opsy_untraced "" ${suite_sources} untraced/application.cpp)
target_link_options(opsy_untraced PRIVATE -Wl,--undefined=start_application)

# The call levels a fault carries (levels/levels.cpp): faults three calls
# deep, in a task, an interrupt handler, a floating-point frame and on a stack
# not the task's, each event read back from the ring and its words checked.
kymo_opsy_image(kymo_opsy_levels levels
	${KYMO_OPSY_DIR}/scheduler.cpp
	${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
	${KYMO_OPSY_DIR}/tests/qemu/qemu_irq.cpp
	levels/levels.cpp)

# A ring that holds the whole suite, some 3,000 events: none is lost, however
# long the machine leaves the host waiting.
target_compile_definitions(opsy_qemu_tests PRIVATE KYMO_TEST_RING_SLOTS=8192)
# The adapter's events read back from the ring, as a case of OpSy's suite.
target_sources(opsy_qemu_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/ring_check.cpp)
# The fault and levels hooks include the inspector. Other images build the
# same scheduler and IRQ sources with different hooks, under normal access.
set_property(SOURCE ring_check.cpp ${KYMO_OPSY_DIR}/tests/qemu/test_faults.cpp
	TARGET_DIRECTORY opsy_qemu_tests APPEND PROPERTY COMPILE_OPTIONS -fno-access-control)
set_property(SOURCE ${KYMO_OPSY_DIR}/scheduler.cpp TARGET_DIRECTORY opsy_qemu_faults
	APPEND PROPERTY COMPILE_OPTIONS "$<$<STREQUAL:$<TARGET_PROPERTY:NAME>,opsy_qemu_faults>:-fno-access-control>")
set_property(SOURCE levels/levels.cpp ${KYMO_OPSY_DIR}/scheduler.cpp ${KYMO_OPSY_DIR}/tests/qemu/qemu_irq.cpp
	APPEND PROPERTY COMPILE_OPTIONS "$<$<STREQUAL:$<TARGET_PROPERTY:NAME>,kymo_opsy_levels>:-fno-access-control>")
# The application's durations across OpSy's contexts, as a case of the suite.
target_sources(opsy_qemu_tests PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/durations_check.cpp)

# OpSy's suite recorded by the host through QEMU's monitor, and the trace
# checked against what the scheduler does (target/tests/opsy_trace.py).
set(scripts ${CMAKE_CURRENT_SOURCE_DIR}/../../tests)
get_directory_property(machine DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION OPSY_QEMU_MACHINE)
kymo_test(opsy_trace_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/opsy_trace.py
	--qemu ${KYMO_QEMU} --machine ${machine}
	--image $<TARGET_FILE:opsy_qemu_tests> --host ${KYMO_HOST})

# The traced suite never sleeps (the adapter's idle_wait): no WFI in its code.
kymo_test(opsy_awake_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/opsy_awake.py
	--objdump ${CMAKE_OBJDUMP} --image $<TARGET_FILE:opsy_qemu_tests>)

# The trace oracle's handling of the SWO on packets no clean capture holds.
kymo_test(opsy_oracle_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/opsy_oracle_test.py)

# The host's warning on an image that runs OpSy without Kymo's hooks: one
# with an event of its own decodes and warns; one with no event at all
# fails saying why; the traced suite is not warned about.
kymo_test(opsy_unhooked_${OPSY_TARGET} ${KYMO_HOST} events $<TARGET_FILE:opsy_untraced>)
set_tests_properties(opsy_unhooked_${OPSY_TARGET} PROPERTIES
	PASS_REGULAR_EXPRESSION "warning: the image runs OpSy without Kymo's hooks"
	FAIL_REGULAR_EXPRESSION "error:")
kymo_test(opsy_unhooked_bare_${OPSY_TARGET} ${KYMO_HOST} events $<TARGET_FILE:opsy_qemu_notify_check>)
set_tests_properties(opsy_unhooked_bare_${OPSY_TARGET} PROPERTIES
	PASS_REGULAR_EXPRESSION "error: .*no event type ids \\(\\.kymo\\.ids\\). the image runs OpSy without Kymo's hooks")
kymo_test(opsy_hooked_${OPSY_TARGET} ${KYMO_HOST} events $<TARGET_FILE:opsy_qemu_tests>)
set_tests_properties(opsy_hooked_${OPSY_TARGET} PROPERTIES FAIL_REGULAR_EXPRESSION "warning:")

# The call levels image's own verdict, at the pace OpSy's suite runs; then
# the image recorded by the host, each fault's probable callers named by
# kymo decode --meaning (target/tests/opsy_levels.py).
kymo_test(kymo_opsy_levels_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/run_qemu.py
	--qemu ${KYMO_QEMU} --machine ${machine}
	--image $<TARGET_FILE:kymo_opsy_levels> --icount-shift 5)
set_tests_properties(kymo_opsy_levels_${OPSY_TARGET} PROPERTIES TIMEOUT 120)
kymo_test(kymo_opsy_levels_host_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/opsy_levels.py
	--qemu ${KYMO_QEMU} --machine ${machine}
	--image $<TARGET_FILE:kymo_opsy_levels> --host ${KYMO_HOST})

# What tracing adds to each path of OpSy's bench, against its record: the
# bench with OpSy's own hooks and the traced one. The records are of the build
# that ships, in the configuration of OpSy's baseline: no such test in another.
kymo_opsy_image(opsy_bench_plain ${KYMO_OPSY_DIR}/tests/qemu/bench
	${KYMO_OPSY_DIR}/scheduler.cpp
	${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
	${KYMO_OPSY_DIR}/tests/qemu/bench/bench.cpp)
if(OPSY_OPTIMISATION STREQUAL "-Os;-DNDEBUG")
	kymo_test(opsy_overhead_${OPSY_TARGET} ${Python3_EXECUTABLE} ${scripts}/overhead.py
		--profile ${KYMO_OPSY_DIR}/tests/qemu/bench/profile.py
		--qemu ${KYMO_QEMU} --machine ${machine} --nm ${CMAKE_NM}
		--plain $<TARGET_FILE:opsy_bench_plain> --traced $<TARGET_FILE:opsy_qemu_bench>
		--expected ${CMAKE_CURRENT_SOURCE_DIR}/bench/overhead-${OPSY_TARGET}.json)
else()
	message(STATUS "opsy_overhead_${OPSY_TARGET} not registered: its record is of -DOPSY_OPTIMISATION=-Os;-DNDEBUG")
endif()

# The programs of a NUCLEO-H563ZI, a Cortex-M33 (board/). Built in every m33
# tree, so that they keep compiling; recorded through the board's ST-Link and
# checked with -DKYMO_OPSY_BOARD=<VID:PID:SERIAL of it>, on a build with -Os
# and NDEBUG, as an image ships. Needs probe-rs to flash them.
set(KYMO_OPSY_BOARD "" CACHE STRING "The VID:PID:SERIAL of the NUCLEO-H563ZI's ST-Link, to record board/")
if(OPSY_TARGET STREQUAL "m33")
	# Another chip of the STM32H5 family, for measuring: its memories
	# (board/stm32h523.ld), with board.cpp's KYMO_BOARD_HSI.
	set(KYMO_OPSY_BOARD_LINKER "${KYMO_OPSY_DIR}/tests/qemu/bench/stm32h563zi.ld" CACHE FILEPATH
		"The board image's linker script")
	set(OPSY_LINKER_SCRIPT_PATH ${KYMO_OPSY_BOARD_LINKER})
	set(board_base ${KYMO_OPSY_DIR}/scheduler.cpp ${KYMO_OPSY_DIR}/tests/qemu/startup.cpp)

	# A traced image of the board. Its ring holds 80 ms of the board's 12,600
	# slots a second: a probe read on a Windows host stalls for 20 ms at times,
	# longer than the 256 slots of the other images last.
	#   kymo_opsy_board_image(<image> <source> [<definitions>...])
	function(kymo_opsy_board_image image source)
		kymo_opsy_image(${image} traced ${board_base} board/${source})
		target_compile_definitions(${image} PRIVATE KYMO_TEST_RING_SLOTS=1024 ${ARGN})
	endfunction()

	# opsy_board, and opsy_board_swo, which leaves the handlers to SWO alone: the
	# interrupts family off.
	kymo_opsy_board_image(opsy_board board.cpp)
	kymo_opsy_board_image(opsy_board_swo board.cpp KYMO_BOARD_INTERRUPTS_ON_SWO)
	# The order of start_swo() that opsy_board does not take.
	kymo_opsy_board_image(opsy_board_order_anchor_first board.cpp KYMO_BOARD_ANCHOR_FIRST)
	# A program in several namespaces, to record and view by namespace: built,
	# not checked.
	kymo_opsy_board_image(opsy_board_modules modules.cpp)
	kymo_opsy_board_image(opsy_board_fault fault.cpp)
	kymo_opsy_board_image(opsy_board_controller controller.cpp)
	kymo_opsy_board_image(opsy_board_member member.cpp)
	kymo_opsy_board_image(opsy_board_fault_free fault_free.cpp)
	# Without hooks nor ring; its register accesses are counted even when the
	# accessor is inlined.
	kymo_opsy_image(opsy_board_second_start "" ${board_base} board/second_start.cpp)
	set_property(SOURCE board/second_start.cpp APPEND PROPERTY COMPILE_OPTIONS -finstrument-functions -fno-access-control)

	if(KYMO_OPSY_BOARD)
		find_program(KYMO_PROBE_RS probe-rs)

		# One board and one probe: the tests take them one at a time, even under ctest -j.
		#   kymo_opsy_board_test(<name> <script> <arguments>...)
		function(kymo_opsy_board_test name script)
			kymo_test(${name} ${Python3_EXECUTABLE} ${scripts}/${script} ${ARGN}
				--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD})
			set_tests_properties(${name} PROPERTIES TIMEOUT 120 RESOURCE_LOCK nucleo_h563)
		endfunction()

		kymo_opsy_board_test(opsy_board_h563 opsy_board.py
			--image $<TARGET_FILE:opsy_board> --host ${KYMO_HOST} --nm ${CMAKE_NM})
		kymo_opsy_board_test(opsy_board_swo_h563 opsy_board.py --interrupts-on-swo
			--image $<TARGET_FILE:opsy_board_swo> --host ${KYMO_HOST} --nm ${CMAKE_NM})
		# The adapter keeps the idle awake: the host never reads the target as zeros.
		set_tests_properties(opsy_board_h563 opsy_board_swo_h563 PROPERTIES
			TIMEOUT 300 FAIL_REGULAR_EXPRESSION "read as zeros")

		# A fault in a task: the trace frozen and the core held, the fault recorded
		# and checked.
		kymo_opsy_board_test(opsy_board_fault_h563 opsy_board_fault.py
			--image $<TARGET_FILE:opsy_board_fault> --host ${KYMO_HOST})

		# An alarm now and then: recorded, and each alarm traced to its cause.
		kymo_opsy_board_test(opsy_board_controller_h563 opsy_board_controller.py
			--image $<TARGET_FILE:opsy_board_controller> --host ${KYMO_HOST})

		# The anchor on the least capable comparator, in both orders of start_swo().
		# No recording: the registers and the session's flag are all it checks.
		kymo_opsy_board_test(opsy_board_order_h563 opsy_board_order.py
			--anchor-first $<TARGET_FILE:opsy_board_order_anchor_first>
			--watch-first $<TARGET_FILE:opsy_board> --nm ${CMAKE_NM})

		# A second start() writes nothing, its registers read back: the call's
		# result, configure's calls and the registers it could have set read by the
		# program and by the probe.
		kymo_opsy_board_test(opsy_board_second_start_h563 opsy_board_second_start.py
			--image $<TARGET_FILE:opsy_board_second_start> --nm ${CMAKE_NM})

		# A watched member gets its comparator and fires: a value curve of g_obj.x in
		# `kymo stats`, its samples the written values, and `kymo check` bounding them.
		kymo_opsy_board_test(opsy_board_member_h563 opsy_board_member.py
			--image $<TARGET_FILE:opsy_board_member> --host ${KYMO_HOST} --nm ${CMAKE_NM})

		# A real fault without a task: the fault of a program where nothing has
		# started a task, captured and decoded by the host: the core's context,
		# unknown, not a task's.
		kymo_opsy_board_test(opsy_board_fault_free_h563 opsy_board_fault.py --without-task
			--image $<TARGET_FILE:opsy_board_fault_free> --host ${KYMO_HOST})
	endif()
elseif(KYMO_OPSY_BOARD)
	message(FATAL_ERROR "board/ runs on the STM32H563, a Cortex-M33: OPSY_TARGET must be m33")
endif()
