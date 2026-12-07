param(
    [string]$BaseUrl = "http://127.0.0.1:8000",
    [string]$AdminToken = $env:ADMIN_TOKEN,
    [string]$DatabaseUser = $env:PGUSER,
    [string]$DatabaseName = $env:PGDATABASE,
    [string]$DatabasePassword = $env:PGPASSWORD
)

$ErrorActionPreference = "Stop"
$BaseUrl = $BaseUrl.TrimEnd("/")

if ([string]::IsNullOrWhiteSpace($AdminToken)) {
    throw "ADMIN_TOKEN or -AdminToken is required."
}
if ([string]::IsNullOrWhiteSpace($DatabaseUser) -or
    [string]::IsNullOrWhiteSpace($DatabaseName) -or
    [string]::IsNullOrWhiteSpace($DatabasePassword)) {
    throw "PGUSER, PGDATABASE, and PGPASSWORD are required for cleanup."
}

function Invoke-Api {
    param(
        [string]$Path,
        [string]$Method = "Get",
        [hashtable]$Headers = @{},
        [object]$Body
    )

    $params = @{
        Uri = "$BaseUrl$Path"
        Method = $Method
        Headers = $Headers
    }
    if ($null -ne $Body) {
        $params.ContentType = "application/json"
        $params.Body = ($Body | ConvertTo-Json -Compress)
    }
    Invoke-RestMethod @params
}

$username = "release_smoke_$([DateTime]::UtcNow.ToString('yyyyMMddHHmmss'))"
$password = "ReleaseSmoke_123456"
$userId = $null

try {
    $health = Invoke-Api "/api/health"
    $body = @{ username = $username; password = $password; nickname = "Release Smoke" }
    $registered = Invoke-Api "/api/auth/register" -Method Post -Body $body
    $userId = $registered.user.user_id
    $login = Invoke-Api "/api/auth/login" -Method Post -Body $body
    $userHeaders = @{ Authorization = "Bearer $($login.token)" }
    $me = Invoke-Api "/api/me" -Headers $userHeaders
    $adminHeaders = @{ "x-admin-token" = $AdminToken }
    $adjusted = Invoke-Api "/api/admin/users/$userId/adjust" -Method Post `
        -Headers $adminHeaders -Body @{ amount = 500; note = "release smoke" }
    $recharge = Invoke-Api "/api/exchange/recharge" -Method Post `
        -Headers $userHeaders -Body @{
            points_amount = 100
            payment_note = "release smoke"
            payment_images = @()
        }
    $withdraw = Invoke-Api "/api/exchange/withdraw" -Method Post `
        -Headers $userHeaders -Body @{
            points_amount = 100
            payment_channel = "usdt"
            payment_note = "release smoke"
            payment_images = @()
        }
    $ledger = Invoke-Api "/api/me/ledger" -Headers $userHeaders
    $quickJoin = Invoke-Api "/api/matchmaking/quick-join" -Method Post -Body @{
        small_blind = 10
        big_blind = 20
        max_players = 6
    }

    [pscustomobject]@{
        Health = $health.status
        RegisteredUser = $registered.user.username
        LoginUser = $login.user.username
        MeUser = $me.user.username
        AdjustedChips = $adjusted.user.chips
        RechargeStatus = $recharge.order.status
        WithdrawStatus = $withdraw.order.status
        LedgerEntries = $ledger.entries.Count
        QuickJoinCreated = $quickJoin.created
        Result = "passed"
    } | ConvertTo-Json -Compress
}
finally {
    if ($userId) {
        $env:PGPASSWORD = $DatabasePassword
        $psql = Get-Command psql -ErrorAction SilentlyContinue
        if (-not $psql) {
            $psql = Get-Item "D:\xiangmu\pgsql\bin\psql.exe" -ErrorAction SilentlyContinue
        }
        if ($psql) {
            $psqlPath = if ($psql.Source) { $psql.Source } else { $psql.FullName }
            & $psqlPath --host 127.0.0.1 --port 5432 `
                --username $DatabaseUser --dbname $DatabaseName `
                --no-psqlrc --set ON_ERROR_STOP=1 `
                --command "DELETE FROM users WHERE user_id = '$userId';" | Out-Null
        } else {
            Write-Warning "psql.exe was not found; test user cleanup was skipped."
        }
    }
}
