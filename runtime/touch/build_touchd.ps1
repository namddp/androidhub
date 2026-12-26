# Reproducible build script for AndroidHub's open-source kernel uinput touch daemon (ah-touchd).
param(
    [string]$NdkBin = "L:\Android\Sdk\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin",
    [string]$OutRoot = "L:\AndroidHubData\vm-pack\berberis\vendor\bin"
)

$ErrorActionPreference = "Stop"
$src = Join-Path $PSScriptRoot "ah_touchd.c"
New-Item -ItemType Directory -Force -Path $OutRoot | Out-Null
$outBin = Join-Path $OutRoot "ah-touchd"

& (Join-Path $NdkBin "x86_64-linux-android34-clang.cmd") -O2 -Wall -Wextra -fPIE -pie $src -o $outBin -lm
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Built ah-touchd:"
Get-FileHash -Algorithm MD5 $outBin | Format-Table Algorithm, Hash, Path -AutoSize
Get-Item $outBin | Select-Object Name, Length | Format-Table -AutoSize
