/**
 * @file    h743.cpp
 * @brief   A NUCLEO-H743ZI (Cortex-M7) under the QEMU images' startup: both
 *          caches on, the data cache in write-back over the ring, and the
 *          cycle counter running.
 *
 * h743.ld puts the data, the ring among it, in the AXI SRAM, which the
 * default memory map caches write-back with write-allocate: what the ring
 * holds may be in a dirty line of the data cache only. A debugger reads the
 * memory through the core's AHBD port, which looks the data cache up, so the
 * host reads what the core wrote. record.py checks it of every index.
 *
 * The core runs from the 64 MHz HSI the chip starts on.
 */
#include "../qemu/qemu.hpp"

#include <cstdint>

namespace
{

constexpr std::uintptr_t scb_ccr = 0xE000ED14;
constexpr std::uint32_t ccr_dc = 1U << 16;
constexpr std::uint32_t ccr_ic = 1U << 17;
constexpr std::uintptr_t scb_ccsidr = 0xE000ED80;
constexpr std::uintptr_t scb_csselr = 0xE000ED84;
constexpr std::uintptr_t scb_iciallu = 0xE000EF50;
constexpr std::uintptr_t scb_dcisw = 0xE000EF60;
constexpr unsigned sets_shift = 13;
constexpr std::uint32_t sets_mask = 0x7FFF;
constexpr unsigned ways_shift = 3;
constexpr std::uint32_t ways_mask = 0x3FF;
constexpr unsigned dcisw_way_shift = 30;   ///< four ways
constexpr unsigned dcisw_set_shift = 5;    ///< 32-byte lines

constexpr std::uintptr_t demcr = 0xE000EDFC;
constexpr std::uint32_t demcr_trcena = 1U << 24;
constexpr std::uintptr_t dwt_ctrl = 0xE0001000;
constexpr std::uint32_t dwt_cyccntena = 1U << 0;

std::uint32_t volatile& reg(std::uintptr_t address)
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a register at a fixed address
	return *reinterpret_cast<std::uint32_t volatile*>(address);
}

void barriers()
{
	asm volatile("dsb 0xF\n\tisb 0xF" ::: "memory");
}

} // namespace

void board_setup()
{
	// The instruction cache, invalidated, then on.
	barriers();
	reg(scb_iciallu) = 0;
	barriers();
	reg(scb_ccr) |= ccr_ic;
	barriers();

	// The data cache, invalidated by set and way, then on.
	reg(scb_csselr) = 0;
	barriers();
	std::uint32_t const ccsidr = reg(scb_ccsidr);
	std::uint32_t const sets = ((ccsidr >> sets_shift) & sets_mask) + 1;
	std::uint32_t const ways = ((ccsidr >> ways_shift) & ways_mask) + 1;
	for (std::uint32_t set = 0; set < sets; ++set)
		for (std::uint32_t way = 0; way < ways; ++way)
			reg(scb_dcisw) = (way << dcisw_way_shift) | (set << dcisw_set_shift);
	barriers();
	reg(scb_ccr) |= ccr_dc;
	barriers();

	reg(demcr) |= demcr_trcena;
	reg(dwt_ctrl) |= dwt_cyccntena;
}
