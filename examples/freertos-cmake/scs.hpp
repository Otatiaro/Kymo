/** @file System Control Space access shared by the FreeRTOS example and test images. */
#pragma once

#include <cstdint>

namespace platform
{

/// Address of a word of the System Control Space.
inline std::uint32_t volatile& scs(std::uintptr_t address)
{
	return *reinterpret_cast<std::uint32_t volatile*>(address); // NOLINT(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a register
}

inline void enable_fpu()
{
#ifdef __ARM_FP
	// CPACR: full access to CP10 and CP11 before the first FPU instruction.
	scs(0xE000ED88) |= 0xFU << 20;
	asm volatile("dsb\n\tisb" ::: "memory");
#endif
}

} // namespace platform
