# JTAG TAP controller driver — PRU assembly example

A real, complete JTAG TAP (Test Access Port) controller driver in PRU
assembly: the PRU acts as the JTAG host of a debugger — it drives TCK, TMS
and TDI, samples TDO, and keeps a shadow copy of the target's 16-state TAP
FSM (IEEE 1149.1) so every pin toggle is a known transition.

This is the low-level piece of the ti-dap debug server for the PocketBeagle
2 (see `devel/tear-down/ti/debugger/docs/design.md`): target engines
(38-bit COP elements, ICEPick routing, ICECrusher) all ride on these raw
TAP scans. The pin assignment is the cape's (design.md §8.1): TAP signals
on PRU1 lines 0–8, P2 header. PRU line numbers are per-core, so the demo
runs unmodified on `pru0` in the simulator.

## Pin map

| PRU line | Signal | Direction | PB2 pin | Role                                                                                                   |
| -------- | ------ | --------- | ------- | ------------------------------------------------------------------------------------------------------ |
| R30.0    | TCK    | out       | P2.02   | test clock, driven                                                                                     |
| R30.1    | TDI    | out       | P2.04   | test data in, sampled by the target on the rising edge                                                 |
| R30.2    | TMS    | out       | P2.06   | test mode select, sampled by the target on the rising edge                                             |
| R31.3    | TDO    | in        | P2.08   | test data out, driven by the target on the falling edge, read by the host while TCK is low             |
| R31.4    | RTCK   | in        | P2.20   | adaptive clock return — followed by the scan engine's `RTCK_ARM` mode, not used in this fixed-TCK demo |

TRST_n (P2.26) and SRST_n (P2.25) are plain gpiod GPIOs on the cape,
outside the PRU — so the PRU resets the target by clocking: five TMS=1
pulses, the TRST replacement IEEE 1149.1 defines for hosts without TRST.

## What the code implements

- **The 16-state transition table** — built at startup into scratchpad
  memory: `table[state*2 + tms] = next state`. This table is the TAP
  controller's core; every other piece of the driver walks it.
- **Reset by clocking** — five TCK pulses with TMS=1 (the TRST pin
  replacement) land the FSM in Test-Logic-Reset from anywhere.
- **Scan sequences** — goto Shift-IR, shift a byte (LSB-first, TMS rising
  on the last bit to exit), goto Update-IR, back to Run-Test/Idle; same
  for DR.
- **TDO collection** — TDO is read while TCK is low, right after the
  falling edge that makes the target drive it: one bit per scan
  iteration, LSB-first, into `R21`.
- **Run-Test/Idle ticks** — a few idle clocks between scans (the
  dle500usb protocol's `IdleCount`).

The demo performs a full connect sequence:

```
reset → Run-Test/Idle → Shift-IR (BYPASS = 0xFF)
      → Update-IR → Run-Test/Idle
      → Shift-DR (shift 0xA5 out, collect TDO into R21)
      → Update-DR → Run-Test/Idle → HALT
```

and leaves `R20 = 0x55AA` — the done-marker that the simulator run below
waits for — plus the collected TDO byte in `R21`.

## Assemble (this repository's assembler)

```sh
pasm -V3 -b -d -DPASM=1 tap.asm tap
```

`-DPASM=1` selects the `.origin 0` block via the `.if PASM` guard (real
silicon loads ICSSG PRU IRAM at 0; the simulator has its own load model
and skips the block because its `.if` treats an undefined symbol as
false). Always pass `-DPASM=1` for silicon: without it the assembler
fails on the guard — `E052: Not found: 'PASM'` — and exits 1.

The source uses the `clpru`-class directives `.set` and `.if/.endif` (and
the simulator's `.if`), so the legacy TI pasm 0.87 binary cannot assemble
it — that toolchain only knows `.assign` and `#ifdef` (see its `DotCmds[]`
in `pasmdot.c`). This repository's assembler accepts both dialects and is
the toolchain the ti-dap build uses (`sbc-pru` build.rs), so the example
is written for it plus the simulator.

## Run on the TI simulator

```sh
git clone https://github.com/TexasInstruments/pru-simulator
cd pru-simulator
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt
.venv/bin/python3 -m tools.headless_runner --json \
    --assembly <path-to-this-repo>/examples/tap/tap.asm \
    --core pru0 \
    --until "reg:r20==0x55AA" \
    --max-steps 20000
```

Expected result (truncated):

```json
{
  "reason": "condition_met",
  "state": {
    "instruction_count": 674,
    "registers": ["...", "...", "0x0000000e", "...", "0x000055aa", "..."]
  }
}
```

`R2 = 0x0000000e` — the shadow TAP state ends in **Run-Test/Idle** (state
14), exactly where a debugger sits after a connect sequence. `R20 =
0x000055aa` is the done-marker. The walk is 37 TCK edges, ~670
instructions and ~750 cycles — a 38-bit COP element scan costs the same
order, trivially cheap for a 333 MHz PRU (design.md §8).

## How this maps to a real JTAG chain

The demo target is inert (TDO reads back whatever the pin sees). On
hardware, TDO carries the target's response:

- in Capture-DR the target loads its data register, which the host
  collects bit-by-bit during Shift-DR (the `and r1.w0, r31.w0, TDO_MASK`
  sampling block in `SHIFT_DR`);
- the IR scan above loads BYPASS (`0xFF`) — the one instruction every
  IEEE 1149.1 device implements, so the connect sequence is safe on any
  chain;
- the dle500usb protocol (38-bit COP elements over the same walk) sits on
  top of exactly these primitives.

## Files

- `tap.asm` — the driver + demo, assembled by this repository's assembler
  (`pasm -V3`) and runnable on the TI PRU simulator.
- `README.md` — this file.
