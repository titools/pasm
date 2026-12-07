// origin below current, reset warning, -1 quirk, entrypoint errors
mov r1, r2
.origin 8
.origin 32
add r1, r2, r3
.origin -1
sub r3, r4, r5
.entrypoint 40
.entrypoint 41
.entrypoint nosuch
