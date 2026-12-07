#define ZS 3
#ifdef ZS
.struct zs
.u32 a
.ends
.assign zs, r2, r2.b3, z
ldi r1, #SIZE(z)
#endif
ldi r0, ZS
