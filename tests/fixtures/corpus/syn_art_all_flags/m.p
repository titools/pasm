.entrypoint 8
.origin 8
init: mov r1, 0x12345678
ldi r2, 0x1234
#include "inc.hp"
qba init
