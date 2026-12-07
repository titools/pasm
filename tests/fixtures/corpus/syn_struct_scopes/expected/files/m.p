// assignments are visible from open scopes only
.struct s2
.u32 a
.u16 b
.ends
.enter outer
.assign s2, r8, r9.b1, w
.origin 8
ldi r1, #SIZE(w)
.enter inner
ldi r2, #OFFSET(w.b)
.leave inner
ldi r3, #OFFSET(w.a)
.leave outer
ldi r4, #SIZE(w)
.using outer
ldi r5, #OFFSET(w.a)
