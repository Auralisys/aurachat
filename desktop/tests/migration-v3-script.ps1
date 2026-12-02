<#
.SYNOPSIS
  Checks that every invocation of desktop/scripts/migration-v3.ps1 starts from a clean environment: the
  confirmations of an earlier session (AURACHAT_MIGRATION_*) must not count for the current command.

.DESCRIPTION
  The script is copied into a throw-away repository tree whose cargo runner and Firebase CLI are fakes that only
  record the environment they receive. Nothing is compiled, no emulator starts, no network is used and no real
  configuration or credential is read. The environment of this process is restored on exit.

  .\desktop\tests\migration-v3-script.ps1 [-Script <another copy of migration-v3.ps1>]
  Exit code: 0 all checks passed, 1 at least one failed.
#>
param([string]$Script = (Join-Path $PSScriptRoot '..\scripts\migration-v3.ps1'))
$ErrorActionPreference = 'Stop'
$Script = (Resolve-Path $Script).Path
$consents = 'AURACHAT_MIGRATION_OP', 'AURACHAT_MIGRATION_BACKUP', 'AURACHAT_MIGRATION_ACCEPT_LOSS', 'AURACHAT_MIGRATION_ALLOW_REAL',
    'AURACHAT_MIGRATION_EXECUTE', 'AURACHAT_MIGRATION_CONFIRM_UID', 'AURACHAT_MIGRATION_UID', 'AURACHAT_MIGRATION_CONFIG_DIR'
$names = @('FIRESTORE_EMULATOR_HOST') + $consents
$leftovers = @{
    FIRESTORE_EMULATOR_HOST = '127.0.0.1:9'; AURACHAT_MIGRATION_OP = 'rollback'; AURACHAT_MIGRATION_BACKUP = 'leftover.json'
    AURACHAT_MIGRATION_ACCEPT_LOSS = '1'; AURACHAT_MIGRATION_ALLOW_REAL = '1'; AURACHAT_MIGRATION_EXECUTE = '1'
    AURACHAT_MIGRATION_CONFIRM_UID = 'leftover-uid'; AURACHAT_MIGRATION_UID = 'leftover-uid'; AURACHAT_MIGRATION_CONFIG_DIR = 'C:\leftover'
}

$root = Join-Path ([IO.Path]::GetTempPath()) "aurachat-migration-script-$PID"
$copy = Join-Path $root 'desktop\scripts\migration-v3.ps1'
$runner = Join-Path $root 'desktop\tests\run-native.ps1'
$bin = Join-Path $root 'bin'
$seenByRunner = Join-Path $root 'desktop\tests\seen.json'
$seenByFirebase = Join-Path $bin 'firebase-seen.txt'
$originalPath = $env:PATH
$originalValues = @{}
foreach ($name in $names) { $originalValues[$name] = [Environment]::GetEnvironmentVariable($name) }

$failures = [System.Collections.Generic.List[string]]::new()
function Check([bool]$Condition, [string]$What) {
    if ($Condition) { Write-Host "PASS $What" } else { Write-Host "FAIL $What"; $failures.Add($What) }
}

function Set-Environment([hashtable]$Values) {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $Values[$name]) }
}

function New-FakeRepository {
    New-Item -ItemType Directory -Force (Split-Path $copy), (Split-Path $runner), $bin, (Join-Path $root 'rules-tests') | Out-Null
    Copy-Item $Script $copy
    # The runner and the Firebase CLI only write down what they were given.
    $list = ($names | ForEach-Object { "'$_'" }) -join ', '
    Set-Content -Path $runner -Encoding UTF8 -Value @"
param([string[]]`$TestArguments = @())
`$seen = [ordered]@{ arguments = `$TestArguments }
foreach (`$name in $list) { `$seen[`$name] = [Environment]::GetEnvironmentVariable(`$name) }
`$seen | ConvertTo-Json | Set-Content (Join-Path `$PSScriptRoot 'seen.json')
`$test = 'test migration_v3::rehearsal::operation ... '
if (Test-Path (Join-Path `$PSScriptRoot 'fail')) { Write-Output (`$test + 'AURACHAT-MIGRATION ERROR fake_error_code'); throw 'Native tests failed' }
Write-Output ('running 1 test'); Write-Output (`$test + 'AURACHAT-MIGRATION RESULT {"fake":true}')
"@
    Set-Content -Path (Join-Path $bin 'firebase.cmd') -Encoding ASCII -Value @(
        '@echo off', 'set AURACHAT_MIGRATION_ > "%~dp0firebase-seen.txt" 2>nul', 'set FIRESTORE_EMULATOR_HOST >> "%~dp0firebase-seen.txt" 2>nul', 'exit /b 0')
}

# Runs the copy of the script with exactly the environment `$Env` (every other variable of the list is unset).
function Invoke-Script([hashtable]$Parameters, [hashtable]$Env = @{}) {
    Remove-Item $seenByRunner, $seenByFirebase -ErrorAction SilentlyContinue
    Set-Environment $Env
    $global:LASTEXITCODE = $null
    $output = & $copy @Parameters *>&1 | Out-String
    $exit = $LASTEXITCODE
    $after = @{}
    foreach ($name in $names) { $after[$name] = [Environment]::GetEnvironmentVariable($name) }
    $seen = $null
    if (Test-Path $seenByRunner) { $seen = Get-Content -Raw $seenByRunner | ConvertFrom-Json }
    $firebase = ''
    if (Test-Path $seenByFirebase) { $firebase = [string](Get-Content -Raw $seenByFirebase) }
    Set-Environment @{}
    [pscustomobject]@{ Exit = $exit; Seen = $seen; Firebase = $firebase; After = $after; Output = $output }
}

function Same-Environment($After, [hashtable]$Expected) {
    foreach ($name in $names) { if ($After[$name] -ne $Expected[$name]) { return $false } }
    return $true
}

try {
    New-FakeRepository
    $env:PATH = "$bin;$originalPath"

    $run = Invoke-Script @{ Mode = 'preflight' } $leftovers
    Check ($run.Exit -eq 0 -and $null -ne $run.Seen) 'preflight without flags runs the engine and exits 0'
    Check ($run.Seen.AURACHAT_MIGRATION_OP -eq 'preflight') 'the operation is the one asked for, not the leftover one'
    # The real test binary writes the line right after "test <name> ... " (libtest, --nocapture), not at line start.
    Check ($run.Output -match '"fake":\s*true') 'the result of the engine is printed even though libtest puts it after the test name'
    foreach ($name in $consents | Where-Object { $_ -ne 'AURACHAT_MIGRATION_OP' }) {
        Check ($null -eq $run.Seen.$name) "leftover $name does not reach the engine"
    }
    Check ($null -eq $run.Seen.FIRESTORE_EMULATOR_HOST) 'a leftover FIRESTORE_EMULATOR_HOST does not redirect a real-account run'
    Check (Same-Environment $run.After $leftovers) 'the environment of the caller is restored (contaminated values come back)'

    $run = Invoke-Script @{ Mode = 'migrate'; AllowReal = $true } $leftovers
    Check ($run.Seen.AURACHAT_MIGRATION_ALLOW_REAL -eq '1') 'an explicit -AllowReal is passed'
    Check ($null -eq $run.Seen.AURACHAT_MIGRATION_EXECUTE) 'a leftover EXECUTE does not stand in for -Execute'
    Check ($null -eq $run.Seen.AURACHAT_MIGRATION_CONFIRM_UID) 'a leftover CONFIRM_UID does not stand in for -ConfirmUid'

    $run = Invoke-Script @{ Mode = 'rollback'; AllowReal = $true; Execute = $true; ConfirmUid = 'u1'; Uid = 'u1'; AcceptLoss = $true; Backup = 'b.json'; ConfigDir = 'C:\cfg'; Emulator = '127.0.0.1:8186' } $leftovers
    $expected = @{ AURACHAT_MIGRATION_OP = 'rollback'; AURACHAT_MIGRATION_ALLOW_REAL = '1'; AURACHAT_MIGRATION_EXECUTE = '1'; AURACHAT_MIGRATION_CONFIRM_UID = 'u1'
        AURACHAT_MIGRATION_UID = 'u1'; AURACHAT_MIGRATION_ACCEPT_LOSS = '1'; AURACHAT_MIGRATION_BACKUP = 'b.json'; AURACHAT_MIGRATION_CONFIG_DIR = 'C:\cfg'
        FIRESTORE_EMULATOR_HOST = '127.0.0.1:8186' }
    foreach ($name in $expected.Keys) { Check ($run.Seen.$name -eq $expected[$name]) "explicit flag reaches the engine as $name=$($expected[$name])" }

    $run = Invoke-Script @{ Mode = 'status' } @{}
    Check ($run.Exit -eq 0 -and $run.Seen.AURACHAT_MIGRATION_OP -eq 'status' -and $null -eq $run.Seen.AURACHAT_MIGRATION_ALLOW_REAL) 'a clean environment stays clean'

    $run = Invoke-Script @{ Mode = 'test' } $leftovers
    Check ($run.Exit -eq 0 -and ($run.Seen.arguments -join ' ') -eq 'migration_v3:: sync::') 'test mode runs the synthetic tests'
    foreach ($name in $names) { Check ($null -eq $run.Seen.$name) "test mode does not pass the leftover $name" }
    Check (Same-Environment $run.After $leftovers) 'test mode restores the environment'

    $run = Invoke-Script @{ Mode = 'rehearse' } $leftovers
    Check ($run.Exit -eq 0 -and (Test-Path (Join-Path $bin 'firebase-seen.txt'))) 'rehearse reaches the Firebase CLI'
    Check ($run.Firebase -notmatch 'AURACHAT_MIGRATION_') 'rehearse does not pass leftover AURACHAT_MIGRATION_* to the emulator command'
    Check (Same-Environment $run.After $leftovers) 'rehearse restores the environment'

    $emulator = $leftovers.Clone()
    $emulator.FIRESTORE_EMULATOR_HOST = '127.0.0.1:8186'
    $run = Invoke-Script @{ Mode = '_rehearsal' } $emulator
    Check ($run.Exit -eq 0 -and ($run.Seen.arguments -join ' ') -match 'emulator_rehearsal') 'the inner rehearsal mode runs the emulator test'
    Check ($run.Seen.FIRESTORE_EMULATOR_HOST -eq '127.0.0.1:8186') 'the inner rehearsal mode keeps the emulator host set by emulators:exec'
    foreach ($name in $consents) { Check ($null -eq $run.Seen.$name) "the inner rehearsal mode does not pass the leftover $name" }
    Check (Same-Environment $run.After $emulator) 'the inner rehearsal mode restores the environment'

    Set-Content (Join-Path (Split-Path $runner) 'fail') 'x'
    $run = Invoke-Script @{ Mode = 'preflight'; AllowReal = $true } $leftovers
    Check ($run.Exit -eq 1 -and $run.Output -match 'FAILED') 'a failing engine run exits 1'
    Check ($run.Output -match 'AURACHAT-MIGRATION ERROR fake_error_code') 'a failing engine run prints its error code'
    Check (Same-Environment $run.After $leftovers) 'a failing run restores the environment too'
} finally {
    $env:PATH = $originalPath
    Set-Environment $originalValues
    Remove-Item $root -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failures.Count) { Write-Host "$($failures.Count) check(s) failed"; exit 1 }
Write-Host 'all checks passed'
exit 0
