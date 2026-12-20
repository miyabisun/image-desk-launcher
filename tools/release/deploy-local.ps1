param(
    [string]$SourceExe = '',
    [string]$InstallDir = 'C:\tools\image-desk',
    [switch]$Build,
    [switch]$Launch
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($env:CARGO_NET_GIT_FETCH_WITH_CLI)) {
    $env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
}

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

function Get-ReportedVersion {
    param([Parameter(Mandatory = $true)][string]$ExePath)
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ExePath
    $psi.Arguments = '--version'
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $proc = [System.Diagnostics.Process]::Start($psi)
    try {
        $stdout = $proc.StandardOutput.ReadToEnd()
        if (-not $proc.WaitForExit(15000)) {
            $proc.Kill()
            throw "--version timed out for $ExePath"
        }
        $text = $stdout.Trim()
        if ($proc.ExitCode -ne 0 -or $text -notmatch '^image-desk-launcher \d+\.\d+\.\d+$') {
            throw "Unexpected --version output from ${ExePath}: '$text' (exit $($proc.ExitCode))"
        }
        return $text
    }
    finally {
        $proc.Dispose()
    }
}

function Stop-RunningLaunchers {
    param([int]$TimeoutSeconds = 10)
    $running = @(Get-Process -Name 'image-desk-launcher' -ErrorAction SilentlyContinue)
    if ($running.Count -eq 0) {
        return
    }
    foreach ($proc in $running) {
        Stop-Process -Id $proc.Id -ErrorAction SilentlyContinue
    }
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        $still = @(Get-Process -Name 'image-desk-launcher' -ErrorAction SilentlyContinue)
        if ($still.Count -eq 0) {
            return
        }
        Start-Sleep -Milliseconds 200
    }
    $remaining = @(Get-Process -Name 'image-desk-launcher' -ErrorAction SilentlyContinue)
    foreach ($proc in $remaining) {
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 300
}

function Remove-FileWithRetry {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [int]$Retries = 20
    )
    if (-not (Test-Path -LiteralPath $Path)) {
        return
    }
    for ($i = 0; $i -lt $Retries; $i++) {
        try {
            Remove-Item -LiteralPath $Path -Force -ErrorAction Stop
            return
        }
        catch {
            Start-Sleep -Milliseconds 250
        }
    }
    throw "Could not remove $Path"
}

Push-Location $repoRoot
try {
    if ($Build) {
        & cargo build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw 'cargo build --release --locked failed'
        }
    }

    if ([string]::IsNullOrWhiteSpace($SourceExe)) {
        $SourceExe = Join-Path $repoRoot 'target\release\image-desk-launcher.exe'
    }
    if (-not (Test-Path -LiteralPath $SourceExe)) {
        throw "Source executable not found: $SourceExe"
    }

    $sourceVersion = Get-ReportedVersion -ExePath $SourceExe
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

    $destExe = Join-Path $InstallDir 'image-desk-launcher.exe'
    $stagedExe = "$destExe.new"
    $oldExe = "$destExe.old"

    Copy-Item -LiteralPath $SourceExe -Destination $stagedExe -Force
    try {
        $stagedVersion = Get-ReportedVersion -ExePath $stagedExe
        if ($stagedVersion -ne $sourceVersion) {
            throw "Staged version mismatch: got '$stagedVersion', expected '$sourceVersion'"
        }
    }
    catch {
        Remove-Item -LiteralPath $stagedExe -Force -ErrorAction SilentlyContinue
        throw
    }

    Stop-RunningLaunchers
    Remove-FileWithRetry -Path $oldExe

    $hadPrevious = Test-Path -LiteralPath $destExe
    if ($hadPrevious) {
        Move-Item -LiteralPath $destExe -Destination $oldExe -Force
    }

    try {
        Move-Item -LiteralPath $stagedExe -Destination $destExe -Force
    }
    catch {
        if ($hadPrevious -and (Test-Path -LiteralPath $oldExe)) {
            Move-Item -LiteralPath $oldExe -Destination $destExe -Force
        }
        Remove-Item -LiteralPath $stagedExe -Force -ErrorAction SilentlyContinue
        throw
    }

    $installedVersion = Get-ReportedVersion -ExePath $destExe
    if ($installedVersion -ne $sourceVersion) {
        if ($hadPrevious -and (Test-Path -LiteralPath $oldExe)) {
            Remove-FileWithRetry -Path $destExe
            Move-Item -LiteralPath $oldExe -Destination $destExe -Force
        }
        throw "Installed version mismatch: got '$installedVersion', expected '$sourceVersion'"
    }

    Remove-FileWithRetry -Path $oldExe
    Write-Host "Deployed $installedVersion to $destExe"

    if ($Launch) {
        Start-Process -FilePath (Join-Path $env:WINDIR 'explorer.exe') -ArgumentList "`"$destExe`""
        Write-Host "Launched $destExe"
    }
}
finally {
    Pop-Location
}
