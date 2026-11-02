; SWAP ra, rb: exchange two registers.
.reg r1, 11
.reg r2, 22
.expect run THalt 2
.expect reg r1 22
.expect reg r2 0
.expect reg r3 11
.expect back TPc 2
        SWAP r1, r2
        SWAP r2, r3
        HALT
