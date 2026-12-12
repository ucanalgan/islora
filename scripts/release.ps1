# Builds a reproducible release binary, strips local build paths, scans for
# personal strings, and writes SHA256SUMS.txt and update.txt into an isolated
# output folder. sign-update.ps1 signs update.txt afterwards.
# Never modifies the user's running Islora or dist/ unless -OutDir is passed.
param(
    [string]$OutDir = "$PSScriptRoot\..\target\release-stage"
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path "$PSScriptRoot\..").Path
# [IO.File] would resolve a relative path against the process folder instead.
$OutDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)

$version = $null
$section = ''
foreach ($line in Get-Content -LiteralPath (Join-Path $repo 'Cargo.toml')) {
    if ($line -match '^\s*\[(.+)\]\s*$') { $section = $Matches[1] }
    elseif ($section -eq 'workspace.package' -and $line -match '^version\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"') {
        $version = $Matches[1]
    }
}
if (-not $version) { throw 'No version like 1.2.3 under [workspace.package] in Cargo.toml.' }

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }

$remap = @(
    "--remap-path-prefix=$repo=."
    "--remap-path-prefix=$cargoHome=.cargo"
)
if ($env:USERPROFILE) {
    $remap += "--remap-path-prefix=$($env:USERPROFILE)=~user"
}

$prevRustflags = $env:RUSTFLAGS
try {
    $env:RUSTFLAGS = ($remap -join ' ')
    Write-Host 'Building release binary (--locked, path-remapped)...'
    Push-Location $repo
    try {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    } finally {
        Pop-Location
    }
} finally {
    $env:RUSTFLAGS = $prevRustflags
}

$exe = Join-Path $repo 'target\release\islora.exe'
if (-not (Test-Path $exe)) { throw "Release binary not found at $exe" }

Write-Host 'Scanning release binary for personal strings...'
$bytes = [IO.File]::ReadAllBytes($exe)
$needles = @($env:USERPROFILE, $env:USERNAME) | Where-Object { $_ -and $_.Length -ge 3 }
$hits = @()
foreach ($needle in $needles) {
    foreach ($enc in [Text.Encoding]::UTF8, [Text.Encoding]::Unicode) {
        $hay = $enc.GetString($bytes)
        if ($hay.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            $hits += "FOUND '$needle' ($($enc.WebName))"
        }
    }
}
if ($hits.Count -gt 0) {
    $hits | ForEach-Object { Write-Error $_ }
    throw 'Aborting release staging: personal strings were found in the binary.'
}

New-Item -ItemType Directory -Force $OutDir | Out-Null
$stagedExe = Join-Path $OutDir 'islora.exe'
Copy-Item -Force $exe $stagedExe

$hash = (Get-FileHash -Algorithm SHA256 $stagedExe).Hash.ToLowerInvariant()
$sumsPath = Join-Path $OutDir 'SHA256SUMS.txt'
[IO.File]::WriteAllText($sumsPath, "$hash  islora.exe`n", [Text.Encoding]::ASCII)

# What the app downloads to learn about the release. ASCII, so no byte order
# mark: the app refuses one.
$size = (Get-Item -LiteralPath $stagedExe).Length
$manifestPath = Join-Path $OutDir 'update.txt'
[IO.File]::WriteAllText($manifestPath, "version=$version`nsize=$size`nsha256=$hash`n", [Text.Encoding]::ASCII)
# A signature of an earlier build no longer fits.
$oldSignature = Join-Path $OutDir 'update.sig'
if (Test-Path -LiteralPath $oldSignature) { Remove-Item -LiteralPath $oldSignature -Force }

Write-Host "Staged: $stagedExe"
Write-Host "SHA256: $hash"
Write-Host "Sums:   $sumsPath"
Write-Host "Update: $manifestPath (version $version)"
