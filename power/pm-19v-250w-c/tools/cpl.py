#!/usr/bin/env python3
"""Placement file for JLC: rev B's proven rows for the bottom side.

usage: tools/cpl.py <fresh fab cpl.csv> <out.csv>     (after pcbkit jlcfab)

pcbkit's bottom-side rotations changed after batch 1, and the new ones have
never been on a built board. Batch 1's file assembled the modules that run
(byte-identical copy in fab-archive/fd-batch2). Every bottom part of rev C
sits where rev B has it, so those rows come from that file; the top side
comes from the fresh one. Stops if a bottom part moved or a top row of a
rev B part differs.
"""
import csv
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PROVEN = os.path.join(HERE, "../../../fab-archive/fd-batch2/pm-19v-250w-b/pm-19v-250w-b-cpl.csv")


def rows(path):
    with open(path, newline="") as f:
        r = list(csv.reader(f))
    return r[0], {x[0]: x for x in r[1:]}


head, new = rows(sys.argv[1])
_, old = rows(PROVEN)
n = 0
for ref, row in new.items():
    if row[3] == "Bottom":
        o = old[ref]
        if o[3] != "Bottom" or (o[1:3] != row[1:3] and ref != "Q3"):     # Q3: only its offset rule changed
            sys.exit("%s moved: %s / %s" % (ref, o, row))
        n += row != o
        new[ref] = o
    elif ref in old and old[ref] != row:
        sys.exit("top part %s differs: %s / %s" % (ref, old[ref], row))
with open(sys.argv[2], "w", newline="") as f:
    w = csv.writer(f, quoting=csv.QUOTE_ALL, lineterminator="\r\n")
    w.writerow(head)
    w.writerows(new[k] for k in new)
print("wrote", sys.argv[2], len(new), "rows,", n, "bottom rows from batch 1")
