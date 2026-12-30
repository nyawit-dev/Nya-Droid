# Package NyawitDroid Windows release archive / optional signed installer (Fase 7).
param(
    [string]$Version = "0.1.0",
    [string]$CertPath = ""
)

$ErrorActionPreference = "Stop"
cargo build --release -p nyctl

$OutDir = "target/dist"
$Stage = "$OutDir/NyawitDroid-$Version-windows-x86_64"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item "target/release/nyctl.exe" "$Stage/nyctl.exe"

if ($CertPath -and (Get-Command signtool -ErrorAction SilentlyContinue)) {
    signtool sign /f $CertPath /fd SHA256 "$Stage/nyctl.exe"
}

$Zip = "$Stage.zip"
if (Test-Path $Zip) { Remove-Item -Force $Zip }
Compress-Archive -Path "$Stage/*" -DestinationPath $Zip
Write-Host "Packaged $Zip"
