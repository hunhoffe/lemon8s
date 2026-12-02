# Lemonade's server for lemon8s: the binaries of Lemonade's own image, on Ubuntu with only what
# its llama.cpp backends use. Lemonade downloads llama.cpp, and ROCm for it, onto the models'
# volume, so neither is here.

FROM ghcr.io/lemonade-sdk/lemonade-server:v2026.48.3@sha256:2eafd3b82eb35cf49dd53be95b3edc7c8dd0120aef2748b60081ec9250a909ea AS lemonade

FROM docker.io/library/ubuntu:noble-20261110.1@sha256:562111b88caa79c71391c0c4d3c2114a7d5c35915c20561fd893cb1e07929e6b AS rootfs

COPY dpkg-excludes /etc/dpkg/dpkg.cfg.d/lemon8s-excludes

# The libraries Lemonade's image installs for its server and backends, without the compiler it
# adds for vLLM, its Vulkan tools, or the packages apt recommends. Lemonade runs sh for lscpu, which
# tells it the CPU backend works, and tar, unzip and xz to unpack backends; the chart's init
# container runs sh, curl, sed, grep and sha256sum. Of Mesa, Vulkan llama.cpp needs only RADV,
# AMD's driver. The packages purged after are ones nothing here runs, among them apt, so nothing in
# the image can install more.
RUN apt-get update && \
    DEBIAN_FRONTEND=noninteractive apt-get full-upgrade -y --no-install-recommends && \
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        libatomic1 \
        libdrm-amdgpu1 \
        libgomp1 \
        libreadline8t64 \
        libssl3t64 \
        libvulkan1 \
        mesa-vulkan-drivers \
        unzip \
        xz-utils && \
    useradd --system --uid 10001 --user-group --home-dir /var/lib/lemonade --no-create-home \
        --shell /usr/sbin/nologin lemonade && \
    install -d -o 10001 -g 10001 -m 0700 /var/lib/lemonade /run/lemonade && \
    dpkg --purge --force-remove-essential --force-depends \
        apt libapt-pkg6.0t64 gpgv ubuntu-keyring unminimize \
        bash login passwd mount e2fsprogs logsave \
        perl-base && \
    rm -rf /etc/apt /var/lib/apt /var/cache/apt /var/cache/debconf/*-old /var/log/* /usr/bin/su && \
    find / -xdev -type f -perm /6000 -exec chmod ug-s {} +

COPY --from=lemonade /opt/lemonade/lemond /opt/lemonade/lemonade /opt/lemonade/
COPY --from=lemonade /opt/lemonade/resources /opt/lemonade/resources

# One layer, so the base image's files purged above aren't still in an earlier one.
FROM scratch
COPY --from=rootfs / /

ENV PATH=/opt/lemonade:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    HOME=/var/lib/lemonade \
    XDG_RUNTIME_DIR=/run/lemonade

USER 10001:10001
WORKDIR /var/lib/lemonade
EXPOSE 13305
CMD ["lemond", "--host", "0.0.0.0"]
