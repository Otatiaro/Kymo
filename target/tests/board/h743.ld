/*
 * NUCLEO-H743ZI: STM32H743ZI, 2 MB of flash; the data in the 512 KB of AXI
 * SRAM, which the data cache covers (h743.cpp), in the regions of the QEMU
 * images' sections.
 */

MEMORY
{
  CODE (rx)  : ORIGIN = 0x08000000, LENGTH = 2M
  RAM  (rwx) : ORIGIN = 0x24000000, LENGTH = 512K
}

INCLUDE sections.ld
