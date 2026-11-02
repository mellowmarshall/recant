; TDecode: ROTL r1, 3 with its F2 field (bits 16..20) set to 2 is not the
; canonical encoding, so it is illegal.
.reg r1, 1
.expect run TDecode 0
.expect reg r1 1
.expect back TPc 0
        .word 0x782200c0    ; opcode 30, rd = 1, F2 = 2, sh = 3
        HALT
