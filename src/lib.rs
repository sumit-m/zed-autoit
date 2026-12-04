//! Zed extension entry point for AutoIt language support.
//!
//! Responsibilities:
//!   1. Grammar + queries: declared in extension.toml (`[grammars.autoit]`)
//!      and the `languages/autoit/` query files. These work without any
//!      Rust code — the extension was grammar-only through v0.0.x.
//!   2. LSP launcher: resolves the `autoit-lsp` binary (PATH first, then
//!      auto-download from the GitHub release) and tells Zed how to spawn it.
//!   3. LSP settings forwarder: pulls the user's `lsp.autoit-lsp.*` block
//!      out of settings.json and hands it to Zed for delivery to the server.
//!      Zed does NOT do this automatically — without these two opt-in
//!      methods the LSP gets empty init options + an empty
//!      `workspace/didChangeConfiguration` payload.
//!
//! Binary resolution order (Option B, locked in CLAUDE.md):
//!   1. `worktree.which("autoit-lsp")` / `worktree.which("autoit-lsp.exe")` —
//!      lets developers + power users override the bundled binary by
//!      dropping one on $PATH (matches the dev workflow we use ourselves).
//!   2. An in-process / on-disk cache from a previous launch of the same
//!      extension version.
//!   3. The latest GitHub Release of `sumit-m/autoit-lsp`, asset selected
//!      per-platform via `zed::current_platform()`.
//!
//! Each downloaded binary lives under a version-keyed directory
//! (`autoit-lsp-<version>/`) inside the extension's data dir. On every
//! resolution we sweep sibling `autoit-lsp-*` directories that don't match
//! the current version — keeps disk usage bounded after extension updates.

use std::fs;

use zed_extension_api::{
    self as zed,
    serde_json::{json, Value},
    settings::LspSettings,
    Architecture, DebugAdapterBinary, DebugConfig, DebugRequest, DebugScenario, DebugTaskDefinition,
    DownloadedFileType, GithubReleaseOptions, LanguageServerId, LanguageServerInstallationStatus,
    Os, Result, StartDebuggingRequestArguments, StartDebuggingRequestArgumentsRequest, TaskTemplate,
    Worktree,
};

/// GitHub repo to pull autoit-lsp releases from. The CI workflow over there
/// publishes per-platform release assets matching the names in
/// `asset_spec_for_platform`. Don't rename — coordinated across both repos.
const LSP_REPO: &str = "sumit-m/autoit-lsp";

/// Name of the binary Zed should launch. Also the name we look for on PATH.
const LSP_BINARY_NAME: &str = "autoit-lsp";

/// DAP adapter name — must match `[debug_adapters.AutoIt]` in extension.toml
/// and the `adapter` field users put in their debug configuration.
const DAP_ADAPTER_NAME: &str = "AutoIt";

/// DAP locator name — must match `[debug_locators.AutoIt]` in extension.toml.
const DAP_LOCATOR_NAME: &str = "AutoIt";

/// Label prefixes of the two tasks in `languages/autoit/tasks.json` the locator
/// reuses as seeds (the locator API yields one debug scenario per task, so each
/// variant needs its own seed). The seed's own command is irrelevant — the
/// launch config is built from scratch — so which task maps to which scenario
/// is chosen only to control order: Zed lists debug scenarios in their seed
/// tasks' sort order, which for these two equal-variable Language tasks is the
/// label. "Check" sorts before "Run", so the "Check" seed carries the plain
/// debug scenario (listed on top) and "Run" carries the break-on-entry one.
/// Renaming either task's label stops its debug entry from appearing.
const RUN_TASK_LABEL_PREFIX: &str = "AutoIt: Run ";
const CHECK_TASK_LABEL_PREFIX: &str = "AutoIt: Check ";
/// Suffix on the Check task's label ("AutoIt: Check <file> (Au3Check)") to trim
/// so the scenario label shows the bare filename.
const CHECK_TASK_LABEL_SUFFIX: &str = " (Au3Check)";

/// The debug-adapter executable. Resolved on PATH first (dev / power users),
/// otherwise auto-downloaded from the latest `autoit-dap` release. Either way
/// the adapter loads its sibling files (`autoit_dbg_agent.dll`,
/// `autoit_dbg_agent64.dll`, `autoit-dap-inject64.exe`) from its own directory,
/// so they must stay together.
const DAP_BINARY_NAME: &str = "autoit-dap";

/// GitHub repo the debugger bundle is downloaded from. Windows-only.
const DAP_REPO: &str = "sumit-m/autoit-dap";

/// Release asset the extension downloads: a zip of the adapter + both agent
/// DLLs + the x64 injector, extracted flat into the version directory. The name
/// is fixed by `sumit-m/autoit-dap/.github/workflows/release.yml`.
const DAP_ASSET_NAME: &str = "autoit-dap-windows.zip";

/// The four files the bundle must contain; the adapter needs all of them side
/// by side. Used to verify a download landed completely.
const DAP_BUNDLE_FILES: [&str; 4] = [
    "autoit-dap.exe",
    "autoit_dbg_agent.dll",
    "autoit_dbg_agent64.dll",
    "autoit-dap-inject64.exe",
];

struct AutoItExtension {
    /// Cached LSP binary path from the last successful resolution. `None` until
    /// the extension instance has resolved at least once. Stored as a plain
    /// path string (Zed's WASI sandbox uses string paths throughout).
    cached_binary_path: Option<String>,
    /// Cached debug-adapter path, same idea as `cached_binary_path`.
    cached_dap_path: Option<String>,
}

/// Per-platform release-asset spec derived from `zed::current_platform()`.
/// Asset name format is fixed by the CI workflow at
/// `autoit-lsp-<target-triple>.<ext>`, e.g.
/// `autoit-lsp-x86_64-pc-windows-msvc.zip`.
struct AssetSpec {
    asset_name: String,    // e.g. "autoit-lsp-x86_64-pc-windows-msvc.zip"
    archive_root: String,  // dir inside the archive, e.g. "autoit-lsp-x86_64-pc-windows-msvc"
    binary_name: String,   // "autoit-lsp.exe" on Windows, "autoit-lsp" elsewhere
    file_type: DownloadedFileType,
}

fn asset_spec_for_platform() -> Result<AssetSpec> {
    let (os, arch) = zed::current_platform();
    // The triples here MUST match the matrix in
    // sumit-m/autoit-lsp/.github/workflows/release.yml. If a new target
    // is added there, add the case here too.
    let target_triple = match (os, arch) {
        (Os::Windows, Architecture::X8664) => "x86_64-pc-windows-msvc",
        (Os::Linux, Architecture::X8664) => "x86_64-unknown-linux-gnu",
        (Os::Mac, Architecture::Aarch64) => "aarch64-apple-darwin",
        // Mac Intel + Linux ARM aren't published yet. Surface a clear
        // error so the user knows it's a platform-coverage gap, not a
        // setup mistake on their end.
        _ => {
            return Err(format!(
                "autoit-lsp doesn't yet ship a binary for {os:?} / {arch:?}. \
                 Currently published targets: x86_64 Windows, x86_64 Linux, \
                 aarch64 macOS. Open an issue if you'd like another target added."
            ));
        }
    };

    let archive_root = format!("autoit-lsp-{target_triple}");
    let (extension, file_type) = if matches!(os, Os::Windows) {
        ("zip", DownloadedFileType::Zip)
    } else {
        ("tar.gz", DownloadedFileType::GzipTar)
    };

    Ok(AssetSpec {
        asset_name: format!("{archive_root}.{extension}"),
        archive_root,
        binary_name: if matches!(os, Os::Windows) {
            "autoit-lsp.exe".into()
        } else {
            "autoit-lsp".into()
        },
        file_type,
    })
}

impl AutoItExtension {
    /// Resolve where the LSP binary lives. See module-level doc-comment for
    /// the priority order.
    fn binary_path(
        &mut self,
        lsp_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<String> {
        // Tier 1: $PATH override (dev + power user workflow). When this hits,
        // we skip the auto-download entirely — the user has explicitly
        // chosen which binary to use.
        if let Some(path) = worktree
            .which(LSP_BINARY_NAME)
            .or_else(|| worktree.which(&format!("{LSP_BINARY_NAME}.exe")))
        {
            return Ok(path);
        }

        // Tier 2: in-process cache hit (same extension instance asked
        // before).
        if let Some(path) = self.cached_binary_path.as_ref() {
            if fs::metadata(path).map(|m| m.is_file()).unwrap_or(false) {
                return Ok(path.clone());
            }
        }

        // Tier 3: download from latest GitHub release.
        zed::set_language_server_installation_status(
            lsp_id,
            &LanguageServerInstallationStatus::CheckingForUpdate,
        );
        let release = zed::latest_github_release(
            LSP_REPO,
            GithubReleaseOptions {
                require_assets: true,
                pre_release: false,
            },
        )
        .map_err(|e| format!("failed to fetch latest autoit-lsp release: {e}"))?;

        let spec = asset_spec_for_platform()?;
        // Version key for the cache dir. Strip a leading 'v' so we get
        // `autoit-lsp-0.3.0/` not `autoit-lsp-v0.3.0/` — slightly cleaner
        // and avoids confusion if Cargo's package version is mixed in.
        let version = release.version.trim_start_matches('v');
        let version_dir = format!("autoit-lsp-{version}");
        let binary_path = format!(
            "{version_dir}/{archive_root}/{binary_name}",
            archive_root = spec.archive_root,
            binary_name = spec.binary_name,
        );

        // Already downloaded this exact version on a previous launch?
        if fs::metadata(&binary_path)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            self.cached_binary_path = Some(binary_path.clone());
            cleanup_orphan_versions("autoit-lsp-", &version_dir);
            return Ok(binary_path);
        }

        // Fresh download.
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == spec.asset_name)
            .ok_or_else(|| {
                format!(
                    "release {} doesn't have a `{}` asset — open an issue \
                     at https://github.com/sumit-m/autoit-lsp/issues if this \
                     persists.",
                    release.version, spec.asset_name
                )
            })?;

        zed::set_language_server_installation_status(
            lsp_id,
            &LanguageServerInstallationStatus::Downloading,
        );
        zed::download_file(&asset.download_url, &version_dir, spec.file_type).map_err(|e| {
            format!(
                "failed to download {} from {}: {e}",
                spec.asset_name, asset.download_url
            )
        })?;

        // Verify the binary landed where we expect — guard against the
        // archive layout changing without anyone noticing.
        if !fs::metadata(&binary_path)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return Err(format!(
                "download succeeded but `{binary_path}` doesn't exist — the \
                 release-asset layout may have changed."
            ));
        }

        // Archives extract with the permission from the original tarball, but
        // Zed's sandbox normalises it to 644 — re-set +x. Safe on all
        // platforms (a no-op on Windows), so no OS guard is needed.
        zed::make_file_executable(&binary_path).map_err(|e| {
            format!("failed to mark {binary_path} executable: {e}")
        })?;

        self.cached_binary_path = Some(binary_path.clone());
        cleanup_orphan_versions("autoit-lsp-", &version_dir);
        zed::set_language_server_installation_status(
            lsp_id,
            &LanguageServerInstallationStatus::None,
        );
        Ok(binary_path)
    }

    /// Resolve the `autoit-dap` debug-adapter executable. Priority mirrors the
    /// LSP: an explicit user-provided path, then `$PATH` (dev / power users),
    /// then the auto-downloaded release bundle. The adapter loads its sibling
    /// files from its own directory, so the bundle keeps all four together.
    fn dap_binary_path(
        &mut self,
        user_path: Option<String>,
        worktree: &Worktree,
    ) -> Result<String> {
        // Tier 1: explicit override.
        if let Some(p) = user_path {
            return Ok(p);
        }
        // Tier 2: $PATH. The injected agent DLLs + inject64 must sit beside it.
        if let Some(p) = worktree
            .which(DAP_BINARY_NAME)
            .or_else(|| worktree.which(&format!("{DAP_BINARY_NAME}.exe")))
        {
            return Ok(p);
        }

        // The debugger injects into the Windows AutoIt3.exe interpreter — it
        // doesn't exist on other platforms.
        let (os, _arch) = zed::current_platform();
        if !matches!(os, Os::Windows) {
            return Err(
                "The AutoIt debugger is Windows-only (it attaches to AutoIt3.exe).".into(),
            );
        }

        // Tier 3: in-process cache from an earlier resolution this session.
        if let Some(p) = self.cached_dap_path.as_ref() {
            if fs::metadata(p).map(|m| m.is_file()).unwrap_or(false) {
                return absolute_in_workdir(p);
            }
        }

        // Tier 4: download the latest release bundle and extract it flat into a
        // version-keyed directory.
        let release = zed::latest_github_release(
            DAP_REPO,
            GithubReleaseOptions {
                require_assets: true,
                pre_release: false,
            },
        )
        .map_err(|e| format!("failed to fetch latest autoit-dap release: {e}"))?;

        let version = release.version.trim_start_matches('v');
        let version_dir = format!("autoit-dap-{version}");
        let binary_path = format!("{version_dir}/{DAP_BINARY_NAME}.exe");

        // Already downloaded this version on a previous launch?
        if fs::metadata(&binary_path)
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            self.cached_dap_path = Some(binary_path.clone());
            cleanup_orphan_versions("autoit-dap-", &version_dir);
            return absolute_in_workdir(&binary_path);
        }

        let asset = release
            .assets
            .iter()
            .find(|a| a.name == DAP_ASSET_NAME)
            .ok_or_else(|| {
                format!(
                    "release {} doesn't have a `{DAP_ASSET_NAME}` asset — open an \
                     issue at https://github.com/sumit-m/autoit-dap/issues if this \
                     persists.",
                    release.version
                )
            })?;

        zed::download_file(&asset.download_url, &version_dir, DownloadedFileType::Zip)
            .map_err(|e| format!("failed to download {DAP_ASSET_NAME}: {e}"))?;

        // The adapter reads its agents + injector from this directory at launch,
        // so a partial extraction would fail confusingly later — verify all four
        // files are present now.
        for f in DAP_BUNDLE_FILES {
            let p = format!("{version_dir}/{f}");
            if !fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false) {
                return Err(format!(
                    "downloaded {DAP_ASSET_NAME} but `{p}` is missing — the \
                     release-bundle layout may have changed."
                ));
            }
        }

        zed::make_file_executable(&binary_path)
            .map_err(|e| format!("failed to mark {binary_path} executable: {e}"))?;

        self.cached_dap_path = Some(binary_path.clone());
        cleanup_orphan_versions("autoit-dap-", &version_dir);
        absolute_in_workdir(&binary_path)
    }
}

/// Remove sibling `<prefix>*` version directories that don't match the current
/// one (`keep`). Run on every binary resolution so disk usage stays bounded
/// after extension updates. Best-effort: errors are ignored — failing to clean
/// an old version directory shouldn't break launch.
/// Turn a path relative to the extension's working directory into an absolute
/// one. The LSP can return a relative command (Zed resolves it against the
/// extension dir), but a debug adapter is spawned from a different cwd, so its
/// command must be absolute.
fn absolute_in_workdir(rel: &str) -> Result<String> {
    std::env::current_dir()
        .map(|d| d.join(rel).to_string_lossy().into_owned())
        .map_err(|e| format!("failed to resolve the extension working directory: {e}"))
}

fn cleanup_orphan_versions(prefix: &str, keep: &str) {
    let entries = match fs::read_dir(".") {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with(prefix) {
            continue;
        }
        if name_str.as_ref() == keep {
            continue;
        }
        // Skip anything that isn't a directory — we only create directories
        // for our cache, but third-party files matching the prefix shouldn't
        // be deleted.
        if !entry.path().is_dir() {
            continue;
        }
        let _ = fs::remove_dir_all(entry.path());
    }
}

impl zed::Extension for AutoItExtension {
    fn new() -> Self {
        Self {
            cached_binary_path: None,
            cached_dap_path: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let command = self.binary_path(language_server_id, worktree)?;
        Ok(zed::Command {
            command,
            args: vec![],
            env: Default::default(),
        })
    }

    fn language_server_initialization_options(
        &mut self,
        server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<Value>> {
        // Pass through `lsp.autoit-lsp.initialization_options` from
        // settings.json so autoit-lsp receives it in `initialize`.
        Ok(LspSettings::for_worktree(server_id.as_ref(), worktree)?.initialization_options)
    }

    fn language_server_workspace_configuration(
        &mut self,
        server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<Value>> {
        // Pass through `lsp.autoit-lsp.settings` for the periodic
        // `workspace/didChangeConfiguration` push. The LSP parses the same
        // shape from either delivery channel.
        Ok(LspSettings::for_worktree(server_id.as_ref(), worktree)?.settings)
    }

    fn get_dap_binary(
        &mut self,
        adapter_name: String,
        config: DebugTaskDefinition,
        user_provided_debug_adapter_path: Option<String>,
        worktree: &Worktree,
    ) -> Result<DebugAdapterBinary> {
        if adapter_name != DAP_ADAPTER_NAME {
            return Err(format!("unknown debug adapter: {adapter_name}"));
        }
        let command = self.dap_binary_path(user_provided_debug_adapter_path, worktree)?;
        Ok(DebugAdapterBinary {
            command: Some(command),
            arguments: vec![],
            envs: vec![],
            cwd: None,
            // stdio transport (no TCP).
            connection: None,
            request_args: StartDebuggingRequestArguments {
                // The user's config JSON becomes the DAP `launch` arguments.
                configuration: config.config,
                request: StartDebuggingRequestArgumentsRequest::Launch,
            },
        })
    }

    fn dap_request_kind(
        &mut self,
        adapter_name: String,
        _config: Value,
    ) -> Result<StartDebuggingRequestArgumentsRequest> {
        if adapter_name != DAP_ADAPTER_NAME {
            return Err(format!("unknown debug adapter: {adapter_name}"));
        }
        // v1 is launch-only (attach lands later).
        Ok(StartDebuggingRequestArgumentsRequest::Launch)
    }

    fn dap_config_to_scenario(&mut self, config: DebugConfig) -> Result<DebugScenario> {
        let launch = match config.request {
            DebugRequest::Launch(l) => l,
            DebugRequest::Attach(_) => {
                return Err("AutoIt debugging is launch-only in v1 (attach not yet supported).".into())
            }
        };
        let mut cfg = json!({
            "program": launch.program,
            "args": launch.args,
        });
        if let Some(cwd) = launch.cwd.filter(|c| !c.is_empty()) {
            cfg["cwd"] = json!(cwd);
        }
        if let Some(soe) = config.stop_on_entry {
            cfg["stopOnEntry"] = json!(soe);
        }
        Ok(DebugScenario {
            label: config.label,
            adapter: config.adapter,
            build: None,
            config: cfg.to_string(),
            tcp_connection: None,
        })
    }

    /// Turn AutoIt tasks into one-click debug scenarios, so `.au3` files show
    /// debug entries in the new-process modal without any `.zed/debug.json`:
    /// the "Check" task → "AutoIt: Debug <file>", the "Run" task → the same but
    /// with `stopOnEntry` ("AutoIt: Debug <file> (break on first line)"). The
    /// seed→scenario mapping is inverted from intuition on purpose, to order the
    /// two entries (see the seed-prefix constants above). AutoIt is interpreted
    /// — there is no build artifact to locate — so we return the full launch
    /// config here with `build: None`, which tells Zed to skip the second phase
    /// (`run_dap_locator`). `build_task.label` is the task template (so it still
    /// reads `$ZED_FILENAME`); `resolved_label` has the real filename
    /// substituted in, so that's what we parse for the label. Any other task
    /// (compile / kill / launch Au3Info / …) returns `None`.
    fn dap_locator_create_scenario(
        &mut self,
        locator_name: String,
        build_task: TaskTemplate,
        resolved_label: String,
        debug_adapter_name: String,
    ) -> Option<DebugScenario> {
        if locator_name != DAP_LOCATOR_NAME || debug_adapter_name != DAP_ADAPTER_NAME {
            return None;
        }
        let (stop_on_entry, file) = if build_task.label.starts_with(CHECK_TASK_LABEL_PREFIX) {
            // Plain debug. "AutoIt: Check foo.au3 (Au3Check)" -> "foo.au3".
            let after_prefix = resolved_label
                .strip_prefix(CHECK_TASK_LABEL_PREFIX)
                .unwrap_or(resolved_label.as_str());
            let file = after_prefix
                .strip_suffix(CHECK_TASK_LABEL_SUFFIX)
                .unwrap_or(after_prefix);
            (false, file)
        } else if build_task.label.starts_with(RUN_TASK_LABEL_PREFIX) {
            // Break on first line. "AutoIt: Run foo.au3" -> "foo.au3".
            let file = resolved_label
                .strip_prefix(RUN_TASK_LABEL_PREFIX)
                .unwrap_or(resolved_label.as_str());
            (true, file)
        } else {
            return None;
        };
        // Mirror `.zed/debug.json`: launch the active file in its directory.
        // Zed substitutes `$ZED_FILE` / `$ZED_DIRNAME` before handing the
        // config to the adapter.
        let config = json!({
            "program": "$ZED_FILE",
            "cwd": "$ZED_DIRNAME",
            "stopOnEntry": stop_on_entry,
        });
        let label = if stop_on_entry {
            format!("AutoIt: Debug {file} (break on first line)")
        } else {
            format!("AutoIt: Debug {file}")
        };
        Some(DebugScenario {
            label,
            adapter: DAP_ADAPTER_NAME.to_string(),
            build: None,
            config: config.to_string(),
            tcp_connection: None,
        })
    }
}

zed::register_extension!(AutoItExtension);
