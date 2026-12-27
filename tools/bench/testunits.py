#!/usr/bin/env python3
"""Test unit boards, up to four at a time, on the quiet 3.3 V of the ST-LINK stick.

Usage: tools/bench/testunits.py [--csv FILE] [--elf FILE] [--minutes N]

Setup: a core with the plane-fd image of --elf, 48 V OFF, stick on J6 / J7 (SWDIO, SWCLK, GND, 3.3 V), units in
the chain, XT60s out. Per round: 3.3 V wire off, swap the boards, 3.3 V wire on. The script sees the core restart,
waits for it to look at the units, and prints one verdict per position; then the next round.

Each board gets the next free number: write it on the board. Everything goes into the csv.

GOOD   expander U5 and all three current monitors answer, no loss, no bus error, temperature plausible
BAD    U5 silent while monitors answer, a monitor missing, or the unit comes and goes
empty  nothing answers: no board, or a board that is dead or not plugged in

It only shows that the chips answer. The 48 V side (FETs, hot-swap, connectors) is not tested.
Only reads the core's RAM; changes nothing on the core or the units.
"""
import argparse
import csv
import datetime
import os
import re
import struct
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import planelog
import ramlog

ELF = os.path.join(HERE, '../../firmware/plane-fd/target/thumbv6m-none-eabi/release/plane-fd')
PLANE_PAD = 16                  # the mutex in front of the Plane struct
PRESENT, LOST, RESET_SEEN, EXPANDER_OK, INPUT_OK = (1 << n for n in range(5))   # granite-proto bits.rs
SETTLE_S, SAMPLES, SAMPLE_GAP_S = 8, 5, 2.0     # the core re-scans a silent unit every 2 s
FIELDS = ['date', 'round', 'position', 'board', 'verdict', 'why', 'monitors', 'temp_c']


def layout(elf):
    """addresses and struct offsets out of the image's symbols and debug info"""
    from elftools.elf.elffile import ELFFile
    e = ELFFile(open(elf, 'rb'))
    out = {}
    for s in e.get_section_by_name('.symtab').iter_symbols():
        if s.name.endswith('8plane_fd5PLANE'):
            out['plane'] = s['st_value'], s['st_size']
        if s.name.endswith('time_driver6driver6DRIVER'):
            out['period'] = s['st_value'] + 16

    def name(d):
        a = d.attributes.get('DW_AT_name')
        return a.value.decode() if a else ''
    for cu in e.get_dwarf_info().iter_CUs():
        for d in cu.iter_DIEs():
            if d.tag == 'DW_TAG_structure_type' and name(d) in ('Plane', 'Channel', 'UnitModel') and 'DW_AT_byte_size' in d.attributes:
                m = {name(c): c.attributes['DW_AT_data_member_location'].value for c in d.iter_children() if c.tag == 'DW_TAG_member'}
                if {'channels', 'silent_monitors', 'times_lost'} & set(m):
                    out[name(d)] = d.attributes['DW_AT_byte_size'].value, m
            if d.tag == 'DW_TAG_enumeration_type' and name(d) == 'ChannelState':
                out['states'] = {c.attributes['DW_AT_const_value'].value: name(c) for c in d.iter_children() if c.tag == 'DW_TAG_enumerator'}
    missing = {'plane', 'period', 'Plane', 'Channel', 'UnitModel', 'states'} - set(out)
    if missing:
        sys.exit('image %s: cannot find %s' % (elf, ', '.join(sorted(missing))))
    return out


def decode(b, lay):
    """core input volts and the four positions, from the PLANE static's bytes"""
    pm = lay['Plane'][1]
    csz, cm = lay['Channel']
    usz, um = lay['UnitModel']
    p = b[PLANE_PAD:]
    units = []
    for i in range(4):
        c, u = p[pm['channels'] + i * csz:][:csz], p[pm['units'] + i * usz:][:usz]
        if c[cm['state']] not in lay['states']:
            raise ValueError('no channel state where one should be')
        silent = c[cm['silent_monitors']:][:2]
        units.append({
            'state': lay['states'][c[cm['state']]], 'naks': c[cm['naks']],
            'silent': silent[1] if silent[0] == 1 else None, 'kinds': list(c[cm['ina']:][:3]),
            'status': struct.unpack_from('<H', u, um['status'])[0],
            'temp': struct.unpack_from('<h', u, um['temperature'])[0] / 10,
            'errors': struct.unpack_from('<H', u, um['segment_errors'])[0],
            'lost': struct.unpack_from('<H', u, um['times_lost'])[0]})
    return struct.unpack_from('<H', p, pm['core_volts'])[0] / 100, units


def verdict(samples, log):
    """samples: one position's dicts over the round; log: the core's own lines about that position"""
    last = samples[-1]
    here = [s['state'] == 'Present' for s in samples]
    if last['state'] == 'Stuck':
        return 'BAD', 'its data line is stuck'
    if not any(here):
        if last['silent']:
            return 'BAD', 'U5 silent, %d of 3 monitors answer' % last['silent']
        if last['lost'] or last['silent'] == 0:
            return 'BAD', 'answered at first, then gone'
        return 'empty', 'nothing answers'
    why = []
    if not all(here) or last['lost']:
        why.append('comes and goes (lost %d x)' % last['lost'])
    if any('silent' in x for x in log):
        why.append('U5 was silent for a while')
    if not last['status'] & EXPANDER_OK:
        why.append('U5 does not take its settings')
    if not last['status'] & INPUT_OK or any('monitor missing' in x for x in log):
        why.append('a current monitor is missing')
    if last['errors']:
        why.append('%d bus errors' % last['errors'])
    if not 5 <= last['temp'] <= 60:
        why.append('temperature reads %.1f C' % last['temp'])
    return ('BAD', ', '.join(why)) if why else ('GOOD', '')


def uptime(lay):
    """seconds since the core started; None when the stick cannot read it"""
    try:
        return struct.unpack('<I', ramlog.dump(lay['period'], 1))[0] * 0.032768
    except (SystemExit, subprocess.TimeoutExpired):
        return None


def about(line, i):
    return re.match(r'unit %d 0x22 silent|unit (monitor missing|lost) %d$' % (i, i), line)


def run_round(lay):
    """one set of boards: (per-position (verdict, why, last sample), None) or (None, reason)"""
    samples, fails = [], 0
    while len(samples) < SAMPLES:
        try:
            volts, units = decode(ramlog.dump(lay['plane'][0], lay['plane'][1] // 4), lay)
        except (SystemExit, subprocess.TimeoutExpired, ValueError) as err:
            fails += 1
            if fails > 5:
                return None, 'the stick cannot read the core: %s' % err
            continue
        if volts > 10:
            return None, '48 V IS ON (%.1f V). Switch it off NOW: never together with the 3.3 V of the stick' % volts
        samples.append(units)
        time.sleep(SAMPLE_GAP_S)
    try:
        ring = [t for _, t in planelog.lines(ramlog.dump(planelog.A, planelog.N)).values()]
    except (SystemExit, subprocess.TimeoutExpired):
        return None, 'the stick lost the core at the end of the round'
    return [verdict([s[i] for s in samples], [x for x in ring if about(x, i)]) + (samples[-1][i],) for i in range(4)], None


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--csv', default=os.path.join(HERE, 'unit-results.csv'))
    ap.add_argument('--elf', default=ELF)
    ap.add_argument('--minutes', type=float, default=120)
    a = ap.parse_args()
    say = lambda *x: print(time.strftime('%H:%M:%S'), *x, flush=True)
    lay = layout(a.elf)
    old = list(csv.DictReader(open(a.csv, newline=''))) if os.path.exists(a.csv) else []
    board = max([int(r['board']) for r in old if r['board']], default=0) + 1
    rnd = max([int(r['round']) for r in old], default=0) + 1
    good, bad, done, checked, waiting = 0, 0, None, False, False       # done: when the core of the last round started
    end = time.time() + 60 * a.minutes
    say('ready. 48 V off, boards in, then the 3.3 V wire on')
    while time.time() < end:
        up = uptime(lay)
        if up is None:
            waiting = False
            time.sleep(1)
            continue
        boot = time.time() - up
        if done is not None and abs(boot - done) < 3:       # not restarted: same boards as the last round
            done = boot
            time.sleep(1)
            continue
        if not waiting:
            say('core is up, looking at the units ...')
            waiting = True
        if up < SETTLE_S:
            time.sleep(1)
            continue
        if not checked:
            v = subprocess.run(['probe-rs', 'verify', *ramlog.PR, a.elf], capture_output=True, text=True, timeout=60)
            if v.returncode:
                sys.exit('the core does not run this image (%s), its numbers would be nonsense:\n%s' % (a.elf, (v.stderr or v.stdout)[-300:]))
            checked = True
        res, reason = run_round(lay)
        now = uptime(lay)
        if res is not None and (now is None or now < up):
            res, reason = None, 'the core restarted during the round'
        if res is None:
            say('NO VERDICT:', reason)
            waiting = False
            time.sleep(3)
            continue
        say('round %d' % rnd)
        new = not os.path.exists(a.csv)
        with open(a.csv, 'a', newline='') as f:
            w = csv.DictWriter(f, FIELDS, lineterminator='\n')
            if new:
                w.writeheader()
            for i, (v, why, s) in enumerate(res):
                num = '' if v == 'empty' else board
                kinds = '' if v != 'GOOD' else '/'.join('INA228' if k else 'INA237' for k in s['kinds'])
                print('   position %d  %-9s %-5s %s' % (i, 'board %s' % num if num else '-', v, why), flush=True)
                w.writerow(dict(zip(FIELDS, [datetime.datetime.now().isoformat(' ', 'seconds'), rnd, i, num, v, why, kinds,
                                             s['temp'] if v == 'GOOD' else ''])))
                if num:
                    board += 1
                    good, bad = good + (v == 'GOOD'), bad + (v == 'BAD')
        say('so far %d good, %d bad. Write the numbers on the boards; 3.3 V wire off, next boards' % (good, bad))
        rnd, done, waiting = rnd + 1, time.time() - now, False


if __name__ == '__main__':
    main()
