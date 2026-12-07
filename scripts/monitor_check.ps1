param(
    [string]$BaseUrl = "http://127.0.0.1:8000",
    [int]$MaxHealthMilliseconds = 1000
)

$ErrorActionPreference = "Stop"
$BaseUrl = $BaseUrl.TrimEnd("/")
$started = [Diagnostics.Stopwatch]::StartNew()
$live = Invoke-WebRequest -Uri "$BaseUrl/api/health/live" -UseBasicParsing
$liveTime = $started.ElapsedMilliseconds
$ready = Invoke-WebRequest -Uri "$BaseUrl/api/health/ready" -UseBasicParsing
$metrics = Invoke-WebRequest -Uri "$BaseUrl/api/metrics" -UseBasicParsing
if ($live.StatusCode -ne 200 -or $ready.StatusCode -ne 200 -or $metrics.StatusCode -ne 200) { throw "monitor endpoint check failed" }
if ($liveTime -gt $MaxHealthMilliseconds) { throw "liveness check exceeded latency threshold" }
if ($metrics.Content -notmatch "fengyue_http_requests_total" -or $metrics.Content -notmatch "fengyue_websocket_connections") { throw "required metrics are missing" }
[pscustomobject]@{ Status = "passed"; LiveStatus = $live.StatusCode; ReadyStatus = $ready.StatusCode; MetricsStatus = $metrics.StatusCode; LiveMilliseconds = $liveTime } | ConvertTo-Json -Compress
