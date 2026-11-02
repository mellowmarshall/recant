; TZero: SWAPBR writes its register.
.expect run TZero 0
.expect back TPc 0
        SWAPBR r0
        HALT
