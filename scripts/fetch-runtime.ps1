[CmdletBinding()]
param(
    [switch]$VerifyOnly,
    [switch]$RequirePresent,
    [string]$RuntimeDir = "",
    [string]$CacheDir = ""
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
$SumsFile = Join-Path $ScriptDir "SHA256SUMS.runtime"

if ([string]::IsNullOrWhiteSpace($RuntimeDir)) {
    $RuntimeDir = Join-Path $RepoRoot "runtime"
}
if ([string]::IsNullOrWhiteSpace($CacheDir)) {
    $CacheDir = Join-Path $RuntimeDir ".cache"
}

$Archives = @(
    @{
        Name   = "scrcpy-win64-v5.0.1.zip"
        Url    = "https://github.com/Genymobile/scrcpy/releases/download/v5.0.1/scrcpy-win64-v5.0.1.zip"
        Prefix = "scrcpy-win64-v5.0.1"
        Dest   = (Join-Path $RuntimeDir "scrcpy")
    },
    @{
        Name   = "gnirehtet-rust-win64-v2.5.1.zip"
        Url    = "https://github.com/Genymobile/gnirehtet/releases/download/v2.5.1/gnirehtet-rust-win64-v2.5.1.zip"
        Prefix = "gnirehtet-rust-win64"
        Dest   = (Join-Path $RuntimeDir "gnirehtet")
    }
)

if (-not (Test-Path $SumsFile)) {
    throw "Missing checksum manifest: $SumsFile"
}

$ExpectedHashes = @{}
foreach ($line in Get-Content $SumsFile) {
    $trimmed = $line.Trim()
    if ([string]::IsNullOrWhiteSpace($trimmed)) { continue }
    $parts = $trimmed -split "\s+"
    if ($parts.Length -lt 2 -or $parts[0] -notmatch "^[0-9a-fA-F]{64}$") {
        throw "Invalid line in SHA256SUMS.runtime: $line"
    }
    $ExpectedHashes[$parts[1]] = $parts[0].ToLowerInvariant()
}

foreach ($item in $Archives) {
    if (-not $ExpectedHashes.ContainsKey($item.Name)) {
        throw "Missing SHA-256 entry for $($item.Name) in $SumsFile"
    }
}
Write-Host "[OK] Checksum manifest $SumsFile validated"

function Test-ArchiveHash([string]$Name) {
    $filePath = Join-Path $CacheDir $Name
    if (-not (Test-Path $filePath)) {
        return $false
    }
    $actual = (Get-FileHash -Path $filePath -Algorithm SHA256).Hash.ToLowerInvariant()
    $expected = $ExpectedHashes[$Name]
    if ($actual -ne $expected) {
        throw "SHA-256 MISMATCH for ${Name}: expected ${expected}, got ${actual}"
    }
    Write-Host "[OK] $Name SHA-256 verified ($actual)"
    return $true
}

if ($VerifyOnly) {
    $missing = $false
    foreach ($item in $Archives) {
        if (-not (Test-ArchiveHash $item.Name)) {
            Write-Host "[INFO] Cached archive not present: $(Join-Path $CacheDir $item.Name)"
            $missing = $true
        }
    }
    foreach ($rel in @("scrcpy\scrcpy-server", "scrcpy\scrcpy.exe", "gnirehtet\gnirehtet.exe", "gnirehtet\gnirehtet.apk")) {
        $p = Join-Path $RuntimeDir $rel
        if (Test-Path $p) {
            Write-Host "[OK] Extracted runtime present: $p"
        } else {
            Write-Host "[INFO] Extracted runtime not present: $p"
            $missing = $true
        }
    }
    if ($RequirePresent -and $missing) {
        throw "Required runtime files are missing"
    }
    exit 0
}

New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

foreach ($item in $Archives) {
    $archivePath = Join-Path $CacheDir $item.Name
    if (-not (Test-ArchiveHash $item.Name)) {
        $tmpPath = "$archivePath.tmp"
        Write-Host "Downloading $($item.Name) from $($item.Url) ..."
        Invoke-WebRequest -Uri $item.Url -OutFile $tmpPath -UseBasicParsing
        Move-Item -Force $tmpPath $archivePath
        if (-not (Test-ArchiveHash $item.Name)) {
            throw "Failed to verify $($item.Name)"
        }
    }

    $tmpExtract = Join-Path ([System.IO.Path]::GetTempPath()) ("escrcpy-extract-" + [System.Guid]::NewGuid().ToString("N"))
    Expand-Archive -Path $archivePath -DestinationPath $tmpExtract -Force

    if (Test-Path $item.Dest) {
        Remove-Item -Recurse -Force $item.Dest
    }
    New-Item -ItemType Directory -Force -Path $item.Dest | Out-Null

    $nested = Join-Path $tmpExtract $item.Prefix
    if (Test-Path $nested) {
        Copy-Item -Path (Join-Path $nested "*") -Destination $item.Dest -Recurse -Force
    } else {
        $dirs = Get-ChildItem -Path $tmpExtract -Directory
        if ($dirs.Count -eq 1) {
            Copy-Item -Path (Join-Path $dirs[0].FullName "*") -Destination $item.Dest -Recurse -Force
        } else {
            Copy-Item -Path (Join-Path $tmpExtract "*") -Destination $item.Dest -Recurse -Force
        }
    }
    Remove-Item -Recurse -Force $tmpExtract
    Write-Host "[OK] Extracted $($item.Name) -> $($item.Dest)"
}

Write-Host "All runtimes verified and extracted under $RuntimeDir"
