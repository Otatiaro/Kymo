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
# OpSy's own bench hooks. bench/overhead.py then holds what tracing adds to
# each path against its record.
target_include_directories(opsy_qemu_bench BEFORE PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/bench ${kymo_include})

# OpSy's suite with Kymo's directories on its include path and an event of
# its own, but no opsy_hooks.hpp: the program that forgot to declare its
# hooks. The host decodes it and warns (opsy_unhooked below).
get_target_property(suite_sources opsy_qemu_tests SOURCES)
add_executable(opsy_untraced ${suite_sources} ${CMAKE_CURRENT_SOURCE_DIR}/untraced/application.cpp)
foreach(variable OPSY_CPU_FLAGS OPSY_ROOT OPSY_LINKER_SCRIPT_PATH)
	get_directory_property(${variable} DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION ${variable})
endforeach()
opsy_qemu_image(opsy_untraced)
target_compile_options(opsy_untraced PRIVATE -g ${OPSY_OPTIMISATION})
target_link_options(opsy_untraced PRIVATE -Wl,--undefined=start_application)
target_include_directories(opsy_untraced PRIVATE ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})

# The call levels a fault carries (levels/levels.cpp): faults three calls
# deep, in a task, an interrupt handler, a floating-point frame and on a stack
# not the task's, each event read back from the ring and its words checked.
add_executable(kymo_opsy_levels
	${KYMO_OPSY_DIR}/scheduler.cpp
	${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
	${KYMO_OPSY_DIR}/tests/qemu/qemu_irq.cpp
	${CMAKE_CURRENT_SOURCE_DIR}/levels/levels.cpp)
opsy_qemu_image(kymo_opsy_levels)
target_compile_options(kymo_opsy_levels PRIVATE -g ${OPSY_OPTIMISATION})
target_include_directories(kymo_opsy_levels BEFORE PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/levels ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})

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
# checked against what the scheduler does (trace/trace.py). It needs the host
# built (cargo build --release in host/), QEMU and Python, or fails saying
# which is missing.
get_directory_property(machine DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION OPSY_QEMU_MACHINE)
find_program(KYMO_QEMU qemu-system-arm HINTS "C:/Program Files/qemu")
find_program(KYMO_HOST kymo HINTS ${CMAKE_CURRENT_SOURCE_DIR}/../../../host/target/release)
find_package(Python3 COMPONENTS Interpreter)
set(missing "")

# The traced suite never sleeps (the adapter's idle_wait): no WFI in its code.
add_test(NAME opsy_awake_${OPSY_TARGET}
	COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/awake/awake.py
		--objdump ${CMAKE_OBJDUMP} --image $<TARGET_FILE:opsy_qemu_tests>)

# The trace oracle's handling of the SWO on packets no clean capture holds.
add_test(NAME opsy_oracle_${OPSY_TARGET}
	COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/trace/oracle_test.py)

foreach(tool KYMO_QEMU KYMO_HOST Python3_EXECUTABLE)
	if(NOT ${tool})
		list(APPEND missing ${tool})
	endif()
endforeach()
if(missing)
	add_test(NAME opsy_trace_${OPSY_TARGET} COMMAND ${CMAKE_COMMAND} -E echo "missing: ${missing}")
	set_tests_properties(opsy_trace_${OPSY_TARGET} PROPERTIES WILL_FAIL ON)
else()
	add_test(NAME opsy_trace_${OPSY_TARGET}
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/trace/trace.py
			--qemu ${KYMO_QEMU} --machine ${machine}
			--image $<TARGET_FILE:opsy_qemu_tests> --host ${KYMO_HOST})

	# The host's warning on an image that runs OpSy without Kymo's hooks: one
	# with an event of its own decodes and warns; one with no event at all
	# fails saying why; the traced suite is not warned about.
	add_test(NAME opsy_unhooked_${OPSY_TARGET} COMMAND ${KYMO_HOST} events $<TARGET_FILE:opsy_untraced>)
	set_tests_properties(opsy_unhooked_${OPSY_TARGET} PROPERTIES
		PASS_REGULAR_EXPRESSION "warning: the image runs OpSy without Kymo's hooks"
		FAIL_REGULAR_EXPRESSION "error:")
	add_test(NAME opsy_unhooked_bare_${OPSY_TARGET} COMMAND ${KYMO_HOST} events $<TARGET_FILE:opsy_qemu_notify_check>)
	set_tests_properties(opsy_unhooked_bare_${OPSY_TARGET} PROPERTIES
		PASS_REGULAR_EXPRESSION "error: .*no event type ids \\(\\.kymo\\.ids\\). the image runs OpSy without Kymo's hooks")
	add_test(NAME opsy_hooked_${OPSY_TARGET} COMMAND ${KYMO_HOST} events $<TARGET_FILE:opsy_qemu_tests>)
	set_tests_properties(opsy_hooked_${OPSY_TARGET} PROPERTIES FAIL_REGULAR_EXPRESSION "warning:")

	# The call levels image's own verdict, at the pace OpSy's suite runs; then
	# the image recorded by the host, each fault's probable callers named by
	# kymo decode --meaning (levels/levels.py).
	add_test(NAME kymo_opsy_levels_${OPSY_TARGET}
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/../../tests/run_qemu.py
			--qemu ${KYMO_QEMU} --machine ${machine}
			--image $<TARGET_FILE:kymo_opsy_levels> --icount-shift 5)
	set_tests_properties(kymo_opsy_levels_${OPSY_TARGET} PROPERTIES TIMEOUT 120)
	add_test(NAME kymo_opsy_levels_host_${OPSY_TARGET}
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/levels/levels.py
			--qemu ${KYMO_QEMU} --machine ${machine}
			--image $<TARGET_FILE:kymo_opsy_levels> --host ${KYMO_HOST})
endif()

# An OpSy program on a NUCLEO-H563ZI (board/board.cpp), recorded through its
# ST-Link and checked (board/board.py): with -DKYMO_OPSY_BOARD=<ST-Link serial
# number>, on an M33 build with -Os and NDEBUG, as an image ships. Needs
# probe-rs to flash it.
set(KYMO_OPSY_BOARD "" CACHE STRING "The serial number of the NUCLEO-H563ZI's ST-Link, to build and record board/")
if(KYMO_OPSY_BOARD)
	if(NOT OPSY_TARGET STREQUAL "m33")
		message(FATAL_ERROR "board/ runs on the STM32H563, a Cortex-M33: OPSY_TARGET must be m33")
	endif()
	get_directory_property(OPSY_CPU_FLAGS DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION OPSY_CPU_FLAGS)
	get_directory_property(OPSY_ROOT DIRECTORY ${KYMO_OPSY_DIR}/tests/qemu DEFINITION OPSY_ROOT)
	# Another chip of the STM32H5 family, for measuring: its memories
	# (board/stm32h523.ld), with board.cpp's KYMO_BOARD_HSI.
	set(KYMO_OPSY_BOARD_LINKER "${KYMO_OPSY_DIR}/tests/qemu/bench/stm32h563zi.ld" CACHE FILEPATH
		"The board image's linker script")
	set(OPSY_LINKER_SCRIPT_PATH ${KYMO_OPSY_BOARD_LINKER})
	find_program(KYMO_PROBE_RS probe-rs)
	# opsy_board, and opsy_board_swo, which leaves the handlers to SWO alone
	# (KYMO_BOARD_INTERRUPTS_ON_SWO): the interrupts family off.
	foreach(image opsy_board opsy_board_swo)
		add_executable(${image}
			${KYMO_OPSY_DIR}/scheduler.cpp
			${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
			${CMAKE_CURRENT_SOURCE_DIR}/board/board.cpp)
		opsy_qemu_image(${image})
		# What OpSy's directory adds to its own images: debug information and
		# the optimisation level.
		target_compile_options(${image} PRIVATE -g ${OPSY_OPTIMISATION})
		# 80 ms of the board's 12,600 slots a second: a probe read on a
		# Windows host stalls for 20 ms at times, longer than the 256 slots of
		# the other images last.
		target_compile_definitions(${image} PRIVATE KYMO_TEST_RING_SLOTS=1024)
		target_include_directories(${image} PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	endforeach()
	target_compile_definitions(opsy_board_swo PRIVATE KYMO_BOARD_INTERRUPTS_ON_SWO)
	add_test(NAME opsy_board_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/board.py
			--image $<TARGET_FILE:opsy_board> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD} --nm ${CMAKE_NM})
	add_test(NAME opsy_board_swo_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/board.py --interrupts-on-swo
			--image $<TARGET_FILE:opsy_board_swo> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD} --nm ${CMAKE_NM})
	# The adapter keeps the idle awake: the host never reads the target as zeros.
	set_tests_properties(opsy_board_h563 opsy_board_swo_h563 PROPERTIES
		TIMEOUT 300 FAIL_REGULAR_EXPRESSION "read as zeros")

	# A program of the same board in several namespaces (board/modules.cpp),
	# to record and view by namespace: built, not checked.
	add_executable(opsy_board_modules
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/modules.cpp)
	opsy_qemu_image(opsy_board_modules)
	target_compile_options(opsy_board_modules PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_modules PRIVATE KYMO_TEST_RING_SLOTS=1024)
	target_include_directories(opsy_board_modules PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})

	# A fault in a task (board/fault.cpp): the trace frozen and the core held,
	# the fault recorded and checked (board/fault.py).
	add_executable(opsy_board_fault
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/fault.cpp)
	opsy_qemu_image(opsy_board_fault)
	target_compile_options(opsy_board_fault PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_fault PRIVATE KYMO_TEST_RING_SLOTS=1024)
	target_include_directories(opsy_board_fault PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_fault_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/fault.py
			--image $<TARGET_FILE:opsy_board_fault> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD})
	set_tests_properties(opsy_board_fault_h563 PROPERTIES TIMEOUT 120)

	# An alarm now and then (board/controller.cpp): recorded, and each alarm
	# traced to its cause (board/controller.py).
	add_executable(opsy_board_controller
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/controller.cpp)
	opsy_qemu_image(opsy_board_controller)
	target_compile_options(opsy_board_controller PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_controller PRIVATE KYMO_TEST_RING_SLOTS=1024)
	target_include_directories(opsy_board_controller PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_controller_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/controller.py
			--image $<TARGET_FILE:opsy_board_controller> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD})
	set_tests_properties(opsy_board_controller_h563 PROPERTIES TIMEOUT 120)

	# The anchor on the least capable comparator, in both orders of
	# start_swo() (board/order.py): the anchor-first image, built with
	# -DKYMO_BOARD_ANCHOR_FIRST, and opsy_board itself, watch-first. No
	# recording: the registers and the session's flag are all it checks.
	add_executable(opsy_board_order_anchor_first
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/board.cpp)
	opsy_qemu_image(opsy_board_order_anchor_first)
	target_compile_options(opsy_board_order_anchor_first PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_order_anchor_first PRIVATE KYMO_TEST_RING_SLOTS=1024 KYMO_BOARD_ANCHOR_FIRST)
	target_include_directories(opsy_board_order_anchor_first PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_order_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/order.py
			--anchor-first $<TARGET_FILE:opsy_board_order_anchor_first>
			--watch-first $<TARGET_FILE:opsy_board>
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD} --nm ${CMAKE_NM})
	set_tests_properties(opsy_board_order_h563 PROPERTIES TIMEOUT 120)

	# A second start() writes nothing, its registers read back
	# (board/second_start.py): the call's result, configure's calls and the
	# registers it could have set read by the program and by the probe.
	add_executable(opsy_board_second_start
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/second_start.cpp)
	opsy_qemu_image(opsy_board_second_start)
	target_compile_options(opsy_board_second_start PRIVATE -g ${OPSY_OPTIMISATION})
	# Count register accesses even when the accessor is inlined.
	set_property(SOURCE board/second_start.cpp APPEND PROPERTY COMPILE_OPTIONS -finstrument-functions -fno-access-control)
	target_include_directories(opsy_board_second_start PRIVATE ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_second_start_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/second_start.py
			--image $<TARGET_FILE:opsy_board_second_start>
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD} --nm ${CMAKE_NM})
	set_tests_properties(opsy_board_second_start_h563 PROPERTIES TIMEOUT 120)

	# A watched member gets its comparator and fires (board/member.py): a
	# value curve of g_obj.x in `kymo stats`, its samples the written values,
	# and `kymo check` bounding them.
	add_executable(opsy_board_member
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/member.cpp)
	opsy_qemu_image(opsy_board_member)
	target_compile_options(opsy_board_member PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_member PRIVATE KYMO_TEST_RING_SLOTS=1024)
	target_include_directories(opsy_board_member PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_member_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/member.py
			--image $<TARGET_FILE:opsy_board_member> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD} --nm ${CMAKE_NM})
	set_tests_properties(opsy_board_member_h563 PROPERTIES TIMEOUT 120)

	# A real fault without a task (board/fault_free.cpp): the fault of a
	# program where nothing has started a task, captured and decoded by the
	# host (board/fault_free.py): the core's context, unknown, not a task's.
	add_executable(opsy_board_fault_free
		${KYMO_OPSY_DIR}/scheduler.cpp
		${KYMO_OPSY_DIR}/tests/qemu/startup.cpp
		${CMAKE_CURRENT_SOURCE_DIR}/board/fault_free.cpp)
	opsy_qemu_image(opsy_board_fault_free)
	target_compile_options(opsy_board_fault_free PRIVATE -g ${OPSY_OPTIMISATION})
	target_compile_definitions(opsy_board_fault_free PRIVATE KYMO_TEST_RING_SLOTS=1024)
	target_include_directories(opsy_board_fault_free PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/traced ${KYMO_OPSY_DIR}/tests/qemu ${kymo_include})
	add_test(NAME opsy_board_fault_free_h563
		COMMAND ${Python3_EXECUTABLE} ${CMAKE_CURRENT_SOURCE_DIR}/board/fault_free.py
			--image $<TARGET_FILE:opsy_board_fault_free> --host ${KYMO_HOST}
			--probe-rs ${KYMO_PROBE_RS} --probe-id ${KYMO_OPSY_BOARD})
	set_tests_properties(opsy_board_fault_free_h563 PROPERTIES TIMEOUT 120)

	# One board and one probe: the tests take them one at a time, even under ctest -j.
	set_tests_properties(opsy_board_h563 opsy_board_swo_h563 opsy_board_fault_h563 opsy_board_controller_h563
		opsy_board_order_h563 opsy_board_second_start_h563 opsy_board_member_h563 opsy_board_fault_free_h563
		PROPERTIES RESOURCE_LOCK nucleo_h563)
endif()
