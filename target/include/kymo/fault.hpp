/**
 * @file    fault.hpp
 * @brief   The fault event: what a Cortex-M fault leaves to read, as the fault
 *          handler finds it.
 *
 * The status registers as read on entry to the handler, the frame the core
 * stacked on exception entry, and the EXC_RETURN the handler was entered with,
 * which says which stack the frame is on. The task that faulted is not in it:
 * the host knows it from the scheduling events that come before.
 *
 * With them, the frame's address, the bounds of the stack it should be on when
 * the adapter knows them, and up to eight words above the frame that may be
 * return addresses: what the host makes the first call levels from, the
 * program having reset since. When the bounds are known, they are searched
 * only if the frame lies inside them.
 *
 * A frame the core could not stack (CFSR's MSTKERR or STKERR set) is recorded
 * as found; the host says it is not to be trusted. MMFAR and BFAR hold an
 * address only when CFSR's MMARVALID or BFARVALID says so.
 *
 * Emitting it records nothing more: what the program does next, freeze the
 * trace, reset, wait for the host, is its own choice (kymo::freeze() keeps the
 * events before the fault from being overwritten).
 *
 * The adapters record it (FreeRTOS, OpSy): the capture below is theirs.
 */
#pragma once

#include <kymo/control.hpp>
#include <kymo/registers.hpp>

#include <array>
#include <cstddef>
#include <cstdint>

namespace kymo
{

namespace detail
{
/// How many words that may be return addresses a fault event carries.
inline constexpr std::size_t fault_return_count = 8;
/// How many words above a fault's frame the capture reads, at most.
inline constexpr std::uint32_t fault_search_words = 64;
} // namespace detail

/**
 * @brief A Cortex-M fault (ARMv7-M, ARMv8-M Mainline). The host reads the fields by name.
 *
 * An event like any other: the application may emit one of its own, which the
 * host shows as a fault. The adapters' fault hooks trust the frame and the
 * EXC_RETURN the kernel passes them: called with others, they record what
 * those point to, and read the words above.
 */
struct fault
{
	static constexpr family kymo_family = family::faults;

	std::uint32_t cfsr;  ///< Configurable Fault Status Register: MMFSR, BFSR, UFSR, low byte up
	std::uint32_t hfsr;  ///< HardFault Status Register
	std::uint32_t mmfar; ///< MemManage Fault Address Register
	std::uint32_t bfar;  ///< BusFault Address Register

	// The frame the core stacked, in its order.
	std::uint32_t r0;
	std::uint32_t r1;
	std::uint32_t r2;
	std::uint32_t r3;
	std::uint32_t r12;
	std::uint32_t lr;
	std::uint32_t pc;
	std::uint32_t xpsr;

	std::uint32_t exc_return; ///< the handler's LR on entry

	std::uint32_t sp;         ///< the frame's address
	std::uint32_t stack_base; ///< the lowest address of the stack the frame should be on, 0 when unknown
	std::uint32_t stack_top;  ///< the address that stack starts from, 0 when unknown

	/// Words above the frame that may be return addresses, nearest the frame first; 0 past the last.
	std::array<std::uint32_t, detail::fault_return_count> returns;
};

namespace detail
{

/// The eight words the core stacks on exception entry, in its order.
struct frame_registers
{
	std::uint32_t r0;
	std::uint32_t r1;
	std::uint32_t r2;
	std::uint32_t r3;
	std::uint32_t r12;
	std::uint32_t lr;
	std::uint32_t pc;
	std::uint32_t xpsr;
};

/// The stack of the current task, which a fault's frame may be on: @p size
/// bytes up from @p base, its lowest address.
struct task_stack
{
	void const* base;
	std::uint32_t size;
};

/**
 * @brief The fault the core is handling, its frame's @p registers at
 *        @p frame, entered with @p exc_return. On the process stack, the
 *        frame is on a task's stack whose bounds are not known (FreeRTOS):
 *        the fault_search_words words above it are read whatever they are,
 *        and the application keeps them readable.
 */
[[nodiscard]] inline fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return) noexcept;

/**
 * @brief The fault the core is handling, its frame's @p registers at
 *        @p frame, entered with @p exc_return. On the process stack, the
 *        frame is in @p stack, the current task's: searched only if it lies
 *        inside.
 */
[[nodiscard]] inline fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
                                         task_stack stack) noexcept;

/**
 * @brief The fault the core is handling, its frame's @p registers at
 *        @p frame, entered with @p exc_return, with no current task (OpSy
 *        before its first task): on the process stack, no stack is known to
 *        hold the frame, and no word above it is read.
 */
[[nodiscard]] inline fault capture_fault_without_task(frame_registers const& registers, void const* frame,
                                                      std::uint32_t exc_return) noexcept;

/** @brief The body the three captures share: theirs alone. */
class fault_capture
{
	/// The stack of a task whose bounds the adapter does not know.
	struct unknown_stack
	{
	};

	/// No current task: no stack to search.
	struct no_task
	{
	};

	/// Where the words above a frame on the process stack are searched: by
	/// default, no stack, none of them.
	struct bounds
	{
		std::uint32_t base = 0;  ///< the stack's lowest address, 0 when no stack is known
		std::uint32_t top = 0;   ///< the address it starts from, 0 when no stack is known
		bool anywhere = false;   ///< no bounds known, but a stack: the words are read whatever they are
	};

	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): an address, as the event records it
	[[nodiscard]] static std::uint32_t address(void const* pointer) noexcept { return static_cast<std::uint32_t>(reinterpret_cast<std::uintptr_t>(pointer)); }

	/// The fault, its frame on the process stack in the current task's @p stack.
	[[nodiscard]] static fault capture(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
	                                   task_stack const& stack) noexcept
	{
		bounds searched;
		searched.base = address(stack.base);
		searched.top = searched.base + stack.size;
		return capture_in(registers, frame, exc_return, searched);
	}

	/// The fault, its frame on the process stack in a stack whose bounds are unknown.
	[[nodiscard]] static fault capture(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
	                                   unknown_stack /*stack*/) noexcept
	{
		bounds searched;
		searched.anywhere = true;
		return capture_in(registers, frame, exc_return, searched);
	}

	/// The fault, with no current task.
	[[nodiscard]] static fault capture(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
	                                   no_task /*stack*/) noexcept
	{
		return capture_in(registers, frame, exc_return, bounds{});
	}

	/**
	 * @brief The fault the core is handling, its frame's @p registers at
	 *        @p frame, entered with @p exc_return; on the process stack,
	 *        searched within @p stack.
	 *
	 * Words above the frame are read from the end of the frame, its
	 * floating-point part included when EXC_RETURN says one was stacked, up to
	 * fault_search_words of them: on the main stack, below its start, from the
	 * vector table; in a known task stack, below its top, and only if the
	 * frame lies inside it; with no task, none; on a stack of unknown bounds,
	 * whatever they are, the application keeping them readable. They are kept
	 * when odd, as a Thumb return address is, and in the Code region. Without
	 * frame pointers nor unwind tables on the target, which word holds which
	 * function's LR is unknown here: the host keeps the words that follow a
	 * call in the program.
	 */
	[[nodiscard]] static fault capture_in(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
	                                      bounds stack) noexcept
	{
		constexpr std::uint32_t process_stack = 1U << 2; // EXC_RETURN.SPSEL
		constexpr std::uint32_t no_fp_frame = 1U << 4;   // EXC_RETURN.FType
		constexpr std::uint32_t basic_frame = 8 * 4;     // r0-r3, r12, lr, pc, xPSR
		constexpr std::uint32_t extended_frame = 26 * 4; // and s0-s15, FPSCR, a reserved word
		constexpr std::uint32_t code_end = 0x20000000;
		// The words from @p start up to @p end, a partial one counted, fault_search_words at most.
		auto const words_below = [](std::uint32_t start, std::uint32_t end)
		{
			std::uint32_t const words = end > start ? ((end - start) / 4) + ((end - start) % 4 != 0 ? 1 : 0) : 0;
			return words < fault_search_words ? words : fault_search_words;
		};

		fault event{};
		event.cfsr = word_at(cfsr);
		event.hfsr = word_at(hfsr);
		event.mmfar = word_at(mmfar);
		event.bfar = word_at(bfar);
		event.r0 = registers.r0;
		event.r1 = registers.r1;
		event.r2 = registers.r2;
		event.r3 = registers.r3;
		event.r12 = registers.r12;
		event.lr = registers.lr;
		event.pc = registers.pc;
		event.xpsr = registers.xpsr;
		event.exc_return = exc_return;
		event.sp = address(frame);

		std::uint32_t const start = event.sp + ((exc_return & no_fp_frame) != 0 ? basic_frame : extended_frame);
		std::uint32_t words = 0;
		if ((exc_return & process_stack) == 0)
		{
			event.stack_top = vector(0);
			if (event.sp < event.stack_top)
				words = words_below(start, event.stack_top);
		}
		else if (stack.anywhere)
		{
			std::uint32_t const to_the_end = (~start / 4) + 1; // the words left up to the end of the address space
			words = to_the_end < fault_search_words ? to_the_end : fault_search_words;
		}
		else
		{
			event.stack_base = stack.base;
			event.stack_top = stack.top;
			if (event.sp >= event.stack_base && event.sp < event.stack_top)
				words = words_below(start, event.stack_top);
		}

		std::size_t count = 0;
		for (std::uint32_t n = 0; n < words && count < event.returns.size(); ++n)
		{
			// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a word of the stack, by its address
			std::uint32_t const word = *reinterpret_cast<std::uint32_t const volatile*>(start + (n * 4));
			if ((word & 1U) != 0 && word < code_end)
				event.returns[count++] = word;
		}
		return event;
	}

	friend fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return) noexcept;
	friend fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
	                           task_stack stack) noexcept;
	friend fault capture_fault_without_task(frame_registers const& registers, void const* frame, std::uint32_t exc_return) noexcept;
};

inline fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return) noexcept
{
	return fault_capture::capture(registers, frame, exc_return, fault_capture::unknown_stack{});
}

inline fault capture_fault(frame_registers const& registers, void const* frame, std::uint32_t exc_return,
                           task_stack stack) noexcept
{
	return fault_capture::capture(registers, frame, exc_return, stack);
}

inline fault capture_fault_without_task(frame_registers const& registers, void const* frame, std::uint32_t exc_return) noexcept
{
	return fault_capture::capture(registers, frame, exc_return, fault_capture::no_task{});
}

} // namespace detail

} // namespace kymo
