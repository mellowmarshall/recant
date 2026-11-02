; PARK rd: park rd at the peak (its flag becomes exactly 1). Backward, PARK wakes.
.expect run THalt 3
.expect reg r1 9
.expect park r1 1
.expect reg r2 1
.expect back TPc 3
        ADDI  r1, 9
        PARK  r1
        ADDI  r2, 1         ; other registers still work
        HALT
