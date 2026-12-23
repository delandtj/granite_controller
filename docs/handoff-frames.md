# Handoff: PRO9 immersion pod, frames and layout

Written 2026-11-19, updated 2026-12-23. Production date: 2026-12-16. About 3 weeks to order frames for 12 blocks
(16 will be asked for). All prints so far are PLA test prints; production prints are PETG by a
contact. PETG in the fluid (ThermaSafe R, PAO) is untested; no time for a long soak.

## What this is

3D-printed frames that hold AXB35-03 (Strix Halo) motherboards upright in a DCX PRO9 immersion
tank. A block = 1 infra frame + 8 node frames + 1 end frame, joined by dovetails, with a plane
carrier hooked on the bus bar side.

- CAD and generators: `mech/frame/` (the vendor board STEP, MoboRef.FCStd and the superseded FCStd saves are on disk but gitignored)
- Layout page (the canonical overview): https://claude.ai/artifact/EHnSezyqRZ5oaNb7SHNWJ6
  (version 1797874543-86a3, 2026-12-21; see the divergence note under "Layout page"). Source copy: `mech/pod-layout/pod-layout.html` with `img/` and `smoke.js`.
- Moved into this repo (granite) on 2026-11-26; `~/Granite/Hardware` is a symlink to `mech/`.
- Tank spec sheet: `"~/Granite/Documents/DCX PRO9 immersion tank spec sheet v1.pdf"`

## The one thing that bites: which way up (frame z points UP since 2026-12-21)

Since the first block in the aquarium (2026-12-21) the block stands with frame z pointing UP:
the whole block is the model turned half a turn about x, so the model's coordinates are the
tank's (infra_frame.py d5c27b9, tools/block_asm.py 483c383). From 2026-11-19 to 12-21 the
rule was the opposite (frame z down, frame z = 0 at the top, render rotated 180 degrees about
y): text and comments written in that time, including plane_carrier.py's header, describe the
old way up. Boards cannot be mirrored, so flipping "up" swaps which side their edge plugs
point to.

Frame axes: x across (0 = bus bar side), y = stacking direction (0 = back = print bed side),
z = frame height axis.

## First block in the aquarium: orientation decided (2026-12-21)

The user built a full block in a test aquarium (photo shared 2026-12-21). It took about half a
day, and it differs from the model in ways that are now decided:

- **The whole block stands the other way up: frame z UP** (see "which way up" above). The
  carrier sits on the frames as modelled (nothing turned relative to the frames); only "up"
  in the tank changed. In the tank: unit XT60s (48 V) at the BOTTOM, node outputs
  (19 V barrel cords, front panel GH) at the TOP, the controller (its holder is part of the
  carrier) below the units, unit 1's chain plug and the infra frame at the right end seen
  from the carrier side. Reason: the AXB35-03's barrel jack is near the top of the board;
  with the node outputs at the bottom (the old way up) stock 18 AWG barrel cords are too
  short, and the user will not make cords.
  - Done in the model: infra_frame.py laid out frame z up, switch on top, core below it facing
    the front (d5c27b9); tools/block_asm.py builds the block as built (483c383).
  - plane_carrier.py's header comment and the layout page follow (frame z up). The carrier's
    geometry needs no change for the orientation.
  - Rule that holds either way: the infra frame sits at unit 1's chain PLUG end. The chain is
    directional (ADR 0005 decision 4: plug = input on the unit's left edge, rotating I2C
    channels), so the core can never feed the far end's socket.
  - The infra frame sits on the side where the first node's cooler sticks out (it has the
    cooler pocket for that).
- **The core stays in the infra frame, on a short ribbon to unit 1.** Plugging the core
  straight into unit 1 on the carrier does not fit: units span y 39..365 of a ~378 mm block,
  the core needs 68 mm + the 4 mm joint gap in front of unit 1, so it would stick out ~33 mm
  past the block, and there are only ~13 mm spare at the end frame. In the aquarium block the
  core is plugged straight in and sticks out (no flat cable at hand).
  - The ribbon lengthens EXP_RSTN and the I2C channels: run the I2C stabilization tests
    (10 nF on U5 pin 28, 5 ms reset pulse, earthed coil touch; docs/handoff.md 2026-12-14)
    with the ribbon fitted.
- **Flat cables per block (to order from RS, 2026-12-21).** One plane and one controller per
  block, so the CAN bus is controller - core only and the units' link joints stay unused.
  - Chain, core -> unit 1: 2x7 (14-way), ~10 cm, MALE end into the core's chain socket
    (right-angle female, 0.64 mm square pins), FEMALE end onto unit 1's chain plug (bare
    right-angle 2x7 header, 6 mm mating pins). Pin 1 (EXP_RSTN) on the red wire.
  - Link, controller -> core: 2x3 (6-way), FEMALE both ends, pin 1 to pin 1 (the AVR-ISP 6-pin
    cable, sold ready-made), ~50 cm until the core's place is settled (plan: 30 to 35 cm
    around the block corner). Controller end on J15 (shrouded, keyed); core end on its bare
    2x3 link plug, NOT keyed: reversed puts AUX_12V on CANH / CANL (survived, link down). Pin
    order 1 CANH, 2 CANL, 3/4 LINK_GND, 5/6 AUX_12V (ADR 0006 decision 3).
  - Not needed: core -> unit 1 link cable (only when CAN runs on through the units to another
    plane or a standby controller). With the 2x3 cable, terminate at the controller and the
    core (JP1); the last unit's JP301 no longer matters for CAN. While a core is plugged
    straight into unit 1 (aquarium block) the link joint mates too and the bus runs to the
    last unit: keep JP301's caps on there.
  - Parts: grey ribbon, 1.27 mm wire pitch, 28 AWG stranded (7/0.127), 14-way and 6-way.
    Female ends: "IDC socket, female, 2 row, 2.54 mm" (14 and 6 way), strain relief clip if
    offered. Male end: a 2x7 IDC plug with 0.64 mm square mating pins of 6 mm or more, or
    easier to source: a female IDC plus a male-male double-ended 2x7 pin header (long pins,
    0.64 mm square) as adapter; pin n still meets pin n. NOT a "DIP plug" / DIP transition
    connector (rows 7.62 mm apart, PCB pins).
  - Press in a vise between flat wood or with an IDC press; cut the cable square first; red
    stripe to pin 1 at both ends, both connectors facing the same way.
  - Quantities (12 cph01 blocks + aquarium block + spares): ~20 of each IDC socket, ~20 2x7
    adapters, a few metres of each cable.
  - Open: PVC ribbon in the fluid (ThermaSafe R / PAO) may leach plasticizer and stiffen: look
    for an oil-resistant cable, or soak a piece with the PETG test.
- **Open, to settle with the block at hand (2026-12-22):**
  - The first node's copper reaches into the infra frame; the user shortened the board legs
    of the first two node frames so it just touches (unclear which way: in the model shorter
    legs bring the copper further INTO the infra frame). User: make it a hole through. Model
    check 2026-12-22 (the numbers here before were from the old layout, z upside down):
    - The pocket (COOLER_*, 6 mm) does cut the shelf front now. Behind it, frame material is
      at x 70..162, z 55..107.5.
    - A hole through the frame does not help above the shelf: the SWITCH is there, 5.5 mm
      behind the front face at its assumed 25 mm thickness. The K129 (5.2 proud) clears it
      by 0.3. The core is 20 mm back and is not in the way.
    - Between two nodes a cooler of about 90 x 90 can be at most 8.7 mm proud of the rail back
      (12.5 for 80 x 80 or less), so the infra frame never needs more than that.
    - K129 on all 8 nodes, sitting on the chip: 0.3 mm to the switch at node 1, 3.6 mm to the
      board in front at nodes 2 to 8. With the ~2 mm shim it needs on the bench, node 1 is
      about 1.7 mm INTO the cased switch.
    - Still to measure: how far the real copper is proud, and its footprint.
    - Way out: the bare switch board, next section. It replaces the earlier idea of moving
      the cased switch 4.5 mm back.
  - Where the core lives.
- **Bare switch board in the infra frame (user, 2026-12-23; measuring NOT finished):** the
  switch comes out of its case and is fixed to the back of the infra frame like the core:
  standoffs with pins through its holes, clips on the edges, no screws, ports up. This
  replaces the shelf for the cased switch and is the reason for the next infra frame print.
  - Measured (user): board 147.4 x 86.5 mm (the model has the case, 160 x 90 x 25).
  - Read off the user's photo (PCB-SWTG018AS V2.1.0, 2026-12-23), scaled on the 147.4 mm, so
    about +-0.5 mm, to confirm with calipers. Ports up, parts facing you, from the bottom left:
    - The PCB itself looks 80 mm high: 86.5 seems to be up to the front of the RJ45 jacks.
    - Three holes, 3.4 mm. Calipers (user), nearest edge to nearest edge: H1-H2 100.4, H1-H3
      138.9, H2-H3 64.5, so centres 103.8, 142.3, 67.9. Use these for the pins. Placed on the
      board with the photo (within ~0.5 mm of the board edges): H1 (3.6, 32.4), H2 (103.5, 4.0),
      H3 (143.4, 58.9).
    - Top edge: SFP cage left, eight RJ45, 12 V jack right, all facing up: no room for clips.
      Free for clips: left edge below H1, right edge y 10..45, bottom edge x 10..24 and
      x 110..125. Reset button SW1 sticks out of the bottom edge near x 135.
    - Two heatsinks of about 15 x 15 (x 39..54 and x 98..113, y 31..47), so the chips on
      this side do not need the case. The two standing capacitors, near (34, 5) and (133, 47),
      may be the tallest parts: height to measure. The back has not been seen.
  - **Pin test print (tools/switch_pin_test.py, 2026-12-23): the board goes on, just, and lies
    flat** on 6 mm standoffs 4 mm high. All three pins are 0.2 mm too far out (user), so the
    caliper distances above are slightly long. **Use these pin positions in the infra frame:**
    H1 (3.82, 32.36), H2 (103.35, 4.18), H3 (143.23, 58.85), centres 103.44, 141.90, 67.66;
    pins 3.1 mm. Not mirrored. Only the pins relative to each other are proven: the board
    edges are still from the photo.
  - Measured (user): just under 16 mm overall at the RJ45 side, solder pins to top of the jacks.
    With the pins 1 mm in front of the 5 mm band the jacks end 22 mm from the frame's back
    (30.5 with the case): 6.8 mm to a K129 with a 2 mm shim, 5.3 mm to a cooler at the 8.7 mm
    limit. The standing capacitors are NOT covered by this. Board centred and facing node 1:
    the one near (34, 5) is in front of the copper (frame x about 148), the one near (133, 47)
    is beside it (x about 49).
  - Still to measure, ports up, parts side facing you, from the bottom left corner:
    1. board thickness, notches or cut corners;
    2. each mounting hole: from the left edge, from the bottom edge, diameter (to 0.1 mm: a
       pin has about 0.15 mm of play per side);
    3. back: tallest solder pin or part (sets the standoff height);
    4. front: height of the jacks, SFP cages, heatsink, tall capacitors; position of anything
       taller than the jacks;
    5. how far jacks and cages stick out past the top edge;
    6. 12 V jack: position, which edge it faces, how far the plug sticks out;
    7. free stretches of about 10 mm on the top and bottom edges, nothing within 3 mm (clips);
    8. a straight photo of each side with a ruler beside the board.
  - Check on opening: is the chip cooled through the case (thermal pad on the metal)? Then the
    bare board needs its own heatsink, and its height counts in 4.
  - **Drawn and test printed 2026-12-23 (infra_frame.py), all clash checks 0. The switch board
    fits and the four clips are good (user)**; light fast print, 61 g. Final prints: 3-4 walls,
    so the 2.2 mm clip arms come out solid.
    - The shelf, its rib and lips and the cooler pocket are gone. Board corner at layout
      (34.3, 104.0), centred across the frame, back of the board 8 mm from the frame's back:
      standoffs 3 mm (user) on the 5 mm bars, 6 mm diameter, pins 3.1.
    - A cross bar (z 104.3..116) carries H2 and the tops of the core's bars, two upright bars
      carry H1 and H3 up into the top band. Core, its pins and its clips are unchanged.
    - Four clips: two on the bottom edge, one on each side edge; none on the top (jacks).
      Upright posts on 3 mm standoffs would be too short to bend, so each post stands on an
      arm that lies in the back plane and bends there: about 1 % strain at 1 mm, 1.5 % if
      the board edge is 0.5 mm off. Barb reaches 1.0 mm over the board (edges from the photo).
    - To the thickest 90 x 90 cooler on node 1 (8.7 mm proud): SFP cage 6.2 mm, capacitor
      C165 4.7 mm (just under 13 mm high, user).
    - Board 1.55 mm thick (user). Assumed: the other capacitor also 13 mm, heatsinks 10 mm, jacks 23 mm from the
      frame's back (1 mm solder pins).
    - Core's XT30: no change needed. The model's plug (20 mm past the board edge) is longer
      than the real one (user, 2026-12-23).
    - Layout page pictures and text still show the cased switch.
- **Controller turned half a turn (as built, user 2026-12-23):** network jack at the top edge,
  because the cable ran into the tank floor at the bottom. Same standoffs, pins and clips; the
  printed carrier half does not change. In plane_carrier.py (ctl_refs, DC_HALF), all clash
  checks 0.
  - Its link plug (J15) now points to the infra frame and would run 9.8 mm into the switch
    supply on half A's pad, so the DQD50 goes on half B's pad (user agreed 2026-12-23). Its
    leads to the switch get about 165 mm longer.
  - The network cable has about 0.5 mm on each side between unit 2's XT60 plug and its module
    B, and 35 mm of height before it must bend outward: slim or right-angle patch cable.
- **Whole block check against the real board model (2026-12-22):** no clashes, except:
  - The board STEP has 3.8 mm posts on the cooler side at the four mounting holes, where our
    standoffs are. If the real boards have them, a board sits 3.8 mm further out and a 3 x 10
    screw has 4.6 mm of thread instead of 8.4. To check on a board.
  - The core's XT30 plug ends 1 mm above the block's bottom edge in the model; the real plug
    is shorter, not a concern (user, 2026-12-23).
  - Two layers at 212 mm do not clear a straight 19 V barrel plug (39 mm above the frame): it
    needs about 240 mm, so a stack of 450 against 422 mm of liquid. Right-angle plugs?
  - With frame z up a frame lifts up off the one on its infra side: build from the infra end.
    The zip ties are at the bottom now: fit them before lowering the block.
- **Rework for the next frames:**
  - the 19 V cords now go over the frame to the boards: give them a path,
  - the 48 V leads from the units' XT60s to the bus bars are hard to reach: open that up,
  - docs/block-cabling.md and the cabling guide to the decided orientation and cables (layout
    page, infra_frame.py and plane_carrier.py done 2026-12-21).

## Current design (all regenerated 2026-11-19, all clash checks 0)

| Part | Generator | Print file | State |
|---|---|---|---|
| Node frame | `Frame.FCStd` (parametric, sheet `Params`) + `tools/export.py` | `frame.3mf` | 216 x 210, pitch 41.6; tails 0.30 clear per side in the grooves (tail_clr) |
| Infra frame | `infra_frame.py` | `infra_frame.3mf` | 36 deep, switch on a ledge + plane core below (on 2.9 mm pin standoffs + clips, no screws); tails as on the node frame |
| End frame | `end_frame.py` | `end_frame.3mf` | 9 mm flat frame, closes the block |
| Plane carrier | `plane_carrier.py` | `plane_carrier_half.3mf` (print twice) | screwed to the frame legs (3 mm self-tapping); unit boards on 2.9 mm pin standoffs + 30 degree clips, no screws |

Run a generator with `freecadcmd <script>.py` from anywhere (paths are relative to the script); each prints `CHK` lines
(validity, clashes). `infra_frame.py` and `end_frame.py` read `Frame.FCStd`, so after changing
the Params sheet regenerate all of them, then `plane_carrier.py` to re-check clashes.

Key numbers:

- Frame 216 wide = board 180 + 18 on the 10-pin power side (`widen_l`) + 18 on the front panel
  header side (`widen_r`, added 2026-11-19). The old 198 mm frame is `Frame.w198.FCStd`.
- Pitch 41.6 = rail 12 + standoff 11 + board 1.6 + 17 on the solder side. `cooler_h` = 23 is the
  cooler height above the PCB that ends flush with the rail back; `standoff_h = cooler_h - 12`.
- Standoffs cannot go below 6 mm (board parts hit the band); checked with `tools/lowso.py`.
- Block length 36 + 8 x 41.6 + 9 = 377.8 mm against a tank half of 379 mm (not measured).
- A row is 246 mm (frame 216 + plane 30.2). Two rows use 492 of the tank's 664.5 mm depth (spec
  sheet, not measured). The strip behind them holds the 48 V supplies (Changbao CB3000,
  287 x 185 x 70, covers off): 8 places = 2 halves x 2 high x 2 deep, with 0.5 mm left over when
  two sit side by side. 64 nodes need 5 supplies, 48 or 56 need 4 (then one deep is enough).
  Decided 2026-11-21: six supplies in every pod (two per mains phase), so two may fail or a
  phase may drop: the other four run at 64% (48 nodes) or 85% (64 nodes) at 150 W per node.
  Six always needs the two-deep fit. Nodes idle at about 20 W (6 to 8% per supply).
- Decided 2026-11-21: the 48 V bars run along the tank's centre bar in a printed holder (to
  design; needs the bar's real section and height). Infra frames face the centre bar in both
  halves. A block cannot be mirrored, so the right half's blocks are turned half a turn and
  carry their planes on the other side of the row.
- The main 48 V bars are copper 15 x 15 x 350 mm (the user makes them, tapped for every lug).
  The block bars are Al 10 x 10 through the frames (Params bar_x 7.7, bar_z 130, bar_pitch 18).
  Open: copper bars lying along the centre bar or upright. Turned right half: block bars end
  at depth 44, 214, 296, 466 mm (span 423 > 350); layers are 212 mm apart in height.
- The block controllers have no RS485 port. The supplies' Modbus RTU goes through a Modbus TCP
  to RTU gateway on the management switch, outside the tank (to buy). The balancing software
  is not written; first pod: a script that sets 48.0 V and logs the currents.
- Plane: the core is in the infra frame (two ribbons of about 10 cm to unit 1), the controller on
  the carrier's top strip (link ribbon around the block corner, 30 to 35 cm), the four units
  (326 mm) along the 8 frames. Chain connector = 3V3, GND, I2C only; link = CAN FD.

## State 2026-11-27 (updated 2026-11-27): print files with the contact

- The contact is printing now from the pushed master (0d6d51d): `frame_flood.3mf`,
  `infra_frame_flood.3mf`, `end_frame_flood.3mf`, `plane_carrier_half.3mf`. Set walls 0 on
  the flood_modifiers object in each *_flood.3mf.
- Next: when the prints arrive, check (1) 3 x 10 self-tapping screws bite in the 2.5 mm
  pilots of the board and core standoffs without splitting them (PETG), (2) the flood
  openings really open (walls 0 leaves the infill exposed on the rail side face),
  (3) the end frame's corner flood boxes (y 5.5..8.5, 95 % inside plastic) print clean.
- Open: the user's new board STEP `mech/frame/Unnamed2-Board without cooler (with
  backplate).step` (100 MB, untracked) is the same board model as MoboLink in Frame.FCStd;
  keep it out of git. Backups `Frame.pre-*.FCStd` are untracked too.
- Dead end: drop-in claw mount (board slid into top/bottom slots, zip tie): built in
  2149b23, reverted the same day, would not fit.

## Infra frame changes after the first PETG prints (2026-12-04)

- Tails: the print contact reports that the tails on the legs do not slide into the grooves
  in PETG (fine in PLA). The grooves are the tail profile plus dt_clr (0.15 per side) and
  are NOT changed. Since 2026-12-05 the tails themselves are thinner, in Frame.FCStd: Params
  tail_clr 0.15 is taken off each flank (same flank angle) and off the tip, by
  `tools/tail_clr.py`. A tail now has 0.30 per side and at the tip in any groove, old or
  new. Node frame and infra frame regenerated (the infra frame inherits its tails; its own
  thinning from 2026-12-04 is gone). The end frame has grooves only: its geometry and print
  file are unchanged, and it gets 0.30 with the new node frames. A node frame printed
  before this still has 0.15 in any groove (end frame included); only widening grooves
  (dt_clr) would help those, at the cost of 0.45 with the new tails. 0.30 is a usual PETG
  sliding fit, not measured on a print. Backup: `Frame.pre-tail-clr.FCStd`.
- Core mount: was four screw standoffs, forgotten when the carrier went to pins and clips.
  Now the same as on the carrier: 9 mm standoffs with a 2.9 mm pin (core holes are 3.2 mm,
  4 mm in from the corners, checked in the board file), two clips on the top edge and two on
  the bottom edge at board x 12..20 and 48..56 (clear of the standoffs and the XT30 plug;
  no parts on the plug side of the board within 2.5 mm of those edges). Clip numbers are the
  carrier's: 2.0 mm posts, 1.5 mm root fillets, 0.3 gap, 0.9 barb. The posts stand on feet
  on the bed and are 14.5 mm free (carrier: 11.5), so they are softer than the carrier's.
  The shelf has a 1.5 mm relief behind each top clip so it can bend back. The core goes in
  from the front, straight onto the pins. Not printed yet.
- Pictures `pod-layout/img/infra-front.png`, `infra-back.png`, `block-plane.png` and `block-side.png`
  re-rendered 2026-12-07 and published to the layout page 2026-12-08.

## Motherboard and core screws: self-tapping, no inserts (2026-11-27)

Superseded for the core on 2026-12-04 (section above): the core has no screws any more.

Decided (user, 2026-12-01): screws are for the motherboards in the node frames, the core in
the infra frame and the carrier on the frame legs. The plane's unit boards are not screwed:
they sit on the carrier's pin standoffs with clips (next section).

- The node frame's four motherboard standoff holes are pilot holes for 3 mm self-tapping screws (3 x 10 pan head,
  ST2.9 works too), no heat-set inserts: 2.5 mm x 10 deep (Params insert_d 2.5,
  insert_depth 10; set by `tools/screw_pilot.py`, the same pilot as the carrier screws).
  3 x 10 through the 1.6 mm board leaves 8.4 mm of thread in the standoff. Do not
  overtighten. Backup with the insert holes: `Frame.pre-screw-pilot.FCStd`.
- The infra frame's four core standoffs (infra_frame.py PILOT_D, PILOT_DEPTH) are the same
  2.5 x 10 pilot, same screws: 1 mm of plastic left under the hole.
- Flood openings: infra_frame.py and end_frame.py now also write `infra_frame_flood.3mf` and
  `end_frame_flood.3mf`, the frame plus the node frame's six FloodModifiers boxes (set walls 0
  on them in the slicer, as on frame_flood.3mf). Infra: same place (y 8..11). End frame (9 mm
  thick): moved to y 5.5..8.5.
- The drop-in claw mount (2149b23) was tried and reverted: it would not fit.

## Plane carrier fixing (changed 2026-11-21)

- The hooks into the frame windows are gone (they needed supports). Each half has four slots
  (3.4 x 5.2) at the ends of its struts for 3 x 12 self-tapping screws into pilot holes in the
  node frame legs: `CarrierPilotHoles` in Frame.FCStd, 2.5 mm x 10 deep in the x = 0 face at
  local y 32.7, z 5 and z 205 (Params car_pilot_*; added by `tools/carrier_pilot.py`).
  Backup without them: `Frame.pre-carrier-pilot.FCStd`. Old carrier:
  `tools/plane_carrier.hooks.superseded.py`.
- Boards: standoffs with a 2.9 mm pin (board holes assumed 3.2 mm) and clips whose barb faces
  are 30 degrees off the post, the user's rule for printing without supports. Prints frame
  side down. Clips are untested and bend across the layers.
- Clips changed 2026-12-02 (89259e5, 809496b), after the first PLA print:
  - The 1.2 mm posts broke off easily at the root (they bend across the layers). Now
    CLIP_T 2.0 with 1.5 mm 45 degree fillets on both sides of the root (CLIP_ROOT).
    Snap-in strain goes from about 0.8 to 1.4 %: fine in PETG, tight in PLA. If a post
    cracks while snapping in, reduce the catch (CLIP_NOSE / CLIP_GAP), not the post.
  - The controller rail (CTL_RAIL) starts 3 mm lower so its edge clips stay on plastic.
  - The units' far-edge clip at board x 10..18 blocked J2, the front panel GH plug, on
    every unit. Far edge, board x: J2 10.3..19.7, J1 21.9..32.1, J52 35.3..44.7,
    J51 46.9..57.1, Q202/Q203 60..71.4. The clip is now x 4.8..9.8, 5 mm wide (UNIT_CLIPS
    carry a width): below x 4.6 the first unit's clip stands over the notch for the
    neighbour's tongue. unit_refs has both GH plug envelopes, so the clash check catches it.
  - The generator also writes `plane_carrier_half.step` (one half, print orientation, same
    as the 3mf). The 3mf is the bare mesh: load it into the slicer settings again.
  - Reprint of one half started 2026-12-02, not yet checked.
- Decided (user, 2026-12-01): the unit boards mount this way, on the 2.9 mm pins with clips,
  no screws. The clip fit is still to be checked: make one, test it (open checks below).
  The core (infra frame) and the carrier itself keep the 3 mm self-tapping screws.
- `tools/render_page.sh` re-renders all page pictures into `pod-layout/img`.

## Locking the block for lifting (2026-11-21)

- The dovetails slide along z and only stop one way: a frame can lift up out of the frame
  behind it (higher y). A block cannot be lifted by one frame.
- The user chose zip ties over tie rods (rejected) and over a plug in the bottom entry pocket.
  `TieSlots` and `TieRecess` in Frame.FCStd (added by `tools/tie_slots.py`): a 4.4 x 2.2 slot
  through each top leg along x at y 0.9..5.3, z 11.3..13.5, and a 1.6 deep recess across the
  groove walls and the tenon top. 3.6 mm ties, head on the inside of the leg, 18 per block.
- The end frame inherits both. `infra_frame.py` cuts the tenon recess itself (its tenons are
  at y 36..42). Backup before this: `Frame.pre-tie.FCStd`. Picture: `tools/tie_view.py`.
- Not printed. Open: the 1.3 mm floor between groove and slot, and a lift test.

## Coolers

- The bridge was designed for a cooler that no longer exists. The board has four cooler posts
  (3.8 mm high) on 75 x 75 mm, the LGA 115x pattern, so such a cooler may mount directly.
- A 20 mm cooler the user found fits as is, but stock is short.
- Dynatron K129 (90 x 90 x 26.5, copper): 2 pieces arrive Tue 2026-11-24. It ends 28.2 mm above
  the PCB and stands 5.2 mm proud of the rail back, into the free space behind the next board,
  where 3.5 mm stays free (`tools/bleed.py`). So it fits the frames as they are, 8 per block.
  The infra frame got a pocket in its ledge for the first node's cooler; the fins end 0.3 mm from
  the switch at its assumed size. `frame_k129.*` (a 47.6 mm deep variant) is obsolete.
- Other candidate: Lori LGA115X-1U-P11, 88 x 88 x 23, full copper, 3 to 15 days lead time.
- 2026-12-11, first AXB35 boards on the bench: the K129 screwed fully down leaves its base
  about 2 mm above the chip, as the 2.1 mm check below predicted (posts 3.8, chip 1.7, the
  K129's pad barely proud). Needs a copper shim/pedestal. Next: measure the gap exactly
  (solder-wire or putty crush test), see how the K129 screws load the base (springs?), then
  size the shim at gap + a few tenths so the base lifts off the posts and the springs carry
  the load. The cooler then rises only by those tenths (3.5 mm stays free behind it).
- 2026-12-11, later: the Chinese 20 mm cooler presses lightly on the chip. What stops it is
  the screws (M3, not M2) bottoming before the springs load the base. User's plan: longer M3
  screws, only the 2 holes on the diagonal through the core, a Thermal Grizzly KryoSheet
  (needs little pressure, does not wash out in the fluid). Notes:
  - Longer screws only help if the thread runs out (shank on the post); if the tip hits
    the bottom of the hole, a shorter screw compresses the spring more. Check without the
    cooler first.
  - KryoSheet is graphite, electrically conductive: cut it to the dies with a margin, so no
    corner or flake can reach the package caps around the bare dies.
  - Two screws make a hinge along the diagonal: tighten a half turn each, alternating, and
    check the free corners do not rock (upright board, fluid flow). If they do: a third
    screw or a spacer of exact height under a free corner.
  - Check: lift once and read the imprint on the sheet (all dies), then temperature under
    a long all-core load in the fluid.

## Open checks (also on the page under "Bench checks")

Mon 2026-11-23, controller and plane boards arrive (a carrier half is printed):
- units on the carrier: the chain connectors on the back (5.2 mm in the board model) pass
  0.8 mm over the rib between unit 1 and 2 and over the end strut of each half (standoffs
  6 mm). Check they clear; measure the mated pair above the back of the board. If they
  touch: cut a 2 mm relief in rib and strut (plane_carrier.py), do not raise the standoffs
  (that makes the row deeper)
- controller link plug (9.0 mm) has 1.0 mm over the ladder
- the 2.9 mm pins in the board holes; the clips snapping over the edge without breaking
  (make one, test: the unit mount on pins and clips is decided, 2026-12-01, the fit is not)
- reprinted half (2026-12-02): the 2.0 mm clips survive snap-in and handling; a GH plug goes
  into J2 beside the moved clip (about 0.5 mm in the model)
- front panel cable: the unit connector is 4 pins (JST GH: 1 PWR_SW, 2 RST_SW, 3 PLED+,
  4 PLED-), by design one less than controller rev C (JST PH 5p with node GND on pin 3).
  Presses return through the 19 V cable, so they need it plugged in. AXB35-03 header
  pinout from the board layout (2026-12-11), Intel-style 2x5, pin 10 keyed: 1 HDD LED+,
  2 PLED+, 3 SSD_LED, 4 PWR_LED_N_GRE, 5 GND, 6 PWRBTN_IN_N, 7 RESET_BUTTON#, 8 GND, 9 GND.
  Cable: GH 1-4 -> header 6, 7, 2, 4 (cabling/node.yml, site book updated). LED drive from
  the AXB35 schematic: pin 2 = 3.3 V always-on through 1k (R62; R42 1k to 5 V not fitted),
  pin 4 PWR_LED_N_GRE pulled low when on: ~1.6 mA through 220 R + TLP291, 47k collector
  pull-up needs ~70 uA, large margin. To confirm on the first board: ~3 mA pin 2 -> 4
  on the meter running, none soft-off (pin 4 must not sink when the board is off)
- to order for the front panel cables (urgent, asked 2026-11-21): JST GH series, 1.25 mm,
  4 positions, latching. Housing GHR-04V-S, contacts SSHL-002T-P0.2 (26 to 30 AWG); shops
  list it as "JST GH 1.25 mm 4-pin" ("GHR" is only the housing's part-number prefix).
  Pre-crimped single-ended leads of 30 cm or more avoid the crimp tool. Not PicoBlade, SH
  or PH. 8 per block: 96 for 12 blocks, 128 for 16, plus spares. Unit header: SM04B-GHS-TB.
  Motherboard end: plain 2.54 mm
- controller on four 10 mm M3 spacers; 2.5 mm between unit 2's 48 V plug and the ESP32 module
- link ribbon length around the corner; core in the infra frame, plugs reaching the carrier side
- first-batch units switch on at about 41.3 V, off at 38.3 V (fixed to 38.0 / 35.0 for the next
  rev in the electronics repo); watch for a false power-good trip at slot start

Tue 2026-11-24, K129:
- its contact pad must stand more than 2.1 mm proud of the base (posts 3.8, chip 1.7), else a
  copper shim; pad size about 35 x 35 scaled off the drawing
- whether its screws suit the board's posts

Whenever possible:
- mains draw of one CB3000 with no load (decides whether idle staging is ever worth it), and
  whether it keeps its setpoint and current limit through a power cycle
- real switch size (assumed 160 x 90 x 25, Sodola SL902-SWTGW218AS)
- tank inside depth (664.5) and half length beside the centre bar (379)
- which board-edge header is the front panel one (`JFP1` in the STEP; four header-like parts
  were cleared without knowing which it is)
- the 2.8 mm wall in front of the end frame's dovetail grooves
- barrel plugs for the 19 V node leads (9 to 13 A), still to order

## Tried and dropped (do not redo)

- Lowering the switch shelf or rotating the core: the core's plug lands on other parts.
- Units on top of the carrier with the controller below: needs a 40 cm I2C ribbon. Rejected by
  the user. Kept as `tools/plane_carrier.units-top.rejected.py`.
- A notch in the rail for the front panel plug: the plug is as long as the rail is deep.
- A ninth node per block: needs a pitch of 37.1, and the plane is built for 8.

## Layout page: how to update

- Edit `mech/pod-layout/pod-layout.html`, run `node smoke.js pod-layout.html` (5 presets,
  expect "bad tokens 0" on each), publish to the artifact URL above with `root` = that folder
  and the `img/*.png` files in `files`.
- Pictures (sheets 8 to 11): `tools/tankview2.py` and `tools/rot_step.py` build STEP files
  rotated to tank-up, rendered with `/usr/bin/solidcraft-cli snapshot`. The scripts write into
  the current directory. Camera yaws that work: 3.85 (carrier side), 4.7124 pitch 0 (square on
  the carrier), 4.34 (infra front), -1.2 (infra back), 3.75 pitch 0.45 (end frame).
- Page brought to frame z up on 2026-12-21: pictures re-rendered (the render scripts no longer
  turn the model; cameras yaw -> -yaw, x -> 216 - x), sheets 8 to 10 text, link and
  termination at the core, one 2x7 chain ribbon, cable schedule. Sheet 3 draws the node frame
  in model axes, which are the tank's now. Still stale: `docs/block-cabling.md` and the
  cabling guide artifact (controller location, link cables).
- The page has never been checked in a browser by the assistant, only by the smoke test.
- **Live page and repo copy have diverged (found 2026-12-21).** The live page (version
  1797874543-86a3) has a mixed CB3000 / CB5000 supply feature (preset n48: 1 x CB5000 +
  3 x CB3000, `supplyList` / `kwLabel` helpers, a generalised renderPower with one-out,
  two-out and phase-loss cards) and still the per-block fuse text and drawing. The repo copy
  has the 2026-12-01 "no block fuse" decision instead and no CB5000. The frame z up edits of
  2026-12-21 went to both (to the live page as text edits, not by replacing it). Do not
  publish the repo copy over the live page, nor the other way round, until the user decides
  how the power section merges: CB5000 mix from live + no-block-fuse from the repo.

## Working rules the user set

- Plain ASCII in files. No Claude signatures in commits. Push only on explicit request.
- Under time pressure: act, keep reports short, and say plainly what was not verified.
