param([switch]$SelfTest)

# Fetches the pinned Android libmpv builds (media-kit, LGPL) and places
# libmpv.so + the JNI helper per ABI, outside git. Run once per checkout:
#   powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv-android.ps1
$ErrorActionPreference = "Stop"

# Pinned jars: media-kit libmpv-android-video-build v1.1.7, default (LGPL).
$artifacts = @(
  @{ Jar = "default-arm64-v8a.jar"; Sha = "4363DFA5D3D415B91C1F16F6FB90C3FE59A77DFD3F9B824D2B24B492D6B09DF9"; Abi = "arm64-v8a" },
  @{ Jar = "default-x86_64.jar"; Sha = "90268CD15F0766E07FB8E427388C621161177C9EB343C544F327BD63232BB236"; Abi = "x86_64" }
)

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
$tmp = Join-Path $env:TEMP "duvy-libmpv-android"
New-Item -ItemType Directory -Force $tmp | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem

foreach ($a in $artifacts) {
  $linkDest = Join-Path $root "src-tauri\libmpv\android\$($a.Abi)"
  $jniDest = Join-Path $root "src-tauri\gen\android\app\src\main\jniLibs\$($a.Abi)"
  if ((Test-Path (Join-Path $linkDest "libmpv.so")) -and (Test-Path (Join-Path $jniDest "libmpv.so"))) {
    Write-Host "libmpv-android $($a.Abi) already present"
    continue
  }
  New-Item -ItemType Directory -Force $linkDest, $jniDest | Out-Null
  $jar = Join-Path $tmp $a.Jar
  $url = "https://github.com/media-kit/libmpv-android-video-build/releases/download/v1.1.7/$($a.Jar)"
  Write-Host "Downloading $($a.Jar)"
  Invoke-WebRequest -UseBasicParsing $url -OutFile $jar
  Assert-Hash $jar $a.Sha

  $zip = [System.IO.Compression.ZipFile]::OpenRead($jar)
  foreach ($name in "libmpv.so", "libmediakitandroidhelper.so") {
    $entry = $zip.Entries | Where-Object { $_.FullName -eq "lib/$($a.Abi)/$name" }
    if (-not $entry) { $zip.Dispose(); throw "missing $name in jar" }
    foreach ($dest in $linkDest, $jniDest) {
      [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $dest $name), $true)
    }
  }
  $zip.Dispose()
  Write-Host "Wrote $($a.Abi) libmpv.so + helper"
}
