.struct hdr
.u32 len
.u16 flag
.u8 f0
.u8 f1
.ends
.assign hdr, r5, r6, h
.origin 8
ldi r10, #SIZE(h)
ldi r11, #OFFSET(h.flag)
mov h.len, r12
mov h.flag, r13
add r1, h.f0, 1
ldi r14, #&h.len+1
ldi r15, #SIZE(hdr)
ldi r16, #OFFSET(hdr)
