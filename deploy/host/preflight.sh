#!/usr/bin/env bash
# Check, without changing anything, whether this host is ready to run lemon8s on its AMD GPU,
# and print the deviceGroups value to install the chart with. Needs no root.
#
# Usage: deploy/host/preflight.sh
# Exits 1 if a check fails, and 0 if every check passes or only warns.
set -euo pipefail

# Tests point these at a fake host.
root=${LEMON8S_HOST_ROOT:-}
kernel=${LEMON8S_KERNEL:-$(uname -r)}

failed=0
pass() { printf 'PASS  %s\n' "$*"; }
warn() { printf 'WARN  %s\n' "$*"; }
fail() {
  printf 'FAIL  %s\n' "$*"
  failed=1
}
info() { printf '      %s\n' "$*"; }

gib() { awk -v b="$1" 'BEGIN { printf "%.1f", b / 1073741824 }'; }

# The fix that exports CWSR sizes, which ROCm needs on gfx1151, is in 6.18.4 and some distro kernels.
kernel_at_least_6_18_4() {
  local major minor patch
  IFS=.- read -r major minor patch _ <<<"$kernel"
  patch=${patch%%[!0-9]*}
  ((major > 6 || (major == 6 && (minor > 18 || (minor == 18 && ${patch:-0} >= 4)))))
}

echo "lemon8s host preflight, kernel $kernel"
echo

gpu=""
for dev in "$root"/sys/class/drm/renderD*/device; do
  [ -r "$dev/vendor" ] || continue
  if [ "$(cat "$dev/vendor")" = 0x1002 ]; then
    gpu=$dev
    break
  fi
done
if [ -z "$gpu" ]; then
  fail "No AMD GPU under /sys/class/drm. Install lemon8s with --set devices=null --set backend=cpu to run on the CPU."
  exit 1
fi
pass "AMD GPU at $(basename "$(dirname "$gpu")")"

gfx=""
for props in "$root"/sys/class/kfd/kfd/topology/nodes/*/properties; do
  [ -r "$props" ] || continue
  version=$(awk '$1 == "gfx_target_version" { print $2 }' "$props")
  if [ -n "$version" ] && [ "$version" != 0 ]; then
    gfx=$props
    break
  fi
done
if [ -z "$gfx" ]; then
  warn "No GPU in the KFD topology, so ROCm can't use it. Vulkan may still work."
elif [ "$(awk '$1 == "gfx_target_version" { print $2 }' "$gfx")" = 110501 ]; then
  pass "Strix Halo (gfx1151)"
  if grep -q '^cwsr_size' "$gfx" && grep -q '^ctl_stack_size' "$gfx"; then
    pass "The kernel exports CWSR sizes, which ROCm needs on gfx1151"
  elif kernel_at_least_6_18_4; then
    warn "The kernel doesn't export CWSR sizes, so the ROCm backend can crash. Use backend=vulkan, or check for the AMDGPU DKMS module."
  else
    warn "Kernel $kernel lacks the CWSR fix, so the ROCm backend can crash. Use backend=vulkan, or update to 6.18.4 or later (Ubuntu 24.04: linux-oem-24.04)."
  fi
else
  warn "Not a Strix Halo (gfx_target_version $(awk '$1 == "gfx_target_version" { print $2 }' "$gfx")); lemon8s is only tested on Strix Halo."
fi

if [ -r "$root/sys/module/amdgpu/version" ]; then
  warn "amdgpu looks like the DKMS module, version $(cat "$root/sys/module/amdgpu/version"). On Strix Halo it conflicts with the kernel's own driver; AMD's Ryzen guide installs ROCm with --no-dkms."
fi

mem_kib=$(awk '$1 == "MemTotal:" { print $2 }' "$root/proc/meminfo")
mem=$((mem_kib * 1024))
info "System memory: $(gib "$mem") GiB"

if [ -r "$gpu/mem_info_vram_total" ]; then
  vram=$(cat "$gpu/mem_info_vram_total")
  if ((vram > 4 * 1073741824)); then
    warn "The BIOS reserves $(gib "$vram") GiB for the GPU alone. AMD recommends a small reservation, such as 0.5 GB, and a larger GPU limit (TTM) instead, so the CPU can use the rest."
  else
    pass "BIOS GPU reservation: $(gib "$vram") GiB"
  fi
fi

if [ -r "$root/sys/module/ttm/parameters/pages_limit" ]; then
  ttm=$(($(cat "$root/sys/module/ttm/parameters/pages_limit") * 4096))
  suggest=$((mem * 8 / 10 / 1073741824))
  if ((ttm * 10 < mem * 6)); then
    warn "The GPU may use only $(gib "$ttm") GiB of system memory (TTM), so large models won't load."
    info "Raise it with AMD's amd-ttm, then reboot: pipx install amd-debug-tools && amd-ttm --set $suggest"
  else
    pass "The GPU may use $(gib "$ttm") GiB of system memory (TTM)"
  fi
fi
if [ -r "$gpu/mem_info_gtt_total" ]; then
  info "GTT the driver reports: $(gib "$(cat "$gpu/mem_info_gtt_total")") GiB"
fi

render=$(basename "$(dirname "$gpu")")
group=""
if [ -e "$root/dev/dri/$render" ]; then
  group=$(stat -c %g "$root/dev/dri/$render")
  pass "/dev/dri/$render belongs to group $group"
else
  fail "/dev/dri/$render is missing"
fi
if [ -e "$root/dev/kfd" ]; then
  kfd_group=$(stat -c %g "$root/dev/kfd")
  if [ -n "$group" ] && [ "$kfd_group" != "$group" ]; then
    warn "/dev/kfd belongs to group $kfd_group, not $group; pass both in deviceGroups"
    group="$group,$kfd_group"
  else
    pass "/dev/kfd belongs to group $kfd_group"
  fi
else
  warn "/dev/kfd is missing, so ROCm can't use the GPU. Vulkan may still work."
fi

echo
if [ -n "$group" ]; then
  echo "Install lemon8s with: --set \"deviceGroups={$group}\""
fi
if ((failed)); then
  echo "Some checks failed; see above."
fi
exit "$failed"
