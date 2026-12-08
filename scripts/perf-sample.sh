#!/bin/bash
# Per-thread CPU and wakeups of a running Unisic, plus its child processes,
# from /proc alone (no perf, no root). The numbers docs/dev/performance.md
# budgets are taken with this.
#   scripts/perf-sample.sh <pid> [seconds=60]
set -eu
P=$1; S=${2:-60}
threads() { for t in /proc/"$P"/task/*; do
    echo "$(tr ' ' _ < "$t"/comm) $(awk '{print $14+$15}' "$t"/stat) $(awk '/^voluntary/{print $2}' "$t"/status)"; done; }
children() { for c in $(pgrep -P "$P" || true); do
    echo "$(cat /proc/"$c"/comm) $(awk '{print $14+$15}' /proc/"$c"/stat)"; done; }
A=$(mktemp -d); trap 'rm -rf "$A"' EXIT
hz=$(getconf CLK_TCK)
rss0=$(awk '/RssAnon/{print $2}' /proc/"$P"/status); threads > "$A"/t0; children > "$A"/c0
sleep "$S"
rss1=$(awk '/RssAnon/{print $2}' /proc/"$P"/status); threads > "$A"/t1; children > "$A"/c1
echo "pid $P over ${S}s: RssAnon ${rss0} -> ${rss1} kB, threads $(ls /proc/"$P"/task | wc -l), children $(wc -l < "$A"/c1)"
paste "$A"/t0 "$A"/t1 | awk -v S="$S" -v HZ="$hz" '
    { c += $5-$2; w += $6-$3
      if ($5-$2 > 0 || ($6-$3)/S >= 1) printf "  %-18s cpu %5.1f%%  wakeups/s %6.1f\n", $1, 100*($5-$2)/HZ/S, ($6-$3)/S }
    END { printf "  TOTAL              cpu %5.1f%%  wakeups/s %6.1f\n", 100*c/HZ/S, w/S }'
paste "$A"/c0 "$A"/c1 | awk -v S="$S" -v HZ="$hz" 'NF==4 { printf "  child %-12s cpu %5.1f%%\n", $1, 100*($4-$2)/HZ/S }'
