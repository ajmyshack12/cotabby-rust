# Cotabby Rust

An unofficial Windows fork of [Cotabby for Windows](https://github.com/Msde-7/cotabby-windows/tree/ddce8239d564f312fb198f9f90bcd0116ee617f9). This alpha rebuilds the desktop app in Rust. It offers up to three English word completions near the caret in supported text fields. A built-in dictionary works offline without a model server, account or separate runtime.

**Status** · Source preview for Windows 11 x64. This fork focuses on word completion. It has its own tray controls and does not migrate settings from the original app. Compatibility depends on the editor's support for Windows UI Automation. Read [how text and audio are handled](docs/Privacy.md) before use.

## Try it

1. Build from source below, or extract a verified Windows package into a folder only trusted users can change. Exit any running copy of Cotabby first.
2. Run `cotabby-rust.exe` as a regular user. In a blank text field, type `infor`. Suggestions start after three letters when a match is available.
3. Press **Tab** or the backtick key to complete the first word. Press **Alt+1** or **Alt+2** for the next choices if shown. Press **Esc** to dismiss. The editor may also handle Esc.
4. Try `:wave` for emoji or `/2+2` for arithmetic. Check the suggested replacement before accepting.
5. Open the tray icon to pause completion, manage optional features or quit. Settings apply to the current session. No installer or automatic startup entry is created.

The optional [Qwen pack](docs/Qwen.md) can use nearby text to rank words. It needs a specific AVX-512 CPU backend and Vulkan. Optional [F13 dictation](docs/Voice.md) uses a separate local speech worker and starts disabled. Both importers require compatible files from an existing installation. Neither pack is included in the source or the lightweight Windows ZIP.

## Build on Windows

Install Git, Rust 1.96 or later with the x64 MSVC toolchain, Microsoft C++ Build Tools and the Windows SDK. Use PowerShell 7.2 or later.

The default branch, [`rust`](https://github.com/ajmyshack12/cotabby-rust/tree/rust), contains the Rust app. [`main`](https://github.com/ajmyshack12/cotabby-rust/tree/main) preserves the original C# project. Use these commands for a fresh checkout.

```powershell
git clone --branch rust https://github.com/ajmyshack12/cotabby-rust.git
Set-Location cotabby-rust
```

Run the following commands from the project root. Cargo needs access to the locked dependencies on the first build.

```powershell
cargo test --release --locked
cargo build --release --locked
$test = Start-Process .\target\release\cotabby-rust.exe -ArgumentList '--self-test' -Wait -PassThru -WindowStyle Hidden
$test.ExitCode
```

A zero exit code confirms dictionary, arithmetic, emoji and UI Automation initialization. This check does not install hooks. Run the executable without arguments to start the app.

From a clean Git checkout, run `.\scripts\Package.ps1` to build and verify the portable archive. Use `-Offline` if all crates are cached. See the [release checklist](docs/Release.md) for test coverage, limitations and required manual checks.

## License

Modified on 2026-12-19. This independent rewrite retains the upstream Git history, icon and data credits. It is distributed under the [GNU AGPL version 3](LICENSE), without warranty. See [third-party notices](THIRD_PARTY_LICENSES.md).
