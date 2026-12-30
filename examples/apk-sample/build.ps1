# Rebuild sample.apk from the committed sources in this directory
# (javac + d8 + aapt2 link + aapt add + zipalign). Fase 1 fixture.
# Requires: JDK (JAVA_HOME or Android Studio JBR) and Android SDK
# (ANDROID_HOME, default %LocalAppData%\Android\Sdk) with build-tools
# and a platforms/android-33* android.jar.
#
# Note: the .so files added are text stubs whose only purpose is to
# exercise ABI listing in `nyctl inspect`; Fase 5 replaces them with
# real native libraries.
$ErrorActionPreference = "Stop"

if (-not $env:JAVA_HOME) {
    foreach ($candidate in @(
        "C:\Program Files\Android\Android Studio\jbr",
        "C:\Program Files\Android\Android Studio Canary\jbr")) {
        if (Test-Path "$candidate\bin\javac.exe") { $env:JAVA_HOME = $candidate; break }
    }
    if (-not $env:JAVA_HOME) { throw "JAVA_HOME is not set and no Android Studio JBR was found" }
}
if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
$sdk = $env:ANDROID_HOME

$buildTools = Get-ChildItem "$sdk\build-tools" -Directory |
    Sort-Object Name -Descending | Select-Object -First 1
if (-not $buildTools) { throw "No build-tools found under $sdk\build-tools" }
$btDir = $buildTools.FullName

$androidJar = $null
foreach ($platform in @("android-33", "android-33-ext4")) {
    $p = "$sdk\platforms\$platform\android.jar"
    if ((Test-Path $p) -and (Get-Item $p).Length -gt 0) { $androidJar = $p; break }
}
if (-not $androidJar) {
    $androidJar = Get-ChildItem "$sdk\platforms\*\android.jar" |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $androidJar) { throw "No android.jar found under $sdk\platforms" }

$base = $PSScriptRoot
$work = Join-Path $base ".build-tmp"
New-Item -ItemType Directory -Force "$work\classes", "$work\stage\lib\arm64-v8a", "$work\stage\lib\x86_64" | Out-Null

function Invoke-Checked([string]$Exe, [string[]]$ArgsList) {
    & $Exe @ArgsList
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

Invoke-Checked "$env:JAVA_HOME\bin\javac.exe" @(
    "-source", "8", "-target", "8", "-cp", $androidJar, "-d", "$work\classes",
    "$base\src\com\example\nyawithello\MainActivity.java",
    "$base\src\com\example\nyawithello\SettingsActivity.java"
)
Invoke-Checked "$btDir\d8.bat" @(
    "--release", "--lib", $androidJar, "--output", "$work\stage",
    "$work\classes\com\example\nyawithello\MainActivity.class",
    "$work\classes\com\example\nyawithello\SettingsActivity.class"
)
Invoke-Checked "$btDir\aapt2.exe" @("compile", "--dir", "$base\res", "-o", "$work\compiled.zip")
# aapt2 link needs an absolute output path on Windows (relative subdir paths fail).
Invoke-Checked "$btDir\aapt2.exe" @(
    "link", "-o", "$work\sample-unsigned.apk", "-I", $androidJar,
    "--manifest", "$base\AndroidManifest.xml", "$work\compiled.zip"
)

"stub libhello.so for Fase1 ABI listing only" | Set-Content -Encoding ascii "$work\stage\lib\arm64-v8a\libhello.so"
"stub libhello.so for Fase1 ABI listing only" | Set-Content -Encoding ascii "$work\stage\lib\x86_64\libhello.so"

Push-Location "$work\stage"
try {
    Invoke-Checked "$btDir\aapt.exe" @("add", "$work\sample-unsigned.apk", "classes.dex", "lib/arm64-v8a/libhello.so", "lib/x86_64/libhello.so")
} finally {
    Pop-Location
}
Invoke-Checked "$btDir\zipalign.exe" @("-f", "4", "$work\sample-unsigned.apk", "$base\sample.apk")
Write-Host "built $base\sample.apk"
