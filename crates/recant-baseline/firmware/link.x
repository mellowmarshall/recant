/* GENERATED from crates/recant-baseline/firmware/src/memory_map.rs by crates/recant-baseline (recant-link-script); do not edit */
/* 1024 KiB of RAM at address 0, PicoRV32's PROGADDR_RESET. The testbench
   memory is the same size and starts zeroed, and it loads the image in
   place, so .data needs no startup copy and .bss no clearing. The heap
   runs from the end of the image to 64 KiB below the top, where
   the stack starts. */
MEMORY { RAM : ORIGIN = 0x00000000, LENGTH = 1048576 }
ENTRY(_start)
SECTIONS {
  .text : { KEEP(*(.text.start)) *(.text .text.*) } > RAM
  .rodata : { *(.rodata .rodata.*) *(.srodata .srodata.*) } > RAM
  .data : { *(.data .data.*) *(.sdata .sdata.*) } > RAM
  .bss (NOLOAD) : { *(.bss .bss.*) *(.sbss .sbss.*) } > RAM
  /DISCARD/ : { *(.comment) *(.eh_frame*) *(.riscv.attributes) }
  _stack_top = ORIGIN(RAM) + LENGTH(RAM);
  _heap_start = ALIGN(16);
}
ASSERT(_heap_start <= _stack_top - 65536, "the image overlaps the stack")
