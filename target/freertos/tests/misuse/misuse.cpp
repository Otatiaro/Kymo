/**
 * @file    misuse.cpp
 * @brief   The functions trace.h declares take the kernel's handles, each its
 *          own type. With no macro, each is called with the handle of its
 *          type and compiles; each KYMO_TEST_VARIANT_<VARIANT> passes a
 *          handle where another is expected, which must not compile
 *          (CMakeLists.txt gives the error each one must give).
 */
// clang-format off: FreeRTOS.h before the kernel's other headers
#include <FreeRTOS.h>
#include <event_groups.h>
#include <queue.h>
#include <stream_buffer.h>
#include <task.h>
// clang-format on

#include <kymo/freertos/trace.h>

#include <cstdint>

/** @brief What the kernel's macros pass, each to its function. */
void trace_points(TaskHandle_t task, QueueHandle_t queue, EventGroupHandle_t group, StreamBufferHandle_t stream,
                  std::uint32_t const* frame)
{
	kymo_freertos_starting(task);
	kymo_freertos_task_create(task, 1, "task");
	kymo_freertos_task_switched_in(task);
	kymo_freertos_task_priority_set(task, 1);
	kymo_freertos_task_priority_inherit(task, 1);
	kymo_freertos_task_priority_disinherit(task, 1);
	kymo_freertos_moved_task_to_ready_state(task);
	kymo_freertos_task_delay(1);
	kymo_freertos_task_delay_until(1);
	kymo_freertos_task_suspend(task);
	kymo_freertos_task_resume(task);
	kymo_freertos_blocking_on_queue_receive(queue);
	kymo_freertos_blocking_on_queue_send(queue);
	kymo_freertos_blocking_on_queue_peek(queue);
	kymo_freertos_task_notify_take_block(0);
	kymo_freertos_task_notify_wait_block(0);
	kymo_freertos_event_group_sync_block(group);
	kymo_freertos_event_group_wait_bits_block(group);
	kymo_freertos_blocking_on_stream_buffer_send(stream);
	kymo_freertos_blocking_on_stream_buffer_receive(stream);
	kymo_freertos_task_notify(task);
	kymo_freertos_mutex_taken(queue);
	kymo_freertos_mutex_released(queue);
	kymo_freertos_mutex_blocked(queue);
	kymo_freertos_isr_enter();
	kymo_freertos_isr_exit();
	kymo_freertos_fault(frame, 0xFFFFFFFD);
	// Each variant makes one of these two calls wrong.
#if defined(KYMO_TEST_VARIANT_QUEUE_AS_TASK)
	kymo_freertos_task_delete(queue);
	kymo_freertos_queue_send(queue);
#elif defined(KYMO_TEST_VARIANT_TASK_AS_QUEUE)
	kymo_freertos_task_delete(task);
	kymo_freertos_queue_send(task);
#elif defined(KYMO_TEST_VARIANT_VOID_POINTER)
	kymo_freertos_task_delete(static_cast<void*>(task));
	kymo_freertos_queue_send(queue);
#else
	kymo_freertos_task_delete(task);
	kymo_freertos_queue_send(queue);
#endif
}
