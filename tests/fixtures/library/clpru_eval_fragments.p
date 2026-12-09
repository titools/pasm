.origin 0

    .var count
    .eval count = 2
    .if count = 2 && 1 = 1
    mov r1, r2
    .else
    mov r3, r4
    .endif
    .if $symcmp("a", "a") = 0 || $symlen("ab") = 5
    mov r5, r6
    .endif
