// nested conditionals; false blocks skip even invalid code
#ifdef FLAG
ldi r0, 1
#ifdef INNER
ldi r1, 2
#else
BADOP R9
#endif
#else
ldi r2, 3
#ifndef FLAG
ldi r3, 4
#endif
#endif
ldi r4, 5
