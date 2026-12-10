; tap.asm — JTAG TAP (Test Access Port) controller driver, IEEE 1149.1.
;
; The PRU acts as the JTAG host of a debugger (on a PocketBeagle 2 it owns
; the header pins of the scan target): it drives TCK, TMS and TDI, samples
; TDO, and keeps a shadow copy of the target's 16-state TAP FSM so every
; pin toggle is a known transition.
;
; Pin map — the ti-dap cape on the PocketBeagle 2 (debugger/docs/design.md
; §8.1: PRU1 lines 0–8 on the P2 header; this demo runs on pru0 in the
; simulator — PRU line numbers are per-core, so the code is identical):
;   R30 line 0 — TCK  (test clock,       driven)                        P2.02
;   R30 line 1 — TDI  (test data in,     sampled by the target on the
;                                     rising edge)                     P2.04
;   R30 line 2 — TMS  (test mode select, sampled by the target on the
;                                     rising edge)                     P2.06
;   R31 line 3 — TDO  (test data out,    driven by the target on the
;                                     falling edge, read by the host
;                                     while TCK is low)                P2.08
;   R31 line 4 — RTCK (adaptive clock return; the scan engine samples
;                     it in RTCK_ARM mode — unused in this demo)       P2.20
;
;   TRST_n and SRST_n are plain gpiod GPIOs on the cape (P2.26 / P2.25),
;   outside the PRU — so the PRU resets the target by clocking: five TMS=1
;   pulses, the TRST replacement IEEE 1149.1 defines for hosts without TRST.
;
; TAP states are numbered exactly as IEEE 1149.1 names them:
;    0 Exit2-DR          5 Capture-DR      10 Pause-IR
;    1 Exit1-DR          6 Update-DR       11 Exit2-IR
;    2 Shift-DR          7 Select-IR       12 Exit1-IR
;    3 Pause-DR          8 Capture-IR      13 Update-IR
;    4 Select-DR         9 Shift-IR        14 Run-Test/Idle
;                                         15 Test-Logic-Reset
;
; The whole driver is built from two loop kinds:
;   WALK  — clock `count` TCK cycles, taking one TMS bit per cycle from
;           `seq` (bit 0 first). Navigates the FSM: e.g. seq=0b0011,
;           count=4 walks Idle → Select-DR → Select-IR → Capture-IR →
;           Shift-IR. The shadow state tracks every edge through the
;           transition table.
;   SCAN8 — shift one byte on TDI (LSB-first) while walking 8 TCK cycles
;           with TMS rising only on the last bit (Shift → Exit). TDO is
;           sampled every cycle into `tdo` (bit i ← scan iteration i).
;   The loops below are hand-unrolled instances of these two kinds.
;
; The demo walks the exact sequence a debugger uses on connect:
;   reset (5×TMS=1) → Run-Test/Idle → Shift-IR (load the BYPASS
;   instruction, 0xFF) → Update-IR → Run-Test/Idle → Shift-DR (shift
;   0xA5 out, collecting TDO) → Update-DR → Run-Test/Idle → HALT with
;   the 0x55AA done-marker in R20 and the collected TDO byte in R21.
;
; Run on the TI simulator (from the simulator checkout):
;   python3 -m tools.headless_runner --json \
;       --assembly <path-to-this-file> --core pru0 \
;       --until "reg:r20==0x55AA" --max-steps 20000
;
; Assemble for real silicon with this repository's assembler:
;   pasm -V3 -b -d -DPASM=1 tap.asm tap

; The simulator's assembler has its own load model and no `.origin`; real
; silicon loads ICSSG PRU IRAM at address 0. `-DPASM=1` guards the directive
; so the same source assembles for both. The simulator's `.if` treats an
; undefined symbol as false, so it skips the block.
.if PASM
.origin 0
.endif

TCK      .set 1                 ; R30 line 0 — P2.02
TDI      .set 2                 ; R30 line 1 — P2.04
TMS      .set 4                 ; R30 line 2 — P2.06
TDO_MASK .set 8                 ; R31 line 3 — P2.08 (the target drives TDO)

IDLE_TICKS .set 2               ; Run-Test/Idle pulses between scans

; Scratchpad layout (bank 0, byte offsets). table[state*2 + tms] holds the
; next state, one byte per outcome; the table covers all 16 states.
TBL_EXIT2_DR  .set 0
TBL_EXIT1_DR  .set 2
TBL_SHIFT_DR  .set 4
TBL_PAUSE_DR  .set 6
TBL_SELECT_DR .set 8
TBL_CAPT_DR   .set 10
TBL_UPDATE_DR .set 12
TBL_SELECT_IR .set 14
TBL_CAPT_IR   .set 16
TBL_SHIFT_IR  .set 18
TBL_PAUSE_IR  .set 20
TBL_EXIT2_IR  .set 22
TBL_EXIT1_IR  .set 24
TBL_UPDATE_IR .set 26
TBL_IDLE      .set 28
TBL_TLR       .set 30

START:
; ---- Build the 16-state transition table in scratchpad memory ------------
; Each word packs one state: low byte = next state on TMS=0, high byte =
; next state on TMS=1.
    ldi r0.w0, TBL_EXIT2_DR
    ldi r1.w0, 0x0602           ; Exit2-DR: 0 → Shift-DR, 1 → Update-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_EXIT1_DR
    ldi r1.w0, 0x0603           ; Exit1-DR: 0 → Pause-DR, 1 → Update-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_SHIFT_DR
    ldi r1.w0, 0x0102           ; Shift-DR: 0 → self, 1 → Exit1-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_PAUSE_DR
    ldi r1.w0, 0x0003           ; Pause-DR: 0 → self, 1 → Exit2-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_SELECT_DR
    ldi r1.w0, 0x0705           ; Select-DR: 0 → Capture-DR, 1 → Select-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_CAPT_DR
    ldi r1.w0, 0x0102           ; Capture-DR: 0 → Shift-DR, 1 → Exit1-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_UPDATE_DR
    ldi r1.w0, 0x040e           ; Update-DR: 0 → Idle, 1 → Select-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_SELECT_IR
    ldi r1.w0, 0x0f08           ; Select-IR: 0 → Capture-IR, 1 → TLR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_CAPT_IR
    ldi r1.w0, 0x0c09           ; Capture-IR: 0 → Shift-IR, 1 → Exit1-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_SHIFT_IR
    ldi r1.w0, 0x0c09           ; Shift-IR: 0 → self, 1 → Exit1-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_PAUSE_IR
    ldi r1.w0, 0x0b0a           ; Pause-IR: 0 → self, 1 → Exit2-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_EXIT2_IR
    ldi r1.w0, 0x0d09           ; Exit2-IR: 0 → Shift-IR, 1 → Update-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_EXIT1_IR
    ldi r1.w0, 0x0d0a           ; Exit1-IR: 0 → Pause-IR, 1 → Update-IR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_UPDATE_IR
    ldi r1.w0, 0x040e           ; Update-IR: 0 → Idle, 1 → Select-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_IDLE
    ldi r1.w0, 0x040e           ; Idle: 0 → self, 1 → Select-DR
    sbbo r1, r0, 0, 2
    ldi r0.w0, TBL_TLR
    ldi r1.w0, 0x0e0f           ; TLR: 0 → self, 1 → Run-Test/Idle
    sbbo r1, r0, 0, 2

; ---- Constants and pin idle levels ---------------------------------------
;   r0.w0  scratchpad address          r8.w0  TCK pin mask
;   r1.w0  scratch value / and-result  r9.w0  TMS pin mask
;   r2.w0  shadow TAP state            r10.w0 TDI pin mask
;   r3.w0  scan bit mask (LSB first)   r11.w0 TCK+TDI (clears TMS)
;   r4.b0  byte shifted out on TDI     r12.w0 TMS sequence bits
;   r5.b0  iterations left             r13.w0 TCK+TMS (clears TDI)
;   r7.w0  tms bit of this cycle       r15.w0 R30 shadow
;   r14.w0 tdi bit of this cycle       r20.w0 done-marker 0x55AA
;                                      r21.w0 TDO byte collected in Shift-DR
    ldi r8.w0, TCK
    ldi r9.w0, TMS
    ldi r10.w0, TDI
    ldi r11.w0, TCK + TDI
    ldi r13.w0, TCK + TMS
    ldi r15.w0, TMS             ; TCK low, TMS high: reset territory
    mov r30.w0, r15.w0

; ---- TAP reset: five TCK pulses with TMS=1 (the TRST replacement) --------
; From any state five TMS=1 rising edges land in Test-Logic-Reset. The
; target's true state before the reset is unknowable, so the shadow assumes
; TLR afterwards — the same assumption every JTAG host makes.
    ldi r2.w0, 15               ; the shadow assumes TLR from the start
    ldi r5.b0, 5
RESET_LOOP:
    or r15.w0, r15.w0, r9.w0    ; TMS high, TCK low
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0    ; rising edge: the FSM takes TMS=1 → TLR
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge
    mov r30.w0, r15.w0
    sub r5.b0, r5.b0, 1
    qbne RESET_LOOP, r5.b0, 0

; ---- Run-Test/Idle: one TMS=1 edge out of Test-Logic-Reset ----------------
; TLR leaves to Run-Test/Idle on TMS=1 (on TMS=0 it self-loops); the shadow
; walks the transition table like every edge below.
    ldi r7.w0, 1                ; this edge takes TMS=1
    or r15.w0, r15.w0, r9.w0    ; TMS high, TCK low
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0    ; rising edge: TLR → Run-Test/Idle
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1         ; state = table[state*2 + tms]
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1

; ---- Goto Shift-IR: from Idle the path is TMS = 1, 1, 0, 0 ----------------
; Sequence bits are consumed LSB-first: bit 0 is the first cycle.
    ldi r12.w0, 0x3             ; Idle → Select-DR → Select-IR → Capture-IR → Shift-IR
    ldi r3.w0, 1
    ldi r5.b0, 4
GOTO_SHIFT_IR:
    and r7.w0, r12.w0, r3.w0    ; this cycle's tms bit (0 or 1)
    qbeq GSI_NZ, r7.w0, 0
    ldi r7.w0, 1
GSI_NZ:
    qbeq GSI_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0    ; TMS high
    qba GSI_EDGE
GSI_TMS0:
    and r15.w0, r15.w0, r11.w0  ; TMS low
GSI_EDGE:
    mov r30.w0, r15.w0          ; setup, TCK low
    or r15.w0, r15.w0, r8.w0    ; rising edge: the target takes TMS
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1         ; state = table[state*2 + tms]
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne GOTO_SHIFT_IR, r5.b0, 0
    ; state = Shift-IR

; ---- Shift the IR byte: the BYPASS instruction, 0xFF ----------------------
; Eight bits LSB-first; TMS stays low for the first seven bits and rises on
; the eighth, so the last rising edge walks Shift-IR → Exit1-IR.
    ldi r4.w0, 0x00ff           ; BYPASS = all ones
    ldi r12.w0, 0x80            ; tms rises on the eighth bit
    ldi r3.w0, 1
    ldi r5.b0, 8
SHIFT_IR:
    and r7.w0, r12.w0, r3.w0    ; tms bit (0 or 1 after normalization)
    and r14.w0, r4.w0, r3.w0    ; tdi bit
    qbeq SI_NZ, r7.w0, 0
    ldi r7.w0, 1
SI_NZ:
    qbeq SI_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0
    qba SI_TMS1
SI_TMS0:
    and r15.w0, r15.w0, r11.w0
SI_TMS1:
    qbeq SI_TDI0, r14.w0, 0
    or r15.w0, r15.w0, r10.w0
    qba SI_TDI1
SI_TDI0:
    and r15.w0, r15.w0, r13.w0  ; TDI low, TMS and TCK preserved
SI_TDI1:
    mov r30.w0, r15.w0          ; setup, TCK low
    or r15.w0, r15.w0, r8.w0    ; rising edge: TDI/TMS sampled, FSM advances
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge: the target drives TDO
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne SHIFT_IR, r5.b0, 0
    ; state = Exit1-IR

; ---- Exit1-IR → Update-IR (tms=1), Update-IR → Run-Test/Idle (tms=0) -----
    ldi r12.w0, 0x1             ; bits: 1 then 0
    ldi r3.w0, 1
    ldi r5.b0, 2
EXIT_IR:
    and r7.w0, r12.w0, r3.w0    ; tms bit (0 or 1 after normalization)
    qbeq EI_NZ, r7.w0, 0
    ldi r7.w0, 1
EI_NZ:
    qbeq EI_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0
    qba EI_TMS1
EI_TMS0:
    and r15.w0, r15.w0, r11.w0
EI_TMS1:
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne EXIT_IR, r5.b0, 0
    ; state = Run-Test/Idle

; ---- Run-Test/Idle pulses between scans ----------------------------------
; Real sequences spend a few idle ticks here (the dle500usb protocol calls
; the count IdleCount); the state stays Idle under TMS=0.
    ldi r5.b0, IDLE_TICKS
IDLE_IR:
    and r15.w0, r15.w0, r11.w0  ; TMS low
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0    ; rising edge: Idle holds under TMS=0
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge
    mov r30.w0, r15.w0
    sub r5.b0, r5.b0, 1
    qbne IDLE_IR, r5.b0, 0
    ; state = Run-Test/Idle

; ---- Goto Shift-DR: from Idle the path is TMS = 1, 0, 0 ------------------
    ldi r12.w0, 0x1             ; Idle → Select-DR → Capture-DR → Shift-DR
    ldi r3.w0, 1
    ldi r5.b0, 3
GOTO_SHIFT_DR:
    and r7.w0, r12.w0, r3.w0    ; tms bit (0 or 1 after normalization)
    qbeq GSD_NZ, r7.w0, 0
    ldi r7.w0, 1
GSD_NZ:
    qbeq GSD_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0
    qba GSD_TMS1
GSD_TMS0:
    and r15.w0, r15.w0, r11.w0
GSD_TMS1:
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne GOTO_SHIFT_DR, r5.b0, 0
    ; state = Shift-DR

; ---- Shift the DR byte: 0xA5 out, TDO collected in r21.w0 ----------------
; Eight bits LSB-first. TDO sits on line 3, so each sample is aligned to
; the top of the byte and slides down: r21 = (r21 >> 1) | (TDO << 7) —
; after eight iterations the first-shifted bit has landed in bit 0, giving
; the byte in transmission order (in the simulator TDO reads 0 — there is
; no real target on the line).
    ldi r4.w0, 0x00a5
    ldi r12.w0, 0x80            ; tms rises on the eighth bit
    ldi r3.w0, 1
    ldi r5.b0, 8
    ldi r21.w0, 0               ; TDO capture buffer
SHIFT_DR:
    and r7.w0, r12.w0, r3.w0    ; tms bit (0 or 1 after normalization)
    and r14.w0, r4.w0, r3.w0    ; tdi bit
    qbeq SD_NZ, r7.w0, 0
    ldi r7.w0, 1
SD_NZ:
    qbeq SD_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0
    qba SD_TMS1
SD_TMS0:
    and r15.w0, r15.w0, r11.w0
SD_TMS1:
    qbeq SD_TDI0, r14.w0, 0
    or r15.w0, r15.w0, r10.w0
    qba SD_TDI1
SD_TDI0:
    and r15.w0, r15.w0, r13.w0  ; TDI low, TMS and TCK preserved
SD_TDI1:
    mov r30.w0, r15.w0          ; setup, TCK low
    or r15.w0, r15.w0, r8.w0    ; rising edge: TDI/TMS sampled, FSM advances
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge: the target drives TDO
    mov r30.w0, r15.w0
    and r1.w0, r31.w0, TDO_MASK ; sample TDO after the falling edge
    lsl r1.w0, r1.w0, 4         ; align it to the top of the byte
    lsr r21.w0, r21.w0, 1       ; slide earlier bits toward bit 0
    or r21.w0, r21.w0, r1.w0
    lsl r1.w0, r2.w0, 1
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne SHIFT_DR, r5.b0, 0
    ; state = Exit1-DR

; ---- Exit1-DR → Update-DR (tms=1), Update-DR → Run-Test/Idle (tms=0) -----
    ldi r12.w0, 0x1             ; bits: 1 then 0
    ldi r3.w0, 1
    ldi r5.b0, 2
EXIT_DR:
    and r7.w0, r12.w0, r3.w0    ; tms bit (0 or 1 after normalization)
    qbeq ED_NZ, r7.w0, 0
    ldi r7.w0, 1
ED_NZ:
    qbeq ED_TMS0, r7.w0, 0
    or r15.w0, r15.w0, r9.w0
    qba ED_TMS1
ED_TMS0:
    and r15.w0, r15.w0, r11.w0
ED_TMS1:
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0
    mov r30.w0, r15.w0
    lsl r1.w0, r2.w0, 1
    add r0.w0, r1.w0, r7.w0
    lbbo r2, r0, 0, 1
    lsl r3.w0, r3.w0, 1
    sub r5.b0, r5.b0, 1
    qbne EXIT_DR, r5.b0, 0
    ; state = Run-Test/Idle: the connect sequence is complete

; ---- Run-Test/Idle pulses, then the done marker ---------------------------
    ldi r5.b0, IDLE_TICKS
IDLE_DR:
    and r15.w0, r15.w0, r11.w0  ; TMS low
    mov r30.w0, r15.w0
    or r15.w0, r15.w0, r8.w0    ; rising edge: Idle holds under TMS=0
    mov r30.w0, r15.w0
    xor r15.w0, r15.w0, r8.w0   ; falling edge
    mov r30.w0, r15.w0
    sub r5.b0, r5.b0, 1
    qbne IDLE_DR, r5.b0, 0

; ---- Done marker ----------------------------------------------------------
; 0x55AA in R20 proves the whole walk completed; --until "reg:r20==0x55AA"
; stops the simulator exactly here. R21 carries the TDO bits sampled
; during the DR scan.
    ldi r20.w0, 0x55aa
    halt
