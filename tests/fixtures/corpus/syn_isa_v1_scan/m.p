// V1-only and V1+ mnemonics, two-word SLP, LDI-loop ZERO
.origin 8
scan r1, 100
slp 0
slp 1
zero &r0, 4
mvib r1.b0, r2
lmbd r1, r2, 3
halt
