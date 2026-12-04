$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$env:WSL_UTF8 = '1'
$env:WSLENV = 'K3S_VERSION/u:K3S_SHA256/u:LEMONADE_IMAGE/u'

$NodeDir = 'C:\l8s\node'
# K3s puts its data under \var\lib\rancher\k3s, and its kubeconfig under \etc\rancher\k3s, on the drive it starts
# from, as K3s's own Windows CI relies on.
$K3sBin = Join-Path (Split-Path -Qualifier $env:GITHUB_WORKSPACE) 'var\lib\rancher\k3s\data\current\bin\k3s.exe'
$Kubeconfig = Join-Path (Split-Path -Qualifier $env:GITHUB_WORKSPACE) 'etc\rancher\k3s\k3s.yaml'
$Distro = 'l8s'

# What never reaches the summary or the annotations, which anyone can read. A line with a Docker config's auths, as
# Rancher Desktop's logs hold, or a PEM block goes whole. Elsewhere, the value after a credential's name goes: a
# token, password, secret, or API key given with = or :, as a flag, or as a Bearer or Basic header, so a line that
# only names one, such as "Node password rejected", stays.
$CredentialLine = '(?i)"auths"|"auth"\s*:|docker config|private key|-----BEGIN'
$CredentialValues = @(
    '(?i)((?:token|password|passwd|secret|api[-_]?key)["'']?\s*[:=]\s*["'']?)[^\s"'',;}]+'
    # An Authorization header's value is its scheme and its credential, so all of it goes.
    '(?i)(authorization["'']?\s*[:=]\s*).*$'
    '(?i)(--(?:[a-z-]*token|password|secret|api-key)[\s=]+)\S+'
    '(?i)((?:bearer|basic)\s+)[A-Za-z0-9._~+/=-]+'
)
# A line worth reading first when something failed.
$DiagnosticLine = '(?i)error|fail|denied|refused|unable|cannot|can''t|couldn''t|not found|no such|timed? ?out|deadline|backoff|crashloop|invalid|forbidden|unauthorized|panic|fatal|exited|warning|not ready|pending|rejected'

function Protect-SpikeText {
    param([AllowEmptyString()][string]$Text)
    $kept = foreach ($line in $Text -split '\r?\n') {
        if ($line -match $CredentialLine) {
            '[a line that could hold a credential, withheld]'
        } else {
            foreach ($pattern in $CredentialValues) { $line = $line -replace $pattern, '$1[withheld]' }
            $line
        }
    }
    $kept -join "`n"
}

function Add-SpikeResult {
    param(
        [Parameter(Mandatory)][string]$Check,
        [Parameter(Mandatory)][string]$Result,
        [string]$Detail
    )
    $Detail = Protect-SpikeText $Detail
    $cell = ($Detail -replace '\|', '\|' -replace '\s*\r?\n\s*', ' ').Trim()
    if ($cell.Length -gt 400) { $cell = $cell.Substring(0, 400) + '...' }
    "| $Check | $Result | $cell |" | Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'results.md')
    @{ check = $Check; result = $Result; detail = $Detail } | ConvertTo-Json -Compress |
        Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'results.jsonl')
}

function Add-SpikeEvidence {
    <#
    .SYNOPSIS
    Records what $Script prints as evidence, or, when $Exists finds nothing to read, one line saying the job never
    reached it, rather than the error from reading something that isn't there.

    .DESCRIPTION
    -Informational evidence, such as system-info, is a notice even when it holds words like "error".
    #>
    param(
        [Parameter(Mandatory)][string]$Title,
        [Parameter(Mandatory)][scriptblock]$Script,
        [scriptblock]$Exists,
        [switch]$Informational
    )
    $reached = -not $Exists -or [bool]$(try { . $Exists 2>$null } catch { $false })
    $text = if ($reached) {
        $raw = try { . $Script 2>&1 | Out-String } catch { "$_" }
        (Protect-SpikeText $raw).TrimEnd()
    } else {
        'not reached'
    }
    # GitHub drops an annotation with an empty message, and an empty log is itself a finding.
    if (-not $text) { $text = '(printed nothing)' }
    $global:LASTEXITCODE = 0
    $markdown = if ($reached) { @("<details><summary>$Title</summary>", '', '```text', $text, '```', '', '</details>', '') } else { @("$($Title): not reached", '') }
    $markdown | Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'evidence.md')
    @{ title = $Title; text = $text; reached = $reached; informational = [bool]$Informational } | ConvertTo-Json -Compress |
        Add-Content -Encoding utf8 (Join-Path $env:RUNNER_TEMP 'evidence.jsonl')
}

function Test-SpikeDistro {
    # wsl.exe -l -q lists the distros' names; without WSL_UTF8 it prints them in UTF-16.
    [bool](@(wsl.exe -l -q 2>$null) | Where-Object { $_.Trim([char]0, ' ') -eq $Distro })
}

function Write-SpikeAnnotation {
    <#
    .SYNOPSIS
    Prints a workflow command that annotates the run, which the run's page shows to anyone, signed in or not.
    #>
    param(
        [Parameter(Mandatory)][ValidateSet('error', 'warning', 'notice')][string]$Kind,
        [Parameter(Mandatory)][string]$Title,
        [AllowEmptyString()][string]$Message
    )
    if ($Title.Length -gt 200) { $Title = $Title.Substring(0, 200) }
    if ($Message.Length -gt 3500) { $Message = $Message.Substring(0, 3500) + "`n[cut]" }
    $data = $Message.Replace('%', '%25').Replace("`r", '%0D').Replace("`n", '%0A')
    $property = $Title.Replace('%', '%25').Replace("`r", '%0D').Replace("`n", '%0A').Replace(':', '%3A').Replace(',', '%2C')
    [Console]::Out.WriteLine("::$Kind title=$property::$data")
}

function Format-Diagnostic {
    <#
    .SYNOPSIS
    Shortens a log to about $Budget characters: its last lines that look like a failure first, within half the
    budget, each once with how often it repeated, then its last lines.
    #>
    param(
        [AllowEmptyString()][string]$Text,
        [int]$Budget = 3000,
        [switch]$TailOnly
    )
    $lines = @($Text -split '\r?\n' | Where-Object { $_.Trim() } | ForEach-Object { if ($_.Length -gt 300) { $_.Substring(0, 300) + '...' } else { $_ } })
    $head = @()
    if (-not $TailOnly) {
        # The same message at another time is one finding: logrus's time="...", klog's "E1204 18:55:25.959520 658 ",
        # and WinSW's "2026-12-04 18:28:27,541 " prefixes don't count.
        $seen = [ordered]@{}
        foreach ($line in $lines | Where-Object { $_ -match $DiagnosticLine }) {
            $message = $line -replace '^time="[^"]*"\s*', '' -replace '^[IWEF]\d{4} [\d:.]+\s+\d+\s+', '' -replace '^\d{4}-\d{2}-\d{2}[ T][\d:.,Z]+\s*', ''
            # Moving a repeat to the end keeps the findings in the order of their latest occurrence.
            $count = 0
            if ($seen.Contains($message)) {
                $count = $seen[$message].count
                $seen.Remove($message)
            }
            $seen[$message] = @{ line = $line; count = $count + 1 }
        }
        $found = @($seen.Values | ForEach-Object { if ($_.count -gt 1) { "$($_.line) (x$($_.count))" } else { $_.line } })
        $kept = [Collections.Generic.List[string]]::new()
        $left = [int]($Budget / 2)
        for ($i = $found.Count - 1; $i -ge 0 -and $left -gt $found[$i].Length; $i--) {
            $kept.Insert(0, $found[$i])
            $left -= $found[$i].Length + 1
        }
        if ($kept.Count) { $head = @('Lines that look like a failure, the latest of each:') + $kept + @('', 'Last lines:') }
    }
    $left = $Budget - ($head -join "`n").Length
    $tail = [Collections.Generic.List[string]]::new()
    for ($i = $lines.Count - 1; $i -ge 0 -and $left -gt $lines[$i].Length; $i--) {
        $tail.Insert(0, $lines[$i])
        $left -= $lines[$i].Length + 1
    }
    (@($head) + $tail) -join "`n"
}

function Write-SpikeSummary {
    <#
    .SYNOPSIS
    Writes the job's checks and evidence to its summary, and as annotations: each failed check as an error, the
    evidence with failure-like lines as warnings, most of them first, the rest as notices, and the passed checks as
    one notice. GitHub keeps 10 of each kind per step.
    #>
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

    $short = ($Title -split ',')[0]
    $results = @(Get-Content -ErrorAction SilentlyContinue (Join-Path $env:RUNNER_TEMP 'results.jsonl') | ForEach-Object { $_ | ConvertFrom-Json })
    foreach ($failed in @($results | Where-Object result -Like 'FAIL*') | Select-Object -First 10) {
        Write-SpikeAnnotation -Kind error -Title "$short [$env:RUNNER_LABEL] $($failed.result): $($failed.check)" -Message (Format-Diagnostic $failed.detail)
    }
    $recorded = @(Get-Content -ErrorAction SilentlyContinue (Join-Path $env:RUNNER_TEMP 'evidence.jsonl') | ForEach-Object { $_ | ConvertFrom-Json })
    $evidence = $recorded | Where-Object reached |
        ForEach-Object {
            $failures = if ($_.informational) { 0 } else { @($_.text -split '\r?\n' | Where-Object { $_ -match $DiagnosticLine }).Count }
            [pscustomobject]@{ Title = $_.title; Text = $_.text; Failures = $failures }
        } |
        Sort-Object -Property Failures -Descending -Stable
    foreach ($kind in 'warning', 'notice') {
        $chosen = @($evidence | Where-Object { ($_.Failures -gt 0) -eq ($kind -eq 'warning') }) | Select-Object -First ($kind -eq 'notice' ? 8 : 10)
        foreach ($block in $chosen) {
            Write-SpikeAnnotation -Kind $kind -Title "$short [$env:RUNNER_LABEL]: $($block.Title)" -Message (Format-Diagnostic $block.Text -TailOnly:($kind -eq 'notice'))
        }
    }
    # One notice for them all keeps the step within GitHub's 10 notices.
    $unreached = @($recorded | Where-Object { -not $_.reached })
    if ($unreached) {
        Write-SpikeAnnotation -Kind notice -Title "$short [$env:RUNNER_LABEL]: $($unreached.Count) evidence blocks not reached" `
            -Message (($unreached | ForEach-Object { "$($_.title): not reached" }) -join "`n")
    }
    $passed = @($results | Where-Object result -EQ PASS)
    if ($passed) {
        Write-SpikeAnnotation -Kind notice -Title "$short [$env:RUNNER_LABEL]: $($passed.Count) of $($results.Count) checks passed" `
            -Message (($passed | ForEach-Object { "PASS $($_.check): $(($_.detail -replace '\s+', ' ').Trim())" }) -join "`n")
    }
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
        if (-not $NonFatal) { throw (Protect-SpikeText "$_") }
        Write-Warning "$Check`: $(Protect-SpikeText "$_")"
    }
    # The runner fails a pwsh step whose last native command failed, and the check has already judged it.
    $global:LASTEXITCODE = 0
}

function Invoke-Checked {
    # Runs a native command with any pipeline input as its stdin, and throws if it fails.
    $file = $args[0]
    $rest = @($args | Select-Object -Skip 1)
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

function Install-SpikeService {
    <#
    .SYNOPSIS
    Runs $Executable as a Windows service through WinSW, since K3s has no service mode of its own (k3s-io/k3s#9298),
    and starts it. A process a step starts doesn't outlive the step; a service does.

    .DESCRIPTION
    The service's stdout and stderr go to $env:RUNNER_TEMP\<Name>.out.log and <Name>.err.log, and WinSW's own record
    of the process, with its exit code, to <Name>.wrapper.log. It runs as LocalSystem, in the workspace, so K3s keeps
    its data and kubeconfig on the workspace's drive.
    #>
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Executable,
        [string[]]$Arguments
    )
    $dir = Join-Path 'C:\l8s\services' $Name
    $wrapper = Join-Path $dir "$Name.exe"
    Get-Pinned -Uri "https://github.com/winsw/winsw/releases/download/$env:WINSW_VERSION/WinSW-x64.exe" -Sha256 $env:WINSW_SHA256 -OutFile $wrapper
    $quoted = foreach ($argument in $Arguments) { if ($argument -match '\s') { "`"$argument`"" } else { $argument } }
    $xml = [Security.SecurityElement]
    @(
        '<service>'
        "  <id>$Name</id>"
        "  <name>$Name</name>"
        "  <description>The Windows node spike's $Name</description>"
        "  <executable>$($xml::Escape($Executable))</executable>"
        "  <arguments>$($xml::Escape($quoted -join ' '))</arguments>"
        "  <workingdirectory>$($xml::Escape($env:GITHUB_WORKSPACE))</workingdirectory>"
        "  <logpath>$($xml::Escape($env:RUNNER_TEMP))</logpath>"
        '  <log mode="append"/>'
        '  <onfailure action="none"/>'
        '  <stoptimeout>15 sec</stoptimeout>'
        '</service>'
    ) | Set-Content -Encoding utf8NoBOM (Join-Path $dir "$Name.xml")
    Invoke-Checked $wrapper install | Out-Null
    Invoke-Checked $wrapper start | Out-Null
    # WinSW's start returns once the service control manager has launched WinSW, which reports Running only after
    # it has started the wrapped process.
    $deadline = (Get-Date).AddSeconds(120)
    while ((Assert-SpikeService $Name) -ne "the $Name service is Running") {
        if ((Get-Date) -gt $deadline) { throw (Get-SpikeServiceFailure $Name 'still StartPending after 120 s') }
        Start-Sleep -Seconds 1
    }
    "the $Name service is Running"
}

function Get-SpikeServiceFailure {
    # Why the service isn't up, with WinSW's record, which holds the exit code, and its last lines.
    param(
        [Parameter(Mandatory)][string]$Name,
        [Parameter(Mandatory)][string]$Why
    )
    $record = Get-Content -Tail 10 -ErrorAction SilentlyContinue (Join-Path $env:RUNNER_TEMP "$Name.wrapper.log")
    $written = Get-Content -Tail 30 -ErrorAction SilentlyContinue (Join-Path $env:RUNNER_TEMP "$Name.err.log")
    (@("the $Name service is $Why", 'WinSW:') + $record + @('Its last lines:') + $written) -join "`n"
}

function Assert-SpikeService {
    <#
    .SYNOPSIS
    Throws, with WinSW's record and the last lines the service wrote, if the service isn't installed or has stopped;
    Running and StartPending both pass.
    #>
    param([Parameter(Mandatory)][string]$Name)
    $status = (Get-Service -Name $Name -ErrorAction SilentlyContinue).Status
    if (-not $status) { throw (Get-SpikeServiceFailure $Name 'not installed') }
    if ($status -notin 'Running', 'StartPending') { throw (Get-SpikeServiceFailure $Name $status) }
    "the $Name service is $status"
}

function Add-SpikeNodeLogEvidence {
    <#
    .SYNOPSIS
    Records the logs the HostProcess pods write on the node, and the files kubelet keeps for their logs, to set
    beside what kubectl logs returns.
    #>
    Add-SpikeEvidence "The pods' logs on the node, under $NodeDir\logs" -Exists { Test-Path (Join-Path $NodeDir 'logs') } {
        foreach ($file in Get-ChildItem (Join-Path $NodeDir 'logs') -Filter *.log) {
            "== $($file.Name)"
            Get-Content -Tail 60 $file.FullName
        }
    }
    Add-SpikeEvidence "Kubelet's files for pod logs" -Informational {
        $roots = @('C:\var\log\pods', (Join-Path (Split-Path -Qualifier $env:GITHUB_WORKSPACE) 'var\log\pods')) | Select-Object -Unique
        foreach ($root in $roots) {
            if (Test-Path $root) {
                Get-ChildItem -Recurse -File $root | ForEach-Object { "$($_.FullName)  $($_.Length) bytes" }
            } else {
                "No $root."
            }
        }
    }
}

function Add-SpikeServiceEvidence {
    param(
        [Parameter(Mandatory)][string]$Name,
        [int]$Tail = 150
    )
    Add-SpikeEvidence "The $Name service: its status, WinSW's record, and its last $Tail lines" -Exists { Get-Service -Name $Name -ErrorAction SilentlyContinue } {
        "Status: $((Get-Service -Name $Name).Status)"
        foreach ($log in @{ name = "$Name.wrapper.log"; lines = 20 }, @{ name = "$Name.err.log"; lines = $Tail }) {
            $path = Join-Path $env:RUNNER_TEMP $log.name
            if (Test-Path $path) { Get-Content -Tail $log.lines $path } else { "No $($log.name) yet." }
        }
    }
}

function Install-Lemonade {
    <#
    .SYNOPSIS
    Puts Lemonade's embeddable build, checked against its pin, and the pods' scripts where the HostProcess pods' hostPath
    reads them.
    #>
    New-Item -ItemType Directory -Force (Join-Path $NodeDir 'scripts') | Out-Null
    Copy-Item (Join-Path $PSScriptRoot 'pod-*.ps1') (Join-Path $NodeDir 'scripts')
    $zip = Join-Path $env:RUNNER_TEMP 'lemonade.zip'
    Get-Pinned -Uri "https://github.com/lemonade-sdk/lemonade/releases/download/v$env:LEMONADE_VERSION/lemonade-embeddable-$env:LEMONADE_VERSION-windows-x64.zip" `
        -Sha256 $env:LEMONADE_ZIP_SHA256 -OutFile $zip
    $unpacked = Join-Path $env:RUNNER_TEMP 'lemonade'
    Expand-Archive -Path $zip -DestinationPath $unpacked -Force
    New-Item -ItemType Directory -Force $NodeDir | Out-Null
    Move-Item (Join-Path $unpacked "lemonade-embeddable-$env:LEMONADE_VERSION-windows-x64") (Join-Path $NodeDir 'lemonade')
    & (Join-Path $NodeDir 'lemonade\lemond.exe') --version
}

function Install-Oras {
    $zip = Join-Path $env:RUNNER_TEMP 'oras.zip'
    Get-Pinned -Uri "https://github.com/oras-project/oras/releases/download/v$env:ORAS_VERSION/oras_$($env:ORAS_VERSION)_windows_amd64.zip" `
        -Sha256 $env:ORAS_ZIP_SHA256 -OutFile $zip
    Expand-Archive -Path $zip -DestinationPath (Join-Path $NodeDir 'oras') -Force
    & (Join-Path $NodeDir 'oras\oras.exe') version | Select-Object -First 1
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
    Install-SpikeService -Name zot -Executable $zot -Arguments 'serve', $config | Out-Null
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

function Get-SpikeManifest {
    <#
    .SYNOPSIS
    Returns one of this directory's manifests with each ${NAME} in it replaced by that environment variable.
    #>
    param([Parameter(Mandatory)][string]$Name)
    $yaml = Get-Content -Raw (Join-Path $PSScriptRoot $Name)
    foreach ($match in [regex]::Matches($yaml, '\$\{([A-Z0-9_]+)\}')) {
        $value = [Environment]::GetEnvironmentVariable($match.Groups[1].Value)
        if (-not $value) { throw "$Name needs $($match.Groups[1].Value), which is unset" }
        $yaml = $yaml.Replace($match.Value, $value)
    }
    $yaml
}

function New-GatewayCertificate {
    <#
    .SYNOPSIS
    Writes a self-signed ECDSA P-256 certificate and key for the gateway, as the chart's own TLS makes one,
    with the certificate itself as ca.crt, the one apps trust.
    #>
    param(
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)][string[]]$IpAddresses
    )
    $key = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve+NamedCurves]::nistP256)
    $request = [Security.Cryptography.X509Certificates.CertificateRequest]::new(
        'CN=lemonade.lemonade.svc', $key, [Security.Cryptography.HashAlgorithmName]::SHA256)
    $names = [Security.Cryptography.X509Certificates.SubjectAlternativeNameBuilder]::new()
    foreach ($name in 'lemonade', 'lemonade.lemonade', 'lemonade.lemonade.svc', 'localhost') { $names.AddDnsName($name) }
    foreach ($address in $IpAddresses) { $names.AddIpAddress([Net.IPAddress]::Parse($address)) }
    $request.CertificateExtensions.Add($names.Build())
    $request.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509KeyUsageExtension]::new(
        [Security.Cryptography.X509Certificates.X509KeyUsageFlags]::DigitalSignature, $true))
    $serverAuth = [Security.Cryptography.OidCollection]::new()
    $serverAuth.Add([Security.Cryptography.Oid]::new('1.3.6.1.5.5.7.3.1')) | Out-Null
    $request.CertificateExtensions.Add([Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($serverAuth, $false))
    $now = [DateTimeOffset]::UtcNow
    $certificate = $request.CreateSelfSigned($now.AddMinutes(-5), $now.AddDays(825))
    New-Item -ItemType Directory -Force $Directory | Out-Null
    foreach ($file in 'tls.crt', 'ca.crt') {
        Set-Content -Encoding Ascii -NoNewline -Path (Join-Path $Directory $file) -Value $certificate.ExportCertificatePem()
    }
    Set-Content -Encoding Ascii -NoNewline -Path (Join-Path $Directory 'tls.key') -Value $key.ExportPkcs8PrivateKeyPem()
    "self-signed for localhost, lemonade.lemonade.svc, and $($IpAddresses -join ', '), until $($certificate.NotAfter.ToString('yyyy-MM-dd'))"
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
    # WSL publishes every port a WSL process listens on at the host's 127.0.0.1, so K3s in WSL would hold the ports a
    # k3s.exe agent on the host listens on there, its load balancer's 6444 first. The VM reads this as it starts.
    $wslconfig = Join-Path $env:USERPROFILE '.wslconfig'
    if (Test-Path $wslconfig) { throw "$wslconfig already exists, and this would need to merge into it: $(Get-Content -Raw $wslconfig)" }
    "[wsl2]`nlocalhostForwarding=false" | Set-Content -Encoding Ascii $wslconfig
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

Export-ModuleMember -Function * -Variable NodeDir, K3sBin, Kubeconfig, Distro
