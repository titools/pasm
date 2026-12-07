// definition, assignment and scope error paths
.u32 nostruct
.ends
.struct st
.u32 b0
.u32 a
.u32 a
.assign st, r0, r1, q
.ends
.assign nope, r0, r1, q
.struct st2
.u16 x
.u32 y
.ends
.assign st2, r10, r11, w2
.struct st3
.u32 p
.u16 q
.u32 r
.ends
.assign st3, r12, r14.b1, w3
.leave _ROOT_
.assign st, r0, r0.b3, q2
