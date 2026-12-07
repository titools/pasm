// optional-before-required, duplicates, empty name/default, arg counts
.macro mm
.mparam a=1, b, c
.endm
mm x
mm x, y, z
.macro m2
.mparam a, a=2
.mparam =5
.mparam b=
.endm
