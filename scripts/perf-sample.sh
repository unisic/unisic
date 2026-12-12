#!/bin/bash
# Per-thread CPU and wakeups of a running Unisic, plus its child processes,
# from /proc alone (no perf, no root). The numbers docs/dev/performance.md
# budgets are taken with this.
#   scripts/perf-sample.sh <pid> [seconds=60]
set -eu
P=$1; S=${2:-60}
# utime+stime from a stat line: fields counted after the ")" closing the task
# name, since a name such as "Thread (pooled)" holds spaces.
ticks() { sed 's/.*) //' "$1" | awk '{print $12+$13}'; }
# One row per task: id name ticks wakeups. Rows are matched by id, so a thread
# that starts or exits during the sample cannot shift the others.
threads() { for t in /proc/"$P"/task/*; do
    echo "${t##*/} $(tr ' ' _ < "$t"/comm) $(ticks "$t"/stat) $(awk '/^voluntary/{print $2}' "$t"/status)"
    done 2>/dev/null || true; }
children() { for c in $(pgrep -P "$P" || true); do
    echo "$c $(tr ' ' _ < /proc/"$c"/comm) $(ticks /proc/"$c"/stat)"; done 2>/dev/null || true; }
proc_ticks() { ticks /proc/"$P"/stat; }
A=$(mktemp -d); trap 'rm -rf "$A"' EXIT
hz=$(getconf CLK_TCK)
rss0=$(awk '/RssAnon/{print $2}' /proc/"$P"/status); p0=$(proc_ticks); threads > "$A"/t0; children > "$A"/c0
sleep "$S"
rss1=$(awk '/RssAnon/{print $2}' /proc/"$P"/status); p1=$(proc_ticks); threads > "$A"/t1; children > "$A"/c1
echo "pid $P over ${S}s: RssAnon ${rss0} -> ${rss1} kB, threads $(ls /proc/"$P"/task | wc -l), children $(wc -l < "$A"/c1)"
# A task absent at the start counts from zero; one gone at the end is dropped
# from the rows, while TOTAL cpu comes from the process-wide counters.
awk -v S="$S" -v HZ="$hz" -v PT="$((p1 - p0))" '
    # A task that exited between its reads leaves a short row: skip it, and
    # skip its id at the end too rather than count it from zero.
    FILENAME == ARGV[1] { if (NF == 4) { t0[$1] = $3; w0[$1] = $4 } else bad[$1] = 1; next }
    NF != 4 || ($1 in bad) { next }
    { dc = $3 - t0[$1]; dw = $4 - w0[$1]; w += dw
      if (dc > 0 || dw / S >= 1) printf "  %-18s cpu %5.1f%%  wakeups/s %6.1f\n", $2, 100*dc/HZ/S, dw/S }
    END { printf "  TOTAL              cpu %5.1f%%  wakeups/s %6.1f\n", 100*PT/HZ/S, w/S }' "$A"/t0 "$A"/t1
awk -v S="$S" -v HZ="$hz" '
    FILENAME == ARGV[1] { if (NF == 3) c0[$1] = $3; else bad[$1] = 1; next }
    NF != 3 || ($1 in bad) { next }
    { printf "  child %-12s cpu %5.1f%%\n", $2, 100*($3 - c0[$1])/HZ/S }' "$A"/c0 "$A"/c1
