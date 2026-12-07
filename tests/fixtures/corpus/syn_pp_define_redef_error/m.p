// redefinition collides with the -DA=9 equate and then with itself
#define A 1
#define A 2
ldi r0, A
