#!/bin/sh
# One envbb process at a time, 2 threads, niced (box is shared). Floor mode per tier.
cd "$(dirname "$0")"
B=./envbb/target/release/envbb
COMMON="--rho 0.02 --threads 2 --max-boxes 300000 --max-rounds 34 --init-nu 8 --init-g 8 --floor-only"
for F in $MOTO_FLOORS; do
  [ -f out/moto_F$F.json ] || nice -n 10 $B --g0 0.14737758229986592 --step 1 --floors $F --smax 49.92625 $COMMON --out out/moto_F$F > /dev/null 2>&1
done
for F in $IPHONE_FLOORS; do
  [ -f out/iphone_F$F.json ] || nice -n 10 $B --g0 17.7 --step 14.258 --floors $F --smax 1350 $COMMON --out out/iphone_F$F > /dev/null 2>&1
done
echo ALLDONE > out/run_all.done
