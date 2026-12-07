.origin 8
start: qbgt fwd, r1, r2
qba start
qblt start, r1, 3
qbeq fwd, r1, r2
qbne fwd, r1, 1
qble fwd, r1, r2
qbge fwd, r1, 200
qbbs fwd, r1.t5
qbbc fwd, r1, 5
wbc r1.t3
wbs r1.t3
jmp fwd
jmp 8
jal r3, fwd
call fwd
ret
loop done, 3
nop0 r1, r2, r3
nop1 r1, r2, r3
nop2 r1, r2, r3
nop3 r1, r2, r3
nop4 r1, r2, r3
nop5 r1, r2, r3
nop6 r1, r2, r3
nop7 r1, r2, r3
nop8 r1, r2, r3
nop9 r1, r2, r3
nopa r1, r2, r3
nopb r1, r2, r3
nopc r1, r2, r3
nopd r1, r2, r3
nope r1, r2, r3
nopf r1, r2, r3
done: qba start
fwd: halt
