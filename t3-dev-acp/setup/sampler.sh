#!/bin/bash
# Records handroll process parentage, stdio fd types and TCP peers every 2s.
out=$1; devip=$(getent ahostsv4 dev.norisessions.com | awk '{print $1}' | sort -u | tr '\n' ' ')
echo "dev.norisessions.com resolves to: $devip" >> "$out"
while true; do
  for pid in $(pgrep -x nori-handroll); do
    ppid=$(awk '{print $4}' /proc/$pid/stat 2>/dev/null)
    pcomm=$(cat /proc/$ppid/comm 2>/dev/null)
    args=$(tr '\0' ' ' < /proc/$pid/cmdline 2>/dev/null | sed "s#$HOME#~#g")
    envsel=$(tr '\0' '\n' < /proc/$pid/environ 2>/dev/null | grep -E '^(NORI_CLOUD_TRANSPORT|NORI_SESSIONS_URL)=' | tr '\n' ' ')
    fd0=$(readlink /proc/$pid/fd/0 2>/dev/null | sed -E 's/[0-9]+/N/'); fd1=$(readlink /proc/$pid/fd/1 2>/dev/null | sed -E 's/[0-9]+/N/')
    tcp=$(ss -tnpH 2>/dev/null | grep "pid=$pid," | awk '{print $1" -> "$5}' | tr '\n' ';')
    echo "$(date -u +%H:%M:%S) pid=handroll parent=$pcomm args=[$args] env=[$envsel] stdin=$fd0 stdout=$fd1 tcp=[$tcp]"
  done >> "$out"
  sleep 2
done
