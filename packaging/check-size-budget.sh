#!/bin/sh
# Fails when a built artifact is more than 10% larger than its recorded size in packaging/size-budget.json.
# Usage: packaging/check-size-budget.sh KEY FILE      (KEY is a key of the JSON file)
# To accept growth, change the recorded bytes in the same PR and give the new "reason" (one line).
set -eu
key=${1:?key}; file=${2:?file}
here=$(cd "$(dirname "$0")" && pwd)
line=$(grep "\"$key\"" "$here/size-budget.json") || { echo "size budget: no key $key" >&2; exit 2; }
bytes=$(printf '%s' "$line" | sed -n 's/.*"bytes": *\([0-9]*\).*/\1/p')
reason=$(printf '%s' "$line" | sed -n 's/.*"reason": *"\([^"]*\)".*/\1/p')
[ -n "$reason" ] || { echo "size budget: $key has no reason" >&2; exit 2; }
if [ -z "$bytes" ]; then echo "size budget: $key not recorded yet ($reason), skipped"; exit 0; fi
actual=$(wc -c < "$file")
limit=$((bytes + bytes / 10))
echo "size budget: $key $actual bytes (recorded $bytes, limit $limit)"
if [ "$actual" -gt "$limit" ]; then
  echo "size budget: $key grew more than 10%. Update packaging/size-budget.json with the new size and a one-line reason if this is intended." >&2
  exit 1
fi
