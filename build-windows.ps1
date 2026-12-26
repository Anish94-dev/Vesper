# Build the Windows executable and copy it to dist\.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

cargo build --release
New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item target\release\vesper.exe dist\vesper-windows-x64.exe -Force
Write-Host "Built executable: dist\vesper-windows-x64.exe"
