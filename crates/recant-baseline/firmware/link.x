/* GENERATED from crates/recant-baseline/firmware/src/memory_map.rs by crates/recant-baseline (recant-link-script); do not edit */
/* 16 KiB of RAM at address 0, PicoRV32's PROGADDR_RESET. The testbench
   memory is the same size; the stack starts at its top. */
MEMORY { RAM : ORIGIN = 0x00000000, LENGTH = 16384 }
ENTRY(_start)
SECTIONS {
  .text : { KEEP(*(.text.start)) *(.text .text.*) } > RAM
  .rodata : { *(.rodata .rodata.*) *(.srodata .srodata.*) } > RAM
  .data : { *(.data .data.*) *(.sdata .sdata.*) } > RAM
  .bss (NOLOAD) : { *(.bss .bss.*) *(.sbss .sbss.*) } > RAM
  /DISCARD/ : { *(.comment) *(.eh_frame*) *(.riscv.attributes) }
  _stack_top = ORIGIN(RAM) + LENGTH(RAM);
}
ASSERT(SIZEOF(.data) == 0 && SIZEOF(.bss) == 0, "the firmware has no startup copy for .data/.bss")
