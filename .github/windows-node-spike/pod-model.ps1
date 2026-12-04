# The model init container of the HostProcess Lemonade pod: pulls the model with ORAS into a directory on the node,
# and checks it against its pin. It runs under Windows PowerShell 5.1, from the node's copy of this directory.
param(
    [Parameter(Mandatory)][string]$Models,
    [Parameter(Mandatory)][string]$Log
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force (Split-Path $Log) | Out-Null
try {
    # A HostProcess container sees the host's files, so it reads the node's paths; the volume's mount shows only
    # whether this containerd maps a hostPath at its mountPath.
    "l8s: in $PWD, CONTAINER_SANDBOX_MOUNT_POINT '$env:CONTAINER_SANDBOX_MOUNT_POINT', the mount at C:\lemonnetes holds oras.exe: $(Test-Path C:\lemonnetes\oras\oras.exe)" |
        Tee-Object -FilePath $Log -Append
    New-Item -ItemType Directory -Force $Models | Out-Null
    # Under Stop, Windows PowerShell turns each line a native command writes to stderr into an error.
    $ErrorActionPreference = 'Continue'
    & (Join-Path (Split-Path $PSScriptRoot) 'oras\oras.exe') pull --plain-http $env:MODEL_REF -o $Models 2>&1 |
        ForEach-Object { "$_" } | Tee-Object -FilePath $Log -Append
    $ErrorActionPreference = 'Stop'
    if ($LASTEXITCODE -ne 0) { throw "oras pull exited $LASTEXITCODE" }
    $hash = (Get-FileHash -Algorithm SHA256 (Join-Path $Models $env:MODEL_FILE)).Hash
    if ($hash -ne $env:MODEL_SHA256) { throw "$env:MODEL_FILE is $hash, not $env:MODEL_SHA256" }
    "l8s: pulled $env:MODEL_REF into $Models, SHA-256 $hash" | Tee-Object -FilePath $Log -Append
} catch {
    "l8s: $_" | Tee-Object -FilePath $Log -Append
    exit 1
}
