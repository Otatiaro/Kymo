/**
 * @file    retune.cpp
 * @brief   An OpSy program on a NUCLEO-H563ZI whose kymo::dwt session start()
 *          never gave, calling retune() on it and holding, for retune.py to
 *          read through the probe.
 *
 * retune() before start() must set nothing: the call's result, false, rests
 * in g_result, and the registers it could have set — DWT_CTRL, the four
 * comparators' addresses and functions, DEMCR, ITM_TCR and TPIU's divisor - are read by the
 * program before and after the call, into g_before and g_after, and by the
 * probe into the same registers. The core then holds, so the probe reads a
 * still target.
 *
 * The program first powers the trace (DEMCR's TRCENA) and clears what a
 * session before it could have left — DWT_CTRL, the comparators' registers
 * and functions, ITM_TCR — to their reset values, so that the call's effect
 * is read against a clean state. The clearing is setup, before the first
 * snapshot; the call sits between the two snapshots. Count entries into
 * Kymo's register accessor too: even writing back the same word must fail.
 */

#include "qemu_test.hpp"

#include <kymo/dwt.hpp>
#include <kymo/registers.hpp>
#include <session_inspector.hpp>

namespace kymo::detail
{
struct register_inspector
{
	static constexpr auto access = &registers::writable;
};
} // namespace kymo::detail

extern "C"
{
std::uint32_t volatile g_accesses = 0;
std::uint32_t volatile g_call_accesses = 0;

[[gnu::no_instrument_function]] void __cyg_profile_func_enter(void* function, void*)
{
	if (function == reinterpret_cast<void*>(kymo::detail::register_inspector::access))
		g_accesses = g_accesses + 1;
}

[[gnu::no_instrument_function]] void __cyg_profile_func_exit(void*, void*)
{
}

extern std::uint32_t _estack;
extern std::uint32_t SystemCoreClock;
void Reset_Handler();
}

namespace app
{
namespace
{

constexpr std::uint32_t core_clock = 8'000'000;
constexpr std::uint32_t swo_baud = 8'000'000;

/**
 * @brief The registers retune() could set, read by the program before and
 *        after the call and by the probe into the same ones: DWT_CTRL, the
 *        four comparators' functions and addresses, DEMCR, ITM_TCR and TPIU's divisor.
 *        Volatile, for the probe reads them and no write may be dropped.
 */
constexpr std::size_t watched = 12;
std::uint32_t volatile g_before[watched];
std::uint32_t volatile g_after[watched];
std::uint32_t volatile g_result = 0; ///< retune()'s result, false: nothing set before start()
std::uint32_t volatile g_done = 0;   ///< 1 once both snapshots are taken, for the probe

std::uint32_t volatile& reg(std::uint32_t address)
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): a register at a fixed address
	return *reinterpret_cast<std::uint32_t volatile*>(address);
}

void snapshot(std::uint32_t volatile (&into)[watched])
{
	using namespace kymo::detail;
	into[0] = word_at(dwt_ctrl);
	for (std::uint32_t n = 0; n < 4; ++n)
	{
		std::uint32_t const comp = dwt_comp0 + n * dwt_comparator_stride;
		into[1 + n] = word_at(comp + dwt_function_offset);
		into[8 + n] = word_at(comp);
	}
	into[5] = word_at(demcr);
	into[6] = word_at(itm_tcr);
	into[7] = word_at(tpiu_acpr);
}

/**
 * @brief Powers the trace and clears what a session before this one could
 *        have left, to its reset values: DWT_CTRL, the four comparators'
 *        registers and functions, ITM_TCR. The core writes these itself; the
 *        read-only fields (DWT_CTRL's comparator count, each function's
 *        comparator id) keep their reset values. Setup, before the first
 *        snapshot.
 *
 *        Two hardware rules the clear works around, each measured on the
 *        NUCLEO-H563ZI: a system reset keeps the DWT's state, so what the
 *        session before left is really there to clear; and DWT_CTRL's
 *        POSTINIT takes only with the tick off, a clear written while the
 *        tick runs keeps the old POSTINIT. The functions' MATCHED, a match of
 *        the session before and read-only, clears on read: a read of each
 *        function empties it, so the snapshots read the reset values and the
 *        call's effect reads against a state the snapshots cannot move.
 */
void clear_session_state()
{
	using namespace kymo::detail;
	reg(demcr) |= demcr_trcena; // the DWT and the ITM write only with the trace powered
	reg(dwt_ctrl) &= ~kymo::dwt::detail::dwt_cycevtena; // the tick off: POSTINIT takes only then
	reg(dwt_ctrl) = 0;
	reg(itm_tcr) = 0;
	for (std::uint32_t n = 0; n < 4; ++n)
	{
		std::uint32_t const comp = dwt_comp0 + n * dwt_comparator_stride;
		reg(comp) = 0;
		reg(comp + dwt_function_offset) = 0;
		// MATCHED, read-only and set by a match of the session before: a read
		// empties it, so that the snapshots below read the reset values.
		std::uint32_t const matched = word_at(comp + dwt_function_offset);
		(void)matched;
	}
}

} // namespace
} // namespace app

int opsy_test_main() // external: OpSy's qemu_test entry point
{
	// A clean state, so the call's effect reads against the reset values: the
	// trace powered, the session's registers cleared.
	app::clear_session_state();
	// A session start() never gave: what reaches a call before start() is its
	// result, false, and nothing written to the hardware.
	auto const session = kymo::dwt::detail::session_inspector::unstarted<app::swo_baud>();
	g_accesses = 0;
	app::snapshot(app::g_before);
	std::uint32_t const before = g_accesses;
	app::g_result = session.retune<app::core_clock>() ? 1 : 0;
	g_call_accesses = g_accesses - before;
	app::snapshot(app::g_after);
	app::g_done = 1;
	while (true)
	{
	}
}
