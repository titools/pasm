// field forms, chained fields, .T in bit ops, trailing comma quirk
.origin 8
add r1.b2, r2.w1, r3.b1
add r1.w0.b1, r2, 3
add r1, r2, r3,
add r1, r2, #5
mov r1.b3, 0xff
clr r1, r2.b3.t7
qbbs l1, r2.w1.t15
l1: qba l1
