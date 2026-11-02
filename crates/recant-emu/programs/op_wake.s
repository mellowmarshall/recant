; WAKE rd: wake a parked rd (its flag becomes exactly 0); then it can be
; read again. Backward, WAKE parks.
.reg r1, 4
.park r1, 1
.expect run THalt 2
.expect park r1 0
.expect reg r2 4
.expect back TPc 2
        WAKE  r1
        ADD   r2, r1
        HALT
