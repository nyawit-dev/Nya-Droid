# Build framework/framework.dex (+ framework.jar for app compilation)
# from the clean-room Java sources in src/. Fase 2.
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

$buildTools = Get-ChildItem "$env:ANDROID_HOME\build-tools" -Directory |
    Sort-Object Name -Descending | Select-Object -First 1
if (-not $buildTools) { throw "No build-tools found under $env:ANDROID_HOME\build-tools" }
$btDir = $buildTools.FullName
$d8 = "$btDir\d8.bat"

$base = $PSScriptRoot
$work = Join-Path $base ".build-tmp"
New-Item -ItemType Directory -Force "$work\classes" | Out-Null
$sources = Get-ChildItem "$base\src" -Recurse -Filter *.java | ForEach-Object { $_.FullName }

function Invoke-Checked([string]$Exe, [string[]]$ArgsList) {
    & $Exe @ArgsList
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" }
}

$javacArgs = @("-source", "8", "-target", "8", "-d", "$work\classes") + $sources
Invoke-Checked "$env:JAVA_HOME\bin\javac.exe" $javacArgs

if (Test-Path "$env:JAVA_HOME\bin\jar.exe") {
    Invoke-Checked "$env:JAVA_HOME\bin\jar.exe" @("cf", "$work\framework.jar", "-C", "$work\classes", ".")
    $dexInput = "$work\framework.jar"
} else {
    $dexInput = "$work\classes"
}
Invoke-Checked $d8 @("--release", "--output", $base, $dexInput)
Move-Item -Force "$base\classes.dex" "$base\framework.dex"
Write-Host "built $base\framework.dex"
