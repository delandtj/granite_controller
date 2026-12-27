# Plane core firmware

**Status**: Proposed
**Date**: 2026-10-29
**Updated**: 2026-10-29 (user answers: image integrity, stagger, latches decided; unit glitch state open; press deadline line asked from the hardware, docs/press-deadline-line.md); 2026-10-30 (the unit hot-swap is an LM5069-2 now, so the latch is this firmware's: decision 7a, and `unit reset` in decision 6 releases instead of pulsing); 2026-11-25 (decision 7b, the power-up clear of the slot OV latches, from the first bench unit with modules; decision 7c, switch-on blanking, from the same session: every rail switch-on latches, not only the unit's power-up; decision 7d, LCLR held while a slot is off, after the bench run of 7c: a switched-off slot latches ~10 ms after the cut, so `off` then `on` stayed latched); 2026-11-26 (decision 4: the monitor kind comes from DEVICE_ID, because the FD batch 2 units carry an INA228 where batch 1 carries an INA238; decision 7e, the module ID as the condition for a slot carrying power, which the firmware did not enforce at all before); 2026-11-30 (naming only: the slot's `ov_latched` is `tripped` everywhere a person or a client reads it - SLOT 0x20 bit 4, EVENTS kind 4, the log line "slot tripped <slot>" - because the latch has three sources and only one is an overvoltage: the module's OV_KILL, the slot monitor's ALERT (the power limit) and the PGOOD-loss trip, which is what a short on a node port sets; the wire is unchanged); 2026-12-14 (decision 7f, proposed: a unit whose 48 V arrives after the core is up, from the demo bench, where every slot left on tripped and 7b ran at boot with no 48 V present; decision 7g: the EXP_RSTN pulse to 5 ms; the address straps read inverted, a closed SW1 switch is now a 1, so a core as delivered (all OFF) is 0x30 and a single-plane setup needs no switch set - user, 2026-12-14; cores flashed before move address on reflash unless SW1 is flipped to go with the RC filter on each expander /RESET of ADR 0005)

Related: docs/adr/0001-48v-power-plane.md (safety rules, TLV message
format, data flow), docs/adr/0005-chained-plane-boards.md (core + unit
boards, chain, unit hot-swap), docs/plane-requirements.md (R14-R20a),
firmware/docs/adr/0001-firmware-architecture.md (controller firmware,
OTA probation ladder). Hardware: power/pp-48/tools/sch/blocks mcu.py,
mux.py, link.py, unit.py, uinput.py.

---

## Context

The chained plane (ADR 0005) is one core board and 1-4 unit boards of
two slots each. Only the core has an MCU, an STM32G070CBT6 (Cortex-M0+,
64 MHz, 128 KB flash in 2 KB pages, 36 KB RAM, 8 MHz HSE crystal). No
firmware exists for it yet. Everything it touches:

| Core pin | Net | Use |
|---|---|---|
| PB8 / PB9 | SCL1 / SDA1 | I2C1 (AF6) slave to the controller, through the ISO1640 |
| PD2 | INT_OUT | high = assert EXP_INT (ISO7721, open drain on the controller side) |
| PA11 / PA12 | SCL2 / SDA2 | I2C2 (AF6) master: TCA9548A 0x70, then one unit segment per channel |
| PB13 | MUX_RST | high = mux reset, all channels off (Q6 inverts; 100k pull-down: MCU in reset = mux running) |
| PA15 / PD1 / PA8 | ADR0-2 | straps, pulled up, closed (ON) = 1 since 2026-12-14 (was closed = 0), so all OFF = 0x30; slave address 0x30 + ADR[2:0] |
| PB11 | VIN_SNS | ADC_IN15, core 48 V input, 220k / 10k divider |
| PB14 | LED_RUN | heartbeat LED |
| PB12 | PRESS_TRIG | edge retriggers U301 74LVC1G123 (~1 s): PRESS_EN to every unit, photoMOS LEDs dark without it |
| PD0 | EXP_RSTN | open drain, every unit's TCA6424A /RESET (bused) |
| PA13 / PA14, NRST | SWD | bench flashing and debug |

The pins were reassigned on 2026-10-30 for the fewest crossings on the
core board (power/pp-48/tools/sch/blocks/mcu.py CORE_PINS); before that
I2C1 was PB6 / PB7, I2C2 PB10 / PB11, PRESS_TRIG PC6, EXP_RSTN PC7.

Per unit, on mux channel k (unit k + 1), every unit with the same
addresses:
- TCA6424A 0x22, 24 lines, all inputs after reset (/RESET only on a
  pull-up, not driven by the core). Per slot (A on P00-P07 / P10-P12,
  B on P14-P17 / P20-P26), outputs OFF, LCLR, RUNOFF, DISARM, PWRD,
  RSTD and inputs PGD, PG, LQ, LED, OVK. Unit: P13 U_OFF (out), P27
  U_PGD (in).
- INA238 0x40 / 0x41 (slot A / B shunt, ALERT sets the slot latch on a
  power limit the firmware programs), INA238 0x44 (unit input, polled).
  The FD batch 2 units have an INA228 in all three places; the firmware
  tells them apart by DEVICE_ID (decision 4, note of 2026-11-26).
- ADC121C027 0x51 / 0x52: module ID resistor per slot (open = no
  module).

The decisions this firmware lives under are already taken:
- No firmware in any safety chain. Every slot and the unit hot-swap
  default ON; the OV cut is a hardware latch; current limits are
  analog (ADR 0001 safety rules 1-6, R14-R15).
- The plane core owns node sequencing: press timing, power-cycle,
  retry and latch policy, stagger. The controller does policy, rules
  and the network (user, 2026-10-29).
- The plane is updated from the controller over the link with its own
  A/B bootloader that keeps the strapped address; ST's ROM bootloader
  is bench recovery only (user, 2026-10-29). Reason: every G070 in the
  ROM bootloader answers the same fixed I2C address, so two planes in
  it at once collide, and a plane stuck there blocks the others.
- Several planes per controller on one isolated I2C link (0x30-0x37).

Two things in the hardware shape the firmware more than the ADRs say:
1. **Expanders keep their outputs across a core reset.** Nothing resets
   a TCA6424A except loss of the unit's 3V3. A core crash in the middle
   of a PWR press leaves the photoMOS on. The rev C controller solved
   this with a hardware deadline (expander held in reset when no press
   runs); the plane has no such line.
2. **A unit can lose and regain 3V3 on its own** (unplugged from
   the chain, core input glitch). Its expander then comes back as all inputs: every
   slot ON, the unit hot-swap ON, latches as the hardware left them.

---

## Decision

1. **Rust, embassy, two images.** `plane-boot` (bootloader, embassy-boot)
   and `plane-fw` (application, embassy-stm32 executor), target
   thumbv6m-none-eabi, in the granite-plane firmware workspace. The
   plane's behaviour (models, sequencer, scan, TLV handling) lives in
   a hardware-free `no_std` crate, `plane-logic`, behind small device
   traits, so the same code runs on the host: unit tests, and the fake
   plane in granite-sim is the real plane logic over simulated devices.
   The wire format is the shared `granite-proto` crate (own spec).

2. **Flash layout** (2 KB pages, sizes to confirm after the first
   build):

   | Region | Size | Content |
   |---|---|---|
   | BOOT | 16 KB | plane-boot, flashed over SWD only, never in the field |
   | STATE | 2 KB | embassy-boot swap state |
   | CONFIG | 2 x 2 KB | plane config, two copies with a sequence number and CRC |
   | ACTIVE | 52 KB | running application |
   | DFU | 54 KB | update image (ACTIVE + 1 page, embassy-boot swap) |

3. **Start-up order** (the expander rule). Before anything else the
   application:
   1. starts the IWDG (~500 ms) and reads the reset cause;
   2. on every channel that has a unit, writes the expander's photoMOS
      outputs (PWRD, RSTD) released, before any read;
   3. then restores the intended state. A slot that was OFF goes
      back OFF (user 2026-10-29: "back off when off was set"):
      - The app keeps the intended per-slot OFF / RUNOFF / DISARM and
        U_OFF state in the TAMP backup registers (magic + CRC),
        rewritten on every change, not only before a commanded reset.
      - **Backup registers valid** (commanded reset, watchdog, any
        reset with VDD kept): adopt. The expanders held their outputs
        through the reset, so an OFF slot never came on; the app
        checks them against the backup registers and keeps them.
        Nothing switches. This replaces ADR 0001 rule 2 ("a watchdog
        reset returns the slot to ON") for slots that were OFF.
      - **Backup registers invalid** (core power loss): hardware
        defaults, every slot ON, and the flag "intended state lost"
        in STATUS. The controller then re-applies the OFF it last
        commanded (controller ADR 0004).

   A crash in a press therefore holds the button for at most the IWDG
   period plus the boot time to step 2, ~0.6 s, under the ~4 s a
   motherboard needs for a forced off.

4. **Discovery and the chain.** At boot and then every 2 s for absent
   channels: release MUX_RST, select channel k (0-3), probe 0x22. A
   unit is present when the expander ACKs; the INA238s and ADCs are
   then probed and their absence is a unit fault, not "no unit". A
   present unit that NAKs twice in a row is marked lost (event), its
   channel goes back on the 2 s re-scan. A unit that appears or comes
   back is configured from scratch (expander direction, INA238
   configuration and power limits) and then put back in its intended
   state: a slot that was OFF goes back OFF (user 2026-10-29), and an
   event "unit reset seen" is raised. While the unit had no 3V3 its
   slots were ON (hardware default); that cannot be avoided. A bus that stays
   stuck (SDA low) gets nine SCL clocks, then a MUX_RST pulse, then
   the channel is skipped until the next re-scan.

   Amended 2026-11-26: configuring a monitor reads its DEVICE_ID first
   and keeps which part it is (slot A, slot B, unit input, per
   channel). The FD batch 2 units carry an **INA228** at U2 / U52 /
   U208 instead of the INA238 - pin-compatible, out of stock was the
   reason - and one plane can have units of both batches on its chain.
   Only the scaling differs, so the kind reaches no further than the
   conversions and the PWR_LIMIT arithmetic in
   `plane-logic/src/drivers/ina.rs`: the INA228 path runs
   `CURRENT_LSB = 0.5 mA` (1 mA would need a SHUNT_CAL of 45875 at the
   slot's 3.5 mOhm, past the part's 15-bit field), reads VBUS and
   CURRENT as 24-bit registers, and gets a 409.6 mW PWR_LIMIT step
   where the INA238 gets 51.2 mW. Everything the link reports is
   unchanged in meaning and resolution (10 mV, mA, 0.1 W, 0.1 C), and
   a DEVICE_ID from neither family is one log line and then treated as
   an INA238.

5. **Polling.** I2C2 at 100 kHz (chain length, ADR 0005 risks). One
   cycle every 50 ms (20 Hz) over every present unit: expander inputs
   (3 bytes), each slot's INA238 bus voltage, current, power and die
   temperature, DIAG_ALRT on change of ALERT state; the unit INA238
   at 2 Hz; ID ADCs at 1 Hz and on a PG / presence change; each unit
   expander's three configuration registers at 1 Hz, and once more
   whenever a slot that is intended off reads PGD high (note of
   2026-12-01: the PP-48 bench found both units' expanders at their
   defaults mid-run, every pin an input, so the slots the plane held
   off were carrying power while it went on writing OFF into registers
   that drove nothing; a mismatch is "unit reset seen" and the unit is
   configured again, `plane-logic/src/expander_watch.rs`). Budget at
   4 units ~25 ms of the 50 ms. The plane model keeps per slot V, I,
   P, min / max since last read, energy (integrated from P against the
   HSE time base; reported with a boot counter so a consumer sees the
   reset), temperature, module ID and class, status bits and the LED
   state (on / off / blinking with period, from the 20 Hz samples).

6. **Slot actions** (all on the plane, the controller sends one CTRL
   record and reads the outcome):

   | Action | Lines | Rules |
   |---|---|---|
   | enable / disable | OFF | OFF kept in RAM and in the backup registers; a CTRL record is the only way to set it. Since 2026-11-26 an `enable on` of a slot whose module ID is open, shorted or out of the ID table is refused (decision 7e) |
   | press PWR / RST | PWRD / RSTD | 50-10000 ms, one press per slot at a time, released by a timer task and again at every boot |
   | clear the slot trip latch | LCLR pulse 10 ms | command only; never automatic (OV is the fault that kills a node). Two exceptions since 2026-11-25, both start-up artifacts and neither a fault reset: the power-up clear of decision 7b (once per unit input start) and the switch-on blanking of decision 7c (LCLR held across every rail switch-on of an unlatched slot) |
   | module run off / on | DISARM, then RUNOFF; release RUNOFF, then DISARM | ordering enforced, never RUNOFF without DISARM |
   | power-cycle | OFF, wait, ON, optional PWR press if the LED stays dark | the ADR 0001 0x47 sequence, with abort |
   | unit reset | U_OFF released | lets the firmware latch of decision 7a go; answers 1 s later with what the unit did |
   | stagger on | OFF on every slot, release one by one | plane-level, delay from config |

   Every action is refused (ack code) when it conflicts with a
   running sequence on the same slot, and recorded as an event when it
   ends.

   Note of 2026-12-27 (`plane-logic/src/outputs.rs`): no action writes a
   line. It changes the plane's state, one function says what the lines
   are for that state, and every tick writes what the expander has not
   accepted yet. A cut that was refused therefore still lands; a
   switch-on that was refused does not: its command fails and the slot
   stays as it was. A forced cut answers ok only once the rail reads
   down, and fails 3 s after the cut if it does not.

7. **Retry and latch policy, plane side.** Slot hot-swaps (LM5069-2)
   retry by themselves; the firmware counts PGD drops per slot in a
   window and, past the configured maximum, sets the slot OFF and
   raises an event (ADR 0001 0x42: max, window, action). The slot OV
   latch and the unit hot-swap latch are never cleared automatically
   in the first release; the controller decides. The only clears the
   plane does by itself are decisions 7b, 7c and 7d, which are
   artifacts of the module's OV comparator running under-supplied - at
   start-up and while its slot is off - and not fault resets.

7b. **Power-up clear of the slot OV latches** (added 2026-11-25, from
   the first bench unit-fd with modules; `plane-logic/src/power_up_clear.rs`).

   - **What the hardware does.** Per slot the OV latch U3 / U53
     (74LVC1G74, power/pp-48-fd/tools/sch/blocks/unit.py, "enable chain
     and OV latch") has `/PRE` on the OV_KILL node - pulled low by the
     module's own overvoltage comparator, by the INA237 ALERT or by the
     PGOOD-loss trip Q6 - and `/CLR` on an RC power-on clear (R11 100k,
     C5 100n, ~10 ms after the unit's 3V3, which arrives over the
     chain) in parallel with Q4, the expander's LCLR line.
   - **Why the RC is not enough.** The module's comparator (MCP65R46,
     power/pm-19v-250w-b/tools/gensch.py) runs from VAUX, fed from VIN
     through 47k into ~1.3 uF behind a 4.7 V zener. For the first
     ~2-3 ms after the slot hands the module VIN that supply is under
     the part's minimum and OV_KILL glitches low. The unit's 3V3 - and
     with it the RC clear - is long settled by then: the chain brings
     3V3 first, then the unit's own hot-swap (LM5069-2) closes, then
     the slot's. So the glitch always lands after the only clear the
     hardware does by itself. Measured: at every power-up both slots
     read `tripped` with the module's VIN at 1.3 V and OV_KILL at
     3.3 V statically; a commanded `clear_latch` then left the slot ON,
     VIN 48.1 V, output 19.1 V.
   - **The rule.** On every rising edge of a unit's input power-good
     U_PGD (P27, the signal decision 7a already watches), boot
     included, the plane waits
     `power_up_clear::SETTLE_MS` (100 ms) and then issues **one** LCLR
     pulse per slot of that unit, through the same mechanism as
     CTRL 0x41. Nothing else changes: the slot's OFF line is untouched,
     so a slot commanded OFF stays OFF.
   - **How long LCLR is held, and why it is not the command's 10 ms**
     (2026-11-25, same bench session). A 10 ms commanded clear left the
     rev B module (power/pm-19v-250w-b) on and made the rev A module
     (power/pm-19v-250w, different VAUX parts) re-latch at once. The
     74LVC1G74's truth table says why: with `/PRE` low, Q is high
     whatever `/CLR` does, so a clear released while the module is
     *still* pulling OV_KILL leaves the slot latched, while a clear
     released **after** OV_KILL has gone back high ends with Q low. The
     hold therefore has to cover the module's whole start-up - the slot
     turns on the moment `/CLR` goes low, VIN ramps from there, and
     only then does VAUX reach the comparator's minimum supply. So the
     power-up clear has its own constant, `power_up_clear::LCLR_HOLD_MS`,
     starting at 50 ms; `sequencer::LCLR_PULSE_MS` stays at the ADR's
     10 ms for CTRL 0x41, which clears a latch on a slot that is
     already running. Both are one-line constants.
     - **The trade-off**: while LCLR is held the slot's OV latch cannot
       fire, so for that long at start-up a real overvoltage would not
       cut the slot. It is bounded, it happens only in the first
       moments after the unit's input comes up, and the module's own
       comparator plus the hardware latch take over the instant the
       hold ends. Lengthening the hold buys start-up robustness and
       pays for it in that blind window.
     - **Resolution caveat**: the line is released at the first `tick`
       at or after the deadline, and the bus task runs every 50 ms, so
       the real hold is the constant rounded up to one poll period. 10
       and 50 ms therefore both come out as one 50 ms cycle; only a
       value above one period actually lengthens the hold. If rev A
       still re-latches at 50 ms, the next value to try is a multiple
       of the period (150 or 250 ms).
   - **Why this is not an automatic fault clear.** It is tied to the
     unit's input stage starting, not to a latch being set. It runs
     once per U_PGD rising edge and never on a latch that sets while
     the unit is up, so a real overvoltage - the fault that kills a
     node, which is why decision 7 says "command only" - still latches
     the slot and stays latched until the controller clears it. If the
     latch is set again after the clear it is reported exactly as
     before (SLOT 0x20 TRIPPED, EVENTS kind 4).
   - **What it leaves alone.** A unit the firmware unit latch holds off
     (decision 7a) gets no clear: its slots carry nothing and U_OFF is
     out on purpose. A slot that is busy with a sequence when the pulse
     comes due is skipped with a log line rather than deferred, because
     a deferred pulse would fire at an unbounded later moment and could
     clear a latch that had set in the meantime; the controller can
     always send `clear_latch` itself.
   - **Reporting.** A log ring line ("unit input up, latch clear due",
     then "power-up latch clear" per slot, or "clear skipped, slot
     busy"). No event and no new wire tag: the latch and its release
     are already visible in SLOT 0x20, and the EVENTS kind 4 the plane
     raises when it first reads the latch is the record that it
     happened. The pulse carries no command sequence number, so it
     leaves the STATUS 0x16 result memory alone.
   - **The one case it over-covers.** A core reset that keeps VDD (a
     watchdog reset, a firmware swap) comes back with no memory of
     U_PGD, so the first poll is a rising edge and the clear runs even
     though the unit's input never restarted. Accepted: the slots were
     up throughout, so any latch standing at that moment was already
     reported, and a latch that matters will set again.

7c. **Switch-on blanking of the slot OV latch** (added 2026-11-25, same
   bench session, after decision 7b was running;
   `plane-logic/src/switch_on_blank.rs`).

   - **What the bench found.** With the power-up clear in, power-up was
     fixed for most slots - but a commanded `on` on a slot whose rail
     had been switched off latched that slot immediately. Of course it
     does: the glitch of decision 7b is not a property of the *unit's*
     power-up, it is a property of **a module getting VIN**, and a
     switch-on is the first VIN that module has seen since it last lost
     it. So every rail switch-on latches, not only the first one after
     the unit's input comes up.
   - **The rule.** Whenever the plane releases a slot's OFF line - every
     path goes through one function, `Plane::set_slot_off`, which is
     what `enable on`, `node on`, the power-cycle's rail-on step and the
     stagger all use - and the slot's latch is **not** set at that
     moment (LQ as this cycle's poll read it), LCLR is asserted *before*
     the OFF line is released and held until
     `switch_on_blank::SWITCH_ON_BLANK_MS` (100 ms) after it. The latch
     then rides out the glitch: while the module pulls `/PRE` low Q is
     high whatever `/CLR` does, so the slot is cut for the width of the
     glitch, and the moment OV_KILL goes back high the held `/CLR` puts
     Q low and the slot stays on.
   - **A slot that is already latched is not touched.** No blanking and
     no clear: the slot stays latched and the action reports exactly as
     it did before. A latch is cleared by `clear_latch` and by the
     power-up clear of 7b, by nothing else (decision 7).
   - **It is not a sequence.** The blanking owns no phase, answers no
     command, and leaves no result and no event (like 7b's quiet
     pulse). Whatever the switch-on was part of - the wake press of
     `node on`, the LED wait of a power-cycle, the next slot of a
     stagger - runs on undisturbed while LCLR is held. The one line it
     holds is shared with the clear pulse of `Phase::ClearLatch`
     (`Plane::release_lclr`): whichever holder finishes last releases
     it, so the effective hold is the longer of the two and neither cuts
     the other short. `sequencer::LCLR_PULSE_MS` for CTRL 0x41 is
     unchanged.
   - **The trade-off**: for 100 ms after *every* switch-on the slot's OV
     latch cannot hold the slot cut, so the unit does not latch a real
     overvoltage inside that window. What is given up is the latching,
     not the cut: the module's own comparator still sees the
     overvoltage and still pulls OV_KILL, so the slot is cut for as long
     as the module pulls. The window is bounded, it only ever falls in
     the first moments of a rail that is coming up anyway, and the
     hardware latch takes over the instant it ends. After it, an
     overvoltage latches and is reported exactly as before (SLOT 0x20
     TRIPPED, EVENTS kind 4).
   - **Reporting.** One log ring line, and only in the bad case:
     "blank ended latched \<slot\>" when the window closes with LQ still
     set, which is a real overvoltage or an OV_KILL pulse wider than the
     window. ("blank not armed \<slot\>" if the LCLR write itself
     failed; the switch-on then goes ahead unblanked, because a slot
     that cannot be blanked is better on and possibly latched than
     refused.)
   - **This is the firmware standing in for hardware.** The right fix is
     on the unit: blank OV_KILL into `/PRE` for the module's start-up in
     hardware (an RC or a one-shot on the OV_KILL node, or `/CLR` held
     from the slot's own enable), so no firmware has to be awake for a
     slot to come up. Until a unit revision carries that, this is the
     stand-in; the constant is one line, and a unit that blanks in
     hardware can have it set to 0.
   - **What it does not cover.** The CTRL 0x4D expander reset: EXP_RSTN
     is on the part that drives LCLR, so the reset releases OFF *and*
     LCLR at once and no firmware can blank across it. A slot that was
     OFF therefore gets VIN for the length of the pulse and can come out
     of it latched; it ends OFF again (decision 3 re-applies the
     intended state) and the controller, which is told by the
     "unit reset seen" event, can `clear_latch`. `Expander::configure`
     itself is glitch-free by construction: a configured part keeps the
     latch it holds, and a part at its defaults is written while its
     pins are still inputs, so no intended-state re-application ever
     releases OFF on its own.

7d. **Clear held while a slot is off** (added 2026-11-25, user decision
   after the bench run of 7c; implemented 2026-11-25,
   `plane-logic/src/sequencer.rs`).

   - **What the bench found.** With 7c flashed, `off` then `on` on the
     B slots (7.1, 7.3) left them latched three rounds out of three: the
     latch set about 10 ms after OFF went high (`slot off 3`, then
     `slot tripped 3` in the log ring), so at the next switch-on the slot
     was already latched and 7c, by its own rule, did nothing. A
     switched-off slot's module input sits at about 1.2 V (cause open:
     leakage from 48 V or back-feed, docs/handoff.md), so the module's
     comparators run below their 1.8 V minimum for as long as the slot
     is off and OV_KILL can go low at any moment, not only at the edge.
     Blanking only the switch-off edge would not be enough.
   - **The rule.** While a slot's OFF line is high, LCLR is held
     asserted. It goes up with OFF (asserted *before* OFF is raised,
     in `Plane::set_slot_off`, the one function every cut goes through,
     so there is no gap) and stays up until the switch-on, where 7c's
     hold takes over: LCLR is then released `SWITCH_ON_BLANK_MS` after
     OFF is released, as before. The latch therefore cannot be set while
     the slot is off and comes up clear at every switch-on.
   - **What changes from decision 7.** A latch set by a real
     overvoltage while the slot was *on* is now cleared by the next
     `off` (or any cut: retry limit, force-off escalation, stagger),
     where before only `clear_latch` and 7b cleared it. That is
     accepted: the slot is cut either way, the latch is reported when
     it sets (SLOT 0x20 TRIPPED, EVENTS kind 4, the log ring), and
     the controller reads the log ring after that event. A slot that is
     latched and *not* cut stays latched as before; only an explicit
     cut, which is an operator or plane decision to take the rail away,
     clears it. The switch-on after it still runs 7c, so an overvoltage
     that is still there latches again 100 ms later.
   - **What it is not.** No phase, no result, no event, like 7b and 7c.
     The line is shared with `Phase::ClearLatch` and 7c through
     `Plane::release_lclr`; the "held while off" holder is one more
     reason to keep LCLR up, and the line is released only when no
     holder wants it.
   - **Reporting.** LQ still set at the end of 7c's window after a
     switch-on from off logs "blank ended latched \<slot\>" as before.
     A slot whose LQ reads set while OFF and LCLR are both high logs
     "tripped while off \<slot\>" once (a stuck latch or a broken LCLR
     path).
   - **Expander reset (CTRL 0x4D)** is still not covered, for the reason
     given in 7c.
   - **Hardware.** As for 7c, the right fix is on the unit (`/CLR` held
     from the slot's own OFF, or `/PRE` gated by it); this is the
     firmware stand-in.

7e. **A slot carries power only for a module the ID table knows**
   (added 2026-11-26, from docs/pm-interface.md "Lost contact" and
   ADR 0003's "ID open (or out of the table) = slot fault";
   `plane-logic/src/id_guard.rs`).

   - **Why the ID and no other line.** Every other signal between a host
     and its module fails *unsafe* when a contact opens: OV_KILL and
     PGOOD are pulled up in the column, so a module that is gone reads
     "no kill" and "good", and RUN is the module's own UVLO divider node,
     which a host may only pull low. The ID divider is the one line that
     changes when it goes: its 10k pull-up takes the ADC to its own
     reference, which is the reading of an empty slot. So the ID is the
     only evidence the plane has that there is a module behind the slot
     at all, and the interface document's rule for every host is that an
     ID which is open, or not in the table, means the slot stays off.
   - **What counts as a valid ID.** A count inside one of the ID table's
     windows: the nominal count of a table resistor (2.2k, 4.7k, 10k,
     22k, 47k) plus or minus `idadc::ID_WINDOW_COUNTS` (200 counts, an
     order more than 1 % resistors and the ADC121C027's error together,
     and well inside the narrowest 561-count gap in the table). Three
     readings are **not** valid: open (`idadc::is_empty`, an empty slot
     or a module whose ID contact has left the column), the table's
     0-ohm row, which the table itself calls a fault, and any count in
     the gaps between the windows, which is a divider the table does not
     describe. The reserved rows of the table (2.2k, 4.7k, 47k) are
     valid: what the rule is about is the contact being there, not which
     model the plane recognises, and the class and the raw count go on
     the wire either way (SLOT 0x22, 0x23).
   - **A switch-on is refused.** Every slot command that ends with the
     rail on - `enable on`, `node on`, `power-cycle`, and a slot named in
     a `stagger on`, which is left out of the stagger rather than cut -
     answers `NotPresent` when the slot's ID is not valid, which is the
     code the controller already shows as "absent"
     (granite-core `JobOutcome::Absent`). `Plane::set_slot_off`, the one
     function every switch-on goes through (decisions 7c and 7d), refuses
     to release an OFF line for such a slot as well, so a path that
     forgets the check cannot switch a rail on by accident. One invalid
     read is enough to refuse: refusing takes nothing away, and a slot
     that stays off is the safe answer. A slot whose ID has never been
     read successfully - the state at boot, after its unit went away, or
     with an ID ADC that does not answer - is refused too: a module the
     plane has never identified is one it cannot supervise. The cost is
     that a dead ID ADC holds its two slots off, which is visible as the
     unit's segment errors and as `PRESENT` clear.
   - **A slot that is on is cut**, through `Plane::set_slot_off`, the
     same path as any other cut, so the LCLR hold of decision 7d goes up
     with the OFF line and the slot cannot latch while it is down. A
     sequence running on the slot is ended `Failed` first, so no button
     is left held on a node whose rail is going away. The cut sets the
     intended state to off, so it happens once and the plane never
     switches the slot back on by itself; the controller does, after a
     module is in and the ID reads valid again.
   - **Debounce: `id_guard::BAD_READS_TO_CUT` = 3 successful reads in a
     row.** The ID net carries 100 nF to ground and the reading is a
     12-bit conversion over a four-joint connector chain, so one count
     landing in a gap must not take a running node's rail away. The
     three reads are not three seconds: the first invalid read pulls the
     ID schedule forward to the bus task's 50 ms cycle (the mechanism a
     PG change already uses, decision 5), so reads two and three come 50
     and 100 ms behind it. The cut therefore lands about 100 ms after the
     ID first reads bad, and within ~1.1 s of the contact opening, the
     second of which is the 1 Hz schedule's own latency.
   - **An I2C error is not an open ID.** A failed ID read is counted as a
     segment error and leaves the verdict and the streak exactly as they
     were, so the streak is over consecutive *successful* reads: a unit
     whose bus is having a bad minute never loses a node over it, and a
     slot that was running keeps running on its last good verdict.
   - **Reporting.** `SLOT 0x20` gains bit 10 `ID_FAULT`, set whenever the
     last successful read was invalid - an empty slot carries it, because
     an empty slot and a module whose contacts are gone read the same -
     and `EVENTS` kind 10 `SlotIdFault` is raised once per cut, which the
     controller names `slot_id_fault` and reads the log ring after. The
     log ring says "id fault, slot off \<slot\>" for a cut and "id fault,
     on refused \<slot\>" for a refusal. `ID_FAULT` is deliberately
     **not** part of STATUS 0x13 "any slot fault": a pod with empty slots
     is normal, and a flag that is always set is a flag nobody reads.
   - **What it does not do.** It never switches a slot on, so a module
     that is screwed down does not come up by itself; it does not touch
     `RUNOFF` or `DISARM`; and it leaves `clear_latch`, the presses and
     `abort` alone, because none of them releases an OFF line. The one
     seam is a slot that is enabled, latched and whose ID has just gone
     bad: a `clear_latch` there lets the hardware latch go and the rail
     comes back for as long as the debounce still has to run, which is
     the ~100 ms until the cut. Refusing `clear_latch` would cost more
     than that seam is worth - it is the operator's only way out of a
     latch, and a slot whose ID is a fault ends up cut either way.

7f. **A unit whose 48 V arrives after the core is up** (proposed
   2026-12-14, from the demo bench; not implemented).

   - **What the bench found.** Core and units on the chain's 3V3, the
     units' XT60s unplugged, every slot intended ON. The log said "unit
     input up, latch clear due 0 / 1" at 0.029 s with no 48 V on
     either unit. The units' 48 V was plugged in live about 175 s
     later:

     | Time | Log line |
     |---|---|
     | 174.479 | slot tripped 2 |
     | 174.629 | unit input up, latch clear due 0 |
     | 174.629 | slot tripped 1 |
     | 174.729 | power-up latch clear 0 / 1 |
     | 175.179 | slot tripped 1 |
     | 175.429 | slot tripped 0 |

     There was no "input up" line for unit 1 at all. Slots 0, 1 and 2
     stayed tripped until `clear_latch` and then `on`, which brought
     all three up clean.
   - **Why 7b missed it** (reading, not measured):
     - U_PGD is the LM5069-2's open-drain PGD, pulled up to the unit's
       3V3. The 3V3 comes over the chain, and with no 48 V the LM5069
       is unpowered and does not pull PGD low. So U_PGD reads "up"
       with no input at all, and 7b's one clear per rising edge is
       spent at boot.
     - When the 48 V does come, PGD may go low for less than one 50 ms
       poll (unit 1: no edge seen) or bounce with the plug (unit 0:
       edge seen).
     - The single clear then lands before the slots' own hot-swaps have
       brought the modules VIN. Each slot hot-swap ramps on its own
       timer after the unit's, so the module's start-up glitch
       (decision 7b) comes 0.5-0.7 s after the clear and latches the
       slot.
   - **The rule (proposed).**
     - **Input up** is U_PGD high **and** the unit input monitor (0x44)
       reading above `UNIT_VIN_UP` (proposal: 40 V) for
       `UNIT_VIN_STABLE_MS` (proposal: 500 ms, longer than a plug
       bounce). Either alone is not enough: U_PGD floats high
       unpowered, and the monitor lags.
     - **While a unit's input is not up**, its slots are treated as
       off for the latch: LCLR held (as decision 7d), the OFF line
       left as intended, nothing reported as tripped.
     - **When input comes up**, every slot whose intent is ON goes
       through the normal switch-on with 7c's blanking, one slot at a
       time. LCLR stays held until the slot's own hot-swap has brought
       the module VIN plus `SWITCH_ON_BLANK_MS`, capped at a bounded
       maximum. A late input is then just a switch-on, the case 7c
       already handles, and 7b's timed clear becomes the boot-time
       special case of it.
     - **When input goes away** (below `UNIT_VIN_UP`, or U_PGD low), the
       unit is back to "not up" and LCLR goes back to held. Intent is
       untouched.
   - **What it gives up.** The blind window of 7b / 7c (no OV latching
     while LCLR is held) now also covers the time from the plug to the
     slot's ramp. That is bounded by the cap, and in it the module's
     VIN is still ramping, so there is no node behind it to protect
     yet.
   - **Open.**
     - Is the slot hot-swap's own power-good readable from the
       expander, so "module has VIN" can replace a timer?
     - What are the slot ramp times for batch 1 against batch 2 (C_T
       100 nF)?
     - Plug bounce on an XT60: scope U_PGD and the unit input during a
       live plug.

7g. **EXP_RSTN pulse length** (2026-12-14, implemented the same day in
   plane-fd core_pins.rs; goes with ADR 0005 decision 4).
   - CTRL 0x4D holds EXP_RSTN low for `EXP_RESET_MS` (plane-fd
     core_pins.rs). It was 1 ms. The unit's next revision puts an RC on
     each TCA6424A /RESET (the 10k R30 with 10 nF, perhaps 100 nF; ADR
     0005). With 100 nF the time constant is 1 ms, and a 1 ms pulse
     only reaches 63 % of the way down.
   - **The rule:** 5 ms. That is five time constants with 100 nF and
     fifty with 10 nF, so it covers either value the bench settles on.
     It is harmless on units without the cap, so it went in before the
     hardware does.

7a. **The unit hot-swap latch is this firmware's** (ADR 0005 decision 3,
   user 2026-10-30: the unit stage became an LM5069-**2**, auto-retry,
   because JLC had one -1 in stock against ~8k of the -2).
   `plane-logic/src/unit_latch.rs`, fed from the poll cycle.

   - **The rule.** U_PGD (P27) low, with the unit's input inside the
     stage's UVLO..OVLO window and the core not already holding the
     unit off, is a unit fault: the core drives U_OFF (P13) high and
     keeps it high. U_PGD low with the input out of that window is the
     bus and not the unit - the stage's own UVLO or OVLO opened the
     FETs and will close them again - so nothing is latched.
   - **Which voltage is "the input".** The core's own 48 V input
     (STATUS 0x11), not the unit's INA237. On the board that part's
     VBUS pin sits on the hot-swap *output* (uinput.py U208), so the
     only absolute voltage it reports reads ~0 V exactly when the
     stage is open, which is every moment the rule has to judge. Core
     and units hang on the same bus behind the same breaker (ADR 0005
     decision 6), and the core reads it at 20 Hz. A core with no
     conversion yet latches nothing. The price: a unit whose *own*
     XT60 came out while the bus is up is latched off, which needs an
     operator's `unit_reset` - deliberate, and the only reading the
     hardware allows.
   - **Debounce.** U_PGD must hold low for 500 ms, and a restart
     attempt must hold it high for 300 ms before it counts as a
     recovery. Both come out of the stage's own numbers (uinput.py
     C203): 160 ms insertion, so a shorter window would latch on every
     normal ramp; 10 ms fault timer at ~0.5 % duty, so ~2 s between
     attempts and a pulse the 20 Hz poll happens to catch can neither
     clear the window nor undo a latch. The unit gets one restart
     attempt before the core reacts, which is what ADR 0005 budgets.
   - **The hold is the intended state.** U_OFF in the backup registers
     is this latch and nothing else writes it, so a reset that keeps
     VDD comes back holding, discovery re-asserts it on a unit whose
     expander reset, and a core power loss drops it: the unit then
     retries, as it does with no core at all, until the core latches
     it again. The poll re-drives U_OFF from the state and not from
     the transition, so a write the bus ate is repaired on the next
     cycle.
   - **At boot there is no special case.** A unit that is merely
     starting reaches PGD inside its insertion time; a unit that is
     retrying never does and is held off 500 ms after the first poll
     that reads it.
   - **Reporting and release.** UNIT 0x30 "hot-swap latched off" and
     "U_OFF asserted", event 19 once per latch, STATUS 0x13 "any unit
     fault". `unit_reset` (CTRL 0x4A) is the only release: it drops
     U_OFF, starts the window from scratch and answers 1 s later with
     Ok when the unit carries power again and Failed when the fault is
     still there.

8. **Controller link.** I2C1 slave at 0x30 + straps, ADR 0001
   transactions in granite-proto's TLV format. A request (block id,
   index) is answered from the plane model encoded on the spot (a few
   microseconds, clock stretching only as a fallback); a block is a
   consistent snapshot. Control writes are queued, executed by the
   sequencer, and acknowledged in STATUS. EXP_INT (INT_OUT high) is
   asserted while the EVENTS ring is non-empty; reading EVENTS clears
   what was read; an overflow leaves one overflow event. The plane
   does nothing when the controller goes away: intended state stays.
   Slot index on the wire: 2 x (unit - 1) + (A = 0, B = 1), 0-7.
   - **An event is a state edge, not a command echo** (2026-11-29).
     `slot_on` and `slot_off` (events 1 and 2) are the slot rail's own
     edge, raised once, in one place: the poll cycle that sees PGD
     move, whatever moved it - a CTRL 0x40 enable, a sequence's cut, a
     retry limit, a trip latch or the bus itself. A control write raises
     nothing of its own; what it did is its result in STATUS 0x16 and
     the line it writes in the log ring. Until 2026-11-29 `cmd_enable`
     echoed one of them per write as well, so a cut that worked was
     reported twice and a cut of a slot that was already off was
     reported anyway (bench, 48 V power cycle).

9. **Firmware update over the link.**
   - Transfer: FW_BEGIN (size, CRC-32, version) erases DFU, FW_DATA
     records (offset, up to 128 bytes, per-record CRC-8 as every
     write) are buffered in RAM and written by the main task; STATUS
     reports busy / next offset, so the controller paces itself and
     never needs a long clock stretch. FW_COMMIT checks the CRC-32
     over DFU and marks the swap; a following CTRL reboot does it.
   - Swap: embassy-boot swaps ACTIVE and DFU with the IWDG fed.
     Expanders hold their outputs; the app saved its intended state
     first (decision 3, commanded reset).
   - Probation: the new image runs unconfirmed. The controller reads
     INFO (version), checks the plane works (units seen as before),
     and sends FW_CONFIRM, the app then marks the image booted. No
     confirm within 120 s, or a watchdog reset before it: the app
     resets and the bootloader swaps back. The same ladder as the
     controller's own OTA (firmware ADR 0001).
   - Integrity: the controller verifies the plane image's signature
     (shipped inside or beside its own signed OTA); the plane checks
     the CRC-32. The link is inside the tank and only the controller
     can write it.
   - Time: ~55 KB at 100 kHz with the TLV overhead, ~10 s per plane,
     planes one after another.

10. **Plane config** in the CONFIG pages: retry policy per slot,
    stagger delay, INA238 power limits per slot, the unit LED
    thresholds. The plane runs on it without a controller; the
    controller holds the desired config and writes it when the
    config hash in INFO differs (compare, write on mismatch, as the
    controller firmware ADR planned for the LTC4282).

11. **Diagnostics.** defmt over RTT on the bench (SWD). In the field:
    a LOG block (last N short records from a RAM ring) and counters
    in STATUS (I2C errors per channel, resets by cause, boot count).
    LED_RUN: 1 Hz heartbeat, fast blink while updating, double blink
    while unconfirmed.

---

## Architecture Overview

### Component Breakdown

1. **plane-logic** (`firmware/plane-logic`, no_std, host-testable)
   - Plane model (units, slots, events), sequencer (per-slot state
     machines and timers), discovery, poll scheduler, the unit
     hot-swap latch (decision 7a), the power-up clear of the slot OV
     latches (decision 7b) and their switch-on blanking (decision 7c),
     the module ID as the condition for a slot carrying power
     (decision 7e, `id_guard.rs`), TLV request handler, config.
   - Device traits: `SegmentBus` (select channel, read / write a
     register at an address), `Clock`, `BackupRegs`, `ConfigStore`,
     `Int`. Drivers for TCA6424A, INA238 / INA228, ADC121C027, TCA9548A
     are written against `SegmentBus` and live here too.
   - Depends on granite-proto.
2. **plane-fw** (`firmware/plane-fw`, thumbv6m)
   - embassy-stm32 glue: I2C2 master as `SegmentBus`, I2C1 slave link
     task, IWDG, TAMP backup registers, flash config pages, ADC for
     VIN_SNS, LED, INT_OUT, embassy-boot FirmwareUpdater for DFU.
   - Tasks: link (slave), bus (poll cycle and actions on the segment
     bus, the only owner of I2C2), sequencer (timers), watchdog / LED.
3. **plane-boot** (`firmware/plane-boot`, thumbv6m)
   - embassy-boot for STM32 with the IWDG fed during the swap. No
     link, no I2C. SWD only.
4. **granite-proto** (`firmware/granite-proto`, no_std; own spec)
   - TLV codec, tags, blocks, CRC-8, the update records.
5. **granite-sim fake plane** (in `firmware/granite-sim`)
   - plane-logic over simulated devices (scenario TOML: units present,
     modules, loads, faults) behind a simulated I2C slave, so the
     controller firmware is developed against the real plane logic.

### Data Flow / Interaction

```
 controller (ESP32)        plane core (STM32G070)                     units
 ---------------         -----------------------------------         -------------
 I2C master  --iso-->  I2C1 slave --> link task                         
 EXP_INT    <--iso--   INT_OUT  <---- event ring                         
                          |  read: encode block from model               
                          |  write: queue CTRL / FW records              
                          v                                              
                       plane-logic: model, sequencer, discovery          
                          ^                    |                         
                          | samples, acks      | expander writes         
                       bus task (I2C2, 20 Hz) --> TCA9548A ch 0..3 --> TCA6424A 0x22
                                                                     INA238 0x40/41/44
                                                                     ADC 0x51/52
```

---

## Alternatives Considered

### Controller drives the units directly, the core MCU as a thin bridge
- **The idea**: the core forwards raw register reads and writes; the
  controller's firmware runs sequences and policy.
- **Optimizes for**: one firmware with all the logic in it.
- **Sharpest tradeoff**: every press deadline and stagger timing then
  crosses the isolated link and the controller, so a controller crash
  or link loss mid-press holds a button. The rev C deadline problem
  moves onto a bus.
- **Bets on**: the link and controller being as reliable as the plane.
  The user decided the other way (plane owns sequencing).

### C with ST HAL / LL instead of Rust
- **The idea**: CubeMX project, ST HAL I2C slave, ST's bootloader
  examples.
- **Optimizes for**: the most worn path for an STM32 I2C slave.
- **Sharpest tradeoff**: no code shared with the controller (protocol,
  model, sim); the TLV codec gets written twice and drifts.
- **Bets on**: the protocol staying small and frozen.

### ST ROM bootloader over I2C for updates
- **The idea**: jump to system memory on command, flash with AN4221.
- **Optimizes for**: no bootloader of our own.
- **Sharpest tradeoff**: a fixed shared address on every plane (one
  plane at a time, a plane stuck there blocks the others) and no
  rollback. Decided against by the user.
- **Bets on**: one plane per link.

### Plane verifies a signature (Ed25519 in plane-boot)
- **The idea**: the bootloader refuses an unsigned image.
- **Optimizes for**: a compromised controller cannot flash a plane.
- **Sharpest tradeoff**: ~6-8 KB of bootloader and a key that can never
  change in the field (BOOT is SWD-only).
- **Bets on**: the controller being a weaker point than physical
  access to the tank. Kept as the nearest alternative (see review
  asks).

---

## Consequences

### Positive
- The plane keeps sequencing and policy through a controller reboot,
  a link loss and a controller update.
- Plane updates in the field without pulling a plane; a bad image rolls
  back on its own.
- The controller and the simulator speak to the same plane logic that
  runs on the board.

### Negative
- A third binary to build, sign, version and ship (inside the
  controller's update).
- 128 KB halves to ~52 KB for the application. embassy on an M0+ must
  stay lean (no defmt in release, no float formatting).
- A crash mid-press is bounded by the watchdog, not by hardware.

### Risks
- **embassy-stm32's I2C slave on the G0 (i2c v2)**: newer and less used
  than its master. Mitigation: a spike first (G070 Nucleo or the core
  board: a slave answering a fixed block to the ESP32 through an
  ISO1640); fallback a small interrupt-driven slave on the PAC.
- **Code size**: if the app passes ~48 KB, drop to a single 'copy'
  update (DFU written, bootloader copies, no swap back), which
  costs the rollback.
- **TAMP backup registers lost with VDD**: they are; a core power loss
  is a power-on reset and the hardware defaults are the right answer
  there - including for the unit latch, which a power loss drops on
  purpose (decision 7a).
- **A unit with a real short retries while the core decides**: ~0.5 %
  duty keeps the FETs inside their SOA and the core is 500 ms behind
  at worst, so the stage sees one restart attempt. A core that is not
  there at all (no 3V3 on the chain, expander in reset) leaves the unit
  retrying for ever, which is the hardware default and the safe one.
- **I2C on the chain**: 4 board-to-board joints to unit 4. The 2 s
  re-scan and the stuck-bus recovery keep one bad joint to one unit.

---

## What an Expert Would Ask

**Q: The core reboots during a firmware update while the operator had
slot 3 OFF. Does slot 3 come on?**
A: No. The update path is a commanded reset: the app writes the
intended state to the backup registers, the expanders hold their
outputs through the swap, and the new image adopts both after checking
them. The same holds for a watchdog reset and for a rollback (the
old image adopts from the backup registers like the new one). Only a
core power loss puts slots ON, and then the controller re-applies OFF.

**Q: What holds a PWR press if the firmware hangs with the IWDG still
fed (a stuck task, the watchdog fed from another)?**
A: The watchdog is fed only from the bus task, after a full poll cycle
in which the sequencer also ran. A hung sequencer stalls the cycle. A
press is also released by the bus task when its deadline has passed,
not only by the timer that set it. A hardware deadline through the chain
(PRESS_EN, docs/press-deadline-line.md) is asked from the hardware;
until it exists this is the only bound.

**Q: Unit 2 is unplugged from the chain and plugged back. What do the slots
on units 2-4 see?**
A: Units 2-4 lose 3V3: their expanders reset to inputs, so every slot
there goes ON (and a slot that was OFF powers up its node) for as long
as it is out. When the units come back the firmware turns the
OFF slots back OFF (decision 4). The plane cannot prevent the ON while it is out; that is
the hardware default by design. Events record it.

**Q: How long does it take to see a node's LED blink pattern, and can
a sleeping node (slow blink) be told from off?**
A: 20 Hz samples of the LED line; blinking is recognised after two
edges and reported with its period. A slow 0.5 Hz breathing LED needs
up to 4 s before it is called blinking rather than off; the LED
timeout of the power-cycle sequence must be longer than that.

**Q: A module's ID contact backs out of the column while its node is
running. What does the plane do, and how fast?**
A: It cuts the slot (decision 7e). The ID is the only line that reveals
the lost contact - OV_KILL and PGOOD read "good" when their pins open -
so an ID that reads open is a module the plane can no longer supervise.
The 1 Hz ID schedule notices within a second, the next two reads come at
the bus cycle to confirm it, and the rail is down about 100 ms after
that. A failed I2C read is not an open ID and confirms nothing. The slot
then stays off: `enable on` answers `NotPresent` until the ID reads a
table module again.

**Q: Several planes on one link: what stops the controller from
updating two at once?**
A: Nothing on the plane needs to; each plane keeps its own address
throughout. The controller updates one at a time anyway to bound the
link load and to keep one failure at a time.

---

## Implementation Plan

### Decisions you will probably want to tweak
- **State after a reset or a unit glitch.** Decided (user
  2026-10-29): a slot that was OFF goes back OFF; the plane restores
  it from the backup registers or its RAM, the controller after a
  core power loss. Alternative: leave the hardware defaults and
  report. Cost to change: one branch in start-up and discovery.
- **Image integrity.** Decided (user 2026-10-29): controller verifies
  the signature, plane checks CRC-32. Alternative: Ed25519 in
  plane-boot. Cost to change later: high, plane-boot is SWD-only.
- **Latches never cleared automatically.** Decided (user 2026-10-29):
  OV latch and unit hot-swap latch need a controller command.
  Alternative: N retries for the unit hot-swap. Cost: config fields.
  Amended 2026-11-25 (decisions 7b and 7c): the slot OV latches get one
  clear per unit input start, and LCLR is held across every rail
  switch-on of a slot that is not already latched, because the module's
  OV comparator glitches while its own supply comes up and the unit's RC
  clear is over by then. Still not a fault reset: a latch that sets
  outside those windows stays set. Alternative, and the better one:
  blank OV_KILL on the unit in hardware (decision 7c, "this is the
  firmware standing in for hardware"). Cost to change: two constants,
  or zero them once a unit revision blanks by itself.
- **The ID rule's two numbers** (decision 7e): the 200-count window
  around a table entry and the three consecutive invalid reads before a
  running slot is cut. Alternative for the window: accept any count under
  the empty threshold, which is what the firmware did before and what let
  a half-mated module run. Alternative for the debounce: cut on the
  first bad read, which the 100 nF on the ID net and the four-joint
  chain argue against. Cost to change: two constants
  (`idadc::ID_WINDOW_COUNTS`, `id_guard::BAD_READS_TO_CUT`) and their
  tests.
- **The unit latch's two windows** (decision 7a): 500 ms of U_PGD low
  to latch, 300 ms high to forget. Alternative: count restart attempts
  the way decision 7 counts a slot's PGD drops, which would need the
  poll to catch 10 ms pulses. Cost to change: two constants in
  `unit_latch.rs` and its tests.
- **Power-up stagger.** Decided (user 2026-10-29): dropped as a boot
  behaviour; each unit has its own input and its slots start before
  the core can act. The stagger stays as a command (stagger on).
- **Flash split.** 16 / 52 / 54 KB. Cost to change: a re-flash over SWD
  of every plane (bootloader and partition table move together).

### Known unknowns and how the plan absorbs them
- embassy-stm32 I2C slave on the G070: default embassy; pivot to a PAC
  slave if the spike shows lost bytes or no clock stretching.
- Application size: default A/B swap; pivot to copy-only above ~48 KB.
- ISO1640 with clock stretching at 100 kHz across several planes:
  default the response is ready before the read starts; measure
  stretch on the bench.
- Chain I2C over 4 joints: default 100 kHz; drop to 50 kHz per channel
  if unit 4 shows errors.

### The mechanical work
- Workspace members plane-logic, plane-boot, plane-fw (own target dir
  and memory.x per image), granite-proto.
- Drivers in plane-logic: TCA9548A, TCA6424A, INA238 (configuration,
  power limit with ALATCH, DIAG_ALRT), ADC121C027.
- Host tests: sequencer timing, start-up adoption, discovery and
  re-scan, TLV round trips.
- granite-sim: fake plane on plane-logic.
- Bench: SWD flash of plane-boot + plane-fw on the first core board,
  controller-side tool to push an update (reuse of the controller
  OTA host tool).

Review asks: answered 2026-10-29 (integrity, stagger, latches as
proposed); the state after a unit glitch stays open.

---

## Open Questions

**Architecture-changers**
- [x] Image integrity: controller-verified, CRC-32 on the plane.
- [x] Press deadline line in the chain: in the hardware (377e93a,
  docs/press-deadline-line.md options B + A, 14-pin chain). Firmware:
  - PRESS_EN is high for ~1 s after the last edge on PB12 (retriggerable
    74LVC1G123). The press task toggles PB12 every ~200 ms while a
    press runs, from software in the same task that owns the press
    deadline. Never from a timer peripheral or DMA: those keep running
    in a hung firmware and would defeat the deadline.
  - A press longer than ~1 s needs the toggling throughout; a press
    ends within ~1 s of the firmware stopping, whatever the expander
    holds.
  - Capability bit "press deadline hardware" set in INFO.
  - EXP_RSTN (PD0, open drain) is the CTRL 0x4D recovery action:
    every unit's expander resets (all slots ON), then the plane
    restores the intended state (decision 3).
    2026-12-14: the line itself was the problem on the demo bench. It
    has no filter, and a finger on a module coil reset every expander
    at once. RC on each /RESET (ADR 0005) and a 5 ms pulse (decision
    7g).

**Behavior definers**
- [x] State after a reset or a unit glitch: OFF slots go back OFF
  (user 2026-10-29).
- [x] Unit hot-swap and OV latches: controller command only. The unit
  hot-swap latch itself is in this firmware since 2026-10-30
  (decision 7a); the LM5069-2 has none of its own. Since 2026-11-25
  the slot OV latches also get the power-up clear of decision 7b, once
  per unit input start, and the switch-on blanking of decision 7c, at
  every rail switch-on of a slot that is not already latched - neither
  is a fault clear.
- [ ] A unit's 48 V arriving after the core is up: decision 7f
  (proposed 2026-12-14). U_PGD reads up with no input, so 7b's clear is
  spent at boot, and the slots trip when the 48 V comes.
- [x] Power-up stagger: dropped, command only.
- [x] After a rollback: adopt from the backup registers like any
  reset.
