param(
    [string]$Tag = '',
    [string]$RepoUrl = 'https://git.sis.jp/miyabisun/image-desk-launcher',
    [string]$SshHost = 'dev',
    [switch]$SkipBuild
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($env:CARGO_NET_GIT_FETCH_WITH_CLI)) {
    $env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
}

$assetName = 'image-desk-launcher-windows-x86_64.zip'
$checksumName = "$assetName.sha256"
$exeName = 'image-desk-launcher.exe'
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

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

Push-Location $repoRoot
$stageDir = Join-Path ([System.IO.Path]::GetTempPath()) ('image-desk-launcher-release-' + [System.Guid]::NewGuid().ToString('N'))
$remoteDir = $null
try {
    $metaJson = (& cargo metadata --no-deps --format-version 1) -join "`n"
    if ($LASTEXITCODE -ne 0) {
        throw 'cargo metadata failed'
    }
    $meta = $metaJson | ConvertFrom-Json
    $pkg = @($meta.packages | Where-Object { $_.name -eq 'image-desk-launcher' })[0]
    if ($null -eq $pkg) {
        throw 'Could not find image-desk-launcher package in cargo metadata'
    }
    $version = [string]$pkg.version
    if ([string]::IsNullOrWhiteSpace($Tag)) {
        $Tag = "v$version"
    }
    if ($Tag -ne "v$version") {
        throw "Tag $Tag does not match Cargo.toml version $version"
    }

    & git rev-parse --verify --quiet "refs/tags/$Tag" | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "Git tag $Tag does not exist locally. Run tools/release/bump-patch.ps1 first."
    }

    $trimmedRepo = $RepoUrl.TrimEnd('/')
    $repoUri = [System.Uri]$trimmedRepo
    $ownerRepo = $repoUri.AbsolutePath.Trim('/')
    if ($ownerRepo -notmatch '^[^/]+/[^/]+$') {
        throw "RepoUrl must look like https://host/owner/repo: $RepoUrl"
    }
    $apiBase = "$($repoUri.Scheme)://$($repoUri.Authority)/api/v1/repos/$ownerRepo"

    if (-not $SkipBuild) {
        Invoke-Checked -FilePath 'cargo' -Arguments @('build', '--release', '--locked')
    }

    $builtExe = Join-Path $repoRoot "target\release\$exeName"
    $licensePath = Join-Path $repoRoot 'LICENSE'
    if (-not (Test-Path -LiteralPath $builtExe)) {
        throw "Built binary not found: $builtExe"
    }
    if (-not (Test-Path -LiteralPath $licensePath)) {
        throw "LICENSE file not found: $licensePath"
    }

    $reported = Get-ReportedVersion -ExePath $builtExe
    if ($reported -ne "image-desk-launcher $version") {
        throw "Built exe reported '$reported', expected 'image-desk-launcher $version'"
    }

    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null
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
        Write-Host "Publishing $Tag to $trimmedRepo using local FORGEJO_TOKEN..."
        $curlCfg = Join-Path $stageDir 'curl.cfg'
        [System.IO.File]::WriteAllText($curlCfg, "header = `"Authorization: token $($env:FORGEJO_TOKEN)`"`n", $utf8NoBom)

        $getRaw = (& curl.exe -sS -K $curlCfg -w "`n%{http_code}" "$apiBase/releases/tags/$Tag" | Out-String)
        if ($LASTEXITCODE -ne 0) {
            throw "Failed to query Forgejo release $Tag"
        }
        $getResp = Parse-CurlResponse -RawOutput $getRaw

        if ($getResp.Status -eq 200) {
            $release = $getResp.Body | ConvertFrom-Json
        }
        elseif ($getResp.Status -eq 404) {
            $payloadPath = Join-Path $stageDir 'release.json'
            $payload = (@{
                    tag_name   = $Tag
                    name       = $Tag
                    draft      = $false
                    prerelease = $false
                } | ConvertTo-Json -Compress)
            [System.IO.File]::WriteAllText($payloadPath, $payload, $utf8NoBom)
            $createRaw = (& curl.exe -sS -K $curlCfg -X POST -H 'Content-Type: application/json' --data-binary "@$payloadPath" -w "`n%{http_code}" "$apiBase/releases" | Out-String)
            if ($LASTEXITCODE -ne 0) {
                throw "Failed to create Forgejo release $Tag"
            }
            $createResp = Parse-CurlResponse -RawOutput $createRaw
            if ($createResp.Status -ne 201) {
                throw "Forgejo release creation failed with HTTP $($createResp.Status)"
            }
            $release = $createResp.Body | ConvertFrom-Json
        }
        else {
            throw "Unexpected HTTP $($getResp.Status) when checking Forgejo release $Tag"
        }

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
        Write-Host "Published release: $($release.html_url)"
    }
    else {
        Write-Host "Publishing $Tag to $trimmedRepo via $SshHost..."
        $remoteDir = '/tmp/image-desk-launcher-release-' + [System.Guid]::NewGuid().ToString('N')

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
if [ "$HTTP_CODE" = "200" ]; then
    RELEASE_ID="$(jq -r '.id' "$RESP_FILE")"
    HTML_URL="$(jq -r '.html_url' "$RESP_FILE")"
elif [ "$HTTP_CODE" = "404" ]; then
    PAYLOAD="$(jq -nc --arg tag "$TAG" '{tag_name: $tag, name: $tag, draft: false, prerelease: false}')"
    HTTP_CODE="$(curl -sS -K "$CURL_CFG" -X POST -H 'Content-Type: application/json' -d "$PAYLOAD" -o "$RESP_FILE" -w '%{http_code}' "$API_BASE/releases")"
    if [ "$HTTP_CODE" != "201" ]; then
        echo "Failed to create release $TAG (HTTP $HTTP_CODE)" >&2
        exit 1
    fi
    RELEASE_ID="$(jq -r '.id' "$RESP_FILE")"
    HTML_URL="$(jq -r '.html_url' "$RESP_FILE")"
else
    echo "Unexpected HTTP $HTTP_CODE querying release $TAG" >&2
    exit 1
fi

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

echo "Published release: $HTML_URL"
'@
        $remoteScriptPath = Join-Path $stageDir 'publish.sh'
        [System.IO.File]::WriteAllText($remoteScriptPath, ($remoteScript -replace "`r`n", "`n"), $utf8NoBom)

        Invoke-Checked -FilePath 'ssh' -Arguments @('-n', '-o', 'BatchMode=yes', $SshHost, "mkdir -p '$remoteDir' && chmod 700 '$remoteDir'")
        Invoke-Checked -FilePath 'scp' -Arguments @('-o', 'BatchMode=yes', $assetPath, $checksumPath, $remoteScriptPath, "${SshHost}:${remoteDir}/")
        Invoke-Checked -FilePath 'ssh' -Arguments @('-n', '-o', 'BatchMode=yes', $SshHost, "bash '$remoteDir/publish.sh' '$apiBase' '$Tag' '$remoteDir' '$assetName' '$checksumName'")
        $remoteDir = $null
    }
}
finally {
    if ($null -ne $remoteDir) {
        & ssh -n -o BatchMode=yes $SshHost "rm -rf '$remoteDir'" 2>$null | Out-Null
    }
    if (Test-Path -LiteralPath $stageDir) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
