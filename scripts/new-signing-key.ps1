# Creates the key that signs Islora releases: ECDSA P-256, encrypted with
# AES-256. openssl asks for the password itself; this script never sees it.
# Run it in your own terminal, once. The key file never goes into the repository.
param(
    [string]$Path = (Join-Path $env:USERPROFILE '.islora\update-key.pem')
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

$full = [IO.Path]::GetFullPath(
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path))

# Refuse this repository, and any other checkout or worktree of it.
$repo = (Resolve-Path -LiteralPath "$PSScriptRoot\..").ProviderPath.TrimEnd('\')
$inside = $full.StartsWith("$repo\", [StringComparison]::OrdinalIgnoreCase)
$folder = Split-Path $full
while ($folder -and -not $inside) {
    $inside = Test-Path -LiteralPath (Join-Path $folder 'crates\island-app')
    $folder = Split-Path $folder
}
if ($inside) {
    throw "Refusing to create the key inside the repository: $full"
}
if (Test-Path -LiteralPath $full) {
    throw "A file already exists, and a signing key is never overwritten: $full"
}

$openssl = Find-OpenSsl
[IO.Directory]::CreateDirectory((Split-Path $full)) | Out-Null
$publicPem = Join-Path ([IO.Path]::GetTempPath()) "islora-pub-$([Guid]::NewGuid().ToString('N')).pem"
$done = $false
try {
    Write-Host 'openssl now asks for a new password for the key, twice.'
    # openssl prints to stderr; only its exit code says whether it failed.
    $ErrorActionPreference = 'Continue'
    & $openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 `
        -pkeyopt ec_param_enc:named_curve -aes-256-cbc -out $full -outpubkey $publicPem
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -ne 0) { throw "openssl could not create the key (exit code $code)." }

    $header = Get-Content -LiteralPath $full -TotalCount 1
    if ($header -cne '-----BEGIN ENCRYPTED PRIVATE KEY-----') {
        throw 'openssl did not write an encrypted key.'
    }

    $base64 = (Get-Content -LiteralPath $publicPem | Where-Object { $_ -notmatch '^-' }) -join ''
    $der = [Convert]::FromBase64String($base64)
    $hex = ([BitConverter]::ToString($der) -replace '-', '').ToLowerInvariant()
    # A P-256 public key in DER: a fixed header, 04, then X and Y.
    $prefix = '3059301306072a8648ce3d020106082a8648ce3d03010703420004'
    if ($der.Length -ne 91 -or -not $hex.StartsWith($prefix)) {
        throw 'openssl did not write a P-256 public key.'
    }
    $done = $true
} finally {
    Remove-Item -LiteralPath $publicPem -Force -ErrorAction SilentlyContinue
    # The path was free before this run, so a half-made key is ours to remove.
    if (-not $done -and (Test-Path -LiteralPath $full)) {
        Remove-Item -LiteralPath $full -Force
    }
}

Write-Host ''
Write-Host "Signing key: $full"
Write-Host 'Public key, for RELEASE_PUBLIC_KEY in crates\island-app\src\platform\update_verify.rs:'
Write-Output $hex.Substring($prefix.Length)
Write-Host ''
Write-Host 'Back up the key file and remember its password. Without both, installed'
Write-Host 'copies of Islora can no longer be updated.'
