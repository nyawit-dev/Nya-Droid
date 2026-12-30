# Build examples/fase2/app.dex (TestApp + StressMain) against the
# framework (framework/build.ps1 runs first). Fase 2.
$ErrorActionPreference = "Stop"
$base = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $base)

& powershell -ExecutionPolicy Bypass -File "$root\framework\build.ps1"
if ($LASTEXITCODE -ne 0) { throw "framework build failed" }

if (-not $env:JAVA_HOME) {
    foreach ($candidate in @(
        "C:\Program Files\Android\Android Studio\jbr",
        "C:\Program Files\Android\Android Studio Canary\jbr")) {
        if (Test-Path "$candidate\bin\javac.exe") { $env:JAVA_HOME = $candidate; break }
    }
}
if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
$buildTools = Get-ChildItem "$env:ANDROID_HOME\build-tools" -Directory |
    Sort-Object Name -Descending | Select-Object -First 1
$btDir = $buildTools.FullName
$frameworkJar = "$root\framework\.build-tmp\framework.jar"
if (-not (Test-Path $frameworkJar)) { throw "framework jar not found: $frameworkJar (run framework/build.ps1)" }

$work = Join-Path $base ".build-tmp"
New-Item -ItemType Directory -Force "$work\classes" | Out-Null

function Invoke-Checked([string]$Exe, [string[]]$ArgsList) {
    & $Exe @ArgsList
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

Invoke-Checked "$env:JAVA_HOME\bin\javac.exe" @(
    "-source", "8", "-target", "8", "-cp", $frameworkJar, "-d", "$work\classes",
    "$base\TestApp.java", "$base\StressMain.java"
)
Invoke-Checked "$btDir\d8.bat" @(
    "--release", "--lib", $frameworkJar, "--output", $base,
    "$work\classes\TestApp.class", "$work\classes\TestApp`$1.class", "$work\classes\StressMain.class"
)
Move-Item -Force "$base\classes.dex" "$base\app.dex"
Write-Host "built $base\app.dex"
