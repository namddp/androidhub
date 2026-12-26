# Reproducible build script for AndroidHub's open-source Gralloc0 VirGL YUV shim (gralloc.ah.so).
# Requires Android NDK (r27/r28+ with LLVM clang).
param(
    [string]$NdkBin = "L:\Android\Sdk\ndk\28.2.13676358\toolchains\llvm\prebuilt\windows-x86_64\bin",
    [string]$OutRoot = "L:\AndroidHubData\vm-pack\berberis\vendor"
)

$ErrorActionPreference = "Stop"
$src = Join-Path $PSScriptRoot "gralloc_ah.c"
$out64Dir = Join-Path $OutRoot "lib64\hw"
$out32Dir = Join-Path $OutRoot "lib\hw"
New-Item -ItemType Directory -Force -Path $out64Dir, $out32Dir | Out-Null

$out64 = Join-Path $out64Dir "gralloc.ah.so"
$out32 = Join-Path $out32Dir "gralloc.ah.so"

& (Join-Path $NdkBin "x86_64-linux-android34-clang.cmd") -shared -fPIC -O3 -msse2 -Wall -Wextra -fvisibility=hidden $src -o $out64 -ldl -llog
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& (Join-Path $NdkBin "i686-linux-android34-clang.cmd") -shared -fPIC -O3 -msse2 -Wall -Wextra -fvisibility=hidden $src -o $out32 -ldl -llog
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Built gralloc.ah.so (64-bit & 32-bit):"
Get-FileHash -Algorithm MD5 $out64, $out32 | Format-Table Algorithm, Hash, Path -AutoSize
