# Kymo's target side, for an application's CMake build:
#
#   add_subdirectory(<kymo>/target kymo)   # or FetchContent, SOURCE_SUBDIR target
#   target_link_libraries(app PRIVATE kymo::kymo)       # the library
#   target_link_libraries(app PRIVATE kymo::freertos)   # and an adapter
#
# kymo::kymo is the headers of target/include, C++17. kymo::freertos adds the
# FreeRTOS adapter: its headers, and its unit, kymo_freertos.cpp, compiled in
# the application with its include paths, which give FreeRTOS's headers, its
# FreeRTOSConfig.h, and the application's kymo_freertos_trace.hpp (see the
# unit). kymo::opsy is OpSy's hooks, header only. Zephyr's adapter is a Zephyr
# module: see zephyr/module.yml at the repository's root.
cmake_minimum_required(VERSION 3.20)
project(kymo LANGUAGES CXX)

add_library(kymo INTERFACE)
add_library(kymo::kymo ALIAS kymo)
target_include_directories(kymo INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/include)
target_compile_features(kymo INTERFACE cxx_std_17)

add_library(kymo_freertos INTERFACE)
add_library(kymo::freertos ALIAS kymo_freertos)
target_sources(kymo_freertos INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/freertos/kymo_freertos.cpp)
target_include_directories(kymo_freertos INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/freertos/include)
target_link_libraries(kymo_freertos INTERFACE kymo)

add_library(kymo_opsy INTERFACE)
add_library(kymo::opsy ALIAS kymo_opsy)
target_include_directories(kymo_opsy INTERFACE ${CMAKE_CURRENT_SOURCE_DIR}/opsy/include)
target_link_libraries(kymo_opsy INTERFACE kymo)
