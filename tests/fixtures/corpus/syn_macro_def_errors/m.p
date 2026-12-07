// nested definition, stray .endm/.mparam, missing .endm
.macro ma
.macro mb
add r1, r2, r3
.endm
.endm
.mparam x
.macro open
add r4, r5, r6
