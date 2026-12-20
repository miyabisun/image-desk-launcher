Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

Push-Location $repoRoot
try {
    $dirty = @(git status --porcelain)
    if ($LASTEXITCODE -ne 0) {
        throw 'git status failed'
    }
    if ($dirty.Count -gt 0) {
        throw 'Working tree is not clean. Commit or stash changes before bumping the patch version.'
    }

    $cargoTomlPath = Join-Path $repoRoot 'Cargo.toml'
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $rawContent = [System.IO.File]::ReadAllText($cargoTomlPath, $utf8NoBom)
    $eol = if ($rawContent.Contains("`r`n")) { "`r`n" } else { "`n" }
    $hasTrailingNewline = $rawContent.EndsWith("`n")

    $lines = [System.Collections.Generic.List[string]]::new()
    foreach ($entry in ($rawContent -split "\r?\n")) {
        $lines.Add($entry)
    }
    if ($hasTrailingNewline -and $lines.Count -gt 0 -and $lines[$lines.Count - 1] -eq '') {
        $lines.RemoveAt($lines.Count - 1)
    }

    $inPackage = $false
    $found = $false
    $oldVersion = ''
    $newVersion = ''
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $line = $lines[$i]
        if ($line -match '^\s*\[([^\]]+)\]\s*$') {
            $inPackage = ($Matches[1].Trim() -eq 'package')
            continue
        }
        if ($inPackage -and $line -match '^(\s*version\s*=\s*")(\d+)\.(\d+)\.(\d+)(".*)$') {
            $major = [int]$Matches[2]
            $minor = [int]$Matches[3]
            $patch = [int]$Matches[4]
            $oldVersion = "$major.$minor.$patch"
            $newVersion = "$major.$minor.$($patch + 1)"
            $lines[$i] = "$($Matches[1])$newVersion$($Matches[5])"
            $found = $true
            break
        }
    }
    if (-not $found) {
        throw "Could not locate [package] version in $cargoTomlPath"
    }

    $tag = "v$newVersion"

    & git rev-parse --verify --quiet "refs/tags/$tag" | Out-Null
    if ($LASTEXITCODE -eq 0) {
        throw "Tag $tag already exists."
    }

    $updated = ($lines -join $eol)
    if ($hasTrailingNewline) {
        $updated += $eol
    }
    [System.IO.File]::WriteAllText($cargoTomlPath, $updated, $utf8NoBom)

    & cargo update --workspace --offline
    if ($LASTEXITCODE -ne 0) {
        throw 'cargo update --workspace --offline failed'
    }

    $changed = @(git diff --name-only)
    if ($LASTEXITCODE -ne 0) {
        throw 'git diff --name-only failed'
    }
    foreach ($file in $changed) {
        if ($file -ne 'Cargo.toml' -and $file -ne 'Cargo.lock') {
            throw "Unexpected modified file: $file"
        }
    }

    & git add Cargo.toml Cargo.lock
    if ($LASTEXITCODE -ne 0) {
        throw 'git add failed'
    }

    & git commit -m "release: $tag"
    if ($LASTEXITCODE -ne 0) {
        throw 'git commit failed'
    }

    & git tag $tag
    if ($LASTEXITCODE -ne 0) {
        throw "git tag $tag failed"
    }

    $sha = (& git rev-parse --short HEAD).Trim()
    Write-Host "Bumped image-desk-launcher $oldVersion -> $newVersion (commit $sha, tag $tag)"
    Write-Host "Next: git push origin main $tag"
}
finally {
    Pop-Location
}
