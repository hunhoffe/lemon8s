# The lemonade container of a HostProcess Lemonade pod: runs lemond.exe on the CPU with its data in a directory on
# the node. It runs under Windows PowerShell 5.1, from the node's copy of this directory.
param(
    [Parameter(Mandatory)][string]$Data,
    [Parameter(Mandatory)][string]$Log,
    [string]$ExtraModels,
    [int]$CtxSize
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force (Split-Path $Log) | Out-Null
try {
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    "l8s: running as $me in session $((Get-Process -Id $PID).SessionId), with USERPROFILE '$env:USERPROFILE'" |
        Tee-Object -FilePath $Log -Append
    # A HostProcess container sees the host's files, so it reads the node's paths; the volume's mount shows only
    # whether this containerd maps a hostPath at its mountPath.
    "l8s: in $PWD, the mount at C:\lemonnetes holds lemond.exe: $(Test-Path C:\lemonnetes\lemonade\lemond.exe)" |
        Tee-Object -FilePath $Log -Append
    "l8s: SystemRoot '$env:SystemRoot', TEMP '$env:TEMP', $((Get-ChildItem env:).Count) environment variables" |
        Tee-Object -FilePath $Log -Append
    # lemond reads USERPROFILE for its default directories before it reads its arguments, and fails without it.
    if (-not $env:USERPROFILE) { $env:USERPROFILE = Join-Path $Data 'profile' }
    $config = Join-Path $Data 'config'
    New-Item -ItemType Directory -Force $config | Out-Null
    $settings = @{ models_dir = (Join-Path $Data 'hub'); llamacpp = @{ backend = 'cpu' } }
    if ($ExtraModels) { $settings.extra_models_dir = $ExtraModels }
    if ($CtxSize) { $settings.ctx_size = $CtxSize }
    $settings | ConvertTo-Json | Set-Content -Encoding Ascii (Join-Path $config 'config.json')
    # Under Stop, Windows PowerShell turns each line a native command writes to stderr into an error.
    $ErrorActionPreference = 'Continue'
    & (Join-Path (Split-Path $PSScriptRoot) 'lemonade\lemond.exe') (Join-Path $Data 'cache') $config --host 0.0.0.0 --port 13305 --no-broadcast 2>&1 |
        ForEach-Object { "$_" } | Tee-Object -FilePath $Log -Append
    $code = $LASTEXITCODE
    "l8s: lemond.exe exited $code" | Tee-Object -FilePath $Log -Append
    exit $code
} catch {
    "l8s: $_" | Tee-Object -FilePath $Log -Append
    exit 1
}
