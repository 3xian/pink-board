param([string]$OutputDirectory = (Join-Path $PSScriptRoot 'dist\release'))
$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'build.ps1') -Test -OutputDirectory $OutputDirectory
$dist = Get-Item -LiteralPath $OutputDirectory
$exe = Join-Path $dist.FullName 'PinkBoard.exe'
$version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Unexpected executable version: $version" }
$license = Join-Path $PSScriptRoot '..\LICENSE'
$name = "PinkBoard-$version-windows-x64"
$stage = New-Item -ItemType Directory -Path (Join-Path $dist.FullName $name) -Force
$files = @(
    (Join-Path $stage.FullName 'PinkBoard.exe'),
    (Join-Path $stage.FullName 'LICENSE'),
    (Join-Path $stage.FullName 'README.txt')
)
Copy-Item -LiteralPath $exe -Destination $files[0]
Copy-Item -LiteralPath $license -Destination $files[1]
@(
    'PinkBoard for Windows',
    '',
    'Extract the ZIP to any folder and open PinkBoard.exe. This portable build does',
    'not install an app or start automatically. It requires x64 Windows with .NET Framework 4.8.',
    '',
    'Open Settings (the gear) and enter your HTTPS server URL and board token.',
    'Click PinkBoard in the notification area (or its overflow arrow) to show or hide',
    'the board. Closing the window hides it; right-click the icon and choose Quit PinkBoard to stop it.'
) | Set-Content -LiteralPath $files[2] -Encoding Ascii
$zip = Join-Path $dist.FullName "$name.zip"
Compress-Archive -LiteralPath $files -DestinationPath $zip -CompressionLevel Optimal -Force
$sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$sha  $name.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding Ascii
Write-Output "$sha  $zip"
