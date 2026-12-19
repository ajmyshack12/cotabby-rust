# Optional F13 dictation

Word completion works without voice files. Dictation starts disabled each time Cotabby Rust opens. When enabled, it uses a local English Whisper Base model. The app opens the microphone only after you press F13 in a supported text box.

## What you need

- Windows x64, the Microsoft Visual C++ x64 runtime, an available default microphone and Windows microphone access for desktop apps.
- A keyboard or input device that sends a physical F13 key event. Cotabby Rust ignores software-injected F13 events. Some remapping tools send injected events.
- A trusted local Cotabby installation that already has the matching offline voice pack. The importer checks the exact Windows x64 files, including Node.js 24.22.3, Transformers.js 4.3.0, ONNX Runtime 1.30.0 and the quantized Whisper Base model. A standard installation may lack this optional pack.
- PowerShell and about 265 MB of free space for the new copy. You do not need a global Node.js installation, an online account or a separate graphics card for speech.

## Import once

1. Open PowerShell in the source or package directory that contains `scripts` and `voice`. Choose a local destination outside the original installation. Use an existing folder that holds or will hold `cotabby-rust.exe`. The apps can be closed.
2. Run the preview. It reads the named runtime files and checks their SHA-256 hashes. The second command copies them if the checks pass.

   ```powershell
   $source = Read-Host 'Original Cotabby installation directory containing app'
   $destination = Read-Host 'Cotabby Rust application directory'
   .\scripts\Import-Voice.ps1 -CotabbyRoot $source -Destination $destination -WhatIf
   .\scripts\Import-Voice.ps1 -CotabbyRoot $source -Destination $destination
   ```

3. Start or restart Cotabby Rust. In the tray menu, select **Enable F13 dictation for this session**.
4. Click an editable field. Press F13, wait for the listening indicator and speak. Press F13 again to finish or Esc to cancel. A recording ends after two minutes. Keep the same text box and insertion point selected until the result appears. Review the words before sending them.

The [importer](../scripts/Import-Voice.ps1) copies only the listed files and uses [the packaged speech worker](../voice/transcribe.mjs). It downloads nothing and runs no installer or dependency script. It verifies the staged files before renaming the staging directory to `voice-runtime`. An interrupted import may leave an inactive `.voice-stage-*` directory. An existing `voice-runtime` is never overwritten. Keep the complete folder beside the executable when moving the app.

## Checks and removal

From the application directory, check file integrity without opening the microphone or starting the speech worker.

```powershell
$check = Start-Process -FilePath .\cotabby-rust.exe -ArgumentList '--check-voice' -WindowStyle Hidden -Wait -PassThru
$check.ExitCode
```

An exit code of 0 means the voice files match. A code of 2 means they are absent, incomplete or different. This check does not exercise speech recognition or the physical microphone. If the pack is missing, leave dictation off and use word completion. To replace or remove it, exit the app and move the complete `voice-runtime` directory outside the application directory. Keep a copy of the original installation.

For an optional developer test, first use `cargo test --offline --lib voice::tests`. To test the actual worker, import the pack into `target\debug\deps` beside the test executable. Run `cargo test --offline --lib voice::tests -- --include-ignored`. The two extra tests use a synthetic English phrase and cancel a transfer. They require Windows PowerShell and an installed English speech synthesis voice. They never open the microphone.

## Privacy and licensing

The app keeps microphone samples in memory. It releases the device before recognition, verifies the runtime files and sends audio to a short-lived local process through a pipe. The worker disables remote model loading, uses local files and returns text through another pipe. Cotabby Rust does not save recordings or transcripts to disk. The destination app receives the inserted text and may sync or save it. Avoid sensitive fields.

Use a local directory that only trusted users can modify. The file checks compare content with a fixed snapshot. They do not establish publisher identity or isolate the child process from Windows. Import only a trusted existing installation.

The repository includes the worker source and the importer. Keep `voice-runtime`, staging directories, model weights and third-party binaries out of Git and release archives. The imported files have their own license terms. Keep `THIRD_PARTY_NOTICES.txt` and the individual dependency licenses with your private copy. Check redistribution rights and notice requirements for each runtime, native dependency and model separately before sharing any of those files.
