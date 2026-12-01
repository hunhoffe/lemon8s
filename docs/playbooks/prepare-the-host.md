# Prepare a Strix Halo host

Before the README's [Try it](../../README.md#try-it) steps, check the host with the preflight script. It changes nothing and needs no root:

```bash
git clone https://github.com/lemonade-sdk/lemon8s && cd lemon8s
deploy/host/preflight.sh
```

It checks the GPU, the kernel, and how much of the system's memory the GPU may use, and ends with the `deviceGroups` value to install lemon8s with. It exits 1 only if a check fails, such as when the host has no AMD GPU.

## What it checks, and how to fix each

**The GPU may use only part of system memory.** By default the kernel lets the GPU use about half of it (the TTM limit), so a model larger than that doesn't load. Raise the limit with AMD's `amd-ttm`, which writes `/etc/modprobe.d/ttm.conf`, then reboot. The script suggests 80% of system memory:

```bash
pipx install amd-debug-tools
amd-ttm --set 99
sudo reboot
```

`amd-ttm --clear` undoes it. See AMD's [Strix Halo system optimization](https://rocm.docs.amd.com/en/latest/how-to/system-optimization/strixhalo.html).

**The BIOS reserves a lot of memory for the GPU.** Memory the BIOS reserves for the GPU is lost to the CPU, which also needs memory to load models. AMD recommends a small reservation, such as 0.5 GB, in the BIOS's UMA or VRAM setting, and a larger TTM limit instead.

**The kernel lacks the CWSR fix.** Without it, Lemonade's ROCm backend can crash on gfx1151. Vulkan works without it: install with `--set backend=vulkan`. Or update the kernel to 6.18.4 or later; on Ubuntu 24.04, `sudo apt install linux-oem-24.04`. Lemonade's [kernel page](https://lemonade-server.ai/gfx1151_linux.html) has the details.

**amdgpu looks like the DKMS module.** On Strix Halo, AMD's DKMS driver conflicts with the kernel's own. Remove it with `sudo apt remove --purge amdgpu-dkms`, reboot, and install ROCm, if you need it on the host, with `amdgpu-install --usecase=rocm --no-dkms`.

**`/dev/kfd` and the render device belong to different groups.** The script prints both in `deviceGroups`.
