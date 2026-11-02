; TAlias backward: the backward ADD has the same alias check.
.dir bwd
.pc 1
.reg r1, 3
.expect run TAlias 0
.expect back THalt 0
        ADD   r1, r1
        HALT
