// the call/return register feeds CALL and RET encodings
.setcallreg r5.w1
.origin 8
call handler
handler: ret
