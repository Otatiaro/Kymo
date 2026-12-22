/**
 * @file    second_start.cpp
 * @brief   A second start(), at another baud rate, returns false, does not call
 *          its configure, accesses no register and leaves what the host reads:
 *          under QEMU, the accesses counted (access_counter.hpp); on hardware,
 *          the registers read back too (target/opsy/tests/board/second_start.cpp).
 */
#include "../qemu/qemu.hpp"

#include <access_counter.hpp>
#include <kymo/dwt.hpp>
#include <session_inspector.hpp>

#include <cstdint>

namespace
{

std::uint32_t configure_calls = 0;

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

} // namespace

void test_main()
{
	using inspect = kymo::dwt::detail::session_inspector;
	bool const first = kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		++configure_calls;
		return swo.exceptions() && swo.ticks();
	});
	if (!first || configure_calls != 1)
		fail("the first start() did not call configure once");
	std::uint32_t const accesses = g_accesses;
	if (accesses == 0)
		fail("the first start()'s register accesses were not counted");
	std::uint32_t const ctrl = inspect::ctrl_set();
	bool const second = kymo::dwt::start<8'000'000>([](kymo::dwt::session<4'000'000>) {
		++configure_calls;
		return true;
	});
	if (second)
		fail("a second start() returned true");
	if (configure_calls != 1)
		fail("a second start() called configure");
	if (g_accesses != accesses)
		fail("a second start() accessed a register");
	if (inspect::swo_baud() != 2'000'000 || inspect::ctrl_set() != ctrl)
		fail("a second start() changed the baud rate or DWT_CTRL published");
	qemu::finish(true);
}