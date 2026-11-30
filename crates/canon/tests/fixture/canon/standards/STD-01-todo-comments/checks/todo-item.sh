#!/bin/sh
# STD-01 §R1: every TODO under src/ names a tracked item as TODO(<id>).
[ -d src ] || exit 0
todos=$(grep -rn 'TODO' src)
case $? in 0) ;; 1) exit 0 ;; *) exit 2 ;; esac
found=$(printf '%s\n' "$todos" | grep -v 'TODO([^)][^)]*)')
[ -z "$found" ] && exit 0
printf '%s\n' "$found" | while IFS=: read -r file line _; do
  printf 'STD-01 §R1 %s:%s: TODO names no tracked item\n' "$file" "$line"
done
exit 1
