/**
 * @file    startup.cpp
 * @brief   Reset path and vector table of the example on mps2-an386: the
 *          data copied, the bss cleared, the FPU on, then main; the kernel's
 *          handlers in the table.
 */
#include <cstdint>

extern "C"
{
extern std::uint32_t _sidata, _sdata, _edata, _sbss, _ebss, _estack;
int main(); // external: the C++ entry point
void Reset_Handler();
void Default_Handler();
void vPortSVCHandler();
void xPortPendSVHandler();
void xPortSysTickHandler();
}

extern "C" void Default_Handler()
{
	for (;;)
	{
	}
}

struct vector_table
{
	std::uint32_t const* stack;
	void (*handlers[15])();
};

__attribute__((section(".isr_vector"), used))
constexpr vector_table vectors{
	&_estack,
	{&Reset_Handler, &Default_Handler, &Default_Handler, &Default_Handler, &Default_Handler,
	 &Default_Handler, nullptr, nullptr, nullptr, nullptr, &vPortSVCHandler, &Default_Handler,
	 nullptr, &xPortPendSVHandler, &xPortSysTickHandler},
};

extern "C" void Reset_Handler()
{
	std::uint32_t const* source = &_sidata;
	for (std::uint32_t* to = &_sdata; to < &_edata; ++to, ++source)
		*to = *source;
	for (std::uint32_t* to = &_sbss; to < &_ebss; ++to)
		*to = 0;
	// CPACR: CP10 and CP11, the FPU, in full access.
	*reinterpret_cast<std::uint32_t volatile*>(0xE000ED88) |= 0xFU << 20;
	asm volatile("dsb\n\tisb" ::: "memory");
	main();
	for (;;)
	{
	}
}
