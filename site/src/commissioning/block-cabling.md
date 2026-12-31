# Block cabling, cable by cable

<div class="cabling">

<p class="kicker">Workshop guide, updated 2026-12-01 (first draft 22 Nov 2026)</p>

<p class="lede">How to make, fit and check every cable in one block: 8 nodes, 4 units, 1 core, 1 controller, 1 switch. You need to be able to crimp and use a multimeter. You do not need to read schematics.</p>

<div class="keys"><p><span class="st ok">Build</span> Follow the steps.</p><p><span class="st test">Make one, test</span> Make one, get it checked, then make the rest.</p><p><span class="st hold">Hold</span> Do not build or connect until the engineer says so.</p></div>

<div class="note hold"><b>This block is not ready to power up.</b> Some ribbon, plug and connector details are still open. They are marked Hold and listed at the end, under <a href="#for-the-engineer-to-clear">For the engineer to clear</a>.</div>

This page is the cable-by-cable work. The order of work for a plane
(addresses, mounting, termination, port modules, checks) is in
[Assembling and cabling planes](planes.md); every pin of every
connector is in [Connectors and pinouts](../reference/pinouts.md).

## Five rules

1. **Power off before plugging or unplugging anything.** Check with
   the meter. The 48 V supplies can deliver enough current to weld a
   tool or burn a wire.
2. **Mains and the 48 V bars are for a qualified person only.**
3. **Meter every home-made cable before it is plugged in.**
4. **Never join controller ground to 48 V ground.** They are separate
   on purpose.
5. **Only approved materials go in the fluid.** No PVC, no sticky
   labels, no glue-lined heat-shrink. Mark cables with tie-on markers.

## Where everything goes

<p class="sub">You are facing the plane, with the infra frame on your left. Unit 1 is next to the infra frame. The 48 V plugs point up, the node connectors point down.</p>

<div class="draw"><svg viewBox="0 0 920 562" style="min-width:680px;max-width:920px" role="img" aria-label="Block seen from the plane side: infra frame on the left, units 1 to 4 left to right, controller above them"><rect x="30" y="70" width="86" height="456" rx="2" fill="var(--cb-bg)" stroke="var(--cb-soft)" stroke-width="1.5"/><rect x="116" y="70" width="756" height="456" rx="2" fill="none" stroke="var(--cb-soft)" stroke-width="1.5" stroke-dasharray="5 4"/><text x="73" y="548" font-size="15" fill="var(--cb-soft)" text-anchor="middle">infra frame</text><text x="494" y="548" font-size="15" fill="var(--cb-soft)" text-anchor="middle">8 node frames, behind the plane</text><rect x="48" y="112" width="48" height="170" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-H)" stroke-width="1.5"/><text x="72" y="192" font-size="14" fill="var(--cb-ink)" text-anchor="middle">switch</text><text x="72" y="210" font-size="12" fill="var(--cb-soft)" text-anchor="middle">in frame</text><rect x="48" y="330" width="56" height="132" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5" stroke-dasharray="5 4"/><text x="76" y="380" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">core</text><text x="76" y="398" font-size="12" fill="var(--cb-soft)" text-anchor="middle">in frame</text><rect x="150" y="96" width="82" height="148" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-G)" stroke-width="1.5"/><text x="191" y="160" font-size="14" fill="var(--cb-ink)" text-anchor="middle">switch</text><text x="191" y="178" font-size="14" fill="var(--cb-ink)" text-anchor="middle">supply</text><rect x="244" y="96" width="250" height="114" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="369" y="160" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">controller</text><rect x="262" y="96" width="38" height="30" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-H)" stroke-width="1.5"/><text x="281" y="117" font-size="13" fill="var(--cb-ink)" text-anchor="middle">J1</text><rect x="478" y="160" width="36" height="34" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-A)" stroke-width="1.5"/><text x="496" y="182" font-size="13" fill="var(--cb-ink)" text-anchor="middle">J15</text><rect x="132" y="294" width="170" height="164" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="217" y="320" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">unit 1</text><rect x="256" y="284" width="36" height="30" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="274" y="304" font-size="11" fill="var(--cb-ink)" text-anchor="middle">48V</text><rect x="144" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><rect x="202" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="171" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="171" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">1</text><text x="229" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="229" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">2</text><path d="M274 284 V254" fill="none" stroke="var(--cb-F)" stroke-width="4" stroke-linejoin="round"/><rect x="146" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="170" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M156 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M183 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><rect x="204" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="228" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M214 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M241 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><rect x="316" y="294" width="170" height="164" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="401" y="320" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">unit 2</text><rect x="440" y="284" width="36" height="30" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="458" y="304" font-size="11" fill="var(--cb-ink)" text-anchor="middle">48V</text><rect x="328" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><rect x="386" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="355" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="355" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">3</text><text x="413" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="413" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">4</text><path d="M458 284 V254" fill="none" stroke="var(--cb-F)" stroke-width="4" stroke-linejoin="round"/><rect x="330" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="354" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M340 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M367 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><rect x="388" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="412" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M398 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M425 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><path d="M302 360 H316 M302 384 H316" fill="none" stroke="var(--cb-boardline)" stroke-width="5" stroke-linejoin="round"/><rect x="500" y="294" width="170" height="164" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="585" y="320" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">unit 3</text><rect x="624" y="284" width="36" height="30" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="642" y="304" font-size="11" fill="var(--cb-ink)" text-anchor="middle">48V</text><rect x="512" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><rect x="570" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="539" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="539" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">5</text><text x="597" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="597" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">6</text><path d="M642 284 V254" fill="none" stroke="var(--cb-F)" stroke-width="4" stroke-linejoin="round"/><rect x="514" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="538" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M524 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M551 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><rect x="572" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="596" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M582 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M609 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><path d="M486 360 H500 M486 384 H500" fill="none" stroke="var(--cb-boardline)" stroke-width="5" stroke-linejoin="round"/><rect x="684" y="294" width="170" height="164" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="769" y="320" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">unit 4</text><rect x="808" y="284" width="36" height="30" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="826" y="304" font-size="11" fill="var(--cb-ink)" text-anchor="middle">48V</text><rect x="696" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><rect x="754" y="332" width="54" height="78" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="723" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="723" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">7</text><text x="781" y="366" font-size="13" fill="var(--cb-soft)" text-anchor="middle">node</text><text x="781" y="390" font-size="20" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">8</text><path d="M826 284 V254" fill="none" stroke="var(--cb-F)" stroke-width="4" stroke-linejoin="round"/><rect x="698" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="722" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M708 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M735 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><rect x="756" y="436" width="20" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="780" y="436" width="26" height="22" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><path d="M766 458 V506" fill="none" stroke="var(--cb-D)" stroke-width="2" stroke-linejoin="round" stroke-dasharray="7 5"/><path d="M793 458 V490" fill="none" stroke="var(--cb-E)" stroke-width="3" stroke-linejoin="round"/><path d="M670 360 H684 M670 384 H684" fill="none" stroke="var(--cb-boardline)" stroke-width="5" stroke-linejoin="round"/><path d="M191 244 V254 H900" fill="none" stroke="var(--cb-F)" stroke-width="4" stroke-linejoin="round"/><path d="M191 254 H110 V500 H78 V462" fill="none" stroke="var(--cb-F)" stroke-width="2" stroke-linejoin="round"/><text x="882" y="274" font-size="13" fill="var(--cb-F)" text-anchor="end">to 48 V distribution</text><path d="M514 177 H532 V226 H136 V276 H24 V350 H48" fill="none" stroke="var(--cb-A)" stroke-width="3" stroke-linejoin="round"/><circle cx="532" cy="212" r="14" fill="var(--cb-A)" stroke="var(--cb-A)" stroke-width="1.5"/><text x="532" y="218" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">A</text><path d="M104 360 H132" fill="none" stroke="var(--cb-C)" stroke-width="4" stroke-linejoin="round"/><path d="M104 392 H132" fill="none" stroke="var(--cb-B)" stroke-width="5" stroke-linejoin="round"/><circle cx="118" cy="333" r="14" fill="var(--cb-C)" stroke="var(--cb-C)" stroke-width="1.5"/><text x="118" y="339" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">C</text><circle cx="118" cy="424" r="14" fill="var(--cb-B)" stroke="var(--cb-B)" stroke-width="1.5"/><text x="118" y="430" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">B</text><circle cx="300" cy="484" r="14" fill="var(--cb-E)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="300" y="490" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">E</text><circle cx="172" cy="506" r="14" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="172" y="512" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">D</text><circle cx="600" cy="254" r="14" fill="var(--cb-F)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="600" y="260" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">F</text><path d="M150 132 H96" fill="none" stroke="var(--cb-G)" stroke-width="3" stroke-linejoin="round"/><circle cx="124" cy="132" r="14" fill="var(--cb-G)" stroke="var(--cb-G)" stroke-width="1.5"/><text x="124" y="138" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">G</text><path d="M281 96 V34 H420" fill="none" stroke="var(--cb-H)" stroke-width="3" stroke-linejoin="round"/><text x="430" y="39" font-size="14" fill="var(--cb-H)" text-anchor="start">to management switch, outside the tank</text><circle cx="281" cy="52" r="14" fill="var(--cb-H)" stroke="var(--cb-H)" stroke-width="1.5"/><text x="281" y="58" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">H</text><path d="M72 112 V34 H120" fill="none" stroke="var(--cb-H)" stroke-width="3" stroke-linejoin="round"/><text x="126" y="39" font-size="14" fill="var(--cb-H)" text-anchor="start">nodes, uplink</text><circle cx="691" cy="326" r="6" fill="var(--cb-A)" stroke="var(--cb-A)" stroke-width="1.5"/><path d="M691 320 V142" fill="none" stroke="var(--cb-A)" stroke-width="1" stroke-linejoin="round"/><text x="884" y="136" font-size="14" fill="var(--cb-A)" text-anchor="end">two termination caps, unit 4 only</text></svg></div>

<div class="tw"><table class="wide"><thead><tr><th></th><th>Cable</th><th>Qty</th><th>Made from</th><th>Length</th><th>Status</th></tr></thead><tbody><tr><td><a href="#cable-a"><b class="m" style="--c:var(--cb-A)">A</b></a></td><td>Controller link</td><td>1</td><td>6-way flat cable</td><td>0.35 m (1 m at most)</td><td><span class="st test">Make one, test</span></td></tr><tr><td><a href="#cable-b"><b class="m" style="--c:var(--cb-B)">B</b></a></td><td>Core to unit 1, chain</td><td>1</td><td>14-way flat cable</td><td>0.15 m</td><td><span class="st hold">Hold</span></td></tr><tr><td><a href="#cable-c"><b class="m" style="--c:var(--cb-C)">C</b></a></td><td>Core to unit 1, link</td><td>1</td><td>6-way flat cable</td><td>0.15 m</td><td><span class="st hold">Hold</span></td></tr><tr><td><a href="#cable-d"><b class="m" style="--c:var(--cb-D)">D</b></a></td><td>Front panel</td><td>8</td><td>4 ways of flat cable</td><td>0.25 m</td><td><span class="st test">Make one, test</span></td></tr><tr><td><a href="#cable-e"><b class="m" style="--c:var(--cb-E)">E</b></a></td><td>Node 19 V</td><td>8</td><td>2 x 14 AWG</td><td>measure</td><td><span class="st hold">Hold</span></td></tr><tr><td><a href="#cable-f"><b class="m" style="--c:var(--cb-F)">F</b></a></td><td>48 V feeds</td><td>1 + 4 + 1 + 1</td><td>16 mm2 feed, red / black pairs</td><td>measure</td><td><span class="st ok">Build</span></td></tr><tr><td><a href="#cable-g"><b class="m" style="--c:var(--cb-G)">G</b></a></td><td>Switch 12 V</td><td>1</td><td>red / black pair</td><td>measure</td><td><span class="st hold">Hold</span></td></tr><tr><td><a href="#cable-h"><b class="m" style="--c:var(--cb-H)">H</b></a></td><td>Network</td><td>8 + 1 + 1</td><td>patch, controller, uplink</td><td>measure</td><td><span class="st test">Make one, test</span></td></tr></tbody></table></div>

### Which node is which

<div class="tw"><table><thead><tr><th>Unit</th><th>Slot A, left</th><th>Slot B, right</th></tr></thead><tbody><tr><td>1</td><td>node 1</td><td>node 2</td></tr><tr><td>2</td><td>node 3</td><td>node 4</td></tr><tr><td>3</td><td>node 5</td><td>node 6</td></tr><tr><td>4</td><td>node 7</td><td>node 8</td></tr></tbody></table></div>

The number follows the position of the unit (plane address 0x30; other
addresses in [Unit order and node numbers](planes.md#4-unit-order-and-node-numbers)).
If two units swap places, their node numbers swap too.

## The units on the carrier

<div class="h"><span class="st test">Make one, test</span></div>

The units are not screwed down. Each unit sits on the plane carrier's
2.9 mm pin standoffs, through its four holes, and is held by printed
clips over the board edge (decided 2026-12-01). The clips are not
proven yet, so do one unit first:

1. Push unit 1 onto its pins, next to the infra frame, until it sits
   flat on the standoffs.
2. Check that every clip snaps over the board edge and does not crack
   or turn white.
3. Try to lift the board gently at each corner: it must not come up.
4. Have it checked. Then slide unit 2 into unit 1 (one push mates both
   joints, 4 mm apart), clip it down, and so on up to unit 4.

The connectors between units carry no load and have no latch: a unit
that is not clipped down can pull out. The core in the infra frame is
the exception: it is held by four 3 mm self-tapping screws. More in
[Mount the boards](planes.md#3-mount-the-boards).

## The unit, connector by connector

<p class="sub">Parts side, to scale. Pin 1 is on the left of every bottom connector.</p>

<div class="draw"><svg viewBox="0 0 630 632" style="min-width:460px;max-width:630px" role="img" aria-label="Unit parts side: XT60 at top right, minus left and plus right. At the bottom J2, J1, J52, J51, each with pin 1 on the left"><rect x="40" y="52" width="549.5" height="504" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="315" y="28" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">TOP of the unit</text><rect x="110.4" y="62.5" width="160.29999999999998" height="395.5" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="190.5" y="276" font-size="15" fill="var(--cb-soft)" text-anchor="middle">port module</text><text x="190.5" y="304" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">slot A</text><rect x="285.3" y="62.5" width="160.29999999999998" height="395.5" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="365.5" y="276" font-size="15" fill="var(--cb-soft)" text-anchor="middle">port module</text><text x="365.5" y="304" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">slot B</text><rect x="453" y="52" width="119" height="133" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="512.5" y="80" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J201 (XT60)</text><circle cx="487.3" cy="129" r="18" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="487.3" y="137" font-size="24" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">-</text><circle cx="537.7" cy="129" r="18" fill="var(--cb-F)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="537.7" y="137" font-size="24" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">+</text><rect x="53.3" y="140.2" width="47.6" height="49" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-A)" stroke-width="1.5"/><text x="44.2" y="108" font-size="14" fill="var(--cb-A)" text-anchor="start" font-weight="700">JP301</text><text x="44.2" y="129" font-size="13" fill="var(--cb-A)" text-anchor="start">2 caps</text><rect x="60" y="149.3" width="16" height="31.5" rx="4" fill="var(--cb-A)" stroke="var(--cb-A)" stroke-width="1.5"/><text x="68" y="161.2" font-size="12" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">2</text><text x="68" y="177.3" font-size="12" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">1</text><rect x="77.5" y="149.3" width="16" height="31.5" rx="4" fill="var(--cb-A)" stroke="var(--cb-A)" stroke-width="1.5"/><text x="85.5" y="161.2" font-size="12" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">4</text><text x="85.5" y="177.3" font-size="12" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">3</text><rect x="114.9" y="494.4" width="60.199999999999996" height="61.60000000000001" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="145.0" y="486" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J2</text><rect x="190.5" y="482.5" width="77" height="73.5" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="229.0" y="474.1" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J1</text><rect x="122.5" y="509.8" width="10" height="28" rx="2" fill="var(--cb-hold)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="127.5" y="567.2" font-size="14" fill="var(--cb-hold)" text-anchor="middle" font-weight="700">1</text><rect x="134.1" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="139.1" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">2</text><rect x="145.6" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="150.6" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">3</text><rect x="157.1" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="162.1" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">4</text><circle cx="211.5" cy="519.6" r="14" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="211.5" y="526.6" font-size="21" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">-</text><circle cx="246.5" cy="519.6" r="14" fill="var(--cb-E)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="246.5" y="526.6" font-size="21" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">+</text><rect x="289.9" y="494.4" width="60.199999999999996" height="61.60000000000001" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="320.0" y="486" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J52</text><rect x="365.5" y="482.5" width="77" height="73.5" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="404.0" y="474.1" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J51</text><rect x="297.5" y="509.8" width="10" height="28" rx="2" fill="var(--cb-hold)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="302.5" y="567.2" font-size="14" fill="var(--cb-hold)" text-anchor="middle" font-weight="700">1</text><rect x="309.1" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="314.1" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">2</text><rect x="320.6" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="325.6" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">3</text><rect x="332.1" y="509.8" width="10" height="28" rx="2" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="337.1" y="567.2" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">4</text><circle cx="386.5" cy="519.6" r="14" fill="var(--cb-sheet)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="386.5" y="526.6" font-size="21" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">-</text><circle cx="421.5" cy="519.6" r="14" fill="var(--cb-E)" stroke="var(--cb-E)" stroke-width="1.5"/><text x="421.5" y="526.6" font-size="21" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">+</text><text x="145" y="587.5" font-size="14" fill="var(--cb-D)" text-anchor="middle">front panel A</text><text x="229" y="605" font-size="14" fill="var(--cb-E)" text-anchor="middle">19 V A</text><text x="320" y="587.5" font-size="14" fill="var(--cb-D)" text-anchor="middle">front panel B</text><text x="404" y="605" font-size="14" fill="var(--cb-E)" text-anchor="middle">19 V B</text></svg></div>

## On the bench

<div class="tw"><table><thead><tr><th>Tool</th><th>Used for</th></tr></thead><tbody><tr><td>IDC press plier, for example Duratool D03028</td><td>Flat-cable connectors (A, B, C). It cannot crimp pins.</td></tr><tr><td>Small crimp plier, for example Engineer PA-09</td><td>GH and Dupont pins (D). It cannot press flat-cable connectors.</td></tr><tr><td>Ferrule crimper and 2.5 mm2 ferrules</td><td>19 V leads (E)</td></tr><tr><td>Multimeter with beeper</td><td>Every cable</td></tr><tr><td>Flush cutter, fine stripper, torque screwdriver with a 1.5 mm hex bit</td><td>Cutting, stripping, module screws (0.15 Nm)</td></tr></tbody></table></div>

## How to press a flat cable

<p class="sub">The same method is used for A, B and C. Numbers run in a zigzag: 1 and 2 are opposite each other.</p>

<div class="draw"><svg viewBox="0 0 610 200" style="min-width:460px;max-width:610px" role="img" aria-label="Ribbon connector numbering: odd numbers in one row, even numbers in the other, 1 at the triangle"><text x="30" y="28" font-size="16" fill="var(--cb-ink)" text-anchor="start" font-weight="700">6-way (A and C)</text><rect x="30" y="46" width="150" height="112" rx="2" fill="var(--cb-bg)" stroke="var(--cb-ink)" stroke-width="1.5"/><path d="M50 40 L66 40 L58 52 Z" fill="none" stroke="var(--cb-hold)" stroke-width="3" stroke-linejoin="round"/><circle cx="59" cy="76" r="18" fill="var(--cb-hold)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="59" y="82" font-size="16" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">1</text><circle cx="59" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="59" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">2</text><circle cx="105" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="105" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">3</text><circle cx="105" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="105" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">4</text><circle cx="151" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="151" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">5</text><circle cx="151" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="151" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">6</text><text x="30" y="184" font-size="14" fill="var(--cb-hold)" text-anchor="start">triangle and red stripe = 1</text><text x="260" y="28" font-size="16" fill="var(--cb-ink)" text-anchor="start" font-weight="700">14-way (B)</text><rect x="260" y="46" width="334" height="112" rx="2" fill="var(--cb-bg)" stroke="var(--cb-ink)" stroke-width="1.5"/><path d="M280 40 L296 40 L288 52 Z" fill="none" stroke="var(--cb-hold)" stroke-width="3" stroke-linejoin="round"/><circle cx="289" cy="76" r="18" fill="var(--cb-hold)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="289" y="82" font-size="16" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">1</text><circle cx="289" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="289" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">2</text><circle cx="335" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="335" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">3</text><circle cx="335" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="335" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">4</text><circle cx="381" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="381" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">5</text><circle cx="381" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="381" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">6</text><circle cx="427" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="427" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">7</text><circle cx="427" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="427" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">8</text><circle cx="473" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="473" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">9</text><circle cx="473" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="473" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">10</text><circle cx="519" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="519" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">11</text><circle cx="519" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="519" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">12</text><circle cx="565" cy="76" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="565" y="82" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">13</text><circle cx="565" cy="126" r="18" fill="var(--cb-sheet)" stroke="var(--cb-ink)" stroke-width="1.5"/><text x="565" y="132" font-size="16" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">14</text><text x="260" y="184" font-size="14" fill="var(--cb-hold)" text-anchor="start">triangle and red stripe = 1</text></svg></div>

1. Cut the cable straight. Do not strip it.
2. Slide it into the connector with the red stripe at the triangle.
3. Check it is square and reaches the far side, then squeeze once until
   both latches click.
4. Trim flush, fold the cable back over the connector and snap on the
   strain relief.
5. Meter it: 1 beeps to 1, 2 to 2, and so on. No pin may beep to its
   neighbour.

If a connector went on wrong, cut it off and use a new one. They cannot
be pressed twice.

<div class="h" id="cable-a"><b class="m" style="--c:var(--cb-A)">A</b><h2>Controller link</h2><span class="st test">Make one, test</span></div>

<p class="sub">Controller J15 to core J2, around the corner of the block, about 0.35 m (1 m at most). It also powers the controller.</p>

<div class="tw"><table><thead><tr><th>Part</th><th>Qty</th></tr></thead><tbody><tr><td>6-way halogen-free flat cable, 3M HF365/06SF</td><td>0.35 m</td></tr><tr><td>2x3 IDC socket, Wurth 61200623021</td><td>2</td></tr></tbody></table></div>

<div class="note test"><b>Check controller J15 first.</b> On the first batch the factory left J15 off (the black 2x3 connector on the underside, at the edge). If it is missing, solder on a Wurth 61200621721 with pin 1 at the bottom of the column, or ask the engineer.</div>

1. Press a socket on each end and meter all six ways.
2. Plug the keyed end into controller J15. It only fits one way.
3. Plug the other end into core J2 with the **stripe up**. This end is
   not keyed, so look before you push.

Pin by pin it carries CAN high and low, the link ground and the 12 V
for the controller: see [Link ribbon (W_LINK)](../reference/pinouts.md#link-ribbon-w_link).

<div class="note test"><b>If it is reversed at the core,</b> 12 V lands on the data pins: the link stays down and the controller has no power. Nothing is damaged. Power off and turn the core end around.</div>

### The core

<div class="draw"><svg viewBox="0 0 720 512" style="min-width:540px;max-width:720px" role="img" aria-label="Core parts side: XT30 at the bottom, link J2 at the left, J3 and J301 at the right, on the back"><rect x="150" y="40" width="408" height="432" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="354" y="26" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">TOP of the core</text><rect x="156" y="205.0" width="48" height="60" rx="2" fill="none" stroke="var(--cb-A)" stroke-width="1.5" stroke-dasharray="5 4"/><text x="142" y="223.0" font-size="14" fill="var(--cb-A)" text-anchor="end" font-weight="700">J2: link A</text><text x="142" y="244" font-size="13" fill="var(--cb-soft)" text-anchor="end">stripe up</text><rect x="492" y="205.0" width="66" height="60" rx="2" fill="none" stroke="var(--cb-C)" stroke-width="1.5" stroke-dasharray="5 4"/><text x="565.8" y="223.0" font-size="14" fill="var(--cb-C)" text-anchor="start" font-weight="700">J3: ribbon C</text><text x="565.8" y="244" font-size="13" fill="var(--cb-soft)" text-anchor="start">stripe up</text><rect x="492" y="280" width="66" height="120" rx="2" fill="none" stroke="var(--cb-B)" stroke-width="1.5" stroke-dasharray="5 4"/><text x="565.8" y="331.0" font-size="14" fill="var(--cb-B)" text-anchor="start" font-weight="700">J301: ribbon B</text><text x="565.8" y="352" font-size="13" fill="var(--cb-soft)" text-anchor="start">stripe up</text><rect x="342" y="364" width="78" height="108" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="381.0" y="355.0" font-size="14" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">J1 (XT30)</text><text x="381.0" y="496" font-size="13" fill="var(--cb-soft)" text-anchor="middle">plug in from below</text><circle cx="366" cy="406" r="14" fill="var(--cb-sheet)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="366" y="413" font-size="21" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">-</text><circle cx="396" cy="406" r="14" fill="var(--cb-F)" stroke="var(--cb-F)" stroke-width="1.5"/><text x="396" y="413" font-size="21" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">+</text><text x="354" y="112" font-size="14" fill="var(--cb-soft)" text-anchor="middle">dashed = on the back</text><text x="517.2" y="151.0" font-size="13" fill="var(--cb-soft)" text-anchor="middle">JP1</text><text x="517.2" y="172" font-size="13" fill="var(--cb-soft)" text-anchor="middle">no caps</text></svg></div>

<div class="h" id="cable-b"><b class="m" style="--c:var(--cb-B)">B</b><h2>Core to unit 1, chain</h2><span class="st hold">Hold</span></div>

<p class="sub">Core J301 to unit 1 J301, on the back of both boards. 14 ways, about 0.15 m.</p>

<div class="note hold"><b>Connectors not chosen yet.</b> The core end needs a male IDC plug and the unit end a socket (Wurth 61201423021). The plugs of B and C sit very close together on the core (7.4 mm between their end pins), so their fit must be tried first.</div>

1. When the parts are approved, press a male plug on the core end and a
   socket on the unit end.
2. Meter all 14 ways from the pins of one end to the holes of the
   other.
3. **Check that 13 and 14 do not beep to each other, and that 13 at one
   end does not beep to 14 at the other.** They are 3.3 V and ground.
4. Fit with the stripe up at both ends, then have it looked at before
   power.

The pins are listed under [J301 - chain out](../reference/pinouts.md#j301---chain-out-to-unit-1).

<div class="h" id="cable-c"><b class="m" style="--c:var(--cb-C)">C</b><h2>Core to unit 1, link</h2><span class="st hold">Hold</span></div>

<p class="sub">Core J3 to unit 1 J303, just above ribbon B. 6 ways, about 0.15 m, same signals as A.</p>

<div class="note hold"><b>Connectors not chosen yet.</b> Male plug at the core, socket at the unit (Wurth 61200623021). Do not use a cable like A here: it has a socket at both ends.</div>

1. When the parts are approved, press both ends and meter 1 to 1
   through 6 to 6.
2. Fit with the stripe up at both ends.

### End of the link: two caps on unit 4

Put two jumper caps on JP301 of unit 4, both upright: one joins pins 1
and 2, the other 3 and 4. They are drawn on the
[unit](#the-unit-connector-by-connector). Units 1 to 3 and the core get
none. Units 2 to 4 plug straight into each other, with no cable.

**Not across:** a cap on pins 1 and 3 shorts the link. Check with the
meter, all power off, ribbon A on: JP301 pin 1 to pin 3 reads about
60 ohm.

<div class="h" id="cable-d"><b class="m" style="--c:var(--cb-D)">D</b><h2>Front panel</h2><span class="st test">Make one, test</span></div>

<p class="sub">Unit J2 (slot A) or J52 (slot B) to the motherboard header on the far side of the frame. Eight cables.</p>

<div class="draw"><svg viewBox="0 0 630 390" style="min-width:460px;max-width:630px" role="img" aria-label="The front-panel cable leaves the bottom of the plane, crosses under the motherboard and rises on the far side"><rect x="170" y="56" width="370" height="290" rx="2" fill="none" stroke="var(--cb-soft)" stroke-width="1.5"/><text x="355" y="82" font-size="14" fill="var(--cb-soft)" text-anchor="middle">one node frame, seen from the infra end</text><text x="355" y="106" font-size="14" fill="var(--cb-soft)" text-anchor="middle">216 mm across</text><rect x="204" y="120" width="300" height="188" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="354" y="208" font-size="17" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">motherboard</text><rect x="106" y="140" width="40" height="146" rx="2" fill="var(--cb-board)" stroke="var(--cb-boardline)" stroke-width="1.5"/><text x="126" y="128" font-size="15" fill="var(--cb-ink)" text-anchor="middle" font-weight="700">plane</text><text x="8" y="262" font-size="14" fill="var(--cb-ink)" text-anchor="start">GH plug,</text><text x="8" y="280" font-size="14" fill="var(--cb-ink)" text-anchor="start">bottom edge</text><rect x="112" y="274" width="28" height="14" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><rect x="472" y="160" width="26" height="56" rx="2" fill="var(--cb-sheet)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="548" y="180" font-size="15" fill="var(--cb-ink)" text-anchor="start" font-weight="700">header</text><text x="548" y="199" font-size="14" fill="var(--cb-soft)" text-anchor="start">far side</text><path d="M126 288 V326 H522 V188 H498" fill="none" stroke="var(--cb-D)" stroke-width="5" stroke-linejoin="round"/><circle cx="330" cy="326" r="14" fill="var(--cb-D)" stroke="var(--cb-D)" stroke-width="1.5"/><text x="330" y="332" font-size="17" fill="var(--cb-tag)" text-anchor="middle" font-weight="700">D</text><text x="355" y="372" font-size="14" fill="var(--cb-soft)" text-anchor="middle">down, under the board along the frame, up the far side</text></svg></div>

<div class="tw"><table class="wide"><thead><tr><th>GH pin</th><th>Way</th><th>Signal</th><th>Motherboard pin</th></tr></thead><tbody><tr><td>1</td><td>red stripe</td><td>PWR_SW</td><td>6, PWRBTN_IN_N</td></tr><tr><td>2</td><td>2nd</td><td>RST_SW</td><td>7, RESET_BUTTON#</td></tr><tr><td>3</td><td>3rd</td><td>PLED+</td><td>2, PLED+</td></tr><tr><td>4</td><td>4th</td><td>PLED-</td><td>4, PWR_LED_N_GRE</td></tr></tbody></table></div>

<div class="note hold"><b>Hold for the motherboard end:</b> the AXB35-03 pinout is known (pin numbers above, Intel-style 2x5, pin 1 the square pad, pin 10 keyed), and so is its power LED drive (3.3 V always-on through 1 kohm on pin 2, pin 4 pulled low while running). Confirm both on the first board as below.</div>

### First, find the pins on the motherboard

1. With the node unpowered, beep pins 5, 8 and 9 to the motherboard's
   ground, for example the metal shell of its network socket: all
   three should beep, pins 6 and 7 should not. **Leave the grounds
   empty.**
2. With the node running from its own adapter, put the meter on mA
   from pin 2 (red probe) to pin 4: about 3 mA (the board's 1 kohm
   alone) says the pinout holds. Shut the node down with the adapter
   still in: no current. With the cable's 220 ohm and the optocoupler
   in the loop it becomes about 1.6 mA.
3. Write the result down and have it checked. It is the same for all
   eight boards of one type.

### Make the cable

1. Cut 0.25 m of 6-way cable. Peel off the 4 ways that include the red
   stripe.
2. At the plane end separate the last 20 mm. Strip only the length of
   the contact's wire barrel, 1 to 1.5 mm.
3. Crimp four JST SSHL-002T-P0.2 contacts. The small wings grip bare
   wire, the large wings grip insulation. Tug each one.
4. Hold the GHR-04V-S housing as it will plug into the unit. Insert the
   stripe wire on the **left** (pin 1), then 2, 3, 4. Each one clicks.
5. At the motherboard end crimp four Harwin M20-1180042 contacts, each
   in its own M20-1060100 housing. Mark the four housings.
6. Meter it, plug it in and route it as drawn. Do this with one cable
   and have the length checked before cutting the other seven.

<div class="note test"><b>Go by the stripe, never by left and right at the far end.</b> Seen from the other side the order looks mirrored.</div>

<div class="note test"><b>There is no ground wire in this cable.</b> The buttons only work when the same slot's 19 V cable is connected.</div>

<div class="h" id="cable-e"><b class="m" style="--c:var(--cb-E)">E</b><h2>Node 19 V</h2><span class="st hold">Hold</span></div>

<p class="sub">Unit J1 (slot A) or J51 (slot B) to the node. The node draws 6.3 A at its 120 W maximum; the slot can give 13.2 A. Eight pairs.</p>

<div class="note hold"><b>The node end is a barrel plug, not chosen yet.</b> The node's jack is not measured, and the best plugs found so far are rated 5 A, below the node's 6.3 A. You may prepare the unit end and leave the other end long.</div>

1. Measure the route first. Use 14 AWG, red and black, in approved
   insulation.
2. Crimp a 2.5 mm2 ferrule on each wire at the unit end.
3. **Black in the left terminal (pin 1, minus), red in the right (pin
   2, plus).** Tighten to about 0.4 Nm and tug.
4. Insulate each free end separately until it is connected.
5. Label both ends with the node number.

<div class="h" id="cable-f"><b class="m" style="--c:var(--cb-F)">F</b><h2>48 V feeds</h2><span class="st ok">Build</span></div>

<p class="sub">The block's feed from the bus to its 48 V distribution block, and from there to four units, the core and the switch supply.</p>

<div class="note"><b>Decided 2026-12-01: no fuse or breaker per block.</b> The bus is protected by the fuses at the power supplies, outside the fluid. The block feed is 2 x 16 mm2. A qualified person connects the feed to the bus.</div>

<div class="note test"><b>To revisit: the thin leads.</b> The core and switch-supply leads (0.75 mm2) have no protection of their own for now. A short on one of them is cleared only by a supply fuse sized for a whole block, so the wire can overheat first. Build them as drawn, meter them twice, and keep them clear of sharp edges.</div>

<div class="tw"><table class="wide"><thead><tr><th>To</th><th>Qty</th><th>End on the cable</th><th>Wire as drawn</th><th>Minus / plus on the board</th></tr></thead><tbody><tr><td>Distribution block, from the bus</td><td>1</td><td>lugs</td><td>2 x 16 mm2</td><td>- (qualified person)</td></tr><tr><td>Unit J201</td><td>4</td><td>XT60H-F, female</td><td>4 mm2 (check it fits the solder cup, else 12 AWG)</td><td>left / right, plug at the top</td></tr><tr><td>Core J1</td><td>1</td><td>XT30U-F, female</td><td>0.75 mm2</td><td>left / right, plug at the bottom</td></tr><tr><td>Switch supply</td><td>1</td><td>bare ends to screw terminals</td><td>0.75 mm2</td><td>2 -Vin / 1 +Vin</td></tr></tbody></table></div>

1. Before soldering, hold the plug against its board connector and find
   plus and minus on both.
2. Slide heat-shrink on first, then solder red to plus and black to
   minus.
3. Shrink each cup separately. Use no glue-lined tube.
4. Beep each wire end to end, and check that red does not beep to
   black.

The distribution block itself is chosen by the engineer. The full
drawing is `cabling/block-power.yml` in the repository.

<div class="h" id="cable-g"><b class="m" style="--c:var(--cb-G)">G</b><h2>Switch 12 V</h2><span class="st hold">Hold</span></div>

<p class="sub">Switch supply (CUI DQD50-48-S12-T) to the switch. Use the numbers printed on the supply.</p>

<div class="note hold"><b>The switch plug is not measured.</b> Its size and which contact is plus must be checked on the switch first.</div>

<div class="tw"><table><thead><tr><th>Terminal</th><th>Name</th><th>Connect to</th></tr></thead><tbody><tr><td>1</td><td>+Vin</td><td>+48 V (lead F)</td></tr><tr><td>2</td><td>-Vin</td><td>48 V minus (lead F)</td></tr><tr><td>3</td><td>Ctrl</td><td><b>leave empty</b> (empty means on)</td></tr><tr><td>4</td><td>Trim</td><td><b>leave empty</b></td></tr><tr><td>5</td><td>-Vout</td><td>switch 0 V</td></tr><tr><td>6</td><td>+Vout</td><td>switch +12 V</td></tr></tbody></table></div>

1. The terminals take 24 to 12 AWG, at 0.4 Nm at most.
2. Do not link -Vout to -Vin. The switch side floats.
3. With the switch unplugged, have the plug measured at 12 V with the
   right polarity before first use.

<div class="h" id="cable-h"><b class="m" style="--c:var(--cb-H)">H</b><h2>Network</h2><span class="st test">Make one, test</span></div>

<p class="sub">Nodes to the block switch, controller to the management switch, switch to the top of rack.</p>

<div class="tw"><table class="wide"><thead><tr><th>From</th><th>To</th><th>Cable</th></tr></thead><tbody><tr><td>Node 1 to 8</td><td>block switch port 1 to 8, same number</td><td>Cat6 patch, no PVC</td></tr><tr><td>Controller J1</td><td>management switch outside the tank</td><td>Cat5e or better, straight, solid wire, no PVC, about 3 m</td></tr><tr><td>Block switch port 9</td><td>top-of-rack switch</td><td>SFP+ DAC, jacket to be approved</td></tr></tbody></table></div>

1. Measure one node's route before the patch cables are ordered.
2. Label both ends of every cable.
3. Never put the controller in a node's port. It belongs on the
   management switch.
4. Where a cable leaves the fluid use solid wire or a potted gland,
   because oil creeps along stranded wire.

## Before power

<p class="sub">Two people, power off.</p>

- [ ] All power is off and the 48 V bus reads 0 V.
- [ ] Every ribbon was metered pin by pin before it was plugged in.
- [ ] Ribbon A: stripe up at the core. Ribbons B and C: stripe up at
      both ends.
- [ ] Unit 4 has both caps on JP301, upright. No other board has caps.
      Meter JP301 pin 1 to pin 3 with ribbon A on: about 60 ohm (near
      0 ohm: a cap is turned, the link is shorted).
- [ ] Units are in order 1 to 4 from the infra frame, pushed home, flat
      on their pins, every clip snapped over the board edge.
- [ ] Every port module is a PM-19V-250W-B (one large coil). The older
      two-coil modules are not used.
- [ ] Each port module has four M2 x 5 hex socket screws (1.5 mm key)
      with split washers, 0.15 Nm at most: snug, never forced.
- [ ] Each 48 V plug: meter from its minus to the bus 0 V bar beeps,
      from its plus does not stay beeping.
- [ ] The core and switch-supply leads were metered twice (they have
      no protection of their own).
- [ ] Each 19 V lead: minus on the left terminal, plus on the right,
      both pass a tug test.
- [ ] Front-panel and 19 V cable of each node come from the same slot.
- [ ] Core J2 pin 3 to core XT30 minus reads open. A beep means the
      isolation is broken: stop.
- [ ] No loose strand, offcut, adhesive label or PVC cable is in the
      block.
- [ ] The engineer has cleared every item marked Hold.

The full list for the plane is in
[Checks before power-up](planes.md#10-checks-before-power-up).

### At first power

Units of the first batch (FD batch 1) switch on at about 41.3 V and off
at about 38.3 V; FD batch 2 units at 38.0 V and 35.0 V. On the core,
the green 3V3 and 12V lights should come on and the controller should
start from ribbon A alone. **Slots with a module switch on by
themselves**, within a second of the unit getting 48 V, so expect 19 V
at the node leads straight away. This needs a core flashed with
plane-fd built from master after 2026-11-29; a core with no firmware
leaves every slot latched off.

## Flash the core

Once per core, on the bench, before it goes into the block: follow
[Flash a plane core over SWD](flash-core.md). Mark the core as flashed
with a tie-on tag, not a sticker.

## If something does not work

<p class="sub">Switch off before changing a cable.</p>

<div class="tw"><table class="wide"><thead><tr><th>What you see</th><th>Look at</th></tr></thead><tbody><tr><td>Smoke, heat, smell or a supply at its current limit</td><td>Switch off. Do not retry. Call the engineer.</td></tr><tr><td>Core lights stay dark</td><td>48 V at the core's XT30 and its polarity.</td></tr><tr><td>Core 12V light on, controller dark</td><td>Cable A: seated at both ends, stripe up at the core.</td></tr><tr><td>Controller runs but does not see the plane</td><td>Cable A, the two caps on unit 4, then call the engineer about the core's address and firmware.</td></tr><tr><td>Controller sees the core but no units</td><td>Ribbon B: seated, stripe up, all 14 ways.</td></tr><tr><td>Units after a certain one are missing</td><td>The board-to-board joint just before the first missing unit, and that unit's clips.</td></tr><tr><td>The units show no lights</td><td>Normal: the units have no lights. Only the core has (3V3, 12V, RUN).</td></tr><tr><td>One slot is off or shows no module</td><td>The module's small connector and its four screws.</td></tr><tr><td>Every slot reads latched off (<code>tripped</code>) at each power-up</td><td>The core has no firmware, or an image older than master of 2026-11-29. Reflash it (<a href="flash-core.html">Flash a plane core over SWD</a>).</td></tr><tr><td>A module gets warm with nothing connected, or the supply draws clearly more per module than the others</td><td>Switch off at once. Check it is a -B module (one large coil); set it aside and call the engineer.</td></tr><tr><td>Power or reset button does nothing</td><td>19 V cable of the same slot connected? Dupont housing on the non-ground pin?</td></tr><tr><td>Node runs but shows as off</td><td>PLED+ and PLED- swapped.</td></tr><tr><td>Buttons act on the wrong node</td><td>Front-panel cable in the wrong slot, or units out of order.</td></tr></tbody></table></div>

## Words used here

<dl><dt>Block</dt><dd>8 nodes with their plane, switch and controller.</dd><dt>Plane</dt><dd>The core and the four units. It powers and controls the nodes.</dd><dt>Core</dt><dd>The small board in the infra frame that talks to the units.</dd><dt>Unit</dt><dd>A board for two nodes, with a port module in each slot.</dd><dt>Port module</dt><dd>The screwed-on board that turns 48 V into 19 V.</dd><dt>Carrier</dt><dd>The printed ladder on the node frames that holds the units on pins and clips.</dd><dt>Infra frame</dt><dd>The first frame of the block, with the switch and the core.</dd><dt>IDC</dt><dd>A flat-cable connector that is pressed on without stripping.</dd><dt>GH</dt><dd>The small latching 4-pin plug on the unit.</dd><dt>Dupont</dt><dd>A single push-on socket for a 2.54 mm pin.</dd></dl>

## For the engineer to clear

<div class="tw"><table class="wide"><thead><tr><th>Open point</th><th>Holds</th></tr></thead><tbody><tr><td>Male IDC plugs (2x7 and 2x3, for 1.27 mm flat cable) for the core end of the two core ribbons. The cable and the unit-end sockets are on the order list; the plugs are not found yet.</td><td>B, C</td></tr><tr><td>Male plug fit in the core's right-angle sockets, and room between neighbouring plugs (7.4 mm between the end pins of B and C).</td><td>B, C</td></tr><tr><td>19 V barrel plug: measure the node jack, and find a plug rated for 6.3 A (the best found so far are rated 5 A).</td><td>E</td></tr><tr><td>Motherboard front-panel header: pinout and LED drive known from the AXB35-03 schematic, to confirm on the first board.</td><td>D</td></tr><tr><td>Switch 12 V plug size and polarity.</td><td>G</td></tr><tr><td>Soak test of flat cable, connectors and housings. Halogen-free does not mean oil-proof.</td><td>all</td></tr><tr><td>Revisit, not a hold: protection of the core and switch-supply leads (0.75 mm2). None of their own for now and no block fuse (decided 2026-12-01), so a short on them is cleared only by a supply fuse sized for a whole block. The switch supply's datasheet also leaves an input fuse to the installer.</td><td>F (built as drawn)</td></tr></tbody></table></div>

<p class="src">Ported from the workshop guide draft of 22 Nov 2026 and brought up to date with the decisions of 2026-12-01 (no block fuse, 16 mm2 feed, the thin leads to revisit, units on pins and clips). Checked against <code>cabling/</code>, <code>docs/block-cabling.md</code> and <code>docs/block-bom.md</code>. Not yet tried on a real block.</p>

</div>
