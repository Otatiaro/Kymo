/**
 * @file    FreeRTOSConfig.h
 * @brief   The test application's kernel configuration, on the Cortex-M4
 *          (port ARM_CM4F) and the Cortex-M33 (port ARM_CM33_NTZ, the core
 *          left in the Secure state it starts in), under QEMU or, with
 *          KYMO_BOARD, on a NUCLEO-H563ZI. The bench's kernels define
 *          KYMO_BENCH, and KYMO_BENCH_BOARD on the board at 250 MHz.
 */
#ifndef FREERTOS_CONFIG_H
#define FREERTOS_CONFIG_H

#ifndef __ASSEMBLER__
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
/** @brief A failed configASSERT: says where, and fails the test. */
void application_assert(char const* file, uint32_t line);
#ifdef __cplusplus
}
#endif
#endif

#ifdef KYMO_BENCH_BOARD
#define configCPU_CLOCK_HZ 250000000UL  /* the bench's PLL1: board/h563_clock.hpp */
#elif defined(KYMO_BOARD)
#define configCPU_CLOCK_HZ 32000000UL   /* the STM32H563's reset clock: HSI, 64 MHz divided by 2 */
#else
#define configCPU_CLOCK_HZ 25000000UL
#endif
#define configTICK_RATE_HZ 1000
#define configUSE_PREEMPTION 1
#define configUSE_TIME_SLICING 0
#define configMAX_PRIORITIES 6
#define configMINIMAL_STACK_SIZE 256
#define configMAX_TASK_NAME_LEN 12
#define configTICK_TYPE_WIDTH_IN_BITS TICK_TYPE_WIDTH_32_BITS
#define configUSE_IDLE_HOOK 0
#define configUSE_TICK_HOOK 0
#define configUSE_TICKLESS_IDLE 0

#define configSUPPORT_STATIC_ALLOCATION 1
#define configSUPPORT_DYNAMIC_ALLOCATION 0
#define configKERNEL_PROVIDED_STATIC_MEMORY 1

#define configUSE_MUTEXES 1
#define configUSE_RECURSIVE_MUTEXES 1
#define configUSE_COUNTING_SEMAPHORES 1
#define configUSE_TASK_NOTIFICATIONS 1
#define configUSE_TIMERS 0
#define configUSE_TRACE_FACILITY 0

#define INCLUDE_vTaskPrioritySet 1
#define INCLUDE_uxTaskPriorityGet 1
#define INCLUDE_vTaskSuspend 1
#define INCLUDE_vTaskDelete 1
#define INCLUDE_vTaskDelay 1
#define INCLUDE_xTaskDelayUntil 1

/* The kernel at the lowest priority; the handlers that call it at 0x20 or
 * below, in the three upper bits every Cortex-M implements. */
#define configKERNEL_INTERRUPT_PRIORITY 0xE0
#define configMAX_SYSCALL_INTERRUPT_PRIORITY 0x20

/* ARM_CM33_NTZ: no TrustZone split, no MPU; the FPU as the image is built,
 * its context saved lazily where there is one, as the M4's port does. */
#define configENABLE_TRUSTZONE 0
#define configRUN_FREERTOS_SECURE_ONLY 1
#define configENABLE_MPU 0
#ifdef __ARM_FP
#define configENABLE_FPU 1
#else
#define configENABLE_FPU 0
#endif
#define configENABLE_MVE 0

/* The bench (KYMO_BENCH) times the kernel as a release ships it: without
 * assertions, as OpSy's and Zephyr's are timed. */
#ifndef KYMO_BENCH
#define configASSERT(condition)                          \
	do                                                   \
	{                                                    \
		if (!(condition))                                \
			application_assert(__FILE__, __LINE__);      \
	} while (0)
#endif

/* The bench's untraced build, the reference its traced build is measured
 * against, defines KYMO_UNTRACED. */
#ifndef KYMO_UNTRACED
#include <kymo/freertos/trace.h>
#endif

#endif
