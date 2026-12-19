# Optional local Qwen ranking

Cotabby Rust can finish words with its built-in dictionary alone. The optional Qwen pack uses the preceding text in the active field to help rank candidates. It runs locally. The source tree contains no Qwen weights or native inference libraries.

## Requirements

- Windows x64 with AVX2, FMA, F16C and AVX-512 F, BW, DQ and VL support enabled.
- A Vulkan driver and the Microsoft Visual C++ x64 runtime, including OpenMP (`VCOMP140.DLL`).
- About 1.34 GB of free disk space for the copy.
- A compatible local Cotabby for Windows installation with the Qwen3.5 2B Base i1 Q4_K_M model and the LLamaSharp 0.27.0 Windows x64 backends. The exact six files must match the SHA-256 values in [the importer](../scripts/Import-Qwen.ps1) and the Rust loader in `src/model.rs` in the source archive.

## Import

1. Open PowerShell in the repository root. Use the original directory containing `app` and `models` as the source. The destination is the directory that holds or will hold `cotabby-rust.exe`. Both paths must be on local drives. Choose a destination outside the original installation.
2. Enter the two paths when prompted. The command with `-WhatIf` checks the original files and previews the destination. The last command installs the pack. Both applications can be closed.

   ```powershell
   $source = Read-Host 'Original Cotabby installation directory'
   $destination = Read-Host 'Cotabby Rust application directory'
   .\scripts\Import-Qwen.ps1 -CotabbyRoot $source -Destination $destination -WhatIf
   .\scripts\Import-Qwen.ps1 -CotabbyRoot $source -Destination $destination
   ```

3. Start or restart Cotabby Rust. Use the tray menu to enable local Qwen ranking if needed. The dictionary can respond while Qwen starts.

The importer reads only the specified files. It makes no downloads or changes to the original installation. It verifies the copies in a temporary directory before renaming it to `qwen`. Running it again verifies a matching pack. An unexpected existing folder or a checksum mismatch stops the import.

## Portable layout

```text
cotabby-rust.exe
qwen/
  ggml-base.dll
  ggml-cpu.dll
  ggml-vulkan.dll
  ggml.dll
  llama.dll
  Qwen3.5-2B-Base.i1-Q4_K_M.gguf
```

The importer takes `ggml-cpu.dll` from `app\runtimes\win-x64\native\avx512`. The other four DLLs come from its sibling `vulkan` folder. The GGUF file comes from `models`. Keep these files together beside the executable. Native library versions matter because the loader passes binary data structures directly to llama.cpp.

## Checks and removal

The initial check examines CPU features and file metadata. The model worker verifies all six file hashes before loading any of the pack's DLLs. Missing files, unsupported CPU features, failed integrity checks and loader errors leave the dictionary available. A successful import alone does not verify a working graphics driver.

Cotabby Rust keeps the verified files open for reading until exit. This lets it release model memory when idle and reload without hashing the pack again. Quit the application before moving or replacing the pack. To return to dictionary mode, move the entire `qwen` folder outside the application directory and restart.
