use std::{
    io::ErrorKind,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use rrepo_server::repository::{
    self,
    upload::{ArtifactKind, RequestedTarget, Upload},
};

use super::interruptible;
use crate::{
    Error,
    cli::{UploadArgs, interactive},
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(
    repository_config: Option<RepositoryConfig>,
    storage_concurrency: NonZeroUsize,
    options: UploadArgs,
) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · upload")?;
    }
    let mut progress = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let (inputs, force) = tokio::task::spawn_blocking(move || prepare(options)).await??;
        if interactive() {
            progress = Some(cliclack::multi_progress("Upload"));
        }
        let progress = progress.as_ref();
        let connecting = progress.map(|group| {
            let bar = group.add(cliclack::spinner());
            bar.start("Connecting to repository");
            bar
        });
        let storage_client = connect(repository_config, storage_concurrency).await?;
        if let Some(bar) = connecting {
            bar.clear();
        }

        Ok(repository::upload::upload(&storage_client, &inputs, force, progress).await?)
    })
    .await;
    if let Some(progress) = &progress {
        match &result {
            Ok(_) => progress.stop(),
            Err(Error::Cancelled) => progress.cancel(),
            Err(_) => progress.error("Upload stopped"),
        }
    }
    match result {
        Ok(count) => {
            if interactive() {
                cliclack::outro(format!("Uploaded {count} archives; indexes updated."))?;
            } else {
                tracing::info!(
                    packages = count,
                    "upload complete; affected indexes rebuilt"
                );
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Upload cancelled."
                } else {
                    "Upload failed."
                });
            }
            Err(error)
        }
    }
}

fn prepare(options: UploadArgs) -> Result<(Vec<Upload>, bool), Error> {
    let (paths, force) = match options.file {
        Some(path) => (vec![path], options.force),
        None => select_files(options.force)?,
    };
    let mut inputs = Vec::new();
    for path in paths {
        let requested = RequestedTarget {
            kind: options.kind,
            platform: options.platform.clone(),
            linux_distro: options.linux_distro.clone(),
            r_series: options.r_series.clone(),
        };
        inputs.push(prepare_file(&path, requested)?);
    }
    Ok((inputs, force))
}

fn select_files(mut force: bool) -> Result<(Vec<PathBuf>, bool), Error> {
    if !interactive() {
        return Err(Error::InputRequired(
            "upload requires one local archive, or a terminal to select files".into(),
        ));
    }
    let mut candidates = Vec::new();
    discover_archives(Path::new("."), &mut candidates)?;
    candidates.sort();
    if candidates.is_empty() {
        return Err(Error::InputRequired(
            "No .tar.gz, .tgz, or .zip archives found in the current directory tree. Run from a directory containing archives, or pass one explicitly: rrepo-server upload <file>".into(),
        ));
    }
    cliclack::log::info("Type to filter · Space to select")?;
    let mut picker = cliclack::multiselect("Archives to upload")
        .filter_mode()
        .max_rows(10);
    for path in candidates {
        let label = path.display().to_string();
        picker = picker.item(path, label, "");
    }
    let paths = picker.interact()?;
    if !force {
        force = cliclack::confirm("Replace existing archives?")
            .initial_value(false)
            .interact()?;
    }
    Ok((paths, force))
}

fn discover_archives(directory: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if file_type.is_dir() {
            if !name.starts_with('.') {
                discover_archives(&entry.path(), paths)?;
            }
        } else if file_type.is_file()
            && [".tar.gz", ".tgz", ".zip"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
        {
            paths.push(entry.path());
        }
    }
    Ok(())
}

fn prepare_file(path: &Path, mut requested: RequestedTarget) -> Result<Upload, Error> {
    let directory = std::env::current_dir()?;
    let relative_path = path.strip_prefix(&directory).unwrap_or(path);
    loop {
        let extraction = interactive().then(cliclack::spinner);
        if let Some(bar) = &extraction {
            bar.start(format!(
                "Extracting DESCRIPTION · {}",
                relative_path.display()
            ));
        }
        let result = repository::upload::prepare(path.to_path_buf(), &requested);
        if let Some(bar) = extraction {
            bar.clear();
        }
        match result {
            Ok(input) => return Ok(input),
            Err(repository::Error::MissingTargetField { field, .. }) if interactive() => {
                let field_label = match field {
                    "kind" => "Package type",
                    "platform" => "Platform",
                    "linux-distro" => "Ubuntu release",
                    "r-series" => "R series",
                    _ => unreachable!("repository requested an unknown target field"),
                };
                let label = format!("{field_label} — {}", relative_path.display());
                match field {
                    "kind" => {
                        requested.kind = Some(
                            cliclack::select(label)
                                .item(ArtifactKind::Source, "Source", "")
                                .item(ArtifactKind::Windows, "Windows binary", "")
                                .item(ArtifactKind::Macos, "macOS binary", "")
                                .item(ArtifactKind::Linux, "Linux binary", "")
                                .interact()?,
                        );
                    }
                    "platform" => requested.platform = Some(cliclack::input(label).interact()?),
                    "linux-distro" => {
                        requested.linux_distro = Some(
                            cliclack::select(label)
                                .item("resolute", "Ubuntu 26.04 LTS", "Resolute")
                                .item("noble", "Ubuntu 24.04 LTS", "Noble")
                                .item("jammy", "Ubuntu 22.04 LTS", "Jammy")
                                .initial_value("noble")
                                .interact()?
                                .to_owned(),
                        );
                    }
                    "r-series" => requested.r_series = Some(cliclack::input(label).interact()?),
                    _ => unreachable!("repository requested an unknown target field"),
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
}
