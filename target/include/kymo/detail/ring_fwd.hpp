#pragma once

// The session needs the ring's type and anchor, not its definition (which
// includes the clock, and through it the registers and the session itself).
#include <cstddef>
#include <cstdint>

namespace kymo
{

template<std::size_t Slots, typename Clock>
class ring;

namespace detail
{

/// The address of slot 0's timestamp word: what the DWT's anchor watches (dwt.hpp).
template<std::size_t Slots, typename Clock>
[[nodiscard]] std::uintptr_t anchor_address(ring<Slots, Clock> const& ring) noexcept;

/// Whether @p Type is a kymo::ring.
template<typename Type>
constexpr bool is_ring = false;
template<std::size_t Slots, typename Clock>
constexpr bool is_ring<ring<Slots, Clock>> = true;

} // namespace detail
} // namespace kymo
