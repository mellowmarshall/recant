#[doc = "The debugger command summary printed by `help`."]
pub const HELP: &str = "\
s, step [N]                    step forward (default 1)
sb, step-back [N]              step backward (default 1)
c, cont                        continue forward
rc, rcont                      continue backward, stopping on return to the start
burn                           continue forward until a BURN completes
rburn                          continue backward to the BURN horizon
park                           continue forward until a PARK, WAKE, PARKZ or WAKEZ completes
rpark                          continue backward until one of those is undone
branch                         continue forward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR completes
rbranch                        continue backward until a BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA or SWAPBR is undone
memory                         continue forward until an EXCH or MXOR completes
rmemory                        continue backward until an EXCH or MXOR is undone
swap                           continue forward until a SWAP or CSWAP completes
rswap                          continue backward until a SWAP or CSWAP is undone
shift                          continue forward until a SLLX, SRLX, ROTL or ROTR completes
rshift                         continue backward until a SLLX, SRLX, ROTL or ROTR is undone
alu                            continue forward until an ALU word (ADD..SLTUX) completes
ralu                           continue backward until an ALU word (ADD..SLTUX) is undone
horizon                        continue forward until a BURN, IN_EXCH or OUT_COMMIT completes
rhorizon                       continue backward to a BURN, IN_EXCH or OUT_COMMIT horizon
in                             continue forward until an IN_EXCH completes
rin                            continue backward to an IN_EXCH horizon
out                            continue forward until an OUT_COMMIT completes
rout                           continue backward to an OUT_COMMIT horizon
until PC|LABEL | if COND       continue forward to PC, or until COND holds
runtil PC|LABEL | if COND      continue backward to PC, or until COND holds
goto STEP|init|prev|now|@NAME  travel to step STEP from the start, to the start, the previous stop, the current step or mark NAME, ignoring breaks and watches
mark NAME                      save the step and machine state as mark NAME, replacing an old NAME
unmark NAME                    remove mark NAME
marks                          list marks by name
clear KIND                     remove every breakpoint, watch, display or mark: KIND is breaks, watches, displays, marks or all
b, break PC|LABEL [if COND]    set a breakpoint, stopping only when COND holds
db, delete PC|LABEL            remove a breakpoint
disable b|break PC|LABEL       disable a breakpoint, keeping it and its condition
enable b|break PC|LABEL        enable a disabled breakpoint
bl, breaks                     list breakpoints
w, watch TARGET [if COND]      watch rN, mem[ADDR], or park[rN], stopping only when COND holds
dw, unwatch INDEX              remove a watch by its zero-based index
disable w|watch INDEX          disable a watch, keeping its index and condition
enable w|watch INDEX           enable a disabled watch
wl, watches                    list watches
p, print TARGET|COND           show rN, mem[ADDR], park[rN], pc or br, or whether COND holds
p/x|u|d|b TARGET               show rN, mem[ADDR], pc or br as hex, unsigned, signed or binary
display TARGET|COND            show a value, or whether COND holds, after every stop
display/x|u|d|b TARGET         show rN, mem[ADDR], pc or br in that format after every stop
undisplay ID                   remove a display by its ID
disable d|display ID           disable a display, keeping its ID
enable d|display ID            enable a disabled display
displays                       list displays
where                          show the step, direction, PC and instruction
status                         show the position, step limit, previous stop and counts of breaks, watches, displays, marks and steps
labels                         list labels by PC with the instruction at each
diff [FROM [TO]]               show what changed from FROM (default init) to TO (default now): init, prev, now or @NAME
regs[/x|u|d|b]                 show registers as signed (default), hex, unsigned or binary
mem[/x|u|d|b] [START [LEN]]    show data words in that format (default first 16)
flags [rN]                     show park flags, or only the park flag of register rN
burns                          list every BURN in the program by PC with its labels
parks                          list every PARK, WAKE, PARKZ and WAKEZ in the program by PC with its labels
io[/x|u|d|b]                   show the remaining input and the output as signed (default), hex, unsigned or binary
state                          show machine state
disasm [[@]PC|LABEL] [WINDOW]  show words within WINDOW (default 4) of the PC, or of @PC, LABEL or PC WINDOW, with > at the PC
ios                            list every IN_EXCH and OUT_COMMIT in the program by PC with its labels
branches                       list every BNZ, CBNZ, BGTZ, CBGTZ, BRA, CBRA and SWAPBR in the program by PC with its labels
halts                          list every HALT in the program by PC with its labels
mems                           list every EXCH and MXOR in the program by PC with its labels
swaps                          list every SWAP and CSWAP in the program by PC with its labels
shifts                         list every SLLX, SRLX, ROTL and ROTR in the program by PC with its labels
alus                           list every ALU word (ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC, SLTUX) in the program by PC with its labels
horizons                       list every BURN, IN_EXCH and OUT_COMMIT in the program by PC with its labels
ins                            list every IN_EXCH in the program by PC with its labels
outs                           list every OUT_COMMIT in the program by PC with its labels
find MNEMONIC|rN               list every program word with that mnemonic, or ILLEGAL, or with register rN as an operand
stats                          show executed step counts by direction and family
steps [N|reset]                show the step limit per command, set it to N, or restore the startup limit
reset                          restore initial state and stats, keep breaks, watches and displays, and marks and the step limit
help                           show commands
q, quit                        exit debugger

COND compares rN, mem[ADDR], park[rN], pc, br and literals with == != < <= > >=.
Words compare as signed 32-bit values; literals are decimal or 0x hex.
Park flags compare with == or != against park[rN], Live, Peak or NullZero.
Combine comparisons with !, &&, || and ( ). until COND works without if.
bl, wl and displays mark disabled breakpoints, watches and displays with [disabled].
print/x, print/u, print/d and print/b are long forms of p/x, p/u, p/d and p/b.
A stop is the end of a step, continue, burn, park, until, goto or reset command.
Display IDs start at 1 and are not used again after undisplay.
An empty line in a terminal repeats the last step, continue, burn, park or until command.
A comment or ; alone does not repeat. goto counts steps from the start and replays
from it when a horizon such as BURN blocks a backward step.
A mark NAME starts with a letter or _ and continues with letters, digits, _ or -.
goto init travels to step 0 like goto 0, and goto now stays at the current step.
labels, status, regs and mem only inspect: they are not stops and do not change the previous state.
burns, parks and io only inspect in the same way. burns and parks list every program word that
decodes to one, reached or not. io shows the input words not yet read and the output words written.
ios, branches and halts list every matching program word by PC, reached or not, and only inspect.
disasm N alone uses N as the WINDOW: write @N, or give a WINDOW, to center on PC N. disasm only inspects.
find takes a mnemonic in any letter case, counts no shift amount as a register, and only inspects.
clear accepts b, w, d and m as short kinds. It is not a stop, does not change the previous state,
and display IDs it removes are not used again.
diff prev compares with the machine state before the last step, continue, burn, park,
until, goto or reset command, and goto prev travels to its step. A command that fails,
or a goto refused by the step limit, does not change that state.
branch and rbranch stop after a branch or jump word, taken or not. Each is a stop, repeats on an
empty line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or
breakpoint hit wins over a branch stop on the same step.
flags rN shows the park flag of one register. flags only inspects: it is not a stop, does not
repeat and does not change the previous state.
disable breaks|watches|displays|all disables every breakpoint, watch or display, or all of them,
and enable breaks|watches|displays|all enables them again. Each keeps every condition, watch index
and display ID. Neither is a stop, repeats or changes the previous state.
flags rN fails for a register outside the register file that .regs sets.
memory and rmemory stop after an EXCH or MXOR word. Each is a stop, repeats on an empty line in a
terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint hit wins
over a memory stop on the same step.
mems lists every EXCH and MXOR in the program by PC, reached or not, and only inspects.
swap and rswap stop after a SWAP or CSWAP word, taken or not. Each is a stop, repeats on an empty
line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint
hit wins over a swap stop on the same step.
swaps lists every SWAP and CSWAP in the program by PC, reached or not, and only inspects.
shift and rshift stop after a SLLX, SRLX, ROTL or ROTR word. Each is a stop, repeats on an empty
line in a terminal and sets the state that diff prev and goto prev use. A watchpoint or breakpoint
hit wins over a shift stop on the same step.
shifts lists every SLLX, SRLX, ROTL and ROTR in the program by PC, reached or not, and only inspects.
alu and ralu stop after an ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC or SLTUX word.
Each is a stop, repeats on an empty line in a terminal and sets the state that diff prev and
goto prev use. A watchpoint or breakpoint hit wins over an alu stop on the same step.
alus lists every ADD, SUB, XOR, NEG, ADDI, XORI, ANDX, ORX, MAC and SLTUX in the program by PC, reached or not, and only inspects.
horizon and rhorizon stop at a BURN, IN_EXCH or OUT_COMMIT word (forward after it completes,
backward at its THorizon boundary). Each is a stop, repeats on an empty line in a terminal and sets
the state that diff prev and goto prev use. A watchpoint or breakpoint hit wins over a horizon stop
on the same step.
horizons lists every BURN, IN_EXCH and OUT_COMMIT in the program by PC, reached or not, and only inspects.
in and rin stop at an IN_EXCH word (forward after it completes, backward at its THorizon boundary).
out and rout stop at an OUT_COMMIT word (forward after it completes, backward at its THorizon boundary).
Each is a stop, repeats on an empty line in a terminal and sets the state that diff prev and goto prev
use. A watchpoint or breakpoint hit wins over an in or out stop on the same step.
ins lists every IN_EXCH in the program by PC, reached or not, and only inspects.
outs lists every OUT_COMMIT in the program by PC, reached or not, and only inspects.

Execution skips the breakpoint at the starting PC and checks where each step lands.
A watchpoint or breakpoint hit wins over a burn, park or until stop on the same step.
Backward continues also stop on return to the start.
Step commands select an ISA direction for the command and preserve the machine's dir field.
";
