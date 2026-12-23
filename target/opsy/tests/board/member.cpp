/**
 * @file    member.cpp
 * @brief   An OpSy program on a NUCLEO-H563ZI watching one member of a static
 *          object, for opsy_board_member.py to record through the probe and check.
 *
 * The core runs on the HSE, bypassed: the 8 MHz the ST-Link gives on MCO.
 * The DWT session anchors the trace ring, watches g_obj.x — a member of a
 * static object, the form watch() takes a member by — and sets the tick that
 * dates the samples. The program then cycles g_obj.x through eight known
 * values, a while apart, forever.
 *
 * opsy_board_member.py records it and checks that the member got its comparator and
 * fires: a value curve of g_obj.x in `kymo stats`, its samples the written
 * values, and `kymo check` bounding them.
 */

#include "qemu_test.hpp"

#include <kymo/dwt.hpp>
#include <kymo/registers.hpp>
#include <opsy_trace.hpp>

#include <cstddef>

extern "C"
{
extern std::uint32_t _estack;
extern std::uint32_t SystemCoreClock;
void Reset_Handler();
}

namespace app
{
namespace
{

std::uint32_t volatile& reg(std::uint32_t address)
{
	return *reinterpret_cast<std::uint32_t volatile*>(address);
}

constexpr std::uint32_t core_clock = 8'000'000;
constexpr std::uint32_t swo_baud = 8'000'000;
constexpr std::uint32_t rcc_cr = 0x44020C00, rcc_cfgr1 = 0x44020C1C;
constexpr std::uint32_t flash_acr = 0x40022000;
constexpr std::uint32_t dbgmcu_cr = 0x44024004;

/** @brief The core on the HSE, bypassed: the ST-Link's 8 MHz */
void board_clock()
{
	reg(rcc_cr) |= 1u << 18; // HSEBYP
	reg(rcc_cr) |= 1u << 16; // HSEON
	while ((reg(rcc_cr) & (1u << 17)) == 0) // HSERDY
	{
	}
	reg(rcc_cfgr1) = (reg(rcc_cfgr1) & ~7u) | 2u; // SW: HSE
	while (((reg(rcc_cfgr1) >> 3) & 7u) != 2u)
	{
	}
	// LATENCY and WRHIGHFREQ: no wait state, which 8 MHz allows in any voltage
	// range, where the reset value has three
	reg(flash_acr) &= ~0x3Fu;
	while ((reg(flash_acr) & 0x3Fu) != 0)
	{
	}
	SystemCoreClock = core_clock;
}

using kymo::detail::demcr;
using kymo::detail::dwt_ctrl;

/** @brief The cycle counter that dates the samples: on from power-up */
void start_cycle_counter()
{
	reg(demcr) |= 1u << 24; // TRCENA
	reg(dwt_ctrl) |= 1u;    // CYCCNTENA
}

/// The watched object: its member x, what the DWT sends on SWO.
struct watched_object
{
	std::int32_t prefix = 0;
	std::int32_t x = 0;
};
static_assert(offsetof(watched_object, x) != 0); // its address, which opsy_board_member.py checks, not the object's

watched_object g_obj;
std::uint32_t volatile g_dwt_started = 0; ///< 1 once the DWT watches g_obj.x, for opsy_board_member.py

/** @brief The values x cycles through, a while apart: each one a sample. */
constexpr std::int32_t values[] = {11, 22, 33, 44, 55, 66, 77, 88};
constexpr std::size_t value_count = sizeof(values) / sizeof(values[0]);

/** @brief A while of some millions of cycles, so the samples stay apart */
void a_while()
{
	for (std::uint32_t n = 0; n < core_clock / 16; ++n)
	{
		asm volatile("" ::: "memory"); // the loop stays: its length dates the samples
	}
}

/**
 * @brief SWO on PB3, which is TRACESWO (AF0) from reset, the trace ring
 *        anchored, g_obj.x watched and the tick set: 8 MBd, which their load
 *        needs at 8 MHz.
 */
void start_swo()
{
	reg(dbgmcu_cr) |= (1u << 5) | (1u << 4); // TRACE_EN, TRACE_IOEN; TRACE_MODE 0: asynchronous
	bool const started = kymo::dwt::start<core_clock>([](kymo::dwt::session<swo_baud> swo) {
		return swo.anchor<&trace_ring>() && swo.watch<&g_obj, &watched_object::x>() && swo.ticks() &&
		       swo.retune<core_clock>();
	});
	if (started)
		g_dwt_started = 1;
}

} // namespace
} // namespace app

int opsy_test_main() // external: OpSy's qemu_test entry point
{
	app::board_clock();
	app::start_cycle_counter();
	app::start_swo();
	for (;;)
	{
		for (std::size_t n = 0; n < app::value_count; ++n)
		{
			app::g_obj.x = app::values[n];
			app::a_while();
		}
	}
}
