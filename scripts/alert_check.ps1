param(
    [string]$BaseUrl = "http://127.0.0.1:8000",
    [string]$BackupDirectory = ".\backups",
    [ValidateRange(1, 3650)][int]$MaxBackupAgeHours = 24
)

$ErrorActionPreference = "Stop"
$BaseUrl = $BaseUrl.TrimEnd("/")
$live = Invoke-WebRequest -Uri "$BaseUrl/api/health/live" -UseBasicParsing
$ready = Invoke-WebRequest -Uri "$BaseUrl/api/health/ready" -UseBasicParsing
if ($live.StatusCode -ne 200) { throw "ALERT: service liveness failed." }
if ($ready.StatusCode -ne 200) { throw "ALERT: service readiness failed." }

$directory = [System.IO.Path]::GetFullPath($BackupDirectory)
$latest = Get-ChildItem -LiteralPath $directory -Filter "*.dump" -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending |
    Select-Object -First 1
if (-not $latest) { throw "ALERT: no PostgreSQL backup was found." }
$ageHours = ((Get-Date) - $latest.LastWriteTime).TotalHours
if ($ageHours -gt $MaxBackupAgeHours) { throw "ALERT: latest PostgreSQL backup is too old." }

[pscustomobject]@{
    Status = "passed"
    LiveStatus = $live.StatusCode
    ReadyStatus = $ready.StatusCode
    LatestBackup = $latest.FullName
    BackupAgeHours = [math]::Round($ageHours, 2)
} | ConvertTo-Json -Compress
