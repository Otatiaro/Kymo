/**
 * @file    misuse.cpp
 * @brief   The fault capture the adapters share, and the check of their
 *          events' padding. With no macro, the adapters' use compiles; each
 *          KYMO_TEST_VARIANT_<VARIANT> is a misuse that must not compile
 *          (CMakeLists.txt gives the error each one must give).
 */
#include <kymo/fault.hpp>
#include <kymo/kymo.hpp>

#include <array>
#include <cstdint>

inline kymo::ring<64> faults;

struct trace : kymo::tracer<trace>
{
	template<kymo::family F>
	static auto& channel(kymo::on<F> /*family*/)
	{
		return faults;
	}
};

/// An adapter's event: a pointer and a word, no padding.
struct adapter_event
{
	void const* object;
	std::uint32_t value;
};

/// An adapter's event with no field.
struct empty_event
{
};

#ifdef KYMO_TEST_VARIANT_PADDED
/// An adapter's event with three bytes of padding.
struct padded_event
{
	std::uint32_t word;
	std::uint8_t byte;
};
#endif

/** @brief An adapter's events, emitted as the adapters emit them. */
void emit_events()
{
	kymo::detail::emit_unpadded<trace>(adapter_event{});
	kymo::detail::emit_unpadded<trace>(empty_event{});
#ifdef KYMO_TEST_VARIANT_PADDED
	kymo::detail::emit_unpadded<trace>(padded_event{});
#endif
}

/** @brief A fault handler's capture, as the adapters make it. */
void on_fault(std::uint32_t const* frame, std::uint32_t exc_return)
{
	alignas(8) static std::array<std::uint32_t, 64> stack{};
	kymo::detail::frame_registers const registers{frame[0], frame[1], frame[2], frame[3], frame[4], frame[5], frame[6], frame[7]};
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return)); // FreeRTOS: the task's stack unknown
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{})); // OpSy, no current task
	// OpSy: the current task's stack. Each variant makes this call wrong.
#if defined(KYMO_TEST_VARIANT_DISCARDED)
	kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{stack.data(), sizeof stack});
#elif defined(KYMO_TEST_VARIANT_SWAPPED)
	trace::emit(kymo::detail::capture_fault(registers, exc_return, frame, kymo::detail::task_stack{stack.data(), sizeof stack}));
#elif defined(KYMO_TEST_VARIANT_RAW_STACK)
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, sizeof stack));
#elif defined(KYMO_TEST_VARIANT_STACK_SWAPPED)
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{sizeof stack, stack.data()}));
#elif defined(KYMO_TEST_VARIANT_OLD_API)
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{stack.data(), sizeof stack}));
	static_cast<void>(kymo::fault_returns(frame[0], exc_return, 0));
#elif defined(KYMO_TEST_VARIANT_OLD_STACK_TOP)
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{stack.data(), sizeof stack}));
	static_cast<void>(kymo::main_stack_top());
#elif defined(KYMO_TEST_VARIANT_BODY)
	trace::emit(kymo::detail::fault_capture::capture(registers, frame, exc_return, kymo::detail::task_stack{stack.data(), sizeof stack}));
#else
	trace::emit(kymo::detail::capture_fault(registers, frame, exc_return, kymo::detail::task_stack{stack.data(), sizeof stack}));
#endif
}
