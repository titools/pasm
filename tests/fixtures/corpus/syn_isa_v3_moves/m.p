.origin 8
ldi r1, 0x1234
ldi r2.w1, 0x1234
mov r1, r2
mov r1.b0, 0x12
mov r1, 0x12345678
mvib r1.b0, r2
mviw r1.w0, r2
mvid r1, r2
mvib *r1.b0++, *r1.b3
mviw *--r1.b2, r2
mvid *&r4, r2
lmbd r1, r2, 3
halt
slp 0
slp 1
zero &r0, 4
fill &r8, 4
