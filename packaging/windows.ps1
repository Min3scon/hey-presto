# Makes dist\Hey-Presto-Windows.zip from a finished release build: cargo build --release
param([string]$Target = "$PSScriptRoot\..\target", [string]$Model)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\.."
$name = 'sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8'
if (-not $Model) {
    $Model = "$Target\$name"
    if (-not (Test-Path $Model)) {
        curl.exe -fsSL "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/$name.tar.bz2" -o "$Target\model.tar.bz2"
        tar.exe -xjf "$Target\model.tar.bz2" -C $Target
    }
}
$vad = "$Target\silero_vad_v5.onnx"
if (-not (Test-Path $vad)) { curl.exe -fsSL "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad_v5.onnx" -o $vad }
$out = "$root\dist\Hey Presto"
if (Test-Path "$root\dist") { Remove-Item "$root\dist" -Recurse -Force }
New-Item -ItemType Directory "$out\speech" | Out-Null
Copy-Item "$Target\release\hey-presto.exe" "$out\Hey Presto.exe"
Copy-Item "$Target\release\sherpa-onnx-c-api.dll", "$Target\release\onnxruntime.dll" $out
Copy-Item "$Model\encoder.int8.onnx", "$Model\decoder.int8.onnx", "$Model\joiner.int8.onnx", "$Model\tokens.txt", $vad "$out\speech"
Copy-Item "$root\LICENSE", "$root\CREDITS.md" $out
Compress-Archive $out "$root\dist\Hey-Presto-Windows.zip"
Get-ChildItem $out -Recurse -File | Measure-Object Length -Sum | ForEach-Object { "app {0:N0} MB" -f ($_.Sum / 1MB) }
"zip {0:N0} MB" -f ((Get-Item "$root\dist\Hey-Presto-Windows.zip").Length / 1MB)
