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
# The model again with its weights in files of their own, so Windows reads them as needed and the app stays small in memory.
& "$out\Hey Presto.exe" pack $Model "$out\speech" | Out-Host # without the pipe it wouldn't wait
if ($LASTEXITCODE) { throw "Packing the speech model failed" }
Copy-Item $vad "$out\speech"
Copy-Item "$root\LICENSE", "$root\CREDITS.md" $out
Copy-Item "$root\assets\bpe.vocab" "$out\speech"
Compress-Archive $out "$root\dist\Hey-Presto-Windows.zip"
Get-ChildItem $out -Recurse -File | Measure-Object Length -Sum | ForEach-Object { "app {0:N0} MB" -f ($_.Sum / 1MB) }
"zip {0:N0} MB" -f ((Get-Item "$root\dist\Hey-Presto-Windows.zip").Length / 1MB)
