/**
 * @file    kymo_freertos.cpp
 * @brief   The FreeRTOS adapter's unit: the functions trace.h's macros call,
 *          each emitting its event (events.hpp) through the application's
 *          tracer.
 *
 * The application builds this unit with its sources, and gives it its
 * tracer in a header of its own on the include path, kymo_freertos_trace.hpp:
 *
 *     #include "trace.hpp" // the application's tracer
 *
 *     namespace kymo::freertos
 *     {
 *     using trace = ::trace;
 *     }
 */
#include <kymo/fault.hpp>
#include <kymo/freertos/events.hpp>
#include <kymo/freertos/trace.h>
#include <kymo/kymo.hpp>
#include <kymo/registers.hpp>

#include <kymo_freertos_trace.hpp>

#include <algorithm>
#include <cstdint>

// The kernel's ticks and its unsigned base type are passed as 32-bit words:
// refused at build time rather than traced wrong.
static_assert(sizeof(TickType_t) == sizeof(std::uint32_t), "the Kymo FreeRTOS adapter needs 32-bit ticks: configTICK_TYPE_WIDTH_IN_BITS TICK_TYPE_WIDTH_32_BITS");
static_assert(sizeof(UBaseType_t) == sizeof(std::uint32_t), "the Kymo FreeRTOS adapter needs a 32-bit UBaseType_t: a Cortex-M port");

namespace kymo::freertos
{
namespace
{

/// The adapter's one way out: each event it emits is checked for padding.
template<typename Event>
[[gnu::always_inline]] inline void emit(Event const& event)
{
	kymo::detail::emit_unpadded<trace>(event);
}

} // namespace

extern "C"
{

void kymo_freertos_starting(task_t idle)
{
	emit(starting{configCPU_CLOCK_HZ, idle});
}

// name: the kernel's pcTaskName, char: text, which the host reads as text.
void kymo_freertos_task_create(task_t task, std::uint32_t priority, char const* name)
{
	task_create event{task, priority, {}};
	std::copy_n(name, configMAX_TASK_NAME_LEN, event.name.begin()); // the rest of the last word stays zero
	emit(event);
}

void kymo_freertos_task_delete(task_t task)
{
	emit(task_delete{task});
}

void kymo_freertos_task_switched_in(task_t task)
{
	emit(task_switched_in{task});
}

void kymo_freertos_task_priority_set(task_t task, std::uint32_t priority)
{
	emit(task_priority_set{task, priority});
}

void kymo_freertos_task_priority_inherit(task_t task, std::uint32_t priority)
{
	emit(task_priority_inherit{task, priority});
}

void kymo_freertos_task_priority_disinherit(task_t task, std::uint32_t priority)
{
	emit(task_priority_disinherit{task, priority});
}

void kymo_freertos_moved_task_to_ready_state(task_t task)
{
	emit(moved_task_to_ready_state{task});
}

void kymo_freertos_task_delay(std::uint32_t ticks)
{
	emit(task_delay{ticks});
}

void kymo_freertos_task_delay_until(std::uint32_t time)
{
	emit(task_delay_until{time});
}

void kymo_freertos_task_suspend(task_t task)
{
	emit(task_suspend{task});
}

void kymo_freertos_task_resume(task_t task)
{
	emit(task_resume{task});
}

void kymo_freertos_blocking_on_queue_receive(queue_t queue)
{
	emit(blocking_on_queue_receive{queue});
}

void kymo_freertos_blocking_on_queue_send(queue_t queue)
{
	emit(blocking_on_queue_send{queue});
}

void kymo_freertos_blocking_on_queue_peek(queue_t queue)
{
	emit(blocking_on_queue_peek{queue});
}

void kymo_freertos_task_notify_take_block(std::uint32_t index)
{
	emit(task_notify_take_block{index});
}

void kymo_freertos_task_notify_wait_block(std::uint32_t index)
{
	emit(task_notify_wait_block{index});
}

// NOLINTBEGIN(cppcoreguidelines-pro-type-const-cast)
void kymo_freertos_event_group_sync_block(event_group_t group)
{
	emit(event_group_sync_block{group});
}

void kymo_freertos_event_group_wait_bits_block(event_group_t group)
{
	emit(event_group_wait_bits_block{group});
}

void kymo_freertos_blocking_on_stream_buffer_send(stream_buffer_t stream)
{
	emit(blocking_on_stream_buffer_send{stream});
}

void kymo_freertos_blocking_on_stream_buffer_receive(stream_buffer_t stream)
{
	emit(blocking_on_stream_buffer_receive{stream});
}
// NOLINTEND(cppcoreguidelines-pro-type-const-cast)

void kymo_freertos_queue_send(queue_t queue)
{
	emit(queue_send{queue});
}

void kymo_freertos_task_notify(task_t task)
{
	emit(task_notify{task});
}

void kymo_freertos_mutex_taken(queue_t mutex)
{
	emit(mutex_taken{mutex});
}

void kymo_freertos_mutex_released(queue_t mutex)
{
	emit(mutex_released{mutex});
}

void kymo_freertos_mutex_blocked(queue_t mutex)
{
	emit(mutex_blocked{mutex});
}

void kymo_freertos_isr_enter()
{
	std::uint32_t const number = kymo::detail::ipsr();
	emit(isr_enter{number, kymo::detail::handler_of(number)});
}

void kymo_freertos_isr_exit()
{
	emit(isr_exit{kymo::detail::ipsr()});
}

void kymo_freertos_fault(std::uint32_t const* frame, std::uint32_t exc_return)
{
	// A task's stack is FreeRTOS's own, its bounds not known here: the words
	// above a frame on it are read whatever they are (trace.h).
	// NOLINTBEGIN(cppcoreguidelines-pro-bounds-pointer-arithmetic,cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers): the frame the core stacked, in its order
	kymo::detail::frame_registers const registers{frame[0], frame[1], frame[2], frame[3], frame[4], frame[5], frame[6], frame[7]};
	// NOLINTEND(cppcoreguidelines-pro-bounds-pointer-arithmetic,cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers)
	emit(kymo::detail::capture_fault(registers, frame, exc_return));
}

} // extern "C"

} // namespace kymo::freertos
