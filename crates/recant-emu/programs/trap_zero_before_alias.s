; Check order: TZero comes before TAlias (ADD r0, r0 names r0 twice).
.expect run TZero 0
.expect back TPc 0
        ADD   r0, r0
        HALT
