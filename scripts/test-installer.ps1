# Installs, upgrades, migrates and uninstalls the staged islora-setup.exe for
# real. It changes the Start menu, the startup entry and the settings of the
# account it runs under, so it only runs on a throwaway CI machine.
param(
    [Parameter(Mandatory)]
    [string]$PreviousStandaloneExe,
    [Parameter(Mandatory)]
    [ValidateSet('en', 'tr')]
    [string]$Language,
    [string]$Stage = "$PSScriptRoot\..\target\release-stage"
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This test changes the real user account. It runs only on a GitHub-hosted runner.'
}

$setup = Join-Path (Resolve-Path $Stage) 'islora-setup.exe'
$staged = Join-Path (Resolve-Path $Stage) 'islora.exe'
$version = (Get-Content (Join-Path $Stage 'update.txt') | Select-String '^version=(.+)$').Matches[0].Groups[1].Value
$app = Join-Path $env:LOCALAPPDATA 'Programs\Islora'
$exe = Join-Path $app 'islora.exe'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Islora.lnk'
$settings = Join-Path $env:APPDATA 'Islora'
$config = Join-Path $settings 'config.toml'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{AE535796-F903-4877-8D05-D3931D46433F}_is1'
$work = Join-Path $env:RUNNER_TEMP "islora-setup-test-$Language"
# A machine where Islora was ever used is not a throwaway one.
if ((Test-Path $entry) -or (Test-Path $settings) -or (Test-Path $app) -or
    (Get-ItemProperty $run -ErrorAction SilentlyContinue).Islora -or
    (Get-Process islora -ErrorAction SilentlyContinue)) {
    throw 'Islora is already used on this account. Nothing was changed.'
}
New-Item -ItemType Directory -Force $work | Out-Null

function Assert([bool]$Condition, [string]$What) {
    if (-not $Condition) { throw "FAILED: $What" }
    Write-Host "  ok: $What"
}
function Wait-Until([scriptblock]$Condition, [int]$Seconds = 20) {
    $end = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $end) { return $false }
        Start-Sleep -Milliseconds 200
    }
    $true
}
function Invoke-Program([string]$File, [string[]]$Options) {
    $process = Start-Process $File -ArgumentList $Options -PassThru
    if (-not $process.WaitForExit(120000)) { $process.Kill(); throw "$File did not end" }
    $process.ExitCode
}
$round = 0
function Install([string[]]$Options = @()) {
    $script:round++
    $log = Join-Path $work "setup-$script:round.log"
    $code = Invoke-Program $setup (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LANG=$Language", "/LOG=`"$log`"") + $Options)
    if ($code -ne 0) { Get-Content $log -Tail 15 | Out-Host }
    $code
}
function Uninstall([string[]]$Options = @()) {
    $code = Invoke-Program (Join-Path $app 'unins000.exe') (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $Options)
    # The uninstaller removes itself, and the folder, a moment after it ends.
    if ($code -eq 0) { Wait-Until { -not (Test-Path $app) } | Out-Null }
    $code
}
function Get-RunEntry { (Get-ItemProperty $run -ErrorAction SilentlyContinue).Islora }
function Set-RunEntry([string]$Command) {
    if (-not (Test-Path $run)) { New-Item $run | Out-Null }
    Set-ItemProperty $run Islora $Command
}
function Get-Hash([string]$File) { (Get-FileHash -Algorithm SHA256 -LiteralPath $File).Hash }
function Get-Copies([string]$Path) { @(Get-Process ([IO.Path]::GetFileNameWithoutExtension($Path)) -ErrorAction SilentlyContinue | Where-Object Path -eq $Path) }
function Start-Copy([string]$Path) {
    Start-Process $Path | Out-Null
    Assert (Wait-Until { (Get-Copies $Path).Count -eq 1 }) "started $Path"
    # Its message loop has to run before it can be asked to close.
    Start-Sleep -Seconds 4
    Assert ((Get-Copies $Path).Count -eq 1) 'it keeps running'
}

Write-Host "1. Fresh install ($Language)"
Assert ((Install) -eq 0) 'setup succeeds'
Assert ((Get-Hash $exe) -eq (Get-Hash $staged)) 'the installed exe is the staged one'
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
Assert ($link.TargetPath -eq $exe) 'the Start menu entry starts it'
$record = Get-ItemProperty $entry
Assert ($record.DisplayName -eq 'Islora' -and $record.DisplayVersion -eq $version) 'installed apps shows the version'
Assert ($record.'Inno Setup: Language' -ceq $Language) "setup saved the $Language language for this installation"
Assert ($null -eq (Get-RunEntry)) 'the startup entry is left to the app'
Assert ((Get-Copies $exe).Count -eq 0) 'a silent setup starts nothing that was not running'

Write-Host '2. First start and the version after an update from inside the app'
Set-ItemProperty $entry DisplayVersion '0.0.1'
Start-Copy $exe
Assert ((Get-ItemProperty $entry).DisplayVersion -eq $version) 'the app corrected its version'
Assert ((Get-RunEntry) -eq "`"$exe`"") 'the app starts with Windows'
Assert (Test-Path $config) 'the app wrote its settings'

Write-Host '3. Install over the running app'
$before = (Get-Copies $exe)[0].Id
Assert ((Install) -eq 0) 'setup succeeds'
Assert (Wait-Until { (Get-Copies $exe).Count -eq 1 }) 'the app runs again'
Assert ((Get-Copies $exe)[0].Id -ne $before) 'it is a new process'
Start-Sleep -Seconds 4

Write-Host '4. An older setup changes nothing'
Set-ItemProperty $entry DisplayVersion '99.0.0'
Assert ((Install) -ne 0) 'setup refuses'
Assert ((Get-Copies $exe).Count -eq 1) 'the app was not closed'
Set-ItemProperty $entry DisplayVersion $version

Write-Host '5. Uninstall the running app'
Set-Content "$exe.old" 'left by an update'
$settingsBefore = Get-Hash $config
Assert ((Uninstall) -eq 0) 'uninstall succeeds'
Assert (-not (Test-Path $app)) 'its folder is gone'
Assert (-not (Test-Path $shortcut)) 'the Start menu entry is gone'
Assert (-not (Test-Path $entry)) 'installed apps no longer lists it'
Assert ($null -eq (Get-RunEntry)) 'the startup entry is gone'
Assert ((Get-Hash $config) -eq $settingsBefore) 'the settings are untouched'

Write-Host '6. Install again with kept settings'
Assert ((Install) -eq 0) 'setup succeeds'
Assert ((Get-RunEntry) -eq "`"$exe`"") 'starting with Windows is back'
Assert ((Uninstall '/DELETESETTINGS') -eq 0) 'uninstall succeeds'
Assert (-not (Test-Path $settings)) 'the published build starts with clean settings'

Write-Host '7. Upgrade from a published standalone version'
$oldFolder = Join-Path $work 'Eski kopya ğ'
New-Item -ItemType Directory -Force $oldFolder | Out-Null
$old = Join-Path $oldFolder 'islora (1).exe'
Assert ((Get-Hash $PreviousStandaloneExe) -ne (Get-Hash $staged)) 'the previous exe differs from the candidate'
Copy-Item -LiteralPath $PreviousStandaloneExe -Destination $old
Set-RunEntry "`"$old`""
Start-Copy $old
Assert (Test-Path $config) 'the previous version wrote its settings'
Assert ((Install) -eq 0) 'setup succeeds'
Assert ((Get-Copies $old).Count -eq 0) 'the old copy was closed'
Assert (Wait-Until { (Get-Copies $exe).Count -eq 1 }) 'the installed copy took over'
Assert ((Get-Hash $exe) -eq (Get-Hash $staged)) 'the installed exe is the release candidate'
Assert ((Get-ItemProperty $entry).'Inno Setup: Language' -ceq $Language) "the upgrade saved the $Language language"
Assert ((Get-RunEntry) -eq "`"$exe`"") 'the startup entry moved'
Assert (Test-Path $old) 'without being asked, the old exe stays'
Start-Sleep -Seconds 4
Assert ((Uninstall) -eq 0) 'uninstall succeeds'
Set-RunEntry "`"$old`""
Assert ((Install '/MOVEOLDCOPY=1') -eq 0) 'setup succeeds'
Assert (-not (Test-Path $old)) 'the old exe is gone when asked for'
$recycled = (New-Object -ComObject Shell.Application).NameSpace(10).Items() |
    Where-Object { $_.ExtendedProperty('System.Recycle.DeletedFrom') -eq $oldFolder }
Assert ($null -ne $recycled) 'it is in the Recycle Bin'
Assert (Test-Path $exe) 'the installed exe is not'

$link = Join-Path $work 'link'
New-Item -ItemType Junction -Path $link -Target $app | Out-Null
Set-RunEntry "`"$link\islora.exe`""
Assert ((Install '/MOVEOLDCOPY=1') -eq 0) 'setup succeeds'
Assert (Test-Path $exe) 'the installed exe, reached through a link, is not taken for an old one'
[IO.Directory]::Delete($link)

Write-Host '8. A copy that does not close'
$taken = $false
$mutex = New-Object System.Threading.Mutex($true, 'Local\Islora', [ref]$taken)
try {
    $modified = (Get-Item $exe).LastWriteTimeUtc
    Assert ((Install) -ne 0) 'setup gives up'
    Assert ((Uninstall) -ne 0) 'uninstall gives up'
    Assert ((Test-Path $exe) -and (Get-Item $exe).LastWriteTimeUtc -eq $modified) 'the app is untouched'
    Assert ((Test-Path $entry) -and (Get-RunEntry) -eq "`"$exe`"") 'its entries are too'
} finally {
    $mutex.Dispose()
}

Write-Host '9. Uninstall with another copy at startup, and with the settings'
Set-RunEntry '"C:\Elsewhere\islora.exe"'
$own = Join-Path $env:LOCALAPPDATA 'Islora\mine.txt'
New-Item -ItemType Directory -Force (Split-Path $own) | Out-Null
Set-Content $own 'not from Islora'
Assert ((Uninstall '/DELETESETTINGS') -eq 0) 'uninstall succeeds'
Assert ((Get-RunEntry) -eq '"C:\Elsewhere\islora.exe"') 'the entry of another copy stays'
Assert (-not (Test-Path $settings)) 'the settings are gone when asked for'
Assert (Test-Path $own) 'a file of the user beside them stays'
Remove-ItemProperty $run Islora
Remove-Item -LiteralPath $own
Write-Host "All installer checks passed ($Language)."
