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
    param([string]$Path, [string]$Method = "Get", [hashtable]$Headers = @{}, [object]$Body)
    $params = @{ Uri = "$BaseUrl$Path"; Method = $Method; Headers = $Headers }
    if ($null -ne $Body) {
        $params.ContentType = "application/json"
        $params.Body = $Body | ConvertTo-Json -Compress
    }
    Invoke-RestMethod @params
}

function New-User([string]$Suffix) {
    $body = @{
        username = "ws_smoke_${Suffix}_$([DateTime]::UtcNow.ToString('yyyyMMddHHmmssfff'))"
        password = "WebSocketSmoke_123456"
        nickname = "WS Smoke $Suffix"
    }
    $registered = Invoke-Api "/api/auth/register" -Method Post -Body $body
    $login = Invoke-Api "/api/auth/login" -Method Post -Body $body
    [pscustomobject]@{
        UserId = $registered.user.user_id
        Username = $body.username
        Token = $login.token
    }
}

function Send-Json($Socket, [object]$Payload) {
    $text = $Payload | ConvertTo-Json -Compress
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($text)
    $segment = [System.ArraySegment[byte]]::new($bytes)
    $Socket.SendAsync(
        $segment,
        [System.Net.WebSockets.WebSocketMessageType]::Text,
        $true,
        [Threading.CancellationToken]::None
    ).GetAwaiter().GetResult() | Out-Null
}

function Receive-Json($Socket, [int]$TimeoutMilliseconds = 5000) {
    $buffer = New-Object byte[] 65536
    $message = [System.Collections.Generic.List[byte]]::new()
    $cancel = [Threading.CancellationTokenSource]::new($TimeoutMilliseconds)
    try {
        do {
            $segment = [System.ArraySegment[byte]]::new($buffer)
            $result = $Socket.ReceiveAsync($segment, $cancel.Token).GetAwaiter().GetResult()
            if ($result.MessageType -eq [System.Net.WebSockets.WebSocketMessageType]::Close) {
                return $null
            }
            $chunk = [byte[]]$buffer[0..($result.Count - 1)]
            $message.AddRange($chunk)
        } while (-not $result.EndOfMessage)
        [System.Text.Encoding]::UTF8.GetString($message.ToArray()) | ConvertFrom-Json
    }
    finally {
        $cancel.Dispose()
    }
}

function Connect-User([string]$TableId, [string]$Token) {
    $url = $BaseUrl.Replace("http://", "ws://").Replace("https://", "wss://")
    $socket = [System.Net.WebSockets.ClientWebSocket]::new()
    $socket.ConnectAsync(
        [Uri]"$url/ws/tables/$TableId`?token=$Token",
        [Threading.CancellationToken]::None
    ).GetAwaiter().GetResult() | Out-Null
    $socket
}

$users = @()
$sockets = @()
$tableId = "ws-smoke-$([guid]::NewGuid().ToString('N'))"
try {
    $health = Invoke-Api "/api/health"
    $users += New-User "one"
    $users += New-User "two"
    $adminHeaders = @{ "x-admin-token" = $AdminToken }
    foreach ($user in $users) {
        Invoke-Api "/api/admin/users/$($user.UserId)/adjust" -Method Post `
            -Headers $adminHeaders -Body @{ amount = 1000; note = "websocket smoke" } | Out-Null
    }
    Invoke-Api "/api/tables" -Method Post -Body @{
        table_id = $tableId
        small_blind = 10
        big_blind = 20
        max_players = 6
    } | Out-Null

    $sockets += Connect-User $tableId $users[0].Token
    Send-Json $sockets[0] @{ type = "join_table"; buy_in = 400 }
    $firstJoined = Receive-Json $sockets[0]
    if ($firstJoined.type -ne "table_joined") {
        throw "first user did not receive table_joined"
    }

    $sockets += Connect-User $tableId $users[1].Token
    Send-Json $sockets[1] @{ type = "join_table"; buy_in = 400 }
    $secondJoined = Receive-Json $sockets[1]
    $secondState = Receive-Json $sockets[1]
    if ($secondJoined.type -ne "table_joined") {
        throw "second user did not receive table_joined"
    }
    if ($secondState.type -notin @("state_sync", "hand_started")) {
        throw "second user did not receive initial table state"
    }

    $sockets[1].CloseOutputAsync(
        [System.Net.WebSockets.WebSocketCloseStatus]::NormalClosure,
        "smoke reconnect",
        [Threading.CancellationToken]::None
    ).GetAwaiter().GetResult() | Out-Null
    $sockets[1].Dispose()
    $sockets = @($sockets[0])

    $reconnected = Connect-User $tableId $users[1].Token
    $sockets += $reconnected
    Send-Json $reconnected @{ type = "reconnect" }
    $sync = Receive-Json $reconnected
    if ($sync.type -ne "state_sync") {
        throw "reconnected user did not receive state_sync"
    }

    [pscustomobject]@{
        Health = $health.status
        TableId = $tableId
        JoinedUsers = 2
        ReconnectState = $sync.type
        Result = "passed"
    } | ConvertTo-Json -Compress
}
finally {
    foreach ($socket in $sockets) {
        if ($socket.State -eq [System.Net.WebSockets.WebSocketState]::Open) {
            $socket.Abort()
        }
        $socket.Dispose()
    }

    if ($users.Count -gt 0) {
        $env:PGPASSWORD = $DatabasePassword
        $psql = Get-Command psql -ErrorAction SilentlyContinue
        if (-not $psql) {
            $psql = Get-Item "D:\xiangmu\pgsql\bin\psql.exe" -ErrorAction SilentlyContinue
        }
        if ($psql) {
            $psqlPath = if ($psql.Source) { $psql.Source } else { $psql.FullName }
            $ids = ($users | ForEach-Object { "'$($_.UserId)'" }) -join ","
            & $psqlPath --host 127.0.0.1 --port 5432 `
                --username $DatabaseUser --dbname $DatabaseName `
                --no-psqlrc --set ON_ERROR_STOP=1 `
                --command "DELETE FROM users WHERE user_id IN ($ids);" | Out-Null
        }
    }
}
