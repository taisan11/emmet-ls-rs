use std::fs;

use zed_extension_api::{self as zed, LanguageServerId, Result};

const REPOSITORY: &str = "taisan11/emmet-ls-rs";
const BINARY_NAME: &str = "emmet-ls-rs";
const DEFAULT_ARGS: &[&str] = &["--stdio"];

struct EmmetLsRsExtension {
    cached_binary_path: Option<String>,
}

impl EmmetLsRsExtension {
    fn binary_path(&mut self, language_server_id: &LanguageServerId) -> Result<String> {
        match self.try_binary_path(language_server_id) {
            Ok(path) => {
                zed::set_language_server_installation_status(
                    language_server_id,
                    &zed::LanguageServerInstallationStatus::None,
                );
                self.cached_binary_path = Some(path.clone());
                Ok(path)
            }
            Err(err) => {
                zed::set_language_server_installation_status(
                    language_server_id,
                    &zed::LanguageServerInstallationStatus::Failed(err.clone()),
                );
                Err(err)
            }
        }
    }

    fn try_binary_path(&mut self, language_server_id: &LanguageServerId) -> Result<String> {
        if let Some(path) = &self.cached_binary_path
            && fs::metadata(path).is_ok_and(|stat| stat.is_file())
        {
            return Ok(path.clone());
        }

        zed::set_language_server_installation_status(
            language_server_id,
            &zed::LanguageServerInstallationStatus::CheckingForUpdate,
        );

        let release = zed::latest_github_release(
            REPOSITORY,
            zed::GithubReleaseOptions {
                require_assets: true,
                pre_release: false,
            },
        )
        .map_err(|err| format!("failed to fetch latest GitHub release for {REPOSITORY}: {err}"))?;

        let (platform, arch) = zed::current_platform();
        let target = target_triple(platform, arch)?;
        let (asset_name, file_type) = match platform {
            zed::Os::Mac | zed::Os::Linux => (
                format!("{BINARY_NAME}-{target}.tar.gz"),
                zed::DownloadedFileType::GzipTar,
            ),
            zed::Os::Windows => (
                format!("{BINARY_NAME}-{target}.zip"),
                zed::DownloadedFileType::Zip,
            ),
        };

        let version_dir = format!("{BINARY_NAME}-{}", release.version);
        let binary_file = match platform {
            zed::Os::Windows => format!("{BINARY_NAME}.exe"),
            zed::Os::Mac | zed::Os::Linux => BINARY_NAME.to_string(),
        };
        let binary_path = format!("{version_dir}/{binary_file}");

        if !fs::metadata(&binary_path).is_ok_and(|stat| stat.is_file()) {
            let asset = release
                .assets
                .iter()
                .find(|asset| asset.name == asset_name)
                .ok_or_else(|| {
                    format!(
                        "no prebuilt binary asset found for {asset_name} in release {}",
                        release.version
                    )
                })?;

            zed::set_language_server_installation_status(
                language_server_id,
                &zed::LanguageServerInstallationStatus::Downloading,
            );

            zed::download_file(&asset.download_url, &version_dir, file_type)
                .map_err(|err| format!("failed to download {asset_name}: {err}"))?;
            zed::make_file_executable(&binary_path)
                .map_err(|err| format!("failed to make {binary_path} executable: {err}"))?;
        }

        prune_other_versions(&version_dir);

        Ok(binary_path)
    }
}

impl zed::Extension for EmmetLsRsExtension {
    fn new() -> Self {
        Self {
            cached_binary_path: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let settings = zed::settings::LspSettings::for_worktree(
            language_server_id.as_ref(),
            worktree,
        )
        .ok();
        let binary = settings.and_then(|settings| settings.binary);
        let (configured_path, configured_args, configured_env) = match binary {
            Some(binary) => (binary.path, binary.arguments, binary.env),
            None => (None, None, None),
        };
        let args = configured_args.unwrap_or_else(|| {
            DEFAULT_ARGS.iter().map(|arg| (*arg).to_string()).collect()
        });
        let env = configured_env
            .map(|env| env.into_iter().collect())
            .unwrap_or_default();

        let command = if let Some(path) = configured_path {
            path
        } else if let Some(path) = worktree.which(BINARY_NAME) {
            path
        } else {
            self.binary_path(language_server_id)?
        };

        Ok(zed::Command { command, args, env })
    }

    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        let options = zed::settings::LspSettings::for_worktree(
            language_server_id.as_ref(),
            worktree,
        )
        .ok()
        .and_then(|settings| settings.initialization_options);
        Ok(options)
    }
}

fn target_triple(platform: zed::Os, arch: zed::Architecture) -> Result<&'static str> {
    match (platform, arch) {
        (zed::Os::Mac, zed::Architecture::Aarch64) => Ok("aarch64-apple-darwin"),
        (zed::Os::Mac, zed::Architecture::X8664) => Ok("x86_64-apple-darwin"),
        (zed::Os::Linux, zed::Architecture::Aarch64) => Ok("aarch64-unknown-linux-gnu"),
        (zed::Os::Linux, zed::Architecture::X8664) => Ok("x86_64-unknown-linux-gnu"),
        (zed::Os::Windows, zed::Architecture::X8664) => Ok("x86_64-pc-windows-msvc"),
        _ => Err(format!(
            "unsupported platform/architecture: {platform:?}/{arch:?}"
        )),
    }
}

fn prune_other_versions(version_dir: &str) {
    if let Ok(entries) = fs::read_dir(".") {
        for entry in entries.flatten() {
            if entry.file_name().to_str() != Some(version_dir) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

zed::register_extension!(EmmetLsRsExtension);
