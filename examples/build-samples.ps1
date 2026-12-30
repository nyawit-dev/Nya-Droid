# Rebuild examples/hello/hello.dex and examples/calc/calc.dex from the
# committed Java sources using javac + d8 (Fase 0).
# Requires: a JDK (JAVA_HOME, or Android Studio's bundled JBR) and an
# Android SDK with build-tools (ANDROID_HOME, default: %LocalAppData%\Android\Sdk).
$ErrorActionPreference = "Stop"

if (-not $env:JAVA_HOME) {
    $studioJbr = "C:\Program Files\Android\Android Studio\jbr"
    $canaryJbr = "C:\Program Files\Android\Android Studio Canary\jbr"
    if (Test-Path "$studioJbr\bin\javac.exe") { $env:JAVA_HOME = $studioJbr }
    elseif (Test-Path "$canaryJbr\bin\javac.exe") { $env:JAVA_HOME = $canaryJbr }
    else { throw "JAVA_HOME is not set and no Android Studio JBR was found" }
}
if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }

$buildTools = Get-ChildItem "$env:ANDROID_HOME\build-tools" -Directory |
    Sort-Object Name -Descending | Select-Object -First 1
if (-not $buildTools) { throw "No build-tools found under $env:ANDROID_HOME\build-tools" }
$d8 = Join-Path $buildTools.FullName "d8.bat"

$root = Split-Path -Parent $PSScriptRoot
$work = Join-Path $PSScriptRoot ".build-tmp"
New-Item -ItemType Directory -Force "$work\classes" | Out-Null

function Invoke-Checked([string]$Exe, [string[]]$ArgsList) {
    & $Exe @ArgsList
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

Invoke-Checked "$env:JAVA_HOME\bin\javac.exe" @(
    "--release", "8", "-d", "$work\classes",
    "$PSScriptRoot\hello\Hello.java", "$PSScriptRoot\calc\Calc.java"
)

foreach ($sample in @(@("Hello", "hello"), @("Calc", "calc"))) {
    $name, $dir = $sample
    Invoke-Checked $d8 @("--release", "--output", "$PSScriptRoot\$dir", "$work\classes\$name.class")
    Move-Item -Force "$PSScriptRoot\$dir\classes.dex" "$PSScriptRoot\$dir\$dir.dex"
    Write-Host "built $PSScriptRoot\$dir\$dir.dex"
}
