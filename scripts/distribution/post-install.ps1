# Index the prebuilt API documentation for the installed targets.
$ErrorActionPreference = 'Stop'
$scoopRoot = $PSScriptRoot
$scoopPlan = Join-Path $scoopRoot 'share/scoop/install'
$scoopTargets = @()
$scoopAllTargets = $false
for ($scoopIndex = 0; $scoopIndex -lt $args.Count; $scoopIndex++) {
    $scoopOption = $args[$scoopIndex]
    switch ($scoopOption) {
        '--target' {
            $scoopIndex++
            if ($scoopIndex -ge $args.Count) { throw '--target requires a value' }
            $scoopTargets += $args[$scoopIndex]
        }
        '--all-targets' { $scoopAllTargets = $true }
        { $_ -in '--help', '-h' } {
            Write-Output 'Usage: ./post-install.ps1 [--target TARGET ... | --all-targets]'
            exit 0
        }
        default { throw "unknown option: $scoopOption (see --help)" }
    }
}

$scoopAvailable = @(Get-Content -LiteralPath "$scoopPlan/targets.list")
$scoopVersion = (Get-Content -LiteralPath "$scoopRoot/VERSION" -TotalCount 1)
function ScoopInstalled([string]$Target) {
    return Test-Path -LiteralPath "$scoopRoot/lib/$Target/scoop.core.slib"
}
if ($scoopAllTargets) {
    if ($scoopTargets.Count -ne 0) { throw '--target and --all-targets are mutually exclusive' }
    $scoopTargets = @($scoopAvailable | Where-Object { ScoopInstalled $_ })
    if ($scoopTargets.Count -eq 0) {
        throw "no target package is installed; extract a scoop-$scoopVersion-target-<target>.tar.xz archive first"
    }
} elseif ($scoopTargets.Count -eq 0) {
    $scoopTargets = @($scoopAvailable[0])
}
foreach ($scoopTarget in $scoopTargets) {
    if ($scoopTarget -cnotin $scoopAvailable) {
        throw "target $scoopTarget is not provided by this release"
    }
    if (-not (ScoopInstalled $scoopTarget)) {
        throw "target $scoopTarget is not installed: extract scoop-$scoopVersion-target-$scoopTarget.tar.xz into $scoopRoot first"
    }
}

foreach ($scoopTarget in $scoopTargets) {
    if (-not (Test-Path -LiteralPath "$scoopRoot/docs/$scoopTarget/index.html")) {
        throw "missing API documentation for $scoopTarget"
    }
}

$scoopLinks = foreach ($scoopTarget in $scoopAvailable) {
    if ((ScoopInstalled $scoopTarget) -and (Test-Path -LiteralPath "$scoopRoot/docs/$scoopTarget/index.html")) {
        '<li><a href="{0}/index.html">{0}</a></li>' -f $scoopTarget
    }
}
$scoopHtml = @'
<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Scoop built-in API documentation</title></head>
<body><main><h1>Scoop built-in API documentation</h1>
<p>Select the target used to compile your application.
All pages, source text, and search resources are included locally.</p><ul>
'@ + "`n" + ($scoopLinks -join "`n") + "`n</ul></main></body></html>`n"
Set-Content -LiteralPath "$scoopRoot/docs/index.html" -Value $scoopHtml -Encoding UTF8
Write-Output "API documentation is ready in $scoopRoot"
