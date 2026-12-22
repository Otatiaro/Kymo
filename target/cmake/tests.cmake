# What the test builds share: target/tests, opsy/tests and freertos/tests.

# The tools the tests run, besides CMake's own (CMAKE_NM, CMAKE_OBJDUMP...).
# The host is built from host/ (cargo build --release). One not found does not
# stop the build: each test that takes it fails, naming it (kymo_test).
find_program(KYMO_QEMU qemu-system-arm HINTS "C:/Program Files/qemu")
find_program(KYMO_HOST kymo HINTS ${CMAKE_CURRENT_LIST_DIR}/../../host/target/release)
find_package(Python3 COMPONENTS Interpreter)
if(NOT Python3_Interpreter_FOUND)
	set(Python3_EXECUTABLE Python3_EXECUTABLE-NOTFOUND)
endif()

# A test that runs a command. When a tool among its arguments was not found,
# its value is <variable>-NOTFOUND: the test is registered all the same, and
# fails naming the variable.
#   kymo_test(<name> <command> <arguments>...)
function(kymo_test name)
	set(missing "")
	foreach(argument IN LISTS ARGN)
		if(argument MATCHES "([A-Za-z0-9_]+)-NOTFOUND$")
			string(APPEND missing " ${CMAKE_MATCH_1}")
		endif()
	endforeach()
	if(missing)
		add_test(NAME ${name} COMMAND ${CMAKE_COMMAND} "-DMISSING=${missing}"
			-P ${CMAKE_CURRENT_FUNCTION_LIST_DIR}/missing.cmake)
	else()
		add_test(NAME ${name} COMMAND ${ARGN})
	endif()
endfunction()
