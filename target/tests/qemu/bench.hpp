/**
 * @file    bench.hpp
 * @brief   What the bench images share: the cycles each scenario took, and
 *          the lines that report them.
 *
 * One code path whatever the image is built for, as OpSy's bench image has
 * (Otatiaro/OpSy, tests/qemu/bench/bench.cpp). Under QEMU, which does not
 * model the cycle counter, every figure is 0: the measure there is the
 * instructions OpSy's profile.py counts between the markers. Built for a
 * board (KYMO_BENCH_BOARD), the markers read the DWT cycle counter, and the
 * lines give cycles. The lines are OpSy's, `BENCH <name> min= median= max=`,
 * one per scenario in enum order, which profile.py takes the names from.
 *
 * The markers themselves, bench::begin<S>() and bench::end<S>(), stay in each
 * image: profile.py finds them by name, one pair per scenario of that image's
 * own enum.
 */
#pragma once

#include "qemu.hpp"

#ifdef KYMO_BENCH_BOARD
#include <kymo/kymo.hpp>
#endif

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>

namespace bench
{

/// The core's cycles on a board; 0 under QEMU.
inline std::uint32_t cycles()
{
#ifdef KYMO_BENCH_BOARD
	return kymo::cycle_clock::now();
#else
	return 0;
#endif
}

#ifdef KYMO_BENCH_BOARD
/** @brief Starts the DWT cycle counter, which kymo::cycle_clock::now() reads. */
inline void start_cycle_counter()
{
	constexpr std::uintptr_t demcr = 0xE000EDFC;
	constexpr std::uintptr_t dwt_ctrl = 0xE0001000;
	constexpr std::uint32_t trcena = 1U << 24;
	constexpr std::uint32_t cyccntena = 1U << 0;
	// NOLINTBEGIN(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): registers at fixed addresses
	*reinterpret_cast<std::uint32_t volatile*>(demcr) |= trcena;
	*reinterpret_cast<std::uint32_t volatile*>(kymo::detail::dwt_cyccnt) = 0;
	*reinterpret_cast<std::uint32_t volatile*>(dwt_ctrl) |= cyccntena;
	// NOLINTEND(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr)
}
#endif

/** @brief The cycles of every iteration of every scenario, and their report. */
template<std::size_t Scenarios, std::size_t Iterations>
class timings
{
public:
	/// The iteration the next end() records.
	void iteration(std::size_t index) { iteration_ = index; }

	/// From a scenario's begin marker.
	void begin() { begun_ = cycles(); }

	/// From a scenario's end marker.
	void end(std::size_t scenario)
	{
		// NOLINTNEXTLINE(cppcoreguidelines-pro-bounds-constant-array-index): scenario < Scenarios, iteration_ < Iterations
		cycles_[scenario][iteration_] = cycles() - begun_;
	}

	/// One BENCH line per scenario, in the order of @p names.
	void report(std::array<char const*, Scenarios> const& names)
	{
		for (std::size_t scenario = 0; scenario < Scenarios; ++scenario)
		{
			auto& samples = cycles_[scenario];   // NOLINT(cppcoreguidelines-pro-bounds-constant-array-index): scenario < Scenarios
			std::sort(samples.begin(), samples.end());
			qemu::write("BENCH ");
			qemu::write(names[scenario]);        // NOLINT(cppcoreguidelines-pro-bounds-constant-array-index): scenario < Scenarios
			qemu::write(" min=");
			qemu::write_unsigned(samples.front());
			qemu::write(" median=");
			qemu::write_unsigned(samples[Iterations / 2]);
			qemu::write(" max=");
			qemu::write_unsigned(samples.back());
			qemu::write("\n");
		}
	}

private:
	std::array<std::array<std::uint32_t, Iterations>, Scenarios> cycles_{};
	std::uint32_t begun_ = 0;
	std::size_t iteration_ = 0;
};

} // namespace bench
