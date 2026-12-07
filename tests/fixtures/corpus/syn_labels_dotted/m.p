// labels may contain dots; .proc creates a leading-dot label
.origin 8
a.b: mov r1, r2
.proc start
qba a.b
qba .start
