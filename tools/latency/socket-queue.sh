#!/usr/bin/env bash
# Read-only sampler for the live latency budget (low-latency program, 2026-12-01).
#
# Question it answers: when the exchange -> our socket stage grows to ~1.2-1.4 s at the open
# and the close (2026-12-01 recording: lit prints p95 1.20 s at 09:30-09:35, 1.20 s at 15:59),
# are the bytes waiting in OUR kernel socket buffer (our reader thread is behind: fixable
# here) or not yet sent by Alpaca (upstream: not fixable here)?
#
# It reads the server container's /proc/<pid>/net/tcp (the container's own network namespace,
# readable without root) every INTERVAL seconds and prints, per sample, the receive queue of the
# Alpaca stream socket (bytes received by the kernel, not yet read by the server), plus the host
# CPU steal since the previous sample. Nothing is written, exec'd or restarted in the container.
#
# Run on the VPS around the open or the close, e.g.
#   bash socket-queue.sh 0.2 2026-12-02-open.csv   (Ctrl-C to stop)
# then compare rx_bytes with the recording's receive lag for the same seconds.
set -euo pipefail
INTERVAL=${1:-0.2}
OUT=${2:-/dev/stdout}
pid=$(docker inspect -f '{{.State.Pid}}' stockwatcher-server-1)
# stream.data.alpaca.markets, re-resolved: the remote address in /proc is hex, little-endian.
hexip() { printf '%02X%02X%02X%02X' $(echo "$1" | awk -F. '{print $4, $3, $2, $1}'); }
targets=""
for ip in $(getent ahostsv4 stream.data.alpaca.markets | awk '{print $1}' | sort -u); do
  targets="$targets $(hexip "$ip"):01BB"
done
read -r _ u n s i w q sq st _ < /proc/stat
prev_total=$((u + n + s + i + w + q + sq + st)); prev_steal=$st
echo "utc_ns,rx_bytes,tx_bytes,steal_pct" > "$OUT"
while :; do
  now=$(date +%s%N)
  rx=0; tx=0
  while read -r _ _ rem _ queues _; do
    for t in $targets; do
      if [ "$rem" = "$t" ]; then
        tx=$((tx + 16#${queues%%:*})); rx=$((rx + 16#${queues##*:}))
      fi
    done
  done < <(tail -n +2 "/proc/$pid/net/tcp")
  read -r _ u n s i w q sq st _ < /proc/stat
  total=$((u + n + s + i + w + q + sq + st))
  steal=$(awk -v a=$((st - prev_steal)) -v b=$((total - prev_total)) 'BEGIN{printf "%.1f", b ? 100*a/b : 0}')
  prev_total=$total; prev_steal=$st
  echo "$now,$rx,$tx,$steal" >> "$OUT"
  sleep "$INTERVAL"
done
