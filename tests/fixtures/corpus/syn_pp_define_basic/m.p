#define A 5
#define FLAG
#define B A+2
#define flag 9
ldi r0, A
ldi r1, A1
ldi r2, flag
ldi r3, B
.codeword FLAG*3
#undef A
#undef A
A1: mov r1, r2
flag2: mov r3, r4
