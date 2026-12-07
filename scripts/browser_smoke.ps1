param(
    [string]$Url = "http://127.0.0.1:4173/",
    [string]$ChromePath = ""
)

$ErrorActionPreference = "Stop"

function Find-Chrome {
    if ($ChromePath -and (Test-Path -LiteralPath $ChromePath)) {
        return (Resolve-Path -LiteralPath $ChromePath).Path
    }

    $candidates = @(
        "$env:ProgramFiles\Google\Chrome\Application\chrome.exe",
        "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe",
        "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe",
        "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe"
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }

    if (-not $candidates) {
        throw "Chrome or Edge was not found. Pass -ChromePath explicitly."
    }
    return $candidates[0]
}

function Invoke-BrowserSmoke([string]$Browser, [string]$Viewport) {
    $profile = Join-Path $env:TEMP ("fengyue-browser-smoke-" + [guid]::NewGuid())
    $output = Join-Path $env:TEMP ("fengyue-browser-smoke-" + [guid]::NewGuid() + ".html")
    $errorOutput = Join-Path $env:TEMP ("fengyue-browser-smoke-" + [guid]::NewGuid() + ".err")
    try {
        Start-Process -FilePath $Browser -ArgumentList @(
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--hide-scrollbars",
            "--user-data-dir=$profile",
            "--window-size=$Viewport",
            "--virtual-time-budget=5000",
            "--dump-dom",
            $Url
        ) -RedirectStandardOutput $output -RedirectStandardError $errorOutput -Wait | Out-Null

        $content = Get-Content -LiteralPath $output -Raw -Encoding UTF8
        foreach ($required in @("FENGYUE TEXAS", "lobby-screen", "lobby-test-login", "match-card")) {
            if ($content -notmatch [regex]::Escape($required)) {
                throw "[$Viewport] required page content was not found: $required"
            }
        }

        [pscustomobject]@{
            Viewport = $Viewport
            Status = "passed"
            Url = $Url
        }
    }
    finally {
        if (Test-Path -LiteralPath $profile) {
            Remove-Item -LiteralPath $profile -Recurse -Force -ErrorAction SilentlyContinue
        }
        Remove-Item -LiteralPath $output, $errorOutput -Force -ErrorAction SilentlyContinue
    }
}

$browser = Find-Chrome
@(
    Invoke-BrowserSmoke $browser "1440,900"
    Invoke-BrowserSmoke $browser "390,844"
) | ConvertTo-Json -Compress
