#!/usr/bin/env bash
set -euo pipefail

fail=0

if [ -d crates/openmouse-ui/src/view ]; then
  while IFS= read -r f; do
    lines=$(wc -l < "$f")
    if [ "$lines" -gt 400 ]; then
      echo "GUARDRAIL FAIL: $f has $lines lines (max 400)" >&2
      fail=1
    fi
  done < <(find crates/openmouse-ui/src/view -name '*.rs')
fi

if grep -rn "openmouse_hid" crates/openmouse-ui/src/; then
  echo "GUARDRAIL FAIL: openmouse-ui must not import openmouse_hid directly" >&2
  fail=1
fi

if grep -rn "Select::new" crates/openmouse-ui/src/ >/dev/null 2>&1; then
  for f in $(grep -rl "Select::new" crates/openmouse-ui/src/); do
    if ! grep -q "current_label(" "$f"; then
      echo "GUARDRAIL FAIL: $f uses Select::new without .current_label(" >&2
      fail=1
    fi
  done
fi

exit "$fail"
