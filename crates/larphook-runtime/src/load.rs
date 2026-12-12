//! Package loading: read `packages/`, apply the signature policy and hand each
//! accepted package to the script host or to the native plugin loader.

use std::path::Path;
use std::sync::Arc;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpError, LarpResult};
use larphook_core::logging::{LogLevel, Logger};
use larphook_core::paths::{Layout, safe_join};
use larphook_diagnostics::SessionTracker;
use larphook_host::{GuardedPlugin, NativePluginLoader};
use larphook_lua::{LuaLimits, ModPermissions, ScriptHost};
use larphook_packages::{
    Candidate, ModManifest, ModType, Rejection, SignatureDecision, TrustStore, apply_policy,
    resolve, verify_folder,
};
use semver::Version;

use crate::{LoadedNative, StartupReport, VERSION, api};

/// The permissions a script sees: each one defaults to off in `mod.toml`.
pub(crate) fn mod_permissions(manifest: &ModManifest) -> ModPermissions {
    ModPermissions {
        assets: manifest.permissions.assets,
        audio: manifest.permissions.audio,
        prompts: manifest.permissions.ui_prompts,
    }
}

pub(crate) struct PackageLoader<'a> {
    pub(crate) layout: &'a Layout,
    pub(crate) config: &'a Config,
    pub(crate) logger: &'a Arc<Logger>,
    pub(crate) loader: &'a dyn NativePluginLoader,
    pub(crate) signature_policy: SignaturePolicy,
    pub(crate) trust: &'a TrustStore,
}

/// Apply `compatibility.toml`'s signature policy to one package folder.
///
/// `warn` loads the folder and writes one line; `require` returns an error so
/// the caller rejects the package; `off` does no work at all.
pub(crate) fn check_signature(
    policy: SignaturePolicy,
    trust: &TrustStore,
    id: &str,
    root: &Path,
    logger: &Logger,
) -> LarpResult<()> {
    if policy == SignaturePolicy::Off {
        return Ok(());
    }
    let state = verify_folder(root, trust);
    match apply_policy(policy, id, &state) {
        SignatureDecision::Allow => Ok(()),
        SignatureDecision::Warn(_) => {
            let message = signature_message("warn", id, &state);
            logger.log(LogLevel::Warn, "packages", Some(id), None, &message);
            Ok(())
        }
        SignatureDecision::Refuse(_) => {
            let error = LarpError::new(
                ErrorCode::PermissionDenied,
                signature_message("require", id, &state),
            );
            logger.log(
                LogLevel::Error,
                "packages",
                Some(id),
                Some(error.code),
                &error.message,
            );
            Err(error)
        }
    }
}

/// One sentence for the log: the mod, the reason, the policy and the fix.
fn signature_message(policy: &str, id: &str, state: &larphook_packages::SignatureState) -> String {
    use larphook_packages::SignatureState;
    let fix = match state {
        SignatureState::Missing => {
            "ask the author to sign the package, or set signature = \"warn\" in compatibility.toml"
        }
        SignatureState::Untrusted { .. } => {
            "add the author's public key with `larphook-cli mods trust <public-key-file>`, then restart LarpCity"
        }
        SignatureState::Invalid { .. } => {
            "download the package again, because its files no longer match its signature"
        }
        SignatureState::Trusted { .. } => "nothing: the package is trusted",
    };
    if policy == "require" {
        format!(
            "{id}: {}. compatibility.toml sets signature = \"require\", so the package is not loaded. To fix: {fix}.",
            state.describe()
        )
    } else {
        format!(
            "{id}: {}. compatibility.toml sets signature = \"warn\", so the package loads anyway. To fix: {fix}.",
            state.describe()
        )
    }
}

pub(crate) fn load_packages(
    context: PackageLoader<'_>,
    scripts: &mut ScriptHost,
    native: &mut Vec<LoadedNative>,
    session: &mut SessionTracker,
    report: &mut StartupReport,
) {
    let PackageLoader {
        layout,
        config,
        logger,
        loader,
        signature_policy,
        trust,
    } = context;
    let mut candidates = Vec::new();
    let entries = match std::fs::read_dir(layout.packages_dir()) {
        Ok(entries) => entries,
        Err(error) => {
            logger.log(
                LogLevel::Warn,
                "packages",
                None,
                Some(ErrorCode::Io),
                &format!(
                    "the packages folder {} cannot be read ({}). To fix: check that the folder exists and that LarpCity can read it.",
                    layout.packages_dir().display(),
                    error
                ),
            );
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        let manifest_path = path.join("mod.toml");
        if !manifest_path.is_file() {
            continue;
        }
        match ModManifest::load(&manifest_path) {
            Ok(manifest) => {
                if config.mods.disabled.iter().any(|id| id == manifest.id()) {
                    logger.log(
                        LogLevel::Info,
                        "packages",
                        Some(manifest.id()),
                        None,
                        &format!(
                            "you turned this mod off in config.toml, so it is not loaded. To fix: run `larphook-cli enable {}`.",
                            manifest.id()
                        ),
                    );
                    continue;
                }
                if let Err(error) =
                    check_signature(signature_policy, trust, manifest.id(), &path, logger)
                {
                    report.rejected.push(Rejection {
                        id: manifest.id().to_owned(),
                        code: error.code,
                        reason: error.message,
                    });
                    continue;
                }
                match manifest.check_permissions(
                    config.security.allow_native_packages,
                    config.security.allow_network_access,
                ) {
                    Ok(()) => candidates.push(Candidate::new(manifest, manifest_path)),
                    Err(error) => {
                        logger.log(
                            LogLevel::Error,
                            "packages",
                            Some(manifest.id()),
                            Some(error.code),
                            &error.message,
                        );
                        report.rejected.push(Rejection {
                            id: manifest.id().to_owned(),
                            code: error.code,
                            reason: error.message,
                        });
                    }
                }
            }
            Err(error) => {
                let id = name.to_owned();
                let message = format!("{id}: {}", error.message);
                logger.log(
                    LogLevel::Error,
                    "packages",
                    Some(&id),
                    Some(error.code),
                    &message,
                );
                report.rejected.push(Rejection {
                    id,
                    code: error.code,
                    reason: message,
                });
            }
        }
    }

    let resolution = resolve(
        &candidates,
        &Version::parse(VERSION).unwrap_or(Version::new(0, 0, 0)),
    );
    // The log line already carries the mod id in brackets. The report is read
    // on its own, so its reason starts with the mod name.
    report
        .rejected
        .extend(resolution.rejections.iter().cloned().map(|mut rejection| {
            rejection.reason = format!("{}: {}", rejection.id, rejection.reason);
            rejection
        }));
    for rejection in &resolution.rejections {
        logger.log(
            LogLevel::Warn,
            "packages",
            Some(&rejection.id),
            Some(rejection.code),
            &rejection.reason,
        );
    }

    for id in &resolution.order {
        let Some(selected) = resolution.selected.get(id) else {
            continue;
        };
        let root = selected.root.clone();
        let Some(candidate) = candidates
            .iter()
            .find(|candidate| candidate.manifest.id() == id)
        else {
            continue;
        };
        if selected.kind == ModType::Native {
            let entry = match safe_join(&root, &candidate.manifest.r#mod.entry) {
                Ok(entry) => entry,
                Err(error) => {
                    let message = format!(
                        "{id}: the entry \"{}\" leaves the package folder ({}). To fix: use a relative path such as {id}.dll.",
                        candidate.manifest.r#mod.entry, error.message
                    );
                    logger.log(
                        LogLevel::Error,
                        "packages",
                        Some(id),
                        Some(error.code),
                        &message,
                    );
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: error.code,
                        reason: message,
                    });
                    continue;
                }
            };
            match loader.open(&entry) {
                Err(reason) => {
                    let message = format!(
                        "{id}: {} cannot be loaded as a native plugin ({}). To fix: rebuild it for this build and put every DLL it needs beside it.",
                        entry.display(),
                        reason
                    );
                    logger.log(
                        LogLevel::Error,
                        "packages",
                        Some(id),
                        Some(ErrorCode::Unsupported),
                        &message,
                    );
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: ErrorCode::Unsupported,
                        reason: message,
                    });
                }
                Ok(plugin) => {
                    let mut plugin = GuardedPlugin::new(id.clone(), plugin, Arc::clone(logger));
                    match plugin.init(api()) {
                        Err(reason) => {
                            let message = format!(
                                "{id}: the native file {} was loaded but LarpHook_PluginInit failed ({}). To fix: check the return value in LarpHook_PluginInit and rebuild the DLL for this build.",
                                entry.display(),
                                reason
                            );
                            // A panic is already logged once by the guard, with
                            // the plugin id. Do not write a second line.
                            if !plugin.is_failed() {
                                logger.log(
                                    LogLevel::Error,
                                    "packages",
                                    Some(id),
                                    Some(ErrorCode::InternalError),
                                    &message,
                                );
                            }
                            report.rejected.push(Rejection {
                                id: id.clone(),
                                code: ErrorCode::InternalError,
                                reason: message,
                            });
                        }
                        Ok(()) => {
                            let _ = session.loaded_mod(id);
                            report.loaded.push(id.clone());
                            logger.log(
                                LogLevel::Info,
                                "packages",
                                Some(id),
                                None,
                                "native plugin loaded",
                            );
                            native.push(LoadedNative {
                                id: id.clone(),
                                plugin,
                            });
                        }
                    }
                }
            }
            continue;
        }
        let entry = candidate.manifest.r#mod.entry.clone();
        match scripts.load(
            id,
            &root,
            &entry,
            mod_permissions(&candidate.manifest),
            LuaLimits::from_config(&config.lua),
        ) {
            Ok(()) => {
                let _ = session.loaded_mod(id);
                report.loaded.push(id.clone());
                logger.log(LogLevel::Info, "packages", Some(id), None, "loaded");
            }
            Err(error) => {
                let message = format!(
                    "{id}: the script {entry} stopped at load: {}. To fix: correct the line the message names, then restart LarpCity or reload the mod.",
                    error.message
                );
                let _ = session.startup_error(&message);
                logger.log(
                    LogLevel::Error,
                    "packages",
                    Some(id),
                    Some(error.code),
                    &message,
                );
                report.rejected.push(Rejection {
                    id: id.clone(),
                    code: error.code,
                    reason: message,
                });
            }
        }
    }
}
