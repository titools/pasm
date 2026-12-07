// a macro may invoke another macro
.macro inner
add r1, r2, r3
.endm
.macro outer
inner
add r4, r5, r6
.endm
.origin 8
outer
