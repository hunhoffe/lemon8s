$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$env:WSL_UTF8 = '1'
$env:WSLENV = 'K3S_VERSION/u:K3S_SHA256/u:LEMONADE_IMAGE/u'

$NodeDir = 'C:\l8s\node'
# K3s puts its data under \var\lib\rancher\k3s on the drive it starts from, as K3s's own Windows CI relies on.
$K3sBin = Join-Path (Split-Path -Qualifier $env:GITHUB_WORKSPACE) 'var\lib\rancher\k3s\data\current\bin\k3s.exe'
$Distro = 'l8s'

function Add-SpikeResult {
    param(
        [Parameter(Mandatory)][string]$Check,
        [Parameter(Mandatory)][string]$Result,
        [string]$Detail
    )
    $cell = ($Detail -replace '\|', '\|' -replace '\s*\r?\n\s*', ' ').Trim()
    if ($cell.Length -gt 400) { $cell = $cell.Substring(0, 400) + '...' }
    "| $Check | $Result | $cell |" | Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'results.md')
}

function Add-SpikeEvidence {
    param(
        [Parameter(Mandatory)][string]$Title,
        [Parameter(Mandatory)][scriptblock]$Script
    )
    $text = try { . $Script 2>&1 | Out-String } catch { "$_" }
    $global:LASTEXITCODE = 0
    @("<details><summary>$Title</summary>", '', '```text', $text.TrimEnd(), '```', '', '</details>', '') |
        Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'evidence.md')
}

function Write-SpikeSummary {
    param([Parameter(Mandatory)][string]$Title)
    $lines = @(
        "### $Title", '',
        "Runner image $env:ImageOS $env:ImageVersion. A check after a FAIL didn't run.", '',
        '| Check | Result | Detail |', '| --- | --- | --- |'
    )
    foreach ($file in 'results.md', 'evidence.md') {
        $path = Join-Path $env:RUNNER_TEMP $file
        if (Test-Path $path) { $lines += Get-Content $path }
        $lines += ''
    }
    $lines | Add-Content -Encoding utf8 $env:GITHUB_STEP_SUMMARY
}

function Invoke-SpikeCheck {
    <#
    .SYNOPSIS
    Runs one check in the caller's scope and records PASS or FAIL, with the check's last output line as the detail.
    #>
    param(
        [Parameter(Mandatory)][string]$Check,
        [Parameter(Mandatory)][scriptblock]$Script,
        [switch]$NonFatal
    )
    try {
        $output = @(. $Script)
        $output | Out-Host
        Add-SpikeResult -Check $Check -Result PASS -Detail ($output | Select-Object -Last 1 | Out-String)
    } catch {
        Add-SpikeResult -Check $Check -Result ($NonFatal ? 'FAIL, recorded' : 'FAIL') -Detail "$_"
        if (-not $NonFatal) { throw }
        Write-Warning "$Check`: $_"
    }
    # The runner fails a pwsh step whose last native command failed, and the check has already judged it.
    $global:LASTEXITCODE = 0
}

function Invoke-Checked {
    # Runs a native command with any pipeline input as its stdin, and throws if it fails.
    $file, $rest = $args
    $output = $input | & $file @rest
    if ($LASTEXITCODE -ne 0) { throw "$file $rest exited $LASTEXITCODE`: $($output | Select-Object -Last 20 | Out-String)" }
    $output
}

function Get-Pinned {
    param(
        [Parameter(Mandatory)][string]$Uri,
        [Parameter(Mandatory)][string]$Sha256,
        [Parameter(Mandatory)][string]$OutFile
    )
    New-Item -ItemType Directory -Force (Split-Path $OutFile) | Out-Null
    Invoke-WebRequest -Uri $Uri -OutFile $OutFile -MaximumRetryCount 3 -RetryIntervalSec 5
    $hash = (Get-FileHash -Algorithm SHA256 $OutFile).Hash
    if ($hash -ne $Sha256) { throw "$Uri is $hash, not $Sha256" }
}

function Wait-Http {
    param(
        [Parameter(Mandatory)][string]$Uri,
        [Parameter(Mandatory)][int]$Seconds
    )
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ($true) {
        try {
            Invoke-WebRequest -Uri $Uri -TimeoutSec 5 | Out-Null
            return
        } catch {
            if ((Get-Date) -gt $deadline) { throw "$Uri didn't answer in ${Seconds}s: $_" }
            Start-Sleep -Seconds 2
        }
    }
}

function Install-NodePayload {
    <#
    .SYNOPSIS
    Puts Lemonade's embeddable build and ORAS, each checked against its pin, where the HostProcess pod's hostPath reads them.
    #>
    $zip = Join-Path $env:RUNNER_TEMP 'lemonade.zip'
    Get-Pinned -Uri "https://github.com/lemonade-sdk/lemonade/releases/download/v$env:LEMONADE_VERSION/lemonade-embeddable-$env:LEMONADE_VERSION-windows-x64.zip" `
        -Sha256 $env:LEMONADE_ZIP_SHA256 -OutFile $zip
    $unpacked = Join-Path $env:RUNNER_TEMP 'lemonade'
    Expand-Archive -Path $zip -DestinationPath $unpacked -Force
    New-Item -ItemType Directory -Force $NodeDir | Out-Null
    Move-Item (Join-Path $unpacked "lemonade-embeddable-$env:LEMONADE_VERSION-windows-x64") (Join-Path $NodeDir 'lemonade')

    $oras = Join-Path $env:RUNNER_TEMP 'oras.zip'
    Get-Pinned -Uri "https://github.com/oras-project/oras/releases/download/v$env:ORAS_VERSION/oras_$($env:ORAS_VERSION)_windows_amd64.zip" `
        -Sha256 $env:ORAS_ZIP_SHA256 -OutFile $oras
    Expand-Archive -Path $oras -DestinationPath (Join-Path $NodeDir 'oras') -Force
    "lemond $(& (Join-Path $NodeDir 'lemonade\lemond.exe') --version), $(& (Join-Path $NodeDir 'oras\oras.exe') version | Select-Object -First 1)"
}

function Start-ModelRegistry {
    <#
    .SYNOPSIS
    Starts zot on 127.0.0.1:5000 and pushes the pinned model to it with ORAS, as the several-hosts proposal packs models.
    #>
    $dir = 'C:\l8s\zot'
    $zot = Join-Path $dir 'zot.exe'
    Get-Pinned -Uri "https://github.com/project-zot/zot/releases/download/$env:ZOT_VERSION/zot-windows-amd64-minimal.exe" `
        -Sha256 $env:ZOT_SHA256 -OutFile $zot
    $config = Join-Path $dir 'config.json'
    @{
        distSpecVersion = '1.1.1'
        storage = @{ rootDirectory = (Join-Path $dir 'storage') }
        http = @{ address = '127.0.0.1'; port = '5000' }
        log = @{ level = 'info' }
    } | ConvertTo-Json | Set-Content -Encoding utf8NoBOM $config
    Start-Process -FilePath $zot -ArgumentList 'serve', $config -NoNewWindow `
        -RedirectStandardOutput (Join-Path $env:RUNNER_TEMP 'zot.out.log') -RedirectStandardError (Join-Path $env:RUNNER_TEMP 'zot.log')
    Wait-Http -Uri 'http://127.0.0.1:5000/v2/' -Seconds 60

    $push = 'C:\l8s\push'
    Get-Pinned -Uri $env:MODEL_URL -Sha256 $env:MODEL_SHA256 -OutFile (Join-Path $push $env:MODEL_FILE)
    # ORAS names the layer after the path it's given, so it pushes from the file's own directory.
    Push-Location $push
    try {
        Invoke-Checked (Join-Path $NodeDir 'oras\oras.exe') push --plain-http $env:MODEL_REF $env:MODEL_FILE
    } finally {
        Pop-Location
    }
}

function Get-LemonadeManifest {
    <#
    .SYNOPSIS
    Returns lemonade-hostprocess.yaml with its ${...} values filled in from the job's environment.
    #>
    $yaml = Get-Content -Raw (Join-Path $PSScriptRoot 'lemonade-hostprocess.yaml')
    foreach ($name in 'HOSTPROCESS_IMAGE', 'MODEL_REF', 'MODEL_FILE', 'MODEL_SHA256') {
        $yaml = $yaml.Replace("`${$name}", [Environment]::GetEnvironmentVariable($name))
    }
    $yaml
}

function Get-ChatBody {
    param([Parameter(Mandatory)][string]$Model)
    @{
        model = $Model
        messages = @(@{ role = 'user'; content = 'What is 7 times 6? Answer with the number only.' })
        temperature = 0
        max_tokens = 32
        enable_thinking = $false
    } | ConvertTo-Json -Depth 5 -Compress
}

function Assert-Answer {
    param([Parameter(Mandatory)][object]$Response)
    $content = $Response.choices[0].message.content
    if ($content -notmatch '\b42\b') { throw "expected 42, got: $($Response | ConvertTo-Json -Depth 10 -Compress)" }
    "answered '$($content.Trim())'"
}

function Install-WslDistro {
    <#
    .SYNOPSIS
    Imports the pinned Ubuntu rootfs as a WSL2 distro and installs wsl.sh and K3s's pinned Linux binary in it.
    #>
    $dir = 'C:\l8s\wsl'
    $rootfs = Join-Path $dir 'rootfs.tar.gz'
    Get-Pinned -Uri $env:UBUNTU_WSL_URL -Sha256 $env:UBUNTU_WSL_SHA256 -OutFile $rootfs
    Invoke-Checked wsl.exe --import $Distro (Join-Path $dir $Distro) $rootfs --version 2
    # Windows checks the script out with CRLF, which bash rejects.
    $script = Join-Path $dir 'wsl.sh'
    [IO.File]::WriteAllText($script, ((Get-Content -Raw (Join-Path $PSScriptRoot 'wsl.sh')) -replace "`r`n", "`n"))
    $source = Invoke-Checked wsl.exe -d $Distro -u root -e wslpath -a $script
    Invoke-Checked wsl.exe -d $Distro -u root -e install -m 0755 $source /usr/local/bin/l8s-spike
    Invoke-Checked wsl.exe -d $Distro -u root -e l8s-spike install
    "$(wsl.exe --version | Select-Object -First 1); kernel $(Invoke-Checked wsl.exe -d $Distro -e uname -r)"
}

function Start-WslServer {
    <#
    .SYNOPSIS
    Starts the K3s server in the WSL2 distro under a wsl.exe that lives as long as it does, and waits for its node.
    #>
    $addresses = (Invoke-Checked wsl.exe -d $Distro -u root -e hostname -I) -split '\s+'
    $wslIp = $addresses[0]
    $hostIp = ((Invoke-Checked wsl.exe -d $Distro -u root -e ip -4 route show default) -split '\s+')[2]
    "WSL_IP=$wslIp", "WINDOWS_IP=$hostIp" | Add-Content -Encoding utf8 $env:GITHUB_ENV
    Start-Process -FilePath wsl.exe -ArgumentList '-d', $Distro, '-u', 'root', '-e', 'l8s-spike', 'server', $wslIp -WindowStyle Hidden
    Invoke-Checked wsl.exe -d $Distro -u root -e l8s-spike wait-node kubernetes.io/os=linux 300
    Invoke-Checked wsl.exe -d $Distro -u root -e k3s kubectl wait --for=condition=Ready node -l kubernetes.io/os=linux --timeout=5m
    "server at ${wslIp}:6443; Windows at $hostIp from WSL"
}

Export-ModuleMember -Function * -Variable NodeDir, K3sBin, Distro
