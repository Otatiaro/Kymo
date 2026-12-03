/**
 * @file    message.hpp
 * @brief   Messages: a text and arguments, the text in the DWARF only. The
 *          application declares the text once, in a structure of its own, and
 *          logs it with its arguments where they happen:
 *
 *     struct pressure
 *     {
 *         static constexpr char kymo_text[] = "pressure {} kPa, valve at {:.1f}%";
 *     };
 *
 *     trace::log<pressure>(kpa, opening);
 *
 * The text takes `std::format`'s replacement fields, numbered in order (`{}`,
 * `{:.1f}`) or by position (`{0}`, `{1:#x}`); the arguments are integers,
 * `bool`, `char`, floating-point numbers or enumerations, copied into the
 * event as they are. The compiler checks the text against the number of
 * arguments; `kymo events` each field's specification against its
 * argument's type.
 *
 * The event is `kymo::message<pressure, the arguments' types...>`, which
 * `kymo::type_id` numbers like any other: its `kymo_text` is the text, and
 * its fields `_0` to `_7` the arguments. Nothing of the text reaches the
 * target's memory: a log costs what the emit of a structure of the same
 * fields costs. The host names the event after the structure, `pressure`.
 * The structure may declare `kymo_family`; a message is else in
 * family::application.
 */
#pragma once

#include <kymo/control.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <type_traits>

namespace kymo
{

namespace detail
{

/** @brief @p text as an array, which the DWARF holds as its bytes. */
template<std::size_t N>
constexpr std::array<char, N> copied(char const (&text)[N])   // NOLINT(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
{
	std::array<char, N> out{};
	for (std::size_t i = 0; i < N; ++i)
		out[i] = text[i];   // NOLINT(cppcoreguidelines-pro-bounds-constant-array-index): i < N
	return out;
}

/// What checks() finds wrong with a text, or fine.
enum class verdict : std::uint8_t
{
	fine,
	unclosed,        ///< a { with no }
	lone_brace,      ///< a } that closes nothing: }} writes one
	named,           ///< a field named: a message's are numbered
	mixed,           ///< numbered in order and by position both
	too_few_fields,  ///< more arguments than fields numbered in order
	too_many_fields, ///< more fields numbered in order than arguments
	beyond,          ///< a position past the last argument
};

/// The base a field's position is written in.
constexpr std::size_t decimal = 10;

/// A replacement field: where its text ends, past its }, and its position
/// when it is numbered by one.
struct field
{
	verdict error;
	std::size_t end;
	bool numbered;
	std::size_t position;
};

/**
 * @brief The replacement field of @p text whose { is just before @p place. The
 *        last character of @p text is its NUL.
 */
template<std::size_t N>
// NOLINTNEXTLINE(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
constexpr field field_from(char const (&text)[N], std::size_t place)
{
	// NOLINTBEGIN(cppcoreguidelines-pro-bounds-constant-array-index): every index is below N - 1
	field out{verdict::fine, place, false, 0};
	for (; out.end + 1 < N && text[out.end] >= '0' && text[out.end] <= '9'; ++out.end)
	{
		out.numbered = true;
		out.position = (out.position * decimal) + static_cast<std::size_t>(text[out.end] - '0');
	}
	if (out.end + 1 < N && text[out.end] != ':' && text[out.end] != '}')
		out.error = verdict::named;
	while (out.end + 1 < N && text[out.end] != '}')
		++out.end;
	if (out.end + 1 >= N && out.error == verdict::fine)
		out.error = verdict::unclosed;
	++out.end;
	return out;
	// NOLINTEND(cppcoreguidelines-pro-bounds-constant-array-index)
}

/// The fields of a text so far: how many numbered in order, and whether
/// some are numbered by position.
struct tally
{
	std::size_t automatic;
	bool positional;
};

/** @brief Counts @p found in @p fields, or says what is wrong with it. */
constexpr verdict add(tally& fields, field const& found, std::size_t arguments)
{
	if (found.error != verdict::fine)
		return found.error;
	if (found.numbered)
	{
		if (fields.automatic != 0)
			return verdict::mixed;
		fields.positional = true;
		return found.position < arguments ? verdict::fine : verdict::beyond;
	}
	if (fields.positional)
		return verdict::mixed;
	++fields.automatic;
	return verdict::fine;
}

/** @brief Whether the text @p text suits @p arguments arguments. */
template<std::size_t N>
// NOLINTNEXTLINE(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
constexpr verdict checks(char const (&text)[N], std::size_t arguments)
{
	tally fields{0, false};
	std::size_t place = 0;
	while (place + 1 < N)   // the last character is the NUL
	{
		// NOLINTBEGIN(cppcoreguidelines-pro-bounds-constant-array-index): place + 1 < N
		char const here = text[place];
		bool const doubled = place + 2 < N && text[place + 1] == here;
		// NOLINTEND(cppcoreguidelines-pro-bounds-constant-array-index)
		if (here == '}' && !doubled)
			return verdict::lone_brace;
		if (here != '{' || doubled)
		{
			place += doubled && (here == '{' || here == '}') ? 2 : 1;
			continue;
		}
		field const found = field_from(text, place + 1);
		verdict const added = add(fields, found, arguments);
		if (added != verdict::fine)
			return added;
		place = found.end;
	}
	if (fields.positional || fields.automatic == arguments)
		return verdict::fine;
	return fields.automatic < arguments ? verdict::too_few_fields : verdict::too_many_fields;
}

/// The most arguments a message takes: message has a field for each.
constexpr std::size_t most_arguments = 8;

/**
 * @brief Checks at compile time that @p Text's text suits @p Args, the
 *        arguments a message of it is logged with.
 */
template<typename Text, typename... Args>
constexpr void check_message()
{
	constexpr verdict found = checks(Text::kymo_text, sizeof...(Args));
	static_assert(found != verdict::unclosed, "kymo message: a { is not closed");
	static_assert(found != verdict::lone_brace, "kymo message: a lone }, write }} for a brace");
	static_assert(found != verdict::named, "kymo message: a field is {} or {N}, not named");
	static_assert(found != verdict::mixed, "kymo message: fields numbered both in order and by position");
	static_assert(found != verdict::too_few_fields, "kymo message: more arguments than fields");
	static_assert(found != verdict::too_many_fields, "kymo message: more fields than arguments");
	static_assert(found != verdict::beyond, "kymo message: a field's position is past the last argument");
	static_assert(sizeof...(Args) <= most_arguments, "kymo message: at most 8 arguments");
	static_assert(((std::is_arithmetic_v<Args> || std::is_enum_v<Args>) && ...),
	              "kymo message: an argument is an integer, a bool, a char, a floating-point number or an enumeration");
}

} // namespace detail

/**
 * @brief The event of a message: its arguments, `_0` to `_7`, and the text
 *        of @p Text, a structure of the application's that declares it as
 *        its `kymo_text`.
 */
template<typename Text, typename... Args>
struct message;

// NOLINTBEGIN(readability-identifier-naming,bugprone-reserved-identifier,cert-dcl37-c,cert-dcl51-cpp): the fields' names are their positions, which the host reads
template<typename Text>
struct message<Text>
{
	static constexpr family kymo_family = family_of<Text>;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0>
struct message<Text, A0>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1>
struct message<Text, A0, A1>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2>
struct message<Text, A0, A1, A2>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2, typename A3>
struct message<Text, A0, A1, A2, A3>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2, typename A3, typename A4>
struct message<Text, A0, A1, A2, A3, A4>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5>
struct message<Text, A0, A1, A2, A3, A4, A5>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5, typename A6>
struct message<Text, A0, A1, A2, A3, A4, A5, A6>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	A6 _6;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};

template<typename Text, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5, typename A6,
         typename A7>
struct message<Text, A0, A1, A2, A3, A4, A5, A6, A7>
{
	static constexpr family kymo_family = family_of<Text>;
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	A6 _6;
	A7 _7;
	static constexpr auto kymo_text = detail::copied(Text::kymo_text);
};
// NOLINTEND(readability-identifier-naming,bugprone-reserved-identifier,cert-dcl37-c,cert-dcl51-cpp)

} // namespace kymo
