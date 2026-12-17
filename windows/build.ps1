param([switch]$Test, [string]$OutputDirectory = (Join-Path $PSScriptRoot 'dist'))
$ErrorActionPreference = 'Stop'
$framework = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
if (-not (Test-Path -LiteralPath (Join-Path $framework 'csc.exe'))) {
    throw 'The x64 .NET Framework 4.8 compiler is required.'
}
$dist = New-Item -ItemType Directory -Path $OutputDirectory -Force
$references = @(
    '/r:System.Net.Http.dll', '/r:System.Web.Extensions.dll', '/r:System.Security.dll',
    "/r:$framework\WPF\WindowsBase.dll", "/r:$framework\WPF\PresentationCore.dll",
    "/r:$framework\WPF\PresentationFramework.dll", "/r:$framework\WPF\UIAutomationTypes.dll",
    '/r:System.Xaml.dll', '/r:System.Drawing.dll', '/r:System.Windows.Forms.dll'
)
$common = @('/nologo', '/platform:x64', '/optimize+', '/utf8output', '/warnaserror+', '/codepage:65001')
$feed = Join-Path $PSScriptRoot 'Feed.cs'
$exe = Join-Path $dist.FullName 'PinkBoard.exe'
& "$framework\csc.exe" @common @references /target:winexe "/out:$exe" $feed (Join-Path $PSScriptRoot 'Program.cs') (Join-Path $PSScriptRoot 'TrayHost.cs') (Join-Path $PSScriptRoot 'AssemblyInfo.cs')
if ($LASTEXITCODE -ne 0) { throw "PinkBoard build failed: $LASTEXITCODE" }
if ($Test) {
    $testExe = Join-Path $dist.FullName 'PinkBoard.Tests.exe'
    & "$framework\csc.exe" @common @references /target:exe "/out:$testExe" $feed (Join-Path $PSScriptRoot 'Tests.cs')
    if ($LASTEXITCODE -ne 0) { throw "Test build failed: $LASTEXITCODE" }
    & $testExe
    if ($LASTEXITCODE -ne 0) { throw "Tests failed: $LASTEXITCODE" }
    $image = Join-Path $dist.FullName ('pinkboard-smoke-' + [Guid]::NewGuid().ToString('N') + '.png')
    $process = Start-Process -FilePath $exe -ArgumentList @('--ui-smoke', "`"$image`"") -WindowStyle Hidden -PassThru
    if (-not $process.WaitForExit(15000)) {
        Stop-Process -Id $process.Id
        throw 'Native UI smoke test timed out.'
    }
    if ($process.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $image)) {
        throw "Native UI smoke failed: $($process.ExitCode). Check $image.error."
    }
    Write-Output "Native UI and tray lifecycle smoke passed: $image"
}
Write-Output "Built $exe"
