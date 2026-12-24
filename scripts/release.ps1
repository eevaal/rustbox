param([string]$OutputDirectory = 'release')

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-Location (Split-Path -Parent $PSScriptRoot)

if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'This release requires Windows x64 and the x86_64-pc-windows-msvc Rust toolchain.'
}

$version = (Get-Content -Raw src-tauri/tauri.conf.json | ConvertFrom-Json).version
$engine = 'src-tauri/bin/sing-box.exe'
$engineHash = '221a7ecb4e3caa723f77976ed4e085d625f54d776d1425492aeef4a90cb814d6'
if (-not (Test-Path -LiteralPath $engine)) {
    $archive = 'sing-box-1.14.11-windows-amd64'
    $cache = New-Item -ItemType Directory -Force -Path 'src-tauri/target/engine-cache'
    $zip = Join-Path $cache.FullName "$archive.zip"
    Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/SagerNet/sing-box/releases/download/v1.14.11/$archive.zip" -OutFile $zip
    if ((Get-FileHash -LiteralPath $zip).Hash -ne '8cccfc8e6c8f1fe5c52095f62140b86c0b507a94b94010db4281b7dec7c27405') {
        throw 'Unexpected sing-box archive checksum.'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath $cache.FullName -Force
    New-Item -ItemType Directory -Force -Path 'src-tauri/bin' | Out-Null
    Copy-Item -LiteralPath (Join-Path $cache.FullName "$archive/sing-box.exe") -Destination $engine
}
if ((Get-FileHash -LiteralPath $engine).Hash -ne $engineHash) {
    throw 'Expected the official sing-box 1.14.11 Windows amd64 executable in src-tauri/bin.'
}

& npm.cmd run tauri build -- --bundles nsis --config src-tauri/tauri.release.conf.json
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
