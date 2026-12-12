//! Package loading: read `packages/`, apply the signature policy and hand each
//! accepted package to the script host or to the native plugin loader.

use std::path::Path;
use std::sync::Arc;

use larphook_core::buildinfo::SignaturePolicy;
use larphook_core::config::Config;
use larphook_core::error::{ErrorCode, LarpResult};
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
        SignatureDecision::Warn(message) => {
            logger.log(LogLevel::Warn, "packages", Some(id), None, &message);
            Ok(())
        }
        SignatureDecision::Refuse(error) => {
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
                    "could not read {}: {error}",
                    layout.packages_dir().display()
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
                    Err(error) => report.rejected.push(Rejection {
                        id: manifest.id().to_owned(),
                        code: error.code,
                        reason: error.message,
                    }),
                }
            }
            Err(error) => {
                let id = name.to_owned();
                logger.log(
                    LogLevel::Error,
                    "packages",
                    None,
                    Some(error.code),
                    &format!("{id}: {}", error.message),
                );
                report.rejected.push(Rejection {
                    id,
                    code: error.code,
                    reason: error.message,
                });
            }
        }
    }

    let resolution = resolve(
        &candidates,
        &Version::parse(VERSION).unwrap_or(Version::new(0, 0, 0)),
    );
    report
        .rejected
        .extend(resolution.rejections.iter().cloned());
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
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: error.code,
                        reason: error.message,
                    });
                    continue;
                }
            };
            match loader.open(&entry) {
                Err(reason) => {
                    logger.log(
                        LogLevel::Error,
                        "packages",
                        Some(id),
                        Some(ErrorCode::Unsupported),
                        &reason,
                    );
                    report.rejected.push(Rejection {
                        id: id.clone(),
                        code: ErrorCode::Unsupported,
                        reason,
                    });
                }
                Ok(plugin) => {
                    let mut plugin = GuardedPlugin::new(id.clone(), plugin, Arc::clone(logger));
                    match plugin.init(api()) {
                        Err(reason) => {
                            // A panic is already logged once by the guard, with
                            // the plugin id. Do not write a second line.
                            if !plugin.is_failed() {
                                logger.log(
                                    LogLevel::Error,
                                    "packages",
                                    Some(id),
                                    Some(ErrorCode::InternalError),
                                    &format!("native init failed: {reason}"),
                                );
                            }
                            report.rejected.push(Rejection {
                                id: id.clone(),
                                code: ErrorCode::InternalError,
                                reason: format!("native init failed: {reason}"),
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
                let _ = session.startup_error(&format!("{id}: {error}"));
                logger.log(
                    LogLevel::Error,
                    "packages",
                    Some(id),
                    Some(error.code),
                    &error.message,
                );
                report.rejected.push(Rejection {
                    id: id.clone(),
                    code: error.code,
                    reason: error.message,
                });
            }
        }
    }
}
