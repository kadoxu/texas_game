param(
    [string]$PgHome = "D:\xiangmu\pgsql",
    [string]$ServiceName = "postgresql-xiangmu-18",
    [int]$Port = 5432,
    [string]$AdminUser = "postgres",
    [Parameter(Mandatory = $true)]
    [string]$AdminPassword,
    [string]$AppDatabase = "texas_holdem",
    [string]$AppUser = "texas_user",
    [Parameter(Mandatory = $true)]
    [string]$AppPassword
)

$ErrorActionPreference = "Stop"

function Assert-Admin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw "Please run PowerShell as Administrator before executing this script."
    }
}

function Assert-File([string]$Path) {
    if (-not (Test-Path $Path)) {
        throw "Missing required file: $Path"
    }
}

Assert-Admin

$bin = Join-Path $PgHome "bin"
$data = Join-Path $PgHome "data"
$initdb = Join-Path $bin "initdb.exe"
$pgCtl = Join-Path $bin "pg_ctl.exe"
$pgIsReady = Join-Path $bin "pg_isready.exe"
$psql = Join-Path $bin "psql.exe"

Assert-File $initdb
Assert-File $pgCtl
Assert-File $pgIsReady
Assert-File $psql

if (-not (Test-Path $data)) {
    Write-Host "Initializing PostgreSQL data directory: $data" -ForegroundColor Cyan
    $pwFile = Join-Path $env:TEMP "texas_holdem_pg_init_password.txt"
    Set-Content -Path $pwFile -Value $AdminPassword -NoNewline -Encoding ASCII
    try {
        & $initdb -D $data -U $AdminUser --encoding=UTF8 --locale=C --auth=scram-sha-256 --pwfile=$pwFile
    } finally {
        Remove-Item -LiteralPath $pwFile -Force -ErrorAction SilentlyContinue
    }
} else {
    Write-Host "Data directory already exists, skipping initdb: $data" -ForegroundColor Yellow
}

$service = Get-Service -Name $ServiceName -ErrorAction SilentlyContinue
if (-not $service) {
    Write-Host "Registering PostgreSQL Windows service: $ServiceName" -ForegroundColor Cyan
    & $pgCtl register -N $ServiceName -D $data -o "-p $Port"
} else {
    Write-Host "Service already exists, skipping registration: $ServiceName" -ForegroundColor Yellow
}

$service = Get-Service -Name $ServiceName
if ($service.Status -ne "Running") {
    Write-Host "Starting PostgreSQL service: $ServiceName" -ForegroundColor Cyan
    Start-Service $ServiceName
}

Write-Host "Waiting for PostgreSQL to accept connections..." -ForegroundColor Cyan
for ($i = 1; $i -le 20; $i++) {
    & $pgIsReady -h 127.0.0.1 -p $Port -U $AdminUser | Out-Host
    if ($LASTEXITCODE -eq 0) {
        break
    }
    Start-Sleep -Seconds 1
}
if ($LASTEXITCODE -ne 0) {
    throw "PostgreSQL service started, but 127.0.0.1:$Port is not accepting connections yet."
}

Write-Host "Creating game database and app user..." -ForegroundColor Cyan
& powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "setup_postgres.ps1") `
    -HostName "127.0.0.1" `
    -Port $Port `
    -AdminUser $AdminUser `
    -AdminPassword $AdminPassword `
    -Database $AppDatabase `
    -AppUser $AppUser `
    -AppPassword $AppPassword

Write-Host ""
Write-Host "Install complete. Set this before starting backend:" -ForegroundColor Green
Write-Host "`$env:DATABASE_URL=`"postgres://${AppUser}:${AppPassword}@127.0.0.1:${Port}/${AppDatabase}`""
