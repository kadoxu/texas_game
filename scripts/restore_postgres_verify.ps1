param(
    [Parameter(Mandatory = $true)][string]$BackupFile,
    [string]$RestoreDatabase = "texas_holdem_restore_check",
    [string]$AdminDatabase = "postgres"
)

$ErrorActionPreference = "Stop"

function Find-PgTool([string]$Name) {
    $command = Get-Command $Name -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    $candidate = Get-ChildItem -Path "C:\Program Files\PostgreSQL", "D:\xiangmu\pgsql" -Filter "$Name.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($candidate) { return $candidate.FullName }
    throw "$Name.exe was not found."
}

foreach ($name in @("PGHOST", "PGPORT", "PGUSER", "PGPASSWORD")) {
    if (-not (Get-Item "Env:$name" -ErrorAction SilentlyContinue)) { throw "$name must be set in the environment." }
}
if (-not (Test-Path -LiteralPath $BackupFile -PathType Leaf)) { throw "Backup file was not found." }

$psql = Find-PgTool "psql"
$pgRestore = Find-PgTool "pg_restore"
$safeName = $RestoreDatabase -replace "[^A-Za-z0-9_]", "_"
if ($safeName -ne $RestoreDatabase) { throw "RestoreDatabase may only contain letters, numbers, and underscores." }

& $psql --host $env:PGHOST --port $env:PGPORT --username $env:PGUSER --dbname $AdminDatabase --no-psqlrc --set ON_ERROR_STOP=1 --command "DROP DATABASE IF EXISTS `"$safeName`";" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Unable to drop the temporary restore database. Use a PostgreSQL administrator role." }
& $psql --host $env:PGHOST --port $env:PGPORT --username $env:PGUSER --dbname $AdminDatabase --no-psqlrc --set ON_ERROR_STOP=1 --command "CREATE DATABASE `"$safeName`";" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Unable to create the temporary restore database. Use a PostgreSQL administrator role or a dedicated restore role." }
try {
    & $pgRestore --host $env:PGHOST --port $env:PGPORT --username $env:PGUSER --dbname $safeName --no-owner --exit-on-error $BackupFile
    if ($LASTEXITCODE -ne 0) { throw "pg_restore failed with exit code $LASTEXITCODE." }
    $tables = & $psql --host $env:PGHOST --port $env:PGPORT --username $env:PGUSER --dbname $safeName --no-psqlrc --tuples-only --no-align --command "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public';"
    [pscustomobject]@{ Status = "passed"; RestoreDatabase = $safeName; PublicTables = ($tables -join '').Trim() } | ConvertTo-Json -Compress
}
finally {
    & $psql --host $env:PGHOST --port $env:PGPORT --username $env:PGUSER --dbname $AdminDatabase --no-psqlrc --set ON_ERROR_STOP=1 --command "DROP DATABASE IF EXISTS `"$safeName`";" | Out-Null
}
