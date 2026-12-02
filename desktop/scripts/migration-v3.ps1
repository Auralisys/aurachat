<#
.SYNOPSIS
  Operational path of the AuraChat v2 -> v3 history migration (Firestore user tree + local cache).

.DESCRIPTION
  A thin wrapper: every step is the Rust engine in desktop/src-tauri/src/migration_v3.rs, the same code the
  app commands run. This script only builds the test binary, sets the confirmations and prints the result.
  It never runs desktop/scripts/migrate-firestore-user.py (the old early-development migration).

  No-write modes
    test              synthetic tests on the fake Firestore (no network, no emulator): migration_v3:: and sync::
    rehearse          the whole cycle on the Firestore emulator with firestore.rules loaded
                      (needs the Firebase CLI and Java, as "npm test" in rules-tests)
    status            v2 / v3 / empty / unsupported
    preflight         what a migration would read and write, blockers and warnings; writes nothing
    verify-download   what a new v3 computer downloads from the account, checked against the account
    rollback-preview  what a rollback would change and whether it would lose v3 writes; writes nothing
    list-backups      backups of this computer for -Uid (files only)
    verify-backup     checks a backup file for -Uid: integrity, counts, pristine or not (files only)

  Write modes (they need -Execute and -ConfirmUid <uid>)
    migrate           backup, then v2 -> v3, then checks; the v3 marker is written last
    rollback          restores the v2 tree from the backup; refuses when v3 writes would be lost unless
                      -AcceptLoss is given
    PREREQUISITE: AuraChat must be closed on EVERY device of the account, this computer and all others, before
    migrate or rollback starts, and stay closed until it ends. There is no atomicity across devices: a v2 client
    that is still open can write to the tree while the migration runs, and the periodic re-read of the marker by
    v3 clients (about 20 s) is not a protection for the cutover. The script can only check this computer (error
    app_running; app_check_failed when the process check itself fails, which also blocks); the other devices are
    yours to close. The "active devices" line of preflight is a hint, not a proof.

  The confirmations belong to one invocation: AURACHAT_MIGRATION_* and FIRESTORE_EMULATOR_HOST already present in
  the environment are cleared for the run and restored afterwards, so only the flags given to this command count.

  Against the real account every mode needs -AllowReal (and the app configured: Firebase login in
  %APPDATA%\dev.aurachat.desktop\config.json). Against an emulator pass -Emulator 127.0.0.1:<port>;
  the engine refuses a host that is not this computer.

.EXAMPLE
  .\desktop\scripts\migration-v3.ps1 test
  .\desktop\scripts\migration-v3.ps1 rehearse
  .\desktop\scripts\migration-v3.ps1 preflight -AllowReal
  .\desktop\scripts\migration-v3.ps1 migrate -AllowReal -Execute -ConfirmUid <uid shown by preflight/status>
  .\desktop\scripts\migration-v3.ps1 rollback-preview -AllowReal
  .\desktop\scripts\migration-v3.ps1 rollback -AllowReal -Execute -ConfirmUid <uid> [-Backup history-v2-<uid>-<ms>.json] [-AcceptLoss]

  Exit codes: 0 done, 1 the engine, a gate or a test failed (the error code is printed, e.g.
  real_account_not_allowed, execute_not_confirmed, app_running, app_check_failed,
  download_verification_failed with the mismatches), 2 "rehearse" without the Firebase CLI.
  Edit nothing while "rehearse" runs: it builds the test binary and starts and stops the emulator on port 8186.
  The script itself (consents per invocation, exit codes) is checked with a fake runner by
  desktop\tests\migration-v3-script.ps1; it needs neither Rust, an emulator nor an account.
#>

[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [ValidateSet('test', 'rehearse', 'status', 'preflight', 'verify-download', 'rollback-preview', 'list-backups', 'verify-backup', 'migrate', 'rollback', '_rehearsal')]
    [string]$Mode,
    [string]$Emulator,
    [switch]$AllowReal,
    [switch]$Execute,
    [string]$ConfirmUid,
    [string]$Uid,
    [string]$Backup,
    [switch]$AcceptLoss,
    [string]$ConfigDir
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$native = Join-Path $repo 'desktop\tests\run-native.ps1'
$tests = 'migration_v3::'

function Invoke-Native([string[]]$TestArguments, [scriptblock]$OnLine) {
    try {
        & $native -TestArguments $TestArguments | ForEach-Object { & $OnLine $_ }
        return $true
    } catch {
        Write-Host "FAILED: $($_.Exception.Message)"
        return $false
    }
}

$names = 'FIRESTORE_EMULATOR_HOST', 'AURACHAT_MIGRATION_OP', 'AURACHAT_MIGRATION_BACKUP', 'AURACHAT_MIGRATION_ACCEPT_LOSS', 'AURACHAT_MIGRATION_ALLOW_REAL',
    'AURACHAT_MIGRATION_EXECUTE', 'AURACHAT_MIGRATION_CONFIRM_UID', 'AURACHAT_MIGRATION_UID', 'AURACHAT_MIGRATION_CONFIG_DIR'
$saved = @{}
foreach ($name in $names) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    # The confirmations belong to this invocation only: a value left in the environment by an earlier session must
    # not stand in for a flag. The one value kept is the emulator host that "firebase emulators:exec" sets for the
    # inner mode.
    foreach ($name in $names) {
        if ($Mode -eq '_rehearsal' -and $name -eq 'FIRESTORE_EMULATOR_HOST') { continue }
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    switch ($Mode) {
        'test' {
            $ok = Invoke-Native @($tests, 'sync::') { param($line) Write-Host $line }
            exit ([int](-not $ok))
        }
        'rehearse' {
            if (-not (Get-Command firebase -ErrorAction SilentlyContinue)) { Write-Host 'The Firebase CLI (firebase-tools) and Java are needed for the emulator, as for "npm test" in rules-tests.'; exit 2 }
            Push-Location (Join-Path $repo 'rules-tests')
            try {
                # The emulator runs the inner mode with FIRESTORE_EMULATOR_HOST set, then stops.
                & firebase emulators:exec --config firebase.json --only firestore --project demo-aurachat 'powershell -NoProfile -ExecutionPolicy Bypass -File ..\desktop\scripts\migration-v3.ps1 _rehearsal'
                exit $LASTEXITCODE
            } finally { Pop-Location }
        }
        '_rehearsal' {
            $ok = Invoke-Native @("${tests}rehearsal::emulator_rehearsal", '--ignored', '--exact', '--nocapture', '--test-threads=1') { param($line) Write-Host $line }
            exit ([int](-not $ok))
        }
        default {
            if ($Emulator) { $env:FIRESTORE_EMULATOR_HOST = $Emulator }
            $env:AURACHAT_MIGRATION_OP = $Mode
            if ($Backup) { $env:AURACHAT_MIGRATION_BACKUP = $Backup }
            if ($AcceptLoss) { $env:AURACHAT_MIGRATION_ACCEPT_LOSS = '1' }
            if ($AllowReal) { $env:AURACHAT_MIGRATION_ALLOW_REAL = '1' }
            if ($Execute) { $env:AURACHAT_MIGRATION_EXECUTE = '1' }
            if ($ConfirmUid) { $env:AURACHAT_MIGRATION_CONFIRM_UID = $ConfirmUid }
            if ($Uid) { $env:AURACHAT_MIGRATION_UID = $Uid }
            if ($ConfigDir) { $env:AURACHAT_MIGRATION_CONFIG_DIR = $ConfigDir }
            $ok = Invoke-Native @("${tests}rehearsal::operation", '--ignored', '--exact', '--nocapture', '--test-threads=1') {
                param($line)
                # libtest writes the line right after "test <name> ... " with --nocapture, so it is not at line start.
                if ($line -match 'AURACHAT-MIGRATION RESULT (.*)$') { $Matches[1] | ConvertFrom-Json | ConvertTo-Json -Depth 30 | Write-Host }
                elseif ($line -match '(AURACHAT-MIGRATION ERROR .*)$') { Write-Host $Matches[1] }
            }
            exit ([int](-not $ok))
        }
    }
} finally {
    foreach ($name in $names) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
}
