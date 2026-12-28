# Signs the staged update.txt with the release key, checks the signature against
# the public key built into the app, uploads update.txt and update.sig to the
# draft release and publishes it. openssl asks for the key password itself.
# -NoUpload stops after signing; only then may -Key and -PublicKeyHex replace the
# release key, for tests.
param(
    [Parameter(Mandatory = $true, Position = 0)][string]$Version,
    [string]$Stage,
    [switch]$NoUpload,
    [string]$Key,
    [string]$PublicKeyHex
)

$ErrorActionPreference = 'Stop'

function Find-OpenSsl {
    $onPath = Get-Command openssl -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($onPath) { return $onPath.Source }
    $roots = @()
    $git = Get-Command git -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($git) {
        # git.exe sits one folder (cmd) or two (ucrt64\bin) below the Git root.
        $parent = Split-Path (Split-Path $git.Source)
        $roots += $parent, (Split-Path $parent)
    }
    if ($env:ProgramFiles) { $roots += Join-Path $env:ProgramFiles 'Git' }
    if ($env:LOCALAPPDATA) { $roots += Join-Path $env:LOCALAPPDATA 'Programs\Git' }
    foreach ($root in $roots) {
        foreach ($sub in 'ucrt64\bin', 'mingw64\bin', 'usr\bin') {
            if (-not $root) { continue }
            $candidate = Join-Path $root "$sub\openssl.exe"
            if (Test-Path -LiteralPath $candidate) { return $candidate }
        }
    }
    throw 'openssl.exe was not found. Install Git for Windows, or put openssl on PATH.'
}

# Runs a program and stops on a non-zero exit code. Stderr alone is no failure.
function Invoke-Native([string]$Program, [string[]]$Arguments) {
    $ErrorActionPreference = 'Continue'
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$([IO.Path]::GetFileName($Program)) $($Arguments[0]) failed with exit code $LASTEXITCODE"
    }
}

function Resolve-Full([string]$Path) {
    [IO.Path]::GetFullPath(
        $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path))
}

if (-not $NoUpload -and
    ($PSBoundParameters.ContainsKey('Key') -or $PSBoundParameters.ContainsKey('PublicKeyHex'))) {
    throw '-Key and -PublicKeyHex are for tests and need -NoUpload.'
}
if ($Version -notmatch '\A[0-9]+\.[0-9]+\.[0-9]+\z') {
    throw "The version must look like 1.2.3, not '$Version'."
}

$repo = (Resolve-Path -LiteralPath "$PSScriptRoot\..").ProviderPath
if (-not $PSBoundParameters.ContainsKey('Key')) {
    $Key = Join-Path $env:USERPROFILE '.islora\update-key.pem'
}
$Key = Resolve-Full $Key
$source = Join-Path $repo 'crates\island-app\src\platform\update_verify.rs'
$found = [regex]::Matches([IO.File]::ReadAllText($source),
    'const RELEASE_PUBLIC_KEY: &str =\s*"([0-9a-fA-F]{128})";')
if ($found.Count -ne 1) { throw "RELEASE_PUBLIC_KEY was not found in $source" }
$sourceKey = $found[0].Groups[1].Value
if (-not $PSBoundParameters.ContainsKey('PublicKeyHex')) { $PublicKeyHex = $sourceKey }
if ($PublicKeyHex -notmatch '\A[0-9a-fA-F]{128}\z') {
    throw 'The public key must be 128 hex characters.'
}
if ($PublicKeyHex -match '\A0+\z') {
    throw 'RELEASE_PUBLIC_KEY is still all zeros. Create the key with new-signing-key.ps1 first.'
}

# Not a parameter default: PowerShell 5.1 leaves $PSScriptRoot empty there.
if (-not $Stage) { $Stage = "$repo\target\release-stage" }
$Stage = Resolve-Full $Stage
$exe = Join-Path $Stage 'islora.exe'
$setup = Join-Path $Stage 'islora-setup.exe'
$sums = Join-Path $Stage 'SHA256SUMS.txt'
$manifest = Join-Path $Stage 'update.txt'
$signature = Join-Path $Stage 'update.sig'
foreach ($file in $exe, $setup, $sums, $manifest, $Key) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "File not found: $file" }
}
# A signature left over from an earlier run must not survive a failure.
if (Test-Path -LiteralPath $signature) { Remove-Item -LiteralPath $signature -Force }

# The manifest must be exactly what release.ps1 writes for this exe: no byte
# order mark, no extra line, and the version asked for.
$size = (Get-Item -LiteralPath $exe).Length
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash.ToLowerInvariant()
$expected = "version=$Version`nsize=$size`nsha256=$hash`n"
$actual = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($manifest))
if ($actual -cne $expected) {
    throw "update.txt does not describe version $Version and the staged islora.exe.`nExpected:`n${expected}Found:`n$actual"
}

$setupHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setup).Hash.ToLowerInvariant()
$expected = "$hash  islora.exe`n$setupHash  islora-setup.exe`n"
$actual = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($sums))
if ($actual -cne $expected) {
    throw "SHA256SUMS.txt does not describe the staged files.`nExpected:`n${expected}Found:`n$actual"
}

# An exe built without the key in the source would refuse every later update.
# Latin-1 keeps one character per byte, so this is a byte search.
$content = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
if ($content.IndexOf($sourceKey, [StringComparison]::Ordinal) -lt 0) {
    throw "The staged islora.exe does not contain the RELEASE_PUBLIC_KEY in $source. Build it again with release.ps1."
}

if (-not $NoUpload) {
    $gh = (Get-Command gh -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1).Source
    if (-not $gh) { throw 'The GitHub CLI (gh) was not found on PATH.' }
    Push-Location -LiteralPath $repo
    try {
        $json = Invoke-Native $gh 'release', 'view', "v$Version", '--json', 'isDraft,assets'
    } finally {
        Pop-Location
    }
    $release = ($json -join "`n") | ConvertFrom-Json
    if (-not $release.isDraft) { throw "Release v$Version is not a draft." }
    # What users get has to be what was staged and signed here.
    foreach ($file in $exe, $setup, $sums) {
        $name = [IO.Path]::GetFileName($file)
        $assets = @($release.assets | Where-Object { $_.name -ceq $name })
        if ($assets.Count -ne 1) { throw "The draft release v$Version has no $name." }
        # No digest is a failure too: the size alone does not tell two builds apart.
        if (-not $assets[0].digest) {
            throw "gh reports no digest for $name in the draft release v$Version, so it cannot be compared with the staged one."
        }
        $local = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()
        if ($assets[0].digest -ne "sha256:$local") {
            throw "$name in the draft release v$Version differs from the staged one."
        }
    }
}

$openssl = Find-OpenSsl
$publicDer = Join-Path ([IO.Path]::GetTempPath()) "islora-pub-$([Guid]::NewGuid().ToString('N')).der"
$verified = $false
try {
    # A P-256 public key in DER: a fixed header, 04, then X and Y.
    $hex = '3059301306072a8648ce3d020106082a8648ce3d03010703420004' + $PublicKeyHex
    $der = New-Object byte[] ($hex.Length / 2)
    for ($i = 0; $i -lt $der.Length; $i++) {
        $der[$i] = [Convert]::ToByte($hex.Substring(2 * $i, 2), 16)
    }
    [IO.File]::WriteAllBytes($publicDer, $der)

    Invoke-Native $openssl 'dgst', '-sha256', '-sign', $Key, '-out', $signature, $manifest
    Write-Host 'Checking the signature against the public key...'
    try {
        Invoke-Native $openssl 'dgst', '-sha256', '-keyform', 'DER', '-verify', $publicDer,
            '-signature', $signature, $manifest
    } catch {
        throw "The signature does not match the public key: this is not the release key. ($_)"
    }
    $verified = $true
} finally {
    Remove-Item -LiteralPath $publicDer -Force -ErrorAction SilentlyContinue
    if (-not $verified -and (Test-Path -LiteralPath $signature)) {
        Remove-Item -LiteralPath $signature -Force
    }
}
Write-Host "Signature: $signature"

if ($NoUpload) {
    Write-Host '-NoUpload: nothing was uploaded.'
    return
}

Push-Location -LiteralPath $repo
try {
    # --clobber lets a run that failed after the upload be repeated.
    Invoke-Native $gh 'release', 'upload', "v$Version", $manifest, $signature, '--clobber'
    Invoke-Native $gh 'release', 'edit', "v$Version", '--draft=false', '--latest'
} finally {
    Pop-Location
}
Write-Host "Published v$Version."
