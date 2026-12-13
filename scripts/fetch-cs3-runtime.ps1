<#
.SYNOPSIS
  Fetches and builds the CloudStream (.cs3) JVM engine runtime into
  src-tauri/cs3-runtime/: a jlink-minimized Temurin JRE 21, the host jar
  compiled from cs3-host/, and the pinned dependency jars from Maven Central.

  The runtime is not committed (like libmpv): release and CI builds run this
  script first, dev builds via `bun run app`. Requires a JDK 21 on PATH (or
  JAVA_HOME) for javac and jlink. Re-running is a no-op once built; pass
  -Force to rebuild.
#>
param([switch]$Force)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$runtimeDir = Join-Path $root "src-tauri/cs3-runtime"
$jarsDir = Join-Path $runtimeDir "jars"
$hostJar = Join-Path $runtimeDir "host.jar"
$javaExe = Join-Path $runtimeDir "jre/bin/java.exe"

if (-not $Force -and (Test-Path $hostJar) -and (Test-Path $javaExe)) {
    Write-Host "cs3 runtime already present; skipping (pass -Force to rebuild)"
    exit 0
}

function Find-JdkTool([string]$name) {
    $cmd = Get-Command $name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    if ($env:JAVA_HOME) {
        $candidate = Join-Path $env:JAVA_HOME "bin/$name.exe"
        if (Test-Path $candidate) { return $candidate }
    }
    return $null
}

$javac = Find-JdkTool "javac"
$jlink = Find-JdkTool "jlink"
if (-not $javac) {
    throw "javac not found: install a JDK 21 (Temurin/Microsoft/OpenJDK) and put it on PATH, or set JAVA_HOME"
}

New-Item -ItemType Directory -Force $jarsDir | Out-Null

# Pinned Maven Central artifacts (all Apache-2.0 / MIT / public-domain):
# Kotlin runtime the plugins were compiled with, coroutines, serialization,
# HTTP/HTML/JSON stacks the host APIs are implemented with, and dex2jar.
$maven = "https://repo1.maven.org/maven2"
$artifacts = @(
    "org/jetbrains/kotlin/kotlin-stdlib/2.2.20/kotlin-stdlib-2.2.20.jar",
    "org/jetbrains/kotlin/kotlin-reflect/2.0.21/kotlin-reflect-2.0.21.jar",
    "org/jetbrains/annotations/23.0.0/annotations-23.0.0.jar",
    "org/jetbrains/kotlinx/kotlinx-coroutines-core-jvm/1.9.0/kotlinx-coroutines-core-jvm-1.9.0.jar",
    "org/jetbrains/kotlinx/kotlinx-serialization-core-jvm/1.7.3/kotlinx-serialization-core-jvm-1.7.3.jar",
    "org/jetbrains/kotlinx/kotlinx-serialization-json-jvm/1.7.3/kotlinx-serialization-json-jvm-1.7.3.jar",
    "org/jsoup/jsoup/1.18.3/jsoup-1.18.3.jar",
    "com/squareup/okhttp3/okhttp/4.12.0/okhttp-4.12.0.jar",
    "com/squareup/okio/okio-jvm/3.6.0/okio-jvm-3.6.0.jar",
    "com/fasterxml/jackson/core/jackson-core/2.17.2/jackson-core-2.17.2.jar",
    "com/fasterxml/jackson/core/jackson-databind/2.17.2/jackson-databind-2.17.2.jar",
    "com/fasterxml/jackson/core/jackson-annotations/2.17.2/jackson-annotations-2.17.2.jar",
    "com/fasterxml/jackson/module/jackson-module-kotlin/2.17.2/jackson-module-kotlin-2.17.2.jar",
    "org/json/json/20240303/json-20240303.jar",
    "de/femtopedia/dex2jar/dex-translator/2.4.38/dex-translator-2.4.38.jar",
    "de/femtopedia/dex2jar/dex-reader-api/2.4.38/dex-reader-api-2.4.38.jar",
    "de/femtopedia/dex2jar/dex-reader/2.4.38/dex-reader-2.4.38.jar",
    "de/femtopedia/dex2jar/dex-ir/2.4.38/dex-ir-2.4.38.jar",
    "de/femtopedia/dex2jar/d2j-base-cmd/2.4.38/d2j-base-cmd-2.4.38.jar",
    "org/ow2/asm/asm/9.10.1/asm-9.10.1.jar",
    "org/ow2/asm/asm-tree/9.10.1/asm-tree-9.10.1.jar",
    "org/ow2/asm/asm-util/9.10.1/asm-util-9.10.1.jar",
    "org/ow2/asm/asm-commons/9.10.1/asm-commons-9.10.1.jar",
    "org/ow2/asm/asm-analysis/9.10.1/asm-analysis-9.10.1.jar"
)

foreach ($artifact in $artifacts) {
    $dest = Join-Path $jarsDir ([IO.Path]::GetFileName($artifact))
    if (-not $Force -and (Test-Path $dest) -and (Get-Item $dest).Length -gt 0) { continue }
    Write-Host "downloading $artifact"
    curl.exe -fL "$maven/$artifact" -o $dest
    if ($LASTEXITCODE -ne 0) { throw "download failed: $artifact" }
}

# Compile the host (clean-room CloudStream API stand-ins + engine).
$srcDir = Join-Path $root "cs3-host/src"
$classesDir = Join-Path $runtimeDir "classes"
if (Test-Path $classesDir) { Remove-Item -Recurse -Force $classesDir }
New-Item -ItemType Directory -Force $classesDir | Out-Null
$sources = (Get-ChildItem -Recurse -File -Filter *.java $srcDir).FullName
if (-not $sources) { throw "no host sources under $srcDir" }
Write-Host "compiling cs3 host ($($sources.Count) files)"
& $javac -cp "$jarsDir/*" -d $classesDir $sources
if ($LASTEXITCODE -ne 0) { throw "cs3 host compile failed" }
& jar --create --file $hostJar -C $classesDir .
if ($LASTEXITCODE -ne 0) { throw "cs3 host jar failed" }
Remove-Item -Recurse -Force $classesDir

# JRE: download Temurin, then jlink a trimmed runtime when jlink exists.
$jreDir = Join-Path $runtimeDir "jre"
if ($Force -and (Test-Path $jreDir)) { Remove-Item -Recurse -Force $jreDir }
if (-not (Test-Path $javaExe)) {
    $tmp = Join-Path $runtimeDir ".jre-download"
    New-Item -ItemType Directory -Force $tmp | Out-Null
    $zip = Join-Path $tmp "jre21.zip"
    Write-Host "downloading Temurin JRE 21"
    curl.exe -fL "https://api.adoptium.net/v3/binary/latest/21/ga/windows/x64/jre/hotspot/normal/eclipse" -o $zip
    if ($LASTEXITCODE -ne 0) { throw "JRE download failed" }
    Expand-Archive $zip -DestinationPath $tmp -Force
    $extracted = Get-ChildItem $tmp -Directory | Where-Object { Test-Path (Join-Path $_.FullName "bin/java.exe") } | Select-Object -First 1
    if (-not $extracted) { throw "downloaded JRE has no bin/java.exe" }
    if ($jlink) {
        Write-Host "jlinking trimmed JRE"
        $jdkHome = Split-Path -Parent (Split-Path -Parent $javac)
        $modulePath = Join-Path $jdkHome "jmods"
        & $jlink --module-path $modulePath --add-modules java.base,java.net.http,java.xml,java.logging,java.management,java.naming,jdk.crypto.ec,jdk.crypto.mscapi,jdk.unsupported,jdk.zipfs `
            --output $jreDir --compress zip-6 2>&1 | ForEach-Object { Write-Host $_ }
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path $javaExe)) {
            Write-Host "jlink failed, copying the full JRE instead"
            if (Test-Path $jreDir) { Remove-Item -Recurse -Force $jreDir }
            Copy-Item -Recurse $extracted.FullName $jreDir
        }
    } else {
        Write-Host "no jlink found, copying the full JRE"
        Copy-Item -Recurse $extracted.FullName $jreDir
    }
    Remove-Item -Recurse -Force $tmp
}

Write-Host "cs3 runtime ready: $runtimeDir"
