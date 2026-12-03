/**
 * @file    h563_clock.hpp
 * @brief   The STM32H563 at 250 MHz, for the bench image on a NUCLEO-H563ZI.
 *
 * The sequence and the values of OpSy's bench image (Otatiaro/OpSy,
 * tests/qemu/bench/bench.cpp, board_clock()), so that the two kernels are
 * timed on the same clock and memory system: VOS0, flash at 5 wait states
 * with prefetch, PLL1 from the 32 MHz HSI (/8, x125, /2), instruction cache
 * on. Keep the two alike. Written on the registers directly: these images
 * have no device headers.
 */
#pragma once

#include <cstdint>

namespace board
{

inline void clock_250mhz()
{
	auto const reg = [](std::uintptr_t address) -> std::uint32_t volatile& {
		return *reinterpret_cast<std::uint32_t volatile*>(address); // NOLINT(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a register
	};

	constexpr std::uintptr_t pwr_voscr = 0x44020810;
	constexpr std::uintptr_t pwr_vossr = 0x44020814;
	constexpr std::uintptr_t flash_acr = 0x40022000;
	constexpr std::uintptr_t rcc_cr = 0x44020C00;
	constexpr std::uintptr_t rcc_cfgr1 = 0x44020C1C;
	constexpr std::uintptr_t rcc_cfgr2 = 0x44020C20;
	constexpr std::uintptr_t rcc_pll1cfgr = 0x44020C28;
	constexpr std::uintptr_t rcc_pll1divr = 0x44020C34;
	constexpr std::uintptr_t icache_cr = 0x40030400;
	constexpr std::uintptr_t icache_sr = 0x40030404;

	reg(pwr_voscr) = 3U << 4;                                 // VOS0
	while ((reg(pwr_vossr) & (1U << 3)) == 0) {}              // VOSRDY
	reg(flash_acr) = 5U | (2U << 4) | (1U << 8);              // LATENCY 5, WRHIGHFREQ 2, PRFTEN
	while ((reg(flash_acr) & 0xFU) != 5U) {}                  // the write lands before the clock rises
	reg(rcc_pll1cfgr) = 0b01U | (0b10U << 2) | (8U << 8) | (1U << 16);   // HSI, 4-8 MHz in, M 8, P out
	reg(rcc_pll1divr) = 124U | (1U << 9);                     // N 125, P 2: 32 / 8 * 125 / 2 = 250 MHz
	reg(rcc_cr) |= 1U << 24;                                  // PLL1ON
	while ((reg(rcc_cr) & (1U << 25)) == 0) {}                // PLL1RDY
	reg(rcc_cfgr2) = 0;                                       // every prescaler at 1
	reg(rcc_cfgr1) = 0b011U;                                  // SW: PLL1
	while (((reg(rcc_cfgr1) >> 3) & 0b11U) != 0b011U) {}      // SWS
	while ((reg(icache_sr) & 1U) != 0) {}                     // BUSYF
	reg(icache_cr) |= 1U;                                     // EN
}

} // namespace board
