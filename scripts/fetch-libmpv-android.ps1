param([switch]$SelfTest)

# Fetches the pinned Android libmpv build (media-kit, LGPL) for arm64-v8a and
# places libmpv.so + the JNI helper beside the Android project, outside git.
# Run once per checkout:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv-android.ps1
$ErrorActionPreference = "Stop"

# Pinned jar: media-kit libmpv-android-video-build v1.1.7, default (LGPL).
$jarName = "default-arm64-v8a.jar"
$jarSha256 = "4363DFA5D3D415B91C1F16F6FB90C3FE59A77DFD3F9B824D2B24B492D6B09DF9"
$url = "https://github.com/media-kit/libmpv-android-video-build/releases/download/v1.1.7/$jarName"

function Assert-Hash([string]$path, [string]$expected) {
  $actual = (Get-FileHash $path -Algorithm SHA256).Hash
  if ($actual -ne $expected) {
    throw "libmpv-android jar checksum mismatch: expected $expected, got $actual. Nothing was written."
  }
}

if ($SelfTest) {
  $probe = Join-Path $env:TEMP "duvy-hash-selftest-android"
  Set-Content $probe "selftest" -NoNewline
  $good = (Get-FileHash $probe -Algorithm SHA256).Hash
  Assert-Hash $probe $good
  $rejected = $false
  try { Assert-Hash $probe ("0" * 64) } catch { $rejected = $true }
  Remove-Item $probe -Force
  if (-not $rejected) { throw "the checksum gate accepted a wrong hash" }
  Write-Host "Self-test passed: the pinned hash gate fails closed."
  exit 0
}

$root = Split-Path -Parent $PSScriptRoot
$linkDest = Join-Path $root "src-tauri\libmpv\android\arm64-v8a"
$jniDest = Join-Path $root "src-tauri\gen\android\app\src\main\jniLibs\arm64-v8a"

if ((Test-Path (Join-Path $linkDest "libmpv.so")) -and (Test-Path (Join-Path $jniDest "libmpv.so"))) {
  Write-Host "libmpv-android already present"
  exit 0
}

$tmp = Join-Path $env:TEMP "duvy-libmpv-android"
New-Item -ItemType Directory -Force $tmp, $linkDest, $jniDest | Out-Null
$jar = Join-Path $tmp $jarName
Write-Host "Downloading $jarName"
Invoke-WebRequest -UseBasicParsing $url -OutFile $jar
Assert-Hash $jar $jarSha256

Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($jar)
foreach ($name in "libmpv.so", "libmediakitandroidhelper.so") {
  $entry = $zip.Entries | Where-Object { $_.FullName -eq "lib/arm64-v8a/$name" }
  if (-not $entry) { $zip.Dispose(); throw "missing $name in jar" }
  foreach ($dest in $linkDest, $jniDest) {
    [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $dest $name), $true)
  }
}
$zip.Dispose()
Write-Host "Wrote libmpv.so + libmediakitandroidhelper.so to $linkDest and $jniDest"
