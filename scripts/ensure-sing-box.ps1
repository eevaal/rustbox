# Both CI tests and release packaging must verify the executable, even on a cache hit.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-Location (Split-Path -Parent $PSScriptRoot)

$engine = 'src-tauri/bin/sing-box.exe'
$engineHash = '221a7ecb4e3caa723f77976ed4e085d625f54d776d1425492aeef4a90cb814d6'
if (-not (Test-Path -LiteralPath $engine)) {
    $archive = 'sing-box-1.14.11-windows-amd64'
    # Do not put the download or extracted archive in Cargo's target cache.
    $bin = New-Item -ItemType Directory -Force -Path 'src-tauri/bin'
    $zip = Join-Path $bin.FullName "$archive-$([guid]::NewGuid()).zip"
    try {
        Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/SagerNet/sing-box/releases/download/v1.14.11/$archive.zip" -OutFile $zip
        if ((Get-FileHash -LiteralPath $zip).Hash -ne '8cccfc8e6c8f1fe5c52095f62140b86c0b507a94b94010db4281b7dec7c27405') {
            throw 'Unexpected sing-box archive checksum.'
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $download = [IO.Compression.ZipFile]::OpenRead($zip)
        try {
            $entry = $download.GetEntry("$archive/sing-box.exe")
            if (!$entry) { throw 'Missing sing-box.exe in the official archive.' }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $bin.FullName 'sing-box.exe'))
        } finally {
            $download.Dispose()
        }
    } finally {
        Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue
    }
}
if ((Get-FileHash -LiteralPath $engine).Hash -ne $engineHash) {
    throw 'Expected the official sing-box 1.14.11 Windows amd64 executable in src-tauri/bin.'
}
