/**
 * @file    hooks.hpp
 * @brief   The OpSy adapter: kymo::opsy::hooks<Trace> turns what OpSy reports into
 *          Kymo events.
 *
 * Each event is named after the OpSy hook that emits it, and carries what
 * the hook gives: the addresses of the task, condition variable or mutex
 * involved, never their names. The host names a task from the ELF: the
 * symbol of a static task, or the entry function its control block holds.
 *
 * OpSy's own handlers, SysTick, the service call and PendSV, are family
 * kernel, which Kymo leaves off by default; the application's decorated
 * handlers are family interrupts.
 *
 * A fault that reaches opsy::fault_isrs is recorded as a kymo::fault
 * (kymo/fault.hpp), before the application's handler runs. The adapter does
 * not freeze the trace: an interrupt of higher priority than a MemManage,
 * BusFault or UsageFault still writes, and overwrites the events before the
 * fault while the handler holds the board. A handler that waits for the host
 * calls kymo::freeze() first.
 *
 * Not recorded: task_stopped (the next task_started or enter_idle says the
 * same), the lock hooks (masked sections come later), mutex_stored_for_task
 * and mutex_restored_for_task, condition_variable_start_waiting (task_wait
 * says it), task_name_changed.
 *
 * idle_wait is a NOP, where OpSy's default is a WFI in a build with NDEBUG:
 * on some parts (the STM32H5 measured) the probe reads the whole system bus
 * as zeros while the core sleeps, the ring included, so a traced program
 * keeps its idle awake. The cost is the idle's power draw while traced.
 *
 * The events go through the application's tracer (kymo.hpp), which routes
 * each family to its channel. OpSy takes its hooks from the program's
 * <opsy_hooks.hpp>, which makes these the program's hooks:
 *
 *     #include <kymo/opsy/hooks.hpp>
 *     #include "trace.hpp" // the application's tracer
 *
 *     namespace opsy
 *     {
 *     /// A class, not an alias: OpSy's task_control_block names it as a friend.
 *     class hooks : public kymo::opsy::hooks<::trace>
 *     {};
 *     }
 *
 * A program that has hooks of its own declares them in that class, each
 * calling the one it hides.
 *
 * Requires OpSy's root on the include path, for its config.hpp.
 */
#pragma once

#include <kymo/fault.hpp>
#include <kymo/kymo.hpp>
#include <kymo/registers.hpp>

#include <config.hpp>

#include <array>
#include <cstddef>
#include <cstdint>

namespace opsy
{
class task_control_block;
class condition_variable;
class mutex;
class scheduler;
enum class wake_reason : std::uint8_t;
} // namespace opsy

namespace kymo::opsy
{

using task_t = ::opsy::task_control_block const*;
using condition_variable_t = ::opsy::condition_variable const*;
using mutex_t = ::opsy::mutex const*;
using handler_t = void (*)();

// Scheduling

/// The scheduler starts.
struct starting
{
	static constexpr family kymo_family = family::scheduling;
	std::uint32_t core_clock; ///< in hertz
};

/// A task joins the active tasks.
struct task_added
{
	static constexpr family kymo_family = family::scheduling;
	task_t task{};
	std::uint8_t priority{}; ///< opsy::task_priority, lower is higher
	std::array<std::uint8_t, 3> padding{}; ///< zero: the event has no padding to copy
};

/// A task leaves the active tasks.
struct task_terminated
{
	static constexpr family kymo_family = family::scheduling;
	task_t task;
};

/// A task takes the core.
struct task_started
{
	static constexpr family kymo_family = family::scheduling;
	task_t task;
};

/// No task is ready: the core goes to the idle task.
struct enter_idle
{
	static constexpr family kymo_family = family::scheduling;
};

/// A task's effective priority moved: a donation through a mutex raised it
/// or ended, or its base priority was set.
struct task_priority_changed
{
	static constexpr family kymo_family = family::scheduling;
	task_t task{};
	std::uint8_t priority{}; ///< the one it moved to, opsy::task_priority, lower is higher
	std::array<std::uint8_t, 3> padding{}; ///< zero: the event has no padding to copy
};

// Causality

/// A task becomes ready.
struct task_ready
{
	static constexpr family kymo_family = family::causality;
	task_t task{};
	::opsy::wake_reason reason{};
	std::array<std::uint8_t, 3> padding{}; ///< zero: the event has no padding to copy
};

/// A task goes to sleep.
struct task_sleep
{
	static constexpr family kymo_family = family::causality;
	task_t task{};
	std::uint32_t padding{}; ///< zero: the event has no padding to copy
	::opsy::time_point until;
};

/// A task waits on a condition variable.
struct task_wait
{
	static constexpr family kymo_family = family::causality;
	task_t task;
	condition_variable_t condition;
};

/// A task waits on a condition variable, with a deadline.
struct task_wait_timeout
{
	static constexpr family kymo_family = family::causality;
	task_t task{};
	condition_variable_t condition{};
	::opsy::time_point until;
};

/// A condition variable is notified once; the context that emits it is the waker.
struct condition_variable_notify_one
{
	static constexpr family kymo_family = family::causality;
	condition_variable_t condition;
};

/// A condition variable is notified for all its waiters.
struct condition_variable_notify_all
{
	static constexpr family kymo_family = family::causality;
	condition_variable_t condition;
};

// Kernel: OpSy's own handlers

/// SysTick is entered.
struct enter_systick
{
	static constexpr family kymo_family = family::kernel;
};

/// SysTick returns.
struct exit_systick
{
	static constexpr family kymo_family = family::kernel;
	bool task_switch; ///< it asked for a context switch
};

/// The service call handler is entered.
struct enter_service_call
{
	static constexpr family kymo_family = family::kernel;
};

/// The service call handler returns.
struct exit_service_call
{
	static constexpr family kymo_family = family::kernel;
	bool task_switch; ///< it asked for a context switch
};

/// PendSV is entered, for a context switch.
struct enter_pend_sv
{
	static constexpr family kymo_family = family::kernel;
};

// Interrupts

/// A decorated interrupt handler is entered, for the exception IPSR holds:
/// the host names the interrupt from the exception, the handler from its
/// address, so that a handler shared by several interrupts is told apart.
struct isr_enter
{
	static constexpr family kymo_family = family::interrupts;
	handler_t handler;
	std::uint32_t exception; ///< IPSR: 16 + the IRQ number
};

/// A decorated interrupt handler returns.
struct isr_exit
{
	static constexpr family kymo_family = family::interrupts;
	handler_t handler;
};

// Exclusion

/// A task takes a mutex.
struct mutex_taken
{
	static constexpr family kymo_family = family::exclusion;
	mutex_t mutex;
	task_t owner;
};

/// A task releases a mutex.
struct mutex_released
{
	static constexpr family kymo_family = family::exclusion;
	mutex_t mutex;
	task_t owner;
};

/// A task blocks on a mutex another task holds.
struct mutex_blocked
{
	static constexpr family kymo_family = family::exclusion;
	mutex_t mutex;
	task_t waiter;
};

/**
 * @brief The hooks OpSy calls, each emitting the event of its name through
 *        @p Trace, the application's tracer.
 *
 * The hooks that read a task's priority or a fault's frame are templates:
 * OpSy declares task_control_block and exception_frame, without defining
 * them, where it includes them.
 */
template<typename Trace>
struct hooks
{
	static void starting(auto& /*idle*/, std::uint32_t core_clock, auto&& /*foreach_task*/) { emit(kymo::opsy::starting{core_clock}); }

	static void task_added(auto& task) { emit(kymo::opsy::task_added{.task = &task, .priority = static_cast<std::uint8_t>(task.current_priority())}); }
	static void task_terminated(::opsy::task_control_block& task) { emit(kymo::opsy::task_terminated{&task}); }
	static void task_started(::opsy::task_control_block& task) { emit(kymo::opsy::task_started{&task}); }
	static void enter_idle() { emit(kymo::opsy::enter_idle{}); }
	/** @brief The idle task's wait: awake, so that the probe reads the ring at any time */
	static void idle_wait() { asm volatile("nop"); }
	static void task_priority_changed(auto& task)
	{
		emit(kymo::opsy::task_priority_changed{.task = &task, .priority = static_cast<std::uint8_t>(task.current_priority())});
	}

	static void task_ready(::opsy::task_control_block& task, ::opsy::wake_reason reason)
	{
		emit(kymo::opsy::task_ready{.task = &task, .reason = reason});
	}
	static void task_sleep(::opsy::task_control_block& task, ::opsy::time_point until)
	{
		emit(kymo::opsy::task_sleep{.task = &task, .until = until});
	}
	static void task_wait(::opsy::task_control_block& task, ::opsy::condition_variable& condition)
	{
		emit(kymo::opsy::task_wait{.task = &task, .condition = &condition});
	}
	static void task_wait_timeout(::opsy::task_control_block& task, ::opsy::condition_variable& condition,
		::opsy::time_point until)
	{
		emit(kymo::opsy::task_wait_timeout{.task = &task, .condition = &condition, .until = until});
	}
	static void condition_variable_notify_one(::opsy::condition_variable& condition)
	{
		emit(kymo::opsy::condition_variable_notify_one{&condition});
	}
	static void condition_variable_notify_all(::opsy::condition_variable& condition)
	{
		emit(kymo::opsy::condition_variable_notify_all{&condition});
	}

	static void enter_systick() { emit(kymo::opsy::enter_systick{}); }
	static void exit_systick(bool task_switch) { emit(kymo::opsy::exit_systick{task_switch}); }
	static void enter_service_call() { emit(kymo::opsy::enter_service_call{}); }
	static void exit_service_call(bool task_switch) { emit(kymo::opsy::exit_service_call{task_switch}); }
	static void enter_pend_sv() { emit(kymo::opsy::enter_pend_sv{}); }

	/** @brief The handler a vector table holds in place of @p Handler: the same, its entry and exit recorded */
	template<handler_t Handler>
	static constexpr auto decorate_isr()
	{
		return +[]
		{
			emit(isr_enter{.handler = Handler, .exception = kymo::detail::ipsr()});
			Handler();
			emit(isr_exit{Handler});
		};
	}

	static void mutex_taken(::opsy::mutex& taken, ::opsy::task_control_block& owner)
	{
		emit(kymo::opsy::mutex_taken{.mutex = &taken, .owner = &owner});
	}
	static void mutex_released(::opsy::mutex& released, ::opsy::task_control_block& owner)
	{
		emit(kymo::opsy::mutex_released{.mutex = &released, .owner = &owner});
	}
	static void mutex_blocked(::opsy::mutex& blocking, ::opsy::task_control_block& waiter)
	{
		emit(kymo::opsy::mutex_blocked{.mutex = &blocking, .waiter = &waiter});
	}

	/**
	 * @brief A fault, as opsy::fault_isrs gives it to the application's handler,
	 *        with the words above its frame that may be return addresses.
	 *
	 * The main stack runs down from the vector table's initial stack pointer;
	 * the process stack is the current task's. A frame outside its task's
	 * stack (an overflow, a corrupted PSP) and a fault on the process stack
	 * with no current task are recorded without searching.
	 *
	 * The capture reads CFSR, HFSR, MMFAR and BFAR again, in place of
	 * @p status: right only while OpSy reads them without clearing them
	 * before this hook, as the OpSy the CI builds with does (OPSY_COMMIT in
	 * .github/workflows/target.yml, 1c94801: cortex_m::read_fault_status(),
	 * then hook::fault()). Check it again when OPSY_COMMIT moves.
	 */
	static void fault(auto const& /*status*/, auto const& frame, std::uint32_t exc_return)
	{
		fault_on<::opsy::scheduler>(frame, exc_return);
	}

private:
	/** @brief The hooks' one way out: each event they emit is checked for padding. */
	[[gnu::always_inline]] static void emit(auto const& event) { kymo::detail::emit_unpadded<Trace>(event); }

	/** @brief fault(), its scheduler a parameter: complete only where OpSy calls the hook. */
	template<typename Scheduler, typename Frame>
	static void fault_on(Frame const& frame, std::uint32_t exc_return)
	{
		// OpSy's exception_frame is the frame where the core stacked it, r0 to xPSR: the capture reads it there.
		constexpr auto word = sizeof(std::uint32_t);
		constexpr std::uint32_t frame_words = 8;
		static_assert(sizeof(Frame) == frame_words * word);
		static_assert(offsetof(Frame, r0) == 0);
		static_assert(offsetof(Frame, r1) == word);
		static_assert(offsetof(Frame, r2) == 2 * word);
		static_assert(offsetof(Frame, r3) == 3 * word);
		static_assert(offsetof(Frame, r12) == 4 * word);
		static_assert(offsetof(Frame, lr) == (frame_words - 3) * word);
		static_assert(offsetof(Frame, pc) == (frame_words - 2) * word);
		static_assert(offsetof(Frame, xpsr) == (frame_words - 1) * word);

		auto const* const task = Scheduler::current_task();
		emit(task == nullptr
		         ? kymo::detail::capture_fault_without_task(&frame, exc_return)
		         : kymo::detail::capture_fault(
		               &frame, exc_return,
		               kymo::detail::task_stack{.base = task->stack_base(), .size = static_cast<std::uint32_t>(task->stack_size())}));
	}
};

} // namespace kymo::opsy
