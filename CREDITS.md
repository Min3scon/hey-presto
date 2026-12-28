# Credits

Hey Presto's own code is under the MIT licence. The downloads also contain work by other people:

| What | By | Licence |
|---|---|---|
| Speech model, parakeet-tdt_transducer 110m English (the files in `speech`) | [NVIDIA](https://huggingface.co/nvidia/parakeet-tdt_ctc-110m), converted to ONNX int8 by the sherpa-onnx project | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Voice detector, Silero VAD v5 (`silero_vad_v5.onnx` in `speech`) | [Silero Team](https://github.com/snakers4/silero-vad) | [MIT](https://github.com/snakers4/silero-vad/blob/master/LICENSE) |
| Speech engine, [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) | k2-fsa | [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0) |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | Microsoft | [MIT](https://github.com/microsoft/onnxruntime/blob/main/LICENSE) |
| Instrument Sans | The Instrument Sans Project Authors | [SIL Open Font Licence 1.1](assets/OFL.txt) |
| Patrick Hand, the handwriting | Patrick Wagesreiter | [SIL Open Font Licence 1.1](assets/hand-OFL.txt) |

`bpe.vocab` in `speech` is the speech model's own list of word pieces (`tokens.txt`) in the form the speech engine needs for names. It's under the model's licence.

The Rust packages it's built from are listed in `Cargo.lock`, each under its own open licence.
