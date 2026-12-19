# Release checklist

The current release target is a portable, unsigned Windows x64 alpha with the built-in English dictionary. A source preview and a downloadable binary are separate decisions.

## Build and verify

1. Check the upstream revision and review all changes for private data, local paths, unexpected files, dependency changes and licensing. Keep local settings, models, native libraries and recordings out of Git.
2. From a clean full checkout on Windows with the tools in the README, run the following commands.

   ```powershell
   cargo fmt --all -- --check
   cargo clippy --release --locked --all-targets -- -D warnings
   .\scripts\Package.ps1
   ```

3. Check `dist/<commit-prefix>`. The packager builds the exact archived revision for the baseline x64 MSVC target. It tests the core, checks the extracted file list and hashes, runs the self-test, and expects both optional pack checks to fail with code 2 when absent. The Windows ZIP includes the revision, notices and matching source. The separate source ZIP is the same archive.
4. Compare `Get-FileHash -Algorithm SHA256 .\*.zip` from the output directory with `SHA256SUMS.txt`. Check the revision against the intended Git commit. A checksum from the same download location cannot establish publisher identity.
5. Repeat on a clean Windows runner. The source includes a sample workflow in `ci/windows.yml`. It is inactive until a maintainer reviews it and places it under `.github/workflows`. It publishes nothing.

## Before a binary release

- Test extraction and ordinary launch on a clean Windows 11 x64 account without Rust or model files. Include a PC without AVX-512, a non-ASCII path, different display scales and two monitors. Check startup, single-instance behavior, tray recovery after Explorer restarts, pause, resume and exit.
- Test Notepad, Firefox, a Chromium editor and the Codex composer with disposable text. Check keyboard navigation, Tab, alternatives, rapid typing, focus changes, selections, IME input, password fields and elevated windows. Stop if an insertion goes to the wrong field or the app interferes with normal typing.
- Record cold and warm latency, memory, first-choice accuracy and missed suggestions. Use `cargo run --release --locked --example timing` and repeat with `-- --holdout`. Both use synthetic prompts. Also measure real time to a visible suggestion on each reference machine. Avoid universal speed claims based on one PC.
- Test absent, corrupted and compatible packs separately. With Qwen installed, `--check-qwen` verifies model loading and a synthetic prediction. With speech installed, `--check-voice` checks file integrity. Follow [the speech test instructions](Voice.md) and test physical F13, microphone consent, stop and cancellation. Avoid redistributing imported files until all rights and notices have been reviewed.
- Confirm the dependency inventory and attribution for the icon, dictionary, emoji and Rust dependencies. Review the [AGPL](../LICENSE) obligations for the exact files distributed. Keep the corresponding source and build instructions available with each binary.
- Review any antivirus warnings. Decide whether to sign the executable. If signing, integrate signing **before** final packaging, repeat the extraction tests and regenerate the checksums. Label an unsigned build clearly.
- Review the changelog, known issues, rollback instructions and support contact. Tag the tested revision only after approval. Publish only the reviewed portable ZIP, matching source and checksums. Never attach a private offline pack, a development directory or a Git bundle.

To roll back a portable build, quit the tray app and run the previous verified copy. Keep the original installation and optional runtime files until this succeeds.
