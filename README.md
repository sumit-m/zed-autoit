<h1 align="center">AutoIt for Zed</h1>

<p align="center">
  <img src="./robot.png" alt="Pixel-art weathered robot holding a magnifying glass and a club - mascot for the AutoIt for Zed extension" width="500">
</p>

First-class support for [AutoIt v3](https://www.autoitscript.com/site/autoit/) (`.au3`, `.a3x`) in the [Zed editor](https://zed.dev): accurate syntax highlighting, native language server, and a fully functional debugger - built from scratch, no third-party LSP wrapped.

> **Platform note:** All language-intelligence and editing features work on **Windows, macOS, and Linux**. Live diagnostics, code formatting, task runners, and debugging use AutoIt's own Windows-only programs, so **those four are Windows-only**; on macOS/Linux they're quietly skipped and everything else works.

## Features

**Language intelligence** (via the [autoit-lsp](https://github.com/sumit-m/autoit-lsp) server)
- **Hover docs** for **3,542 functions** (core builtins + UDF library) - signature, summary, parameters, return value, and a link to the canonical docs page.
- **Go-to-definition** and **find-references** - for functions, variables, and constants, within a file and across `#include`d files (project-wide when a folder is open).
- **Completion** - context-aware for variables (`$`), macros (`@`), builtin and user-defined functions, included symbols, and `#include` paths.
- **Signature help** - parameter popup with the active argument highlighted (needs two Zed settings - see [Configuration](#configuration)).
- **Inlay hints** - parameter-name labels on call sites.
- **Semantic highlighting** - distinguishes user-defined vs builtin functions, parameters vs locals vs globals, constants, and macros (see [Semantic highlighting](#semantic-highlighting)).
- **Document highlight** - every occurrence of the symbol under the cursor, reads vs writes.
- **Call hierarchy** - incoming/outgoing call trees across the `#include` graph and project.
- **Document color** - swatches next to `0xRRGGBB` literals in color-taking GUI calls.
- **Document symbols / outline** - functions, parameters, `Global`/`Const`/`Enum`, and `#Region` blocks (see [Outline](#outline)).
- **Code actions** - add a missing `#include <Lib.au3>`; fix function-name casing.
- **Live diagnostics** *(Windows)* - uses AutoIt's official checker (Au3Check); red squiggles ~400ms after you stop typing, no save needed.
- **Code formatting** *(Windows)* - tidy up indentation and casing (see [Code formatting](#code-formatting)).

**Debugging** *(Windows)* - a full debugger: breakpoints, stepping, call stack, rich variable inspection, and expression evaluation. See [Debugging](#debugging).

**Editing**
- **Syntax highlighting** via a from-scratch [tree-sitter grammar](https://github.com/sumit-m/tree-sitter-autoit) - 182 corpus tests, 99.96% pass against AutoIt's bundled Examples (2,662 files).
- **Folding** for functions, `#Region` blocks, control-flow bodies, and block comments - including `#region` blocks Zed's built-in folding can't (see [Folding](#folding)).
- **Brackets, indentation, outline navigation**, and **19 bundled snippets** (`Func`, `If`, `For`, `While`, `Switch`, `Region`, `MsgBox`, hot-keys, …).

**Tasks** *(Windows)* - 7 one-keystroke run tasks for AutoIt scripts (run, Au3Check, compile, Au3Info, Koda, kill). See [Tasks](#tasks).

## Requirements

- **Zed** 1.19 or later.
- **Any OS** for the grammar + language-intelligence features.
- **Windows + AutoIt v3 installed** for diagnostics, formatting, tasks, and debugging - these use AutoIt's Windows-only programs. A normal installer setup works with no configuration; a **portable / unzipped** install at a non-standard path needs `au3checkPath` set (see [Configuration](#configuration)).
- **SciTE4AutoIt3** (the full SciTE bundle) for code formatting - found automatically once installed.

## Installation

Open Zed → command palette (`cmd-shift-p` / `ctrl-shift-p`) → `extensions` → search **AutoIt** → install. For a normal AutoIt install, that's it - everything is found automatically.

## Debugging

A full debugger for `.au3` scripts - breakpoints, stepping, variable inspection, and expression evaluation, inside Zed. **Windows-only**, supporting both 32-bit and 64-bit AutoIt3.exe **3.3.18.0**.

**Capabilities**
- **Breakpoints** - line breakpoints plus **conditional** (`$i > 100`), **hit-count** (`5`, `>5`, `%3`), and **logpoints** (`{expr}` interpolation - logs instead of stopping).
- **Data breakpoints** - break whenever a variable's value changes, wherever the write happens.
- **Stepping** - step over / into / out of, with an accurate current line.
- **Call stack** - per-frame function and line across multiple `#include` files; select a frame to inspect its scope.
- **Variables** - Locals and Globals per frame, with rich rendering of every AutoIt type: numbers, strings, booleans, multi-dimensional arrays, maps, `DllStruct` fields, COM objects (labelled by ProgID, expandable to their members), function references, pointers, and binary.
- **Evaluate / watch** - any AutoIt expression in the selected frame's scope; array/map/object results expand.
- **Set variable** - edit scalar values live.
- **Exception breakpoints** - a **Runtime errors** filter (on by default) and a **COM errors** filter (off by default, surfaces `$oError`).
- **Console** - `ConsoleWrite` and stderr stream to the Debug Console.

**Getting started**

Open a `.au3` file and press `F4` (or the **+** in the debug panel) → **Debug** tab. Two entries appear with no configuration needed:

- **AutoIt: Debug** *filename* - run under the debugger.
- **AutoIt: Debug** *filename* **(break on first line)** - stop on the first statement.

Set breakpoints by clicking the gutter, then launch. The debugger is downloaded automatically the first time you start a session, and no `.zed/debug.json` is required.

**32-bit vs 64-bit**

The debugger matches the interpreter your script runs under. A script is debugged as **64-bit** when it carries the standard AutoIt3Wrapper directive on its own line (anywhere in the file):

```autoit
#AutoIt3Wrapper_UseX64=y
```

Without it (or with `=n`), the script is debugged as 32-bit.

**Requirements & limitations**
- Windows, with AutoIt v3 **3.3.18.0** installed - both the 32-bit and 64-bit interpreters are supported; other AutoIt versions aren't.
- A recent version of Zed (one with debugger support).
- **Launch-only** for now - attaching to a running script isn't supported yet.

## Configuration

Language-server settings live under `lsp.autoit-lsp.settings` in your `settings.json` (`%APPDATA%\Zed\settings.json`, or `.zed/settings.json` per-workspace):

```json
{
  "lsp": {
    "autoit-lsp": {
      "settings": {
        "au3checkPath": "D:\\Tools\\AutoIt3\\Au3Check.exe",
        "debounceMs": 400,
        "au3checkExtraArgs": "-w 1 -w 2 -d"
      }
    }
  }
}
```

| Setting | Default | Description |
|---|---|---|
| `au3checkPath` | (auto) | Absolute path to `Au3Check.exe`. Needed only for portable installs at non-standard locations. If the path doesn't exist, it's ignored and AutoIt is found automatically. |
| `debounceMs` | `400` | Milliseconds after the last keystroke before re-linting. Clamped to `[50, 5000]`. The first edit after open/save lints immediately. |
| `au3checkExtraArgs` | `""` | Flags appended verbatim to `Au3Check.exe` (quote-aware, so `-I "C:\My Includes"` works). Use for warning levels (`-w 1 …`) or the strict undeclared-variable check (`-d`). Run `Au3Check.exe -h` for the list. Open files re-lint on change. |

### Signature help and inlay hints

Served by the LSP but controlled by Zed's own editor settings. **Signature help** is off by default - enable with:

```json
{ "auto_signature_help": true, "show_signature_help_after_edits": true }
```

(Or trigger manually anytime with **Ctrl+I** / **Cmd+I**.) **Inlay hints** follow Zed's `inlay_hints.enabled`, which is on by default in recent releases.

### Code formatting

Tidies up indentation and casing in the current file. Available automatically once [SciTE4AutoIt3](https://www.autoitscript.com/site/autoit-script-editor/downloads/) is installed.

Zed formats on save by default. You can also trigger it manually with **Format Document** (`alt-shift-f` / `option-shift-f`). To turn off format-on-save for AutoIt:

```json
{ "languages": { "AutoIt": { "format_on_save": "off" } } }
```

### Folding

LSP folds for functions, `#Region` blocks, control-flow bodies, and block comments - opt in (otherwise Zed's indentation folding can't fold `#region`):

```json
{ "languages": { "AutoIt": { "document_folding_ranges": "on" } } }
```

### Outline

To use the LSP's richer symbol tree (top-level variables/constants, parameters nested under functions, region contents nested, all collapsible) instead of the tree-sitter default:

```json
{ "languages": { "AutoIt": { "document_symbols": "on" } } }
```

### Semantic highlighting

Classifies identifiers more precisely than syntax alone - most visibly, your own functions render differently from builtins (e.g. `MyHelper` vs `_ArrayAdd`), which most themes color out of the box. Finer distinctions (parameter vs variable, constant, macro) are **theme-dependent**: themes that don't style them simply fall back to the normal highlighting, with no regression.

## Tasks

All tasks scope to AutoIt files and appear in the Command Palette under **task: spawn**. AutoIt is found automatically - no editing needed for standard installs.

| Task | What it does |
|---|---|
| **AutoIt: Run** *filename* | Runs the script, streaming `ConsoleWrite()` output to the terminal. |
| **AutoIt: Check** *filename* **(Au3Check)** | Lints with the official `Au3Check.exe`. |
| **AutoIt: Compile** *filename* **(Aut2Exe)** | Direct compile to a standalone Windows binary. |
| **AutoIt: Compile** *filename* **with Options (AutoIt3Wrapper GUI)** | `/ShowGui` to pick icon / version info / console mode before compile. |
| **AutoIt: Launch Au3Info** | The window-info inspector GUI. |
| **AutoIt: Launch Koda Form Designer** | The drag-and-drop GUI builder. |
| **AutoIt: Kill** *filename* | Terminates the `AutoIt3.exe` process running the current file. |

## Limitations

- **No color picker** (Zed limitation - [zed#52208](https://github.com/zed-industries/zed/issues/52208)). Swatches render next to `0x…` literals, but clicking one doesn't open an editable picker yet - it'll work once Zed ships one.
- **Snippets can fire inside strings/comments** (Zed limitation). A snippet suggestion may pop up where it shouldn't; it resolves once Zed respects scope for snippets.

## Troubleshooting

**Diagnostics don't appear.** Confirm AutoIt is installed; for portable installs, set `au3checkPath` (see [Configuration](#configuration)). If AutoIt can't be found, diagnostics are disabled.

**Hover shows nothing on a function I defined.** Confirm it uses standard `Func Name(...)` syntax and the file is saved. Macros (`@CRLF`, …) are covered by completion detail, not hover.

**Tasks fail with `'x86' is not recognized` or similar.** Make sure Zed's default shell is PowerShell, not `cmd.exe` or bash. Override in a workspace `tasks.json` if you use another shell.

**"Format Document" doesn't appear.** Install the full [SciTE4AutoIt3](https://www.autoitscript.com/site/autoit-script-editor/downloads/) bundle (not just base AutoIt3), then reload Zed. A portable SciTE install at a custom path isn't currently supported for formatting.

**Debugging doesn't start.** Confirm you're on Windows with AutoIt **3.3.18.0** installed, and that you're on a recent version of Zed.

## License

MIT - see [LICENSE](LICENSE).

## Acknowledgments

- The Au3Check invocation pattern and stdout-parsing regex are adapted from [loganch/AutoIt-VSCode](https://github.com/loganch/AutoIt-VSCode) (MIT).
- Builtin function metadata is derived from the official [AutoIt v3 documentation](https://www.autoitscript.com/autoit3/docs/) - only structured fields (name, signature, parameters, summary, return value), not the prose.
- Sibling repos: [tree-sitter-autoit](https://github.com/sumit-m/tree-sitter-autoit) (grammar), [autoit-lsp](https://github.com/sumit-m/autoit-lsp) (language server), [autoit-dap](https://github.com/sumit-m/autoit-dap) (debug adapter).
