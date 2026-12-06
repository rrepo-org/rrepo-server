use std::path::{Path, PathBuf};

use rrepo_server::repository::{
    self,
    upload::{ArtifactKind, RequestedTarget, Upload},
};

use crate::{
    Error,
    cli::{self, Connection, UploadArgs},
    connections::connect,
};

pub(crate) async fn run(connection: Connection, options: UploadArgs) -> Result<(), Error> {
    let interactive = crate::cli::interactive();
    if interactive {
        cliclack::intro("Upload packages")?;
    }
    let mut progress = None;
    let result = super::interruptible(async {
        let connection =
            tokio::task::spawn_blocking(move || crate::connections::resolve(connection)).await??;
        let (inputs, force) = tokio::task::spawn_blocking(move || prepare(options)).await??;
        if cli::interactive() {
            progress = Some(cliclack::progress_bar(1));
        }
        let progress = progress.as_ref();
        if let Some(progress) = progress {
            progress.start("Connecting to repository");
        }
        let storage = connect(&connection).await?;
        if interactive
            && let Err(error) =
                tokio::task::spawn_blocking(move || crate::connections::remember(connection))
                    .await?
        {
            tracing::warn!(%error, "could not save recent connection");
        }
        let count = repository::upload::upload(&storage, &inputs, force, progress).await?;
        if let Some(progress) = progress {
            progress.stop(format!(
                "Archives uploaded: {count}; affected indexes rebuilt."
            ));
        } else {
            tracing::info!(
                packages = count,
                "upload complete; affected indexes rebuilt"
            );
        }
        Ok(())
    })
    .await;
    if let Some(progress) = &progress {
        progress.clear();
    }
    if interactive {
        match &result {
            Ok(()) => cliclack::outro("Upload complete.")?,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Upload cancelled."
                } else {
                    "Upload failed."
                });
            }
        }
    }
    result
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
    if !cli::interactive() {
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
    cliclack::log::info(
        "Archives in the current directory tree.\nType to filter, Space to select, Enter to continue.",
    )?;
    let mut picker = cliclack::multiselect("Package archives")
        .filter_mode()
        .max_rows(10);
    for path in candidates {
        let label = path.display().to_string();
        picker = picker.item(path, label, "");
    }
    let paths = picker.interact()?;
    if !force {
        force = cliclack::confirm("Allow replacing existing artifacts?")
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
    loop {
        match repository::upload::prepare(path.to_path_buf(), &requested) {
            Ok(input) => return Ok(input),
            Err(repository::Error::MissingTargetField { field, .. }) if cli::interactive() => {
                let label = format!("{}: {field}", path.display());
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
                        let directory = std::env::current_dir()?;
                        let relative_path = path.strip_prefix(&directory).unwrap_or(path);
                        requested.linux_distro = Some(
                            cliclack::select(format!("Linux distro — {}", relative_path.display()))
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
