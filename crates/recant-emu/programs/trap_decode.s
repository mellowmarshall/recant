; TDecode: the word of ADD r2, r1 with reserved bit 0 set is not canonical,
; so it decodes as illegal.
.expect run TDecode 1
.expect reg r1 1
.expect back TPc 1
        ADDI  r1, 1
        .word 0x04410001    ; ADD r2, r1 is 0x04410000
        HALT
