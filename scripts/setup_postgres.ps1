param(
    [string]$HostName = "127.0.0.1",
    [int]$Port = 5432,
    [string]$AdminUser = "postgres",
    [Parameter(Mandatory = $true)]
    [string]$AdminPassword,
    [string]$Database = "texas_holdem",
    [string]$AppUser = "texas_user",
    [Parameter(Mandatory = $true)]
    [string]$AppPassword
)

$ErrorActionPreference = "Stop"

function Find-Psql {
    $command = Get-Command psql -ErrorAction SilentlyContinue
    if ($command) {
        return $command.Source
    }

    $projectZipPsql = "D:\xiangmu\pgsql\bin\psql.exe"
    if (Test-Path $projectZipPsql) {
        return $projectZipPsql
    }

    $candidates = Get-ChildItem -Path "C:\Program Files\PostgreSQL" -Filter psql.exe -Recurse -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending
    if ($candidates) {
        return $candidates[0].FullName
    }

    throw "psql.exe was not found. Please install PostgreSQL command line tools first."
}

function Escape-SqlLiteral([string]$Value) {
    return $Value.Replace("'", "''")
}

function Invoke-Psql([string]$DatabaseName, [string]$Sql) {
    & $PsqlPath `
        --host $HostName `
        --port $Port `
        --username $AdminUser `
        --dbname $DatabaseName `
        --set ON_ERROR_STOP=1 `
        --command $Sql
}

$PsqlPath = Find-Psql

if ($AdminPassword.Trim().Length -gt 0) {
    $env:PGPASSWORD = $AdminPassword
}

$escapedAppPassword = Escape-SqlLiteral $AppPassword

Write-Host "Checking PostgreSQL connection..." -ForegroundColor Cyan
Invoke-Psql "postgres" "SELECT version();"

Write-Host "Creating game database user: $AppUser" -ForegroundColor Cyan
Invoke-Psql "postgres" @"
DO `$`$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '$AppUser') THEN
        CREATE ROLE $AppUser LOGIN PASSWORD '$escapedAppPassword';
    ELSE
        ALTER ROLE $AppUser LOGIN PASSWORD '$escapedAppPassword';
    END IF;
END
`$`$;
"@

$databaseExists = (& $PsqlPath `
    --host $HostName `
    --port $Port `
    --username $AdminUser `
    --dbname "postgres" `
    --tuples-only `
    --no-align `
    --command "SELECT 1 FROM pg_database WHERE datname = '$Database';").Trim()

if ($databaseExists -ne "1") {
    Write-Host "Creating database: $Database" -ForegroundColor Cyan
    & $PsqlPath `
        --host $HostName `
        --port $Port `
        --username $AdminUser `
        --dbname "postgres" `
        --set ON_ERROR_STOP=1 `
        --command "CREATE DATABASE $Database OWNER $AppUser;"
} else {
    Write-Host "Database already exists: $Database" -ForegroundColor Yellow
}

Write-Host "Granting database privileges..." -ForegroundColor Cyan
Invoke-Psql "postgres" "GRANT ALL PRIVILEGES ON DATABASE $Database TO $AppUser;"
Invoke-Psql $Database "GRANT ALL ON SCHEMA public TO $AppUser; ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON TABLES TO $AppUser; ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON SEQUENCES TO $AppUser;"

$databaseUrl = "postgres://${AppUser}:${AppPassword}@${HostName}:${Port}/${Database}"
Write-Host ""
Write-Host "PostgreSQL game account setup complete." -ForegroundColor Green
Write-Host "Backend DATABASE_URL:" -ForegroundColor Green
Write-Host "`$env:DATABASE_URL=`"$databaseUrl`""
