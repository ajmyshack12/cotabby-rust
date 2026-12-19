# Text, keyboard and microphone access

Cotabby Rust uses a system-wide keyboard hook for typing events, completion shortcuts and optional dictation. It briefly watches mouse clicks to dismiss suggestions or cancel an operation. The hook remains installed while the app runs. To stop it, exit the tray app.

Windows UI Automation supplies the focused control, labels, position and text around the caret. The app uses up to 2,048 UTF-16 code units before the caret and 168 after it for a field snapshot. It checks the target again before inserting text through Windows input events. Focus can change between checks. A shortcut can be consumed without an insertion if the text or focus changes quickly.

The app skips controls marked as passwords, known password managers and some sensitive field labels. These are best-effort checks. Custom editors, websites and forms can omit or misreport their field type. **Pause completion or exit before entering private information.** Check the destination before accepting a suggestion.

## What stays on the PC

- The desktop app has no telemetry or online completion service. It does not capture screenshots, read the clipboard, keep a typing history or write transcripts. The receiving editor can save or sync inserted text.
- If a compatible Qwen pack is present, local ranking starts enabled. The worker can reuse a matching token sequence for four seconds. It aims to unload the model after 90 seconds of inactivity. Those timers do not guarantee that Windows or device memory is erased.
- [Dictation](Voice.md) requires a separate pack and an explicit choice each session. F13 starts recording in a supported field. Press F13 again to finish or Esc to cancel. A local child process receives audio through a pipe. The app does not save a recording. Windows, drivers and other applications have their own privacy rules.

Import only trusted runtimes. Store the application and its optional packs in a folder that other users cannot modify. File hashes help detect unexpected files and changes. They cannot protect a compromised computer.

Development commands are separate. Cargo can fetch dependencies, and the timing example writes synthetic test results under `bench`. Never include real private text in a public test case or issue.
