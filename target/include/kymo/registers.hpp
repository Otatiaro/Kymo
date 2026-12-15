/**
 * @file    registers.hpp
 * @brief   The Cortex-M registers Kymo reads and writes (ARMv7-M and ARMv8-M
 *          Mainline), each address once, and the readers of the exception
 *          the core is handling and of its vector table.
 *
 * Kymo's own, all in kymo::detail: the clock, enable_cycle_counter(), the
 * fault capture, the adapters and dwt.hpp read them here. The fields of a
 * register stay with the code that sets them, but for those several files
 * use.
 */
#pragma once

#include <cstdint>

namespace kymo
{
void enable_cycle_counter();
namespace dwt::detail
{
class session_state;
}
}

namespace kymo::detail
{

// System control block
constexpr std::uintptr_t vtor = 0xE000ED08;  ///< Vector Table Offset Register
constexpr std::uintptr_t cfsr = 0xE000ED28;  ///< Configurable Fault Status Register
constexpr std::uintptr_t hfsr = 0xE000ED2C;  ///< HardFault Status Register
constexpr std::uintptr_t mmfar = 0xE000ED34; ///< MemManage Fault Address Register
constexpr std::uintptr_t bfar = 0xE000ED38;  ///< BusFault Address Register

// Debug
constexpr std::uintptr_t demcr = 0xE000EDFC;    ///< Debug Exception and Monitor Control Register
constexpr std::uint32_t demcr_trcena = 1U << 24; ///< the DWT and the ITM on

/// The key that unlocks a CoreSight lock register: DWT_LAR, ITM_LAR.
constexpr std::uint32_t coresight_unlock = 0xC5ACCE55;

// Data Watchpoint and Trace
constexpr std::uintptr_t dwt_ctrl = 0xE0001000;
constexpr std::uint32_t dwt_cyccntena = 1U << 0; ///< the cycle counter running
constexpr std::uintptr_t dwt_cyccnt = 0xE0001004;  ///< the cycle counter
constexpr std::uintptr_t dwt_comp0 = 0xE0001020;   ///< comparator 0's DWT_COMPn
constexpr std::uint32_t dwt_comparator_stride = 16;
constexpr std::uint32_t dwt_mask_offset = 4;      ///< DWT_MASKn from DWT_COMPn, ARMv7-M only
constexpr std::uint32_t dwt_function_offset = 8;  ///< DWT_FUNCTIONn from DWT_COMPn
constexpr std::uintptr_t dwt_lar = 0xE0001FB0;     ///< the DWT's lock, which some Cortex-M7 have

// Instrumentation Trace Macrocell
constexpr std::uintptr_t itm_tcr = 0xE0000E80;
constexpr std::uintptr_t itm_lar = 0xE0000FB0;

// Trace Port Interface Unit
constexpr std::uintptr_t tpiu_cspsr = 0xE0040004;
constexpr std::uintptr_t tpiu_acpr = 0xE0040010;
constexpr std::uintptr_t tpiu_sppr = 0xE00400F0;
constexpr std::uintptr_t tpiu_ffcr = 0xE0040304;

class registers
{
	friend void kymo::enable_cycle_counter();
	friend class kymo::dwt::detail::session_state;
	friend std::uint32_t word_at(std::uintptr_t address) noexcept;

	[[nodiscard, gnu::always_inline]] static std::uint32_t volatile& writable(std::uintptr_t address) noexcept
	{
		// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a register at a fixed address
		return *reinterpret_cast<std::uint32_t volatile*>(address);
	}
};

/** @brief The value read from the register at @p address. */
[[nodiscard, gnu::always_inline]] inline std::uint32_t word_at(std::uintptr_t address) noexcept
{
	return registers::writable(address);
}

/** @brief The exception the core is handling, IPSR as read: its other bits read as zero, and 0 is thread mode. */
[[nodiscard, gnu::always_inline]] inline std::uint32_t ipsr() noexcept
{
	std::uint32_t value{};
	asm volatile("mrs %0, ipsr" : "=r"(value)); // a special register: no C++ reads it
	return value;
}

/** @brief Entry @p index of the vector table VTOR points to: 0 is the initial main stack pointer. */
[[nodiscard, gnu::always_inline]] inline std::uint32_t vector(std::uint32_t index) noexcept
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): the table at the address VTOR holds
	auto const* const table = reinterpret_cast<std::uint32_t const*>(word_at(vtor));
	// NOLINTNEXTLINE(cppcoreguidelines-pro-bounds-pointer-arithmetic): the table's length is the part's
	return table[index];
}

/** @brief The handler the vector table VTOR points to holds for @p exception, as IPSR numbers it. */
[[nodiscard, gnu::always_inline]] inline auto handler_of(std::uint32_t exception) noexcept -> void (*)()
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): the table at the address VTOR holds
	auto const* const table = reinterpret_cast<void (*const*)()>(word_at(vtor));
	// NOLINTNEXTLINE(cppcoreguidelines-pro-bounds-pointer-arithmetic): the table's length is the part's
	return table[exception];
}

} // namespace kymo::detail

/**
 * @brief Runs the DWT cycle counter, which the timestamps read: called once,
 *        before the first event. A debugger may have started it already;
 *        without it, every timestamp reads the same.
 */
inline void kymo::enable_cycle_counter()
{
	using namespace detail;
	registers::writable(demcr) |= demcr_trcena;
	registers::writable(dwt_lar) = coresight_unlock; // ignored where there is no lock
	registers::writable(dwt_ctrl) |= dwt_cyccntena;
}

// Complete the other writer here too, even when included without dwt.hpp.
// NOLINTNEXTLINE(misc-header-include-cycle): either header alone must define both the accessor and its friend.
#include <kymo/detail/session_state.hpp> // IWYU pragma: export
