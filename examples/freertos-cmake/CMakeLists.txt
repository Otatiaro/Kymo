# A FreeRTOS application traced by Kymo, built with FreeRTOS-Kernel's own
# CMake, as an application of one's own takes Kymo (README, the CMake
# build). For QEMU's mps2-an386 (Cortex-M4F), which CI builds it for:
#
#   cmake -S examples/freertos-cmake -B build/example -G Ninja \
#         -DCMAKE_TOOLCHAIN_FILE=$PWD/target/cmake/arm-none-eabi.cmake \
#         -DKYMO_FREERTOS_DIR=<FreeRTOS-Kernel's sources>
#   cmake --build build/example
#
# It runs under QEMU, and kymo records it:
#   qemu-system-arm -machine mps2-an386 -kernel build/example/example.elf \
#       -nographic -monitor none -serial none -qmp tcp:127.0.0.1:4444,server=on,wait=off
#   kymo record --probe qemu --probe-id 127.0.0.1:4444 --elf build/example/example.elf
cmake_minimum_required(VERSION 3.20)
project(kymo_freertos_example C CXX ASM)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(KYMO_FREERTOS_DIR "" CACHE PATH "FreeRTOS-Kernel's sources")

# The core, for the kernel and the application alike.
set(core -mcpu=cortex-m4 -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16)
add_compile_options(${core} -Os -g -ffunction-sections -fdata-sections
	"$<$<COMPILE_LANGUAGE:CXX>:-fno-exceptions;-fno-rtti;-fno-threadsafe-statics>")
add_link_options(${core} --specs=nano.specs -nostartfiles -Wl,--gc-sections
	-T ${CMAKE_CURRENT_SOURCE_DIR}/mps2-an386.ld)

# Kymo: the library, and the FreeRTOS adapter's headers.
add_subdirectory(${CMAKE_CURRENT_SOURCE_DIR}/../../target kymo)

# The kernel's configuration: FreeRTOSConfig.h, which includes the adapter's
# trace.h, so the configuration takes kymo::freertos.
add_library(freertos_config INTERFACE)
target_include_directories(freertos_config SYSTEM INTERFACE ${CMAKE_CURRENT_SOURCE_DIR})
target_link_libraries(freertos_config INTERFACE kymo::freertos)

set(FREERTOS_PORT GCC_ARM_CM4F CACHE STRING "")
set(FREERTOS_HEAP 4 CACHE STRING "")
add_subdirectory(${KYMO_FREERTOS_DIR} freertos)

add_executable(example main.cpp startup.cpp)
set_target_properties(example PROPERTIES SUFFIX ".elf"
	LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/mps2-an386.ld)
target_include_directories(example PRIVATE ${CMAKE_CURRENT_SOURCE_DIR})
target_link_libraries(example PRIVATE freertos_kernel kymo::kymo)
# The adapter's unit, compiled here, with kymo_freertos_trace.hpp.
kymo_freertos_adapter(example)
