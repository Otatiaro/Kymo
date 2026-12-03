# Kymo's target side, for an application's CMake build. Kymo is C++17: the
# project that adds it enables CXX, project(app C CXX).
#
#   add_subdirectory(<kymo>/target kymo)   # or FetchContent, SOURCE_SUBDIR target
#   target_link_libraries(app PRIVATE kymo::kymo)   # the library
#
# The FreeRTOS adapter: FreeRTOSConfig.h includes kymo/freertos/trace.h, so
# the kernel's build and the application's both take kymo::freertos, its
# headers; the adapter's unit, kymo_freertos.cpp, is compiled once, in the
# application, with its include paths, which give FreeRTOS's headers, its
# FreeRTOSConfig.h and the application's kymo_freertos_trace.hpp:
#
#   target_link_libraries(freertos_config INTERFACE kymo::freertos)
#   kymo_freertos_adapter(app)
#
# kymo::opsy is OpSy's hooks, header only. Zephyr's adapter is a Zephyr
# module: see zephyr/module.yml at the repository's root.
cmake_minimum_required(VERSION 3.20)

get_property(kymo_languages GLOBAL PROPERTY ENABLED_LANGUAGES)
if(NOT "CXX" IN_LIST kymo_languages)
	message(FATAL_ERROR "Kymo is C++17: enable CXX in the project that adds it, project(<name> C CXX)")
endif()

add_library(kymo INTERFACE)
add_library(kymo::kymo ALIAS kymo)
target_include_directories(kymo INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/include)
target_compile_features(kymo INTERFACE cxx_std_17)

add_library(kymo_freertos INTERFACE)
add_library(kymo::freertos ALIAS kymo_freertos)
target_include_directories(kymo_freertos INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/freertos/include)
target_link_libraries(kymo_freertos INTERFACE kymo)

set(KYMO_FREERTOS_UNIT ${CMAKE_CURRENT_SOURCE_DIR}/freertos/kymo_freertos.cpp CACHE INTERNAL "")

# Compiles the FreeRTOS adapter's unit in `target`, the application, which
# takes kymo::freertos too.
function(kymo_freertos_adapter target)
	target_sources(${target} PRIVATE ${KYMO_FREERTOS_UNIT})
	target_link_libraries(${target} PRIVATE kymo::freertos)
endfunction()

add_library(kymo_opsy INTERFACE)
add_library(kymo::opsy ALIAS kymo_opsy)
target_include_directories(kymo_opsy INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/opsy/include)
target_link_libraries(kymo_opsy INTERFACE kymo)
