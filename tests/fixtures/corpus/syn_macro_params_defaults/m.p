.origin 8
.macro twice
.mparam dst=r0, cnt=1
loop: add dst, dst, dst
qba loop
.endm
twice r4, 2
twice r5
