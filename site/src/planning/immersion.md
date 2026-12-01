# Immersion constraints

The controller and the power planes are built to run submerged in
single-phase hydrocarbon fluid, with two-phase fluorinated fluid as a
possible later case. The boards themselves follow these rules; the
cabling, glands, port module screws and anything you add on J9 have to
follow them as well.

## Electrical safety in the fluid

- **No fuses in the fluid.** Fuses are rated in air: cooled by the
  fluid they blow late or not at all, they can arc in it, and they
  cannot be replaced in the tank. Overcurrent inside the tank is
  handled by electronic limiters (one hot-swap per unit, one per slot,
  the port module's own current limit). The only fuses are **outside
  the fluid, at the power supplies**, upstream of the 48 V bus; there
  is no fuse or breaker per block (decided 2026-12-01).
- The bus is SELV: 48-60 V nominal. The plane parts on it are rated
  100 V, except the units' current monitors (INA237 on FD batch 1,
  INA228 on batch 2), which are 85 V parts. Bus transients are clamped
  by a TVS at every board input (96.8 V clamp).
- The controller side (controller, Ethernet, USB, probes, the link
  ribbons and the 12 V they carry) is isolated from the bus on each
  plane core. This is
  functional isolation, not a safety barrier; keep it intact by never
  connecting the controller's ground to the bus ground.
- Reverse polarity on the bus is prevented only by the keyed XT30 /
  XT60 connectors. Make and check the power cables before they go into
  the tank.

## Materials

- No PVC cable jackets. Use PE, PTFE, FEP or ETFE insulated wire.
- Silicone (jacket, potting, thermal pad, LED lens) is accepted in PAO
  (2026-11-23). In any other fluid, soak-test it first.
- Connector housings in PA, PBT or LCP. JST PH and GH housings are PA;
  their long-term behaviour in the target fluid is one of the open
  soak-test items and should be verified for a production run.
- Ribbon cable: halogen-free polyolefin flat cable (3M HF365 series),
  not the common grey PVC ribbon (3M 3365). Halogen-free is not the
  same as oil-proof: soak-test the ribbon and its IDC sockets.
- No adhesive labels on the boards: they come off and foul the pump.
  Record MACs, plane addresses and serials elsewhere; the silkscreen is
  cosmetic.
- No parts with vents or sealed air cavities, on the boards or on
  add-ons, and no fans or heatsinks anywhere.

## Connectors in the fluid

- Every joint between units is a 2x7 and a 2x3 2.54 mm pin header
  plugged into a socket, gold-plated contacts, no latch. The units are held by the plane
  carrier, on its 2.9 mm pin standoffs with clips over the board edge,
  not by the connector; keep every clip on so a joint cannot work
  loose (the clip fit is still to be tested on the first block). A joint that comes apart
  takes the core's 3.3 V away from the units behind it (their logic
  runs on it, over the chain), so they lose all control: no switching,
  no presses, no readings, and their slot latches have no supply, so
  no overvoltage cut either. By the schematic their running slots stay
  on; this has not been tried on a board.
- The ribbons (controller to core, core to unit 1) end in IDC sockets
  or plugs held by friction only. Dress them so they do not pull on
  the connector, with the strain reliefs fitted.
- The port module's power runs through its four M2 screws; use the
  split lock washers so the clamping holds through thermal cycles.

## Cables through the tank wall

- Oil wicks along stranded conductors. Use solid-conductor cables, or
  potted glands where a stranded cable leaves the fluid.
- The Ethernet pairs on the controller are impedance-calculated for the
  fluid (relative permittivity about 2.1), so the Ethernet cable may run
  through the fluid to a gland in the wall.
- The USB-C service port is calculated for air. Use it with the board
  out of the fluid, before sealing and after a board has been lifted
  out for service.

## Things you lose once sealed

- The controller's USB console. After sealing, the only paths into the
  controller are the network and, in the last resort, lifting the board
  out.
- The plane cores' SWD connectors, their address DIP switches and the
  termination jumper caps. A plane's address cannot be changed once it
  is in the fluid.
- Pressing BOOT or EN on the controller: there are no buttons, only
  test pads.
- The status LEDs, the plane core LEDs and the RJ45 LEDs as a reliable
  indication: they are there, but do not plan a procedure around
  seeing them.

The commissioning chapters are written around these losses: every
network-affecting change is commit-confirmed, controller firmware
updates validate themselves and roll back, and every controller has a recovery
token and optionally a fleet key so it can be reset to factory state
from the network. Plane firmware is the exception: it is flashed over
SWD only, so a sealed plane keeps its image until its core is lifted
out. Flash the release you intend before sealing. Record the MAC and
token of every controller and the address of every plane **before**
they go into the fluid.

## Soak testing

The OCP immersion component compatibility guideline asks for at least
500 hours at about 1.2 times the operating temperature for any part of
uncertain material. Open items at the time of writing: on the
controller the HanRun magjack (LED lenses and potting), the JST
housings, the J15 box header and the ESP32 module's shield can; on the
planes the JST GH housings and contacts, the 2x7 and 2x3 pin headers
and sockets, the jumper caps, the XT30 / XT60 connectors, the screw
terminals, the DIP switch, the photoMOS and isolator packages, and the
port module's aux header and socket; in the cabling the halogen-free
ribbon, its IDC sockets and plugs, and the front-panel housings. Add your probes, floats and cable
to that list for your fluid.
