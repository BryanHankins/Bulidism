#!/usr/bin/env bash
# Fails when the shipped wasm outgrows its budget, so size creep is a decision, not an accident.
#   scripts/check-wasm-size.sh web/pkg/bim_wasm_bg.wasm
# Budgets are for the wasm-bindgen output (what CI, the Docker images and browsers load): raw bytes
# and gzip -9 bytes (roughly what a gzip-serving host sends). When growth is intended, raise the
# numbers below in the same PR and say why in its description.
set -euo pipefail
# 2026-12-03: CI (stable Rust) 1,720,652 raw / 349,155 gzip; Docker images (Rust 1.90)
# 1,237,545 raw / 370,563 gzip. The toolchains compress differently, so both get headroom.
RAW_BUDGET=${WASM_RAW_BUDGET:-2000000}   # 2.0 MB
GZIP_BUDGET=${WASM_GZIP_BUDGET:-430000}  # 430 KB

wasm=${1:?usage: $0 <path to bim_wasm_bg.wasm>}
raw=$(stat -c%s "$wasm")
gz=$(gzip -9 -c "$wasm" | wc -c)
row() { printf '| %s | %s | %s | %s%% |\n' "$1" "$2" "$3" "$(( $2 * 100 / $3 ))"; }
table=$(printf '| wasm | bytes | budget | used |\n|---|---|---|---|\n'; row raw "$raw" "$RAW_BUDGET"; row gzip "$gz" "$GZIP_BUDGET")
echo "$table"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  { echo "### wasm size"; echo; echo "$table"; } >> "$GITHUB_STEP_SUMMARY"
fi
fail=0
if [ "$raw" -gt "$RAW_BUDGET" ]; then echo "::error::wasm is $raw bytes, over the $RAW_BUDGET budget"; fail=1; fi
if [ "$gz" -gt "$GZIP_BUDGET" ]; then echo "::error::gzipped wasm is $gz bytes, over the $GZIP_BUDGET budget"; fail=1; fi
if [ "$fail" = 1 ]; then
  echo "If the growth is intended, raise the budget in scripts/check-wasm-size.sh and say why in the PR."
fi
exit "$fail"
