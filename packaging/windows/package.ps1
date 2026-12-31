# Run from the repository root after building for x86_64-pc-windows-msvc.
$ErrorActionPreference = 'Stop'
$version = $env:RELEASE_VERSION
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Set RELEASE_VERSION to MAJOR.MINOR.PATCH' }

$binary = (Resolve-Path 'target/x86_64-pc-windows-msvc/release/reference-viewer.exe').Path
$output = 'target/installers'
New-Item -ItemType Directory -Force -Path $output | Out-Null
$wix = if ($env:WIX) {
    Join-Path $env:WIX 'bin'
} else {
    Join-Path ${env:ProgramFiles(x86)} 'WiX Toolset v3.14\bin'
}
$object = 'target/viewer.wixobj'
$msi = "$output/reference-viewer-v$version-windows-x64.msi"

& "$wix/candle.exe" -nologo -arch x64 "-dVersion=$version" "-dBinary=$binary" -out $object packaging/windows/viewer.wxs
if ($LASTEXITCODE -ne 0) { throw 'WiX compilation failed' }
& "$wix/light.exe" -nologo -spdb -out $msi $object
if ($LASTEXITCODE -ne 0) { throw 'WiX linking failed' }
if ((Get-Item $msi).Length -eq 0) { throw 'The MSI is empty' }
