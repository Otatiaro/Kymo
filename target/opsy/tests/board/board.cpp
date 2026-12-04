/**
 * @file    board.cpp
 * @brief   An OpSy program on a NUCLEO-H563ZI, traced by the adapter, for
 *          board.py to record through the probe and check.
 *
 * The core runs on the HSE, bypassed: the 8 MHz the ST-Link gives on MCO.
 * TIM2 counts that clock and interrupts once a millisecond. Its handler wakes
 * `sampler` through a condition variable, then pends a second interrupt, of a
 * higher priority, that preempts it on the spot: one nested interrupt per
 * period.
 *
 * Two tasks share a mutex. `logger`, the lower, holds it for about half a
 * period, then sleeps; `sampler`, woken by the timer, takes it. When the
 * timer comes while `logger` holds it, `sampler` blocks, `logger` inherits
 * its priority, and the mutex is handed over on release. Each period
 * `sampler` takes is a duration, `sampling`, the wait for the mutex included.
 *
 * Each period, `sampler` emits a `setpoint`, as an axis drive takes one per
 * cycle of its bus: a half sine of 200 periods, from 0 to 10000 and back,
 * repeated. Its `position` is a curve the host reads. `sampler` also writes
 * it to `g_position`, which the DWT watches: each write goes out on SWO (PB3,
 * 8 MBd), dated by the anchor on the ring's slot 0. The DWT also sends every
 * exception's entry and exit on SWO, and a tick every 16384 cycles.
 *
 * Built with KYMO_BOARD_INTERRUPTS_ON_SWO, the program leaves the handlers
 * to SWO alone: it disables the interrupts family once SWO traces the
 * exceptions, and the ring holds no isr_enter or isr_exit.
 *
 * For measuring, not checked by board.py: KYMO_BOARD_NO_SWO leaves SWO off;
 * KYMO_BOARD_SWO_BAUD sets its baud rate, which divides the core clock;
 * KYMO_BOARD_NO_TICKS leaves the DWT's tick off; KYMO_BOARD_CORE_250MHZ runs
 * the core at 250 MHz on PLL1 from the HSE, the timer's period still a
 * millisecond; KYMO_BOARD_HSI takes the HSI instead of the HSE, for a board
 * of the STM32H5 family with no clock on its HSE (KYMO_OPSY_BOARD_LINKER
 * then gives its memories); KYMO_BOARD_REARM_DWT puts the exceptions' trace
 * and the tick back when a debugger turned them off, as a J-Link does when it
 * connects.
 *
 * Built without NDEBUG: the idle task spins on NOP, and the probe can read
 * the ring while nothing runs.
 */

#include "qemu_test.hpp"

#include <kymo/dwt.hpp>
#include <opsy.hpp>
#include <opsy_trace.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <mutex>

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

constexpr std::uint32_t timer_irq = 45;  ///< TIM2
constexpr std::uint32_t nested_irq = 46; ///< TIM3's line, pended from software; TIM3 stays off
#ifdef KYMO_BOARD_CORE_250MHZ
constexpr std::uint32_t core_clock = 250'000'000;
#else
constexpr std::uint32_t core_clock = 8'000'000;
#endif
constexpr std::uint32_t period_cycles = core_clock / 1000;
#ifdef KYMO_BOARD_SWO_BAUD
constexpr std::uint32_t swo_baud = KYMO_BOARD_SWO_BAUD;
#else
constexpr std::uint32_t swo_baud = 8'000'000;
#endif
static_assert(core_clock % swo_baud == 0, "the TPIU divides the core clock by a whole number");
#ifdef KYMO_BOARD_NO_SWO
constexpr bool swo_on = false;
#else
constexpr bool swo_on = true;
#endif
#ifdef KYMO_BOARD_NO_TICKS
constexpr bool ticks_on = false;
#else
constexpr bool ticks_on = true;
#endif

/// The timer's level, below OpSy's callable one, at which the nested interrupt sits
constexpr auto timer_priority = opsy::isr_priority::from_preempt_sub<opsy::preemption_bits>(opsy::opsy_preemption + 2, 0);

constexpr std::uint32_t rcc_cr = 0x44020C00, rcc_cfgr1 = 0x44020C1C, rcc_apb1lenr = 0x44020C9C;
constexpr std::uint32_t flash_acr = 0x40022000;
constexpr std::uint32_t tim2 = 0x40000000;
constexpr std::uint32_t tim_cr1 = tim2 + 0x00, tim_dier = tim2 + 0x0C, tim_sr = tim2 + 0x10;
constexpr std::uint32_t tim_egr = tim2 + 0x14, tim_psc = tim2 + 0x28, tim_arr = tim2 + 0x2C;

opsy::task<1024> g_sampler;
opsy::task<1024> g_logger;
opsy::idle_task<256> g_idle;

opsy::mutex g_mutex;
opsy::isr_lock g_lock{timer_priority};
opsy::condition_variable g_tick{timer_priority};
std::uint32_t g_ticks = 0;  ///< periods sampler has not taken yet, under g_lock
std::uint32_t g_nested = 0; ///< nested interrupts taken
std::uint32_t g_shared = 0; ///< under g_mutex
std::int32_t g_position = 0; ///< the last setpoint, watched by the DWT
std::uint32_t volatile g_dwt_started = 0; ///< 1 once the DWT sends g_position, for board.py

void timer_isr()
{
	reg(tim_sr) = ~1u; // UIF
	{
		std::lock_guard guard{g_lock};
		++g_ticks;
	}
	g_tick.notify_one();
	opsy::cortex_m::set_pending(nested_irq); // taken here, before this handler returns
}

void nested_isr()
{
	++g_nested;
}

/** @brief The core on the HSE, bypassed: the ST-Link's 8 MHz; or on the HSI */
void board_clock()
{
#ifdef KYMO_BOARD_HSI
	// The HSI, 64 MHz, divided by 8 for the core, or by 2 for PLL1.
	reg(rcc_cr) = (reg(rcc_cr) & ~(3u << 3)) | ((core_clock == 8'000'000 ? 3u : 1u) << 3); // HSIDIV
	while ((reg(rcc_cr) & (1u << 5)) == 0) // HSIDIVF
	{
	}
	[[maybe_unused]] constexpr std::uint32_t pll_source = 0b01u, pll_m = 8u; // 32 MHz / 8
#else
	reg(rcc_cr) |= 1u << 18; // HSEBYP
	reg(rcc_cr) |= 1u << 16; // HSEON
	while ((reg(rcc_cr) & (1u << 17)) == 0) // HSERDY
	{
	}
	[[maybe_unused]] constexpr std::uint32_t pll_source = 0b11u, pll_m = 2u; // 8 MHz / 2
#endif
#ifdef KYMO_BOARD_CORE_250MHZ
	// The sequence of target/freertos/tests/board/h563_clock.hpp, PLL1 from
	// the HSE: VOS0, flash at 5 wait states with prefetch, 8 / 2 * 125 / 2.
	constexpr std::uint32_t pwr_voscr = 0x44020810, pwr_vossr = 0x44020814;
	constexpr std::uint32_t rcc_cfgr2 = 0x44020C20, rcc_pll1cfgr = 0x44020C28, rcc_pll1divr = 0x44020C34;
	reg(pwr_voscr) = 3u << 4; // VOS0
	while ((reg(pwr_vossr) & (1u << 3)) == 0) // VOSRDY
	{
	}
	reg(flash_acr) = 5u | (2u << 4) | (1u << 8); // LATENCY 5, WRHIGHFREQ 2, PRFTEN
	while ((reg(flash_acr) & 0xFu) != 5u)
	{
	}
	reg(rcc_pll1cfgr) = pll_source | (0b10u << 2) | (pll_m << 8) | (1u << 16); // 4 MHz in, P out
	reg(rcc_pll1divr) = 124u | (1u << 9);                               // N 125, P 2
	reg(rcc_cr) |= 1u << 24;                                            // PLL1ON
	while ((reg(rcc_cr) & (1u << 25)) == 0)                             // PLL1RDY
	{
	}
	reg(rcc_cfgr2) = 0; // every prescaler at 1
	reg(rcc_cfgr1) = (reg(rcc_cfgr1) & ~7u) | 3u; // SW: PLL1
	while (((reg(rcc_cfgr1) >> 3) & 7u) != 3u)
	{
	}
	SystemCoreClock = core_clock;
	return;
#endif
#ifndef KYMO_BOARD_HSI
	reg(rcc_cfgr1) = (reg(rcc_cfgr1) & ~7u) | 2u; // SW: HSE
	while (((reg(rcc_cfgr1) >> 3) & 7u) != 2u)
	{
	}
#endif
	// LATENCY and WRHIGHFREQ: no wait state, which 8 MHz allows in any voltage
	// range, where the reset value has three
	reg(flash_acr) &= ~0x3Fu;
	while ((reg(flash_acr) & 0x3Fu) != 0)
	{
	}
	SystemCoreClock = core_clock;
}

/** @brief TIM2 on the core clock, an update interrupt every period */
void start_timer()
{
	reg(rcc_apb1lenr) |= 1u; // TIM2EN, which the timer needs two cycles to see
	while ((reg(rcc_apb1lenr) & 1u) == 0)
	{
	}
	reg(tim_psc) = 0;
	reg(tim_arr) = period_cycles - 1;
	reg(tim_egr) = 1u; // UG: loads the prescaler
	reg(tim_sr) = 0;
	reg(tim_dier) = 1u; // UIE
	reg(tim_cr1) = 1u;  // CEN
}

/// A period sampler takes: from its wake to the mutex released, the wait for the mutex included.
struct sampling
{
	std::uint32_t tick;
};

/// The position an axis is to reach, in micrometres.
struct setpoint
{
	std::int32_t position;
};

constexpr std::size_t half_wave = 200; ///< periods
constexpr std::int32_t peak = 10000;   ///< micrometres, reached at the middle period

/// The cosine of @p x, |x| at most π/2, by its Taylor series.
constexpr double cosine(double x)
{
	double term = 1.0, sum = 1.0;
	for (int n = 1; n < 16; ++n)
	{
		term *= -x * x / ((2 * n - 1) * (2 * n));
		sum += term;
	}
	return sum;
}

/// The half sine, computed by the compiler: the image links no floating-point arithmetic.
constexpr auto setpoints = [] {
	constexpr double pi = 3.14159265358979323846;
	std::array<std::int32_t, half_wave> positions{};
	for (std::size_t n = 0; n < half_wave; ++n)
	{
		double const x = pi * static_cast<double>(n) / half_wave - pi / 2;
		positions[n] = static_cast<std::int32_t>(peak * cosine(x) + 0.5);
	}
	return positions;
}();

static_assert(setpoints[0] == 0 && setpoints[half_wave / 2] == peak);

void sampler()
{
	// From a running task: a priority change before scheduler::start asks
	// for a switch with no process stack to save to.
	g_sampler.base_priority(opsy::task_priority::high);
	g_logger.base_priority(opsy::task_priority::low);
	start_timer();
	while (true)
	{
		{
			std::lock_guard guard{g_lock};
			while (g_ticks == 0)
				g_tick.wait(g_lock);
			g_ticks = 0;
		}
		auto const sampled = trace::scope(sampling{g_shared});
		std::lock_guard guard{g_mutex};
		std::int32_t const position = setpoints[g_shared % half_wave];
		trace::emit(setpoint{position});
		g_position = position;
		++g_shared;
	}
}

void rearm_swo();

void logger()
{
	using namespace std::chrono_literals;
	while (true)
	{
		{
			std::lock_guard guard{g_mutex};
			for (std::uint32_t volatile k = 0; k < period_cycles / 16; k = k + 1)
			{
			}
		}
#ifdef KYMO_BOARD_REARM_DWT
		rearm_swo();
#endif
		opsy::sleep_for(2ms);
	}
}

// ─── The vector table: OpSy's handlers and the two interrupts ───────────────

using handler_t = void (*)();

enum class exception : std::uint8_t
{
	nmi = 2,
	hard_fault = 3,
	mem_manage = 4,
	bus_fault = 5,
	usage_fault = 6,
	svcall = 11,
	pendsv = 14,
	systick = 15
};

std::uint32_t volatile g_unexpected = 0; ///< the exception the table did not expect, for a debugger

[[noreturn]] void unexpected_exception()
{
	g_unexpected = opsy::cortex_m::ipsr();
	while (true)
	{
	}
}

/** @brief The shape SvdGenerator generates, enough of it for with() */
struct alignas(512) vector_table
{
	using exception_type = exception;

	constexpr vector_table(std::uint32_t* stack, handler_t reset) : initial_sp(stack)
	{
		for (auto& handler : handlers)
			handler = &unexpected_exception;
		handlers[0] = reset;
	}

	template<exception Exception, handler_t Handler>
	constexpr auto with() const -> vector_table
	{
		auto copy = *this;
		copy.handlers[static_cast<std::size_t>(Exception) - 1] = Handler;
		return copy;
	}

	template<std::uint32_t Irq, handler_t Handler>
	constexpr auto with() const -> vector_table
	{
		auto copy = *this;
		copy.handlers[15 + Irq] = opsy::hooked_isr::wrap<Handler>;
		return copy;
	}

	constexpr auto with(auto&& install) const { return install(*this); }

	std::uint32_t* initial_sp;
	handler_t handlers[15 + 64];
};

constexpr auto g_table = vector_table(&_estack, Reset_Handler)
	.with(opsy::scheduler::isrs)
	.with<timer_irq, timer_isr>()
	.with<nested_irq, nested_isr>();

constexpr std::uint32_t vtor = 0xE000ED08;
constexpr std::uint32_t demcr = 0xE000EDFC, dwt_ctrl = 0xE0001000;

/** @brief The cycle counter that timestamps the events: on from power-up, whatever a probe set */
void start_cycle_counter()
{
	reg(demcr) |= 1u << 24;  // TRCENA
	reg(dwt_ctrl) |= 1u;     // CYCCNTENA
}

constexpr std::uint32_t dbgmcu_cr = 0x44024004;

/**
 * @brief SWO on PB3, which is TRACESWO (AF0) from reset, g_position watched
 *        every exception traced and a tick every 16384 cycles: 8 MBd by
 *        default, which their load needs at 8 MHz
 */
void start_swo()
{
	if constexpr (!swo_on)
		return;
	reg(dbgmcu_cr) |= (1u << 5) | (1u << 4); // TRACE_EN, TRACE_IOEN; TRACE_MODE 0: asynchronous
	bool const early = kymo::dwt::anchor(trace_ring); // refused: SWO not started
	kymo::dwt::start({.trace_clock = core_clock, .baud = swo_baud});
	if (!early && kymo::dwt::anchor(trace_ring) && kymo::dwt::watch(g_position))
	{
		kymo::dwt::exceptions();
#ifdef KYMO_BOARD_INTERRUPTS_ON_SWO
		kymo::disable(kymo::family::interrupts);
#endif
		if constexpr (ticks_on)
			kymo::dwt::ticks();
		g_dwt_started = 1;
	}
}

/**
 * @brief SWO started again when a debugger turned it off: a J-Link writes
 *        DWT_CTRL as it connects, and its STM32H5 script DBGMCU_CR, the trace
 *        clock with it. The comparators are taken again in the same order.
 */
[[maybe_unused]] void rearm_swo()
{
	constexpr std::uint32_t trace_en = 1u << 5, exctrcena = 1u << 16;
	if (g_dwt_started == 0 || ((reg(dbgmcu_cr) & trace_en) != 0 && (reg(dwt_ctrl) & exctrcena) != 0))
		return;
	reg(dbgmcu_cr) |= trace_en | (1u << 4);
	// The TPIU without its clock stalls the bus that reaches it, the core's
	// and the debugger's: not a word to it until TRACE_EN holds.
	if ((reg(dbgmcu_cr) & trace_en) == 0)
		return;
	kymo::dwt::start({.trace_clock = core_clock, .baud = swo_baud});
	(void) kymo::dwt::anchor(trace_ring);
	(void) kymo::dwt::watch(g_position);
	kymo::dwt::exceptions();
	if constexpr (ticks_on)
		kymo::dwt::ticks();
}

} // namespace
} // namespace app

int opsy_test_main()
{
	app::board_clock();
	app::start_cycle_counter();
	app::start_swo();
	app::reg(app::vtor) = reinterpret_cast<std::uint32_t>(&app::g_table);
	opsy::cortex_m::set_priority(app::timer_irq, app::timer_priority);
	opsy::cortex_m::set_priority(app::nested_irq, opsy::scheduler::os_callable_priority);
	opsy::cortex_m::enable_interrupt(app::timer_irq);
	opsy::cortex_m::enable_interrupt(app::nested_irq);

	(void) app::g_sampler.start([] { app::sampler(); });
	(void) app::g_logger.start([] { app::logger(); });
	opsy::scheduler::start(app::g_idle);
}
