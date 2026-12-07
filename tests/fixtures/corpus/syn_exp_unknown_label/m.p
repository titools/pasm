// forward reference resolves; never-defined labels fail in pass 2 only,
// and pass 2 stops at the first error
.origin 8
ldi r0, fwd
fwd: add r1, r2, r3
.codeword nosuch1
.codeword nosuch2
