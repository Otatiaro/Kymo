/**
 * @file    no_task.cpp
 * @brief   A fault with no current task (OpSy before its first task) reads no
 *          word of the stack: on the process stack, the capture records the
 *          frame alone, its stack's bounds 0.
 *
 * The words above the frame are all return addresses the capture would keep
 * (odd, in the Code region): the same frame captured with a stack of unknown
 * bounds (FreeRTOS) finds them, which shows they would show.
 */
#include "../qemu/qemu.hpp"

#include <kymo/fault.hpp>

#include <array>
#include <cstdint>

namespace
{

/// EXC_RETURN: back to thread mode, on the process stack, a frame without the floating-point part.
constexpr std::uint32_t process_stack_return = 0xFFFFFFFDU;

constexpr std::uint32_t frame_words = 8;

/// The frame, then words above it that look like return addresses.
alignas(8) std::array<std::uint32_t, frame_words + kymo::detail::fault_search_words> stack{};

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

/// The frame's registers, r0 to r3, r12, lr, pc, xPSR, as the core stacks them.
constexpr std::array<std::uint32_t, frame_words> registers{0x10U, 0x11U, 0x12U, 0x13U, 0x1CU, 0x0000'0201U, 0x0000'0300U, 0x0100'0000U};

/// Whether @p event holds registers, its frame at @p frame, entered with process_stack_return.
bool holds_frame(kymo::fault const& event, void const* frame)
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): an address, as the event records it
	auto const frame_address = static_cast<std::uint32_t>(reinterpret_cast<std::uintptr_t>(frame));
	return event.r0 == registers[0] && event.r1 == registers[1] && event.r2 == registers[2] &&
	       event.r3 == registers[3] && event.r12 == registers[4] && event.lr == registers[5] &&
	       event.pc == registers[6] && event.xpsr == registers[7] &&
	       event.exc_return == process_stack_return && event.sp == frame_address;
}

} // namespace

void test_main()
{
	for (std::uint32_t n = 0; n < frame_words; ++n)
		stack[n] = registers[n];
	for (std::uint32_t n = frame_words; n < stack.size(); ++n)
		stack[n] = 0x0000'1001U + (n * 4); // odd, in the Code region
	void const* const frame = stack.data();

	kymo::fault const anywhere = kymo::detail::capture_fault(frame, process_stack_return);
	if (anywhere.returns[0] != stack[frame_words])
		fail("unknown stack: the words above the frame not read, the check below would prove nothing");

	kymo::fault const none = kymo::detail::capture_fault_without_task(frame, process_stack_return);
	if (!holds_frame(none, frame))
		fail("no task: the frame");
	if (none.stack_base != 0 || none.stack_top != 0)
		fail("no task: a stack's bounds");
	for (std::uint32_t const word : none.returns)
		if (word != 0)
			fail("no task: a word of the stack read");
	qemu::write("fault with no task: the frame alone\n");
	qemu::finish(true);
}
