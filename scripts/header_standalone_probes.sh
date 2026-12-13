#!/usr/bin/env bash
# T72: standalone header probes, both compilers, both include orders for
# Vessel-touching pairs. Compile-only; any error fails the probe.
INC="$(cd "$(dirname "$0")/../crates/orbitersdk_shim/include" && pwd)"
combos=("Orbitersdk.h" "DrawAPI.h" "Vessel.h Orbitersdk.h" "Orbitersdk.h DrawAPI.h"
        "DrawAPI.h Vessel.h" "gcCoreAPI.h" "MFDAPI.h" "windows.h Orbitersdk.h"
        "Orbitersdk.h windows.h" "Orbitersdk.h gcCoreAPI.h" "gcCoreAPI.h Orbitersdk.h"
        "Vessel.h DrawAPI.h" "DrawAPI.h Orbitersdk.h Vessel.h")
fail=0
for combo in "${combos[@]}"; do
  : > /tmp/hdr_probe.cpp
  for h in $combo; do printf '#include "%s"\n' "$h" >> /tmp/hdr_probe.cpp; done
  echo 'int main(){return 0;}' >> /tmp/hdr_probe.cpp
  for cc in g++ clang++-14; do
    if ! $cc -fsyntax-only -std=c++14 -w -I "$INC" -x c++ /tmp/hdr_probe.cpp 2>/tmp/hdr_err.txt; then
      echo "FAIL $cc [$combo]:"; grep 'error:' /tmp/hdr_err.txt | head -3; fail=1
    fi
  done
done
[ $fail -eq 0 ] && echo ALL-PROBES-PASS || echo PROBES-FAILED
