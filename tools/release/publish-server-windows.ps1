param(
    [string]$Tag = '',
    [string]$RepoUrl = 'https://git.sis.jp/miyabisun/image-desk',
    [string]$GitUrl = 'ssh://git@git.sis.jp:2222/miyabisun/image-desk.git',
    [string]$SshHost = 'dev'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($env:CARGO_NET_GIT_FETCH_WITH_CLI)) {
    $env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
}

$assetName = 'image-desk-windows-x86_64.zip'
$checksumName = "$assetName.sha256"
$exeName = 'image-desk.exe'

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [Parameter(Mandatory = $true)][string[]]$Arguments
    )
    & $FilePath @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$FilePath failed with exit code $LASTEXITCODE"
    }
}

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
        if ($proc.ExitCode -ne 0) {
            throw "--version failed with exit code $($proc.ExitCode) for $ExePath"
        }
        return $stdout.Trim()
    }
    finally {
        $proc.Dispose()
    }
}

function Parse-CurlResponse {
    param([Parameter(Mandatory = $true)][string]$RawOutput)
    $normalized = $RawOutput -replace "`r`n", "`n"
    $idx = $normalized.LastIndexOf("`n")
    if ($idx -lt 0) {
        return @{ Status = [int]$normalized.Trim(); Body = '' }
    }
    return @{
        Status = [int]$normalized.Substring($idx + 1).Trim()
        Body   = $normalized.Substring(0, $idx)
    }
}

$trimmedRepo = $RepoUrl.TrimEnd('/')
$repoUri = [System.Uri]$trimmedRepo
$ownerRepo = $repoUri.AbsolutePath.Trim('/')
if ($ownerRepo -notmatch '^[^/]+/[^/]+$') {
    throw "RepoUrl must look like https://host/owner/repo: $RepoUrl"
}
$apiBase = "$($repoUri.Scheme)://$($repoUri.Authority)/api/v1/repos/$ownerRepo"

if ([string]::IsNullOrWhiteSpace($Tag)) {
    $latestJson = (& curl.exe -fsS "$apiBase/releases/latest" | Out-String)
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($latestJson)) {
        throw "Could not resolve latest release tag from $apiBase/releases/latest"
    }
    $latestRelease = $latestJson | ConvertFrom-Json
    $Tag = [string]$latestRelease.tag_name
}

if ($Tag -notmatch '^v(\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?)$') {
    throw "Tag must start with 'v' followed by semver (e.g. v0.3.1): $Tag"
}
$expectedVersion = $Matches[1]

$workDir = Join-Path ([System.IO.Path]::GetTempPath()) ('image-desk-server-win-' + [System.Guid]::NewGuid().ToString('N'))
$srcDir = Join-Path $workDir 'src'
$stageDir = Join-Path $workDir 'stage'
$remoteDir = $null

try {
    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null
    Write-Host "Cloning $GitUrl at tag $Tag..."
    Invoke-Checked -FilePath 'git' -Arguments @('clone', '--depth', '1', '--branch', $Tag, $GitUrl, $srcDir)

    Push-Location $srcDir
    try {
        Write-Host 'Building image-desk frontend...'
        Invoke-Checked -FilePath 'npm' -Arguments @('--prefix', 'client', 'ci', '--no-audit', '--no-fund')
        Invoke-Checked -FilePath 'npm' -Arguments @('--prefix', 'client', 'run', 'build')
        $indexHtml = Join-Path $srcDir 'client\dist\index.html'
        if (-not (Test-Path -LiteralPath $indexHtml) -or (Get-Item -LiteralPath $indexHtml).Length -eq 0) {
            throw "Frontend build did not produce $indexHtml"
        }

        Write-Host "Building image-desk $expectedVersion for Windows..."
        Invoke-Checked -FilePath 'cargo' -Arguments @('build', '--locked', '--release', '--package', 'image-desk')
    }
    finally {
        Pop-Location
    }

    $builtExe = Join-Path $srcDir "target\release\$exeName"
    $licensePath = Join-Path $srcDir 'LICENSE'
    if (-not (Test-Path -LiteralPath $builtExe)) {
        throw "Built binary not found: $builtExe"
    }
    if (-not (Test-Path -LiteralPath $licensePath)) {
        throw "LICENSE file not found: $licensePath"
    }

    $reported = Get-ReportedVersion -ExePath $builtExe
    if ($reported -ne "image-desk $expectedVersion") {
        throw "Built exe reported '$reported', expected 'image-desk $expectedVersion'"
    }

    $assetPath = Join-Path $stageDir $assetName
    $checksumPath = Join-Path $stageDir $checksumName

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::Open($assetPath, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $licensePath, 'LICENSE', [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $builtExe, $exeName, [System.IO.Compression.CompressionLevel]::Optimal) | Out-Null
    }
    finally {
        $zip.Dispose()
    }

    $verifyZip = [System.IO.Compression.ZipFile]::OpenRead($assetPath)
    try {
        $entries = @($verifyZip.Entries | ForEach-Object { $_.FullName } | Sort-Object)
        if (($entries -join ',') -ne "$exeName,LICENSE") {
            throw "Unexpected zip entries: $($entries -join ', ')"
        }
    }
    finally {
        $verifyZip.Dispose()
    }

    $hash = (Get-FileHash -LiteralPath $assetPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($checksumPath, "$hash  $assetName`n", $utf8NoBom)

    if (-not [string]::IsNullOrWhiteSpace($env:FORGEJO_TOKEN)) {
        Write-Host "Attaching Windows assets to $trimmedRepo release $Tag using local FORGEJO_TOKEN..."
        $curlCfg = Join-Path $stageDir 'curl.cfg'
        [System.IO.File]::WriteAllText($curlCfg, "header = `"Authorization: token $($env:FORGEJO_TOKEN)`"`n", $utf8NoBom)

        $getRaw = (& curl.exe -sS -K $curlCfg -w "`n%{http_code}" "$apiBase/releases/tags/$Tag" | Out-String)
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to query Forgejo release $Tag"
        }
        $getResp = Parse-CurlResponse -RawOutput $getRaw
        if ($getResp.Status -ne 200) {
            throw "Expected existing Forgejo release $Tag, got HTTP $($getResp.Status)"
        }
        $release = $getResp.Body | ConvertFrom-Json
        $releaseId = $release.id

        $assetsJson = (& curl.exe -fsS -K $curlCfg "$apiBase/releases/$releaseId/assets" | Out-String)
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to list assets for release $releaseId"
        }
        $existingAssets = @()
        if (-not [string]::IsNullOrWhiteSpace($assetsJson)) {
            $existingAssets = @($assetsJson | ConvertFrom-Json)
        }

        foreach ($item in @(
                @{ Name = $assetName; Path = $assetPath },
                @{ Name = $checksumName; Path = $checksumPath }
            )) {
            $matches = @($existingAssets | Where-Object { $_.name -eq $item.Name })
            foreach ($old in $matches) {
                Invoke-Checked -FilePath 'curl.exe' -Arguments @('-fsS', '-K', $curlCfg, '-X', 'DELETE', "$apiBase/releases/$releaseId/assets/$($old.id)")
            }
            $uploadedJson = (& curl.exe -fsS -K $curlCfg -X POST -F "attachment=@$($item.Path)" "$apiBase/releases/$releaseId/assets?name=$($item.Name)" | Out-String)
            if ($LASTEXITCODE -ne 0) {
                throw "Failed to upload asset $($item.Name)"
            }
            $uploaded = $uploadedJson | ConvertFrom-Json
            Write-Host "Uploaded $($uploaded.name) ($($uploaded.size) bytes)"
        }
        Write-Host "Updated release: $($release.html_url)"
    }
    else {
        Write-Host "Attaching Windows assets to $trimmedRepo release $Tag via $SshHost..."
        $remoteDir = '/tmp/image-desk-server-win-' + [System.Guid]::NewGuid().ToString('N')

        $remoteScript = @'
#!/usr/bin/env bash
set -euo pipefail
umask 077

API_BASE="$1"
TAG="$2"
REMOTE_DIR="$3"
ASSET_NAME="$4"
CHECKSUM_NAME="$5"

cleanup() {
    rm -rf "$REMOTE_DIR"
}
trap cleanup EXIT

set -a
# shellcheck disable=SC1090
source ~/.config/.secrets >/dev/null 2>&1
set +a

if [ -z "${FORGEJO_TOKEN:-}" ]; then
    echo "FORGEJO_TOKEN is not set in ~/.config/.secrets" >&2
    exit 1
fi

CURL_CFG="$REMOTE_DIR/.curl.cfg"
printf 'header = "Authorization: token %s"\n' "$FORGEJO_TOKEN" > "$CURL_CFG"

RESP_FILE="$REMOTE_DIR/resp.json"
HTTP_CODE="$(curl -sS -K "$CURL_CFG" -o "$RESP_FILE" -w '%{http_code}' "$API_BASE/releases/tags/$TAG")"
if [ "$HTTP_CODE" != "200" ]; then
    echo "Expected existing release $TAG, got HTTP $HTTP_CODE" >&2
    exit 1
fi
RELEASE_ID="$(jq -r '.id' "$RESP_FILE")"
HTML_URL="$(jq -r '.html_url' "$RESP_FILE")"

ASSETS_FILE="$REMOTE_DIR/assets.json"
curl -fsS -K "$CURL_CFG" -o "$ASSETS_FILE" "$API_BASE/releases/$RELEASE_ID/assets"

for NAME in "$ASSET_NAME" "$CHECKSUM_NAME"; do
    EXISTING_IDS="$(jq -r --arg name "$NAME" '.[] | select(.name == $name) | .id' "$ASSETS_FILE")"
    for AID in $EXISTING_IDS; do
        curl -fsS -K "$CURL_CFG" -X DELETE "$API_BASE/releases/$RELEASE_ID/assets/$AID" >/dev/null
    done
    UPLOAD_FILE="$REMOTE_DIR/upload.json"
    curl -fsS -K "$CURL_CFG" -X POST -F "attachment=@$REMOTE_DIR/$NAME" -o "$UPLOAD_FILE" "$API_BASE/releases/$RELEASE_ID/assets?name=$NAME"
    SIZE="$(jq -r '.size' "$UPLOAD_FILE")"
    echo "Uploaded $NAME ($SIZE bytes)"
done

echo "Updated release: $HTML_URL"
'@
        $remoteScriptPath = Join-Path $stageDir 'publish-server.sh'
        [System.IO.File]::WriteAllText($remoteScriptPath, ($remoteScript -replace "`r`n", "`n"), $utf8NoBom)

        Invoke-Checked -FilePath 'ssh' -Arguments @('-n', '-o', 'BatchMode=yes', $SshHost, "mkdir -p '$remoteDir' && chmod 700 '$remoteDir'")
        Invoke-Checked -FilePath 'scp' -Arguments @('-o', 'BatchMode=yes', $assetPath, $checksumPath, $remoteScriptPath, "${SshHost}:${remoteDir}/")
        Invoke-Checked -FilePath 'ssh' -Arguments @('-n', '-o', 'BatchMode=yes', $SshHost, "bash '$remoteDir/publish-server.sh' '$apiBase' '$Tag' '$remoteDir' '$assetName' '$checksumName'")
        $remoteDir = $null
    }
}
finally {
    if ($null -ne $remoteDir) {
        & ssh -n -o BatchMode=yes $SshHost "rm -rf '$remoteDir'" 2>$null | Out-Null
    }
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
