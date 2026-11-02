; XORI rd, imm16: rd ^= zero-extended imm16.
.reg r2, -1
.expect run THalt 3
.expect reg r1 0xff0f
.expect reg r2 0xffff7fff
.expect back TPc 3
        XORI r1, 0xffff     ; zero-extends: r1 = 0x0000ffff
        XORI r1, 0x00f0
        XORI r2, 0x8000     ; only bit 15 flips
        HALT
