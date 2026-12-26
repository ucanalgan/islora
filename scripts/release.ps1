# Builds a reproducible release binary, strips local build paths, scans for
# personal strings, wraps it in an installer, and writes SHA256SUMS.txt and
# update.txt into an isolated output folder. sign-update.ps1 signs update.txt
# afterwards. The installer needs Inno Setup 6.7 or later.
# Never modifies the user's running Islora or dist/ unless -OutDir is passed.
param(
    [string]$OutDir = "$PSScriptRoot\..\target\release-stage",
    # ISCC.exe, where it is not in one of its usual folders.
    [string]$Iscc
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

# Looked for before the long build.
if (-not $Iscc) {
    $onPath = Get-Command ISCC.exe -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    $candidates = @()
    if ($onPath) { $candidates += $onPath.Source }
    if ($env:LOCALAPPDATA) { $candidates += Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe' }
    foreach ($root in ${env:ProgramFiles(x86)}, $env:ProgramFiles) {
        if ($root) { $candidates += Join-Path $root 'Inno Setup 6\ISCC.exe' }
    }
    $Iscc = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $Iscc -or -not (Test-Path -LiteralPath $Iscc -PathType Leaf)) {
    throw 'ISCC.exe was not found. Install Inno Setup 6 (winget install JRSoftware.InnoSetup), or pass -Iscc.'
}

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

$needles = @($env:USERPROFILE, $env:USERNAME) | Where-Object { $_ -and $_.Length -ge 3 }
function Assert-NoPersonalStrings([string]$File) {
    Write-Host "Scanning $([IO.Path]::GetFileName($File)) for personal strings..."
    $bytes = [IO.File]::ReadAllBytes($File)
    $hits = @()
    # UTF-16 text may start at an odd offset too.
    $views = @(
        , @([Text.Encoding]::UTF8, 0)
        , @([Text.Encoding]::Unicode, 0)
        , @([Text.Encoding]::Unicode, 1)
    )
    foreach ($view in $views) {
        $enc = $view[0]
        $hay = $enc.GetString($bytes, $view[1], $bytes.Length - $view[1])
        foreach ($needle in $needles) {
            if ($hay.IndexOf($needle, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $hits += "'$needle' ($($enc.WebName))"
            }
        }
    }
    if ($hits.Count -gt 0) {
        throw "Aborting release staging: $File contains $($hits -join ', ')."
    }
}
Assert-NoPersonalStrings $exe

New-Item -ItemType Directory -Force $OutDir | Out-Null
$stagedExe = Join-Path $OutDir 'islora.exe'
Copy-Item -Force $exe $stagedExe

function Invoke-Iscc([string]$Folder, [string[]]$Options) {
    & $Iscc '/Qp' "/DAppVersion=$version" "/DSourceExe=$stagedExe" "/O$Folder" @Options `
        (Join-Path $repo 'installer\islora.iss') | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
    Join-Path $Folder 'islora-setup.exe'
}

Write-Host 'Building the installer...'
$setup = Join-Path $OutDir 'islora-setup.exe'
# A setup of an earlier build must not survive a failure.
if (Test-Path -LiteralPath $setup) { Remove-Item -LiteralPath $setup -Force }
# Compression would hide a personal string, so an uncompressed twin is scanned.
$twinFolder = Join-Path ([IO.Path]::GetTempPath()) "islora-setup-$([Guid]::NewGuid().ToString('N'))"
try {
    Assert-NoPersonalStrings (Invoke-Iscc $twinFolder '/DUncompressed')
} finally {
    if (Test-Path -LiteralPath $twinFolder) { Remove-Item -LiteralPath $twinFolder -Recurse -Force }
}
$setup = Invoke-Iscc $OutDir @()
Assert-NoPersonalStrings $setup

$hash = (Get-FileHash -Algorithm SHA256 $stagedExe).Hash.ToLowerInvariant()
$setupHash = (Get-FileHash -Algorithm SHA256 $setup).Hash.ToLowerInvariant()
$sumsPath = Join-Path $OutDir 'SHA256SUMS.txt'
[IO.File]::WriteAllText($sumsPath, "$hash  islora.exe`n$setupHash  islora-setup.exe`n", [Text.Encoding]::ASCII)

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
Write-Host "Setup:  $setup"
Write-Host "SHA256: $setupHash"
Write-Host "Sums:   $sumsPath"
Write-Host "Update: $manifestPath (version $version)"
