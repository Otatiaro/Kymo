#pragma once

#include <kymo/ring.hpp>
#include <test_clock.hpp>

#include <cstdint>

/// Each channel's clock: each read 10 cycles after the previous one.
using step_clock = test_clock<10>;
using packet_ring = kymo::ring<16, step_clock>;

std::uint32_t write_index(packet_ring const& ring);
