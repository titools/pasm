// errors in expanded lines are attributed to the invocation site
.macro bad
BADOP R1
add r1, r2, r3
.endm
.origin 8
bad
add r1, r2, r3
