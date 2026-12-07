param(
    [string]$OutputDirectory = ".\backups",
    [ValidateRange(1, 3650)][int]$RetentionDays = 14
)

$ErrorActionPreference = "Stop"

function Find-PgDump {
    $command = Get-Command pg_dump -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }

    $candidates = Get-ChildItem -Path "C:\Program Files\PostgreSQL", "D:\xiangmu\pgsql" `
        -Filter pg_dump.exe -Recurse -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending
    if ($candidates) {
        return $candidates[0].FullName
    }

    throw "pg_dump.exe was not found."
}

foreach ($name in @("PGHOST", "PGPORT", "PGUSER", "PGDATABASE", "PGPASSWORD")) {
    if (-not (Get-Item "Env:$name" -ErrorAction SilentlyContinue)) {
        throw "$name must be set in the environment. The value is never printed."
    }
}

$pgDump = Find-PgDump
$directory = [System.IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Path $directory -Force | Out-Null

$timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
$database = $env:PGDATABASE -replace "[^A-Za-z0-9_.-]", "_"
$output = Join-Path $directory "$database-$timestamp.dump"

& $pgDump `
    --host $env:PGHOST `
    --port $env:PGPORT `
    --username $env:PGUSER `
    --dbname $env:PGDATABASE `
    --format=custom `
    --no-owner `
    --file $output

if ($LASTEXITCODE -ne 0) {
    Remove-Item -LiteralPath $output -Force -ErrorAction SilentlyContinue
    throw "pg_dump failed with exit code $LASTEXITCODE."
}

$hash = (Get-FileHash -LiteralPath $output -Algorithm SHA256).Hash
$cutoff = (Get-Date).AddDays(-$RetentionDays)
$removed = Get-ChildItem -LiteralPath $directory -Filter "$database-*.dump" -File -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -ne $output -and $_.LastWriteTime -lt $cutoff }
foreach ($oldBackup in $removed) {
    Remove-Item -LiteralPath $oldBackup.FullName -Force
}
[pscustomobject]@{
    Status = "passed"
    File = $output
    Bytes = (Get-Item -LiteralPath $output).Length
    Sha256 = $hash
    RetentionDays = $RetentionDays
    RemovedOldBackups = @($removed).Count
} | ConvertTo-Json -Compress
