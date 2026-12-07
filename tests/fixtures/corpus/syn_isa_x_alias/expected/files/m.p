// -X selects V2: burst transfers, indirect MVIx, XIN-form ZERO
.origin 8
fill &r8, 4
xin 253, r1, 124
xout 250, r1, 4
xchg 252, r1, 1
mvib *r1.b0++, *r1.b3
zero &r0, 4
