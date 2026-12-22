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

# A test that compiles a source, C++17 with every warning an error, and passes
# if it compiles or, given the error it must be refused with, a regular
# expression, if GCC gives that error ("" for none):
#   kymo_compile_test(<name> <cpu> <source> <error> [<options>...])
# The errors are GCC's: with another compiler, no such test is registered.
if(NOT CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
	message(STATUS "Compile tests not registered: they expect GCC's errors, not ${CMAKE_CXX_COMPILER_ID}'s")
endif()
function(kymo_compile_test name cpu source error)
	if(NOT CMAKE_CXX_COMPILER_ID STREQUAL "GNU")
		return()
	endif()
	add_test(NAME ${name}
		COMMAND ${CMAKE_CXX_COMPILER} -std=c++17 -mcpu=${cpu} -mthumb -fsyntax-only -Wall -Wextra -Werror
			-I ${CMAKE_CURRENT_FUNCTION_LIST_DIR}/../include ${ARGN} ${CMAKE_CURRENT_SOURCE_DIR}/${source})
	if(error)
		set_tests_properties(${name} PROPERTIES PASS_REGULAR_EXPRESSION "${error}")
	endif()
endfunction()

# The compile tests of a source with variants, <prefix>-<variant> each, which
# defines KYMO_TEST_VARIANT_<VARIANT>:
#   kymo_variant_tests(<prefix> <cpu> <source> "<options>" <variant> <error> [<variant> <error>]...)
function(kymo_variant_tests prefix cpu source options)
	while(ARGN)
		list(POP_FRONT ARGN variant error)
		string(TOUPPER "${variant}" macro)
		string(REPLACE "-" "_" macro "${macro}")
		kymo_compile_test(${prefix}-${variant} ${cpu} ${source} "${error}" -DKYMO_TEST_VARIANT_${macro} ${options})
	endwhile()
endfunction()
