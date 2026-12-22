/**
 * @file    member.hpp
 * @brief   Static objects a ring is a member of, private and past the start
 *          of the object: a member of its own, one it inherits, one of a
 *          member; and a tracer to each.
 */
#pragma once

#include "events.hpp"

#include <cstdint>

namespace app
{

/// A class that keeps its ring private, and gives it to a tracer's route.
class box
{
public:
	void open() { ++opened; }
	constexpr auto& channel() { return events; }

private:
	std::uint32_t opened = 0;
	kymo::ring<ring_slots> events;
};

/// The ring is a base class's, itself past the start of the object.
struct header
{
	std::uint32_t version = 1;
};
struct derived : header, box // NOLINT(misc-multiple-inheritance): what puts the ring's class past the start
{
};

/// The ring is a member's.
struct outer
{
	std::uint32_t before = 0;
	box inner;
};

inline box own;
inline derived heir;
inline outer nest;

struct to_own : kymo::tracer<to_own>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/) { return own.channel(); }
};

struct to_heir : kymo::tracer<to_heir>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/) { return heir.channel(); }
};

struct to_nest : kymo::tracer<to_nest>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/) { return nest.inner.channel(); }
};

} // namespace app

/** @brief Counts in each object, from a unit of its own: the debug
 *         information describes the objects once per unit. */
void count_opened();
