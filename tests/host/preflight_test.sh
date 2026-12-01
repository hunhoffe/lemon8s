#!/usr/bin/env bash
# Run deploy/host/preflight.sh against fake hosts and check what it reports.
set -euo pipefail

script=$(cd "$(dirname "$0")/../.." && pwd)/deploy/host/preflight.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
status=0

# A Strix Halo with 128 GB: $1 is the TTM limit in pages, $2 the BIOS reservation in bytes,
# $3 "cwsr" if the kernel exports CWSR sizes.
fake_host() {
  local host=$work/$RANDOM
  mkdir -p "$host/sys/class/drm/renderD128/device" "$host/sys/class/kfd/kfd/topology/nodes/0" \
    "$host/sys/class/kfd/kfd/topology/nodes/1" "$host/sys/module/ttm/parameters" "$host/proc" "$host/dev/dri"
  echo 0x1002 >"$host/sys/class/drm/renderD128/device/vendor"
  echo "$2" >"$host/sys/class/drm/renderD128/device/mem_info_vram_total"
  echo 66000000000 >"$host/sys/class/drm/renderD128/device/mem_info_gtt_total"
  echo "gfx_target_version 0" >"$host/sys/class/kfd/kfd/topology/nodes/0/properties"
  {
    echo "gfx_target_version 110501"
    if [ "${3:-}" = cwsr ]; then
      echo "cwsr_size 1234"
      echo "ctl_stack_size 5678"
    fi
  } >"$host/sys/class/kfd/kfd/topology/nodes/1/properties"
  echo "$1" >"$host/sys/module/ttm/parameters/pages_limit"
  echo "MemTotal:       130000000 kB" >"$host/proc/meminfo"
  touch "$host/dev/dri/renderD128" "$host/dev/kfd"
  echo "$host"
}

# $1 a name, $2 the expected exit code, $3 the host, $4 the kernel, then patterns the output must have.
expect() {
  local name=$1 want=$2 host=$3 kernel=$4 out got=0
  shift 4
  out=$(LEMON8S_HOST_ROOT=$host LEMON8S_KERNEL=$kernel "$script") || got=$?
  if [ "$got" != "$want" ]; then
    echo "not ok: $name exited $got, not $want"
    echo "$out"
    status=1
    return
  fi
  for pattern in "$@"; do
    if ! grep -qE -- "$pattern" <<<"$out"; then
      echo "not ok: $name: no line matches $pattern"
      echo "$out"
      status=1
      return
    fi
  done
  echo "ok: $name"
}

expect "a tuned host" 0 "$(fake_host 26214400 536870912 cwsr)" 6.18.4-200.fc43.x86_64 \
  '^PASS  Strix Halo' '^PASS  The kernel exports CWSR' '^PASS  The GPU may use 100.0 GiB' \
  '^PASS  BIOS GPU reservation: 0.5 GiB' 'deviceGroups=\{[0-9]+\}'
expect "default TTM and a large reservation" 0 "$(fake_host 8000000 68719476736 cwsr)" 6.18.4 \
  '^WARN  The GPU may use only 30.5 GiB' 'amd-ttm --set 99$' '^WARN  The BIOS reserves 64.0 GiB'
expect "an old kernel" 0 "$(fake_host 26214400 536870912)" 6.8.0-49-generic \
  '^WARN  Kernel 6.8.0-49-generic lacks the CWSR fix'
expect "a new kernel without CWSR" 0 "$(fake_host 26214400 536870912)" 6.19.1 \
  "^WARN  The kernel doesn't export CWSR"
empty=$work/empty
mkdir -p "$empty"
expect "no GPU" 1 "$empty" 6.18.4 '^FAIL  No AMD GPU'

exit "$status"
