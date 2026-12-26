param([string]$OutputDirectory = 'release')

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-Location (Split-Path -Parent $PSScriptRoot)

if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'This release requires Windows x64 and the x86_64-pc-windows-msvc Rust toolchain.'
}

$version = (Get-Content -Raw src-tauri/tauri.conf.json | ConvertFrom-Json).version
& "$PSScriptRoot/ensure-sing-box.ps1"

# Tauri builds the frontend and Windows binary once, bundles NSIS and restores
# the portable binary. Package that same output, without another cargo build.
& npm.cmd run tauri build -- --bundles nsis --config src-tauri/tauri.release.conf.json -- --locked
if ($LASTEXITCODE -ne 0) { throw 'Tauri release build failed.' }

$build = 'src-tauri/target/release'
$name = "RustBox_${version}_x64"
$output = New-Item -ItemType Directory -Force -Path $OutputDirectory
$setup = Join-Path $output.FullName "$name-setup.exe"
$portable = Join-Path $output.FullName "$name-portable.zip"
$resources = (Get-Content -Raw src-tauri/tauri.release.conf.json | ConvertFrom-Json).bundle.resources
$payload = @(Join-Path $build 'rustbox.exe')
foreach ($file in $resources.PSObject.Properties) {
    $source = Join-Path 'src-tauri' $file.Name
    $target = Join-Path $build $file.Value
    if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $target).Hash) {
        throw "Unexpected packaged file: $target"
    }
    $payload += $target
}
Copy-Item -LiteralPath "$build/bundle/nsis/$name-setup.exe" -Destination $setup -Force
Compress-Archive -LiteralPath $payload -DestinationPath $portable -Force
Get-FileHash -LiteralPath $setup,$portable -Algorithm SHA256 | ForEach-Object {
    '{0}  {1}' -f $_.Hash.ToLowerInvariant(), (Split-Path -Leaf $_.Path)
} | Set-Content -Encoding Ascii -LiteralPath (Join-Path $output.FullName 'SHA256SUMS.txt')
Get-ChildItem -LiteralPath $output.FullName | Select-Object Name,Length
