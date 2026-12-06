use super::interruptible;
use super::rebuild;
use crate::cli::UploadOptions;
use crate::{
    Error,
    cli::{UploadArgs, interactive},
    connection::{connect, resolve},
};
use cliclack::{MultiProgress, ProgressBar};
use futures_util::{StreamExt, stream::FuturesUnordered};
use rrepo_server::repository::upload::{ArtifactKind, RequestedTarget, Upload};
use rrepo_server::{
    repository::{self, Error as RepositoryError, lock::WriteLock},
    storage::StorageClient,
};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub(crate) async fn run(args: UploadArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · upload")?;
    }
    let mut progress = None;
    let mut setup = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        let (inputs, force) = tokio::task::spawn_blocking(move || prepare(args.options)).await??;
        if interactive() {
            let group = cliclack::multi_progress("Upload");
            let spinner = group.add(cliclack::spinner());
            spinner.start("Connecting to repository");
            setup = Some(spinner);
            progress = Some(group);
        }
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;
        Ok(upload(
            &storage_client,
            &inputs,
            force,
            progress.as_ref(),
            setup.as_ref(),
        )
        .await?)
    })
    .await;
    if let Some(spinner) = &setup {
        spinner.clear();
    }
    if let Some(group) = &progress {
        match &result {
            Ok(_) => group.stop(),
            Err(Error::Cancelled) => group.cancel(),
            Err(_) => group.error("Upload stopped"),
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

fn prepare(options: UploadOptions) -> Result<(Vec<Upload>, bool), Error> {
    let (paths, force) = match options.file {
        Some(path) => (vec![path], options.force),
        None => select_files(options.force)?,
    };
    let inputs = paths
        .into_iter()
        .map(|path| {
            let requested = RequestedTarget {
                kind: options.kind,
                platform: options.platform.clone(),
                linux_distro: options.linux_distro.clone(),
                r_series: options.r_series.clone(),
            };
            prepare_file(&path, requested)
        })
        .collect::<Result<Vec<_>, _>>()?;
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
    let mut picker = candidates.into_iter().fold(
        cliclack::multiselect("Archives to upload")
            .filter_mode()
            .max_rows(10),
        |picker, path| {
            let label = path.display().to_string();
            picker.item(path, label, "")
        },
    );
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

async fn upload(
    storage_client: &StorageClient,
    inputs: &[Upload],
    force: bool,
    progress: Option<&MultiProgress>,
    setup: Option<&ProgressBar>,
) -> Result<usize, RepositoryError> {
    // Duplicate destinations fail before taking the batch lock.
    let keys = repository::upload::destinations(inputs)?;
    if let Some(spinner) = setup {
        spinner.set_message("Waiting for writer lock");
    }
    let lock = WriteLock::acquire(storage_client).await?;
    if let Some(spinner) = setup {
        spinner.set_message("Checking upload destinations");
    }
    if let Err(error) = repository::upload::check_destinations(storage_client, &keys, force).await {
        lock.release(storage_client).await?;
        return Err(error);
    }
    if let Some(spinner) = setup {
        spinner.clear();
    }
    let result = upload_locked(storage_client, inputs, progress).await;
    match result {
        Ok(count) => {
            lock.release(storage_client).await?;
            Ok(count)
        }
        Err(error) => Err(RepositoryError::Incomplete(Box::new(error))),
    }
}

async fn upload_locked(
    storage_client: &StorageClient,
    inputs: &[Upload],
    progress: Option<&MultiProgress>,
) -> Result<usize, RepositoryError> {
    let mut pending = inputs.iter();
    let mut jobs = FuturesUnordered::new();
    jobs.extend(
        pending
            .by_ref()
            .take(storage_client.concurrency())
            .map(|input| upload_one(storage_client, input, progress)),
    );
    let mut failure = None;
    while let Some(result) = jobs.next().await {
        if let Err(error) = result {
            failure.get_or_insert(error);
        }
        // Stop scheduling on failure, but finish active jobs before returning.
        // Their storage writes and blocking extraction must stay inside the batch lock.
        if failure.is_none()
            && let Some(input) = pending.next()
        {
            jobs.push(upload_one(storage_client, input, progress));
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    let targets = inputs
        .iter()
        .map(|input| input.artifact.target.clone())
        .collect();
    rebuild::refresh(storage_client, &targets, progress).await?;
    Ok(inputs.len())
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Repository object keys and archive extensions are case-sensitive"
)]
async fn upload_one(
    storage_client: &StorageClient,
    input: &Upload,
    progress: Option<&MultiProgress>,
) -> Result<(), RepositoryError> {
    let path = input.artifact.repository_path();
    let bar = progress.map(|group| {
        let bar = group.add(cliclack::spinner());
        bar.start(format!("Extracting DESCRIPTION · {path}"));
        bar
    });
    let result = async {
        let file = input.path.clone();
        let (archive, description) =
            tokio::task::spawn_blocking(move || repository::upload::read_archive(&file)).await??;
        if let Some(bar) = &bar {
            bar.set_message(format!("Validating · {path}"));
        }
        // Recheck identity in case a local file changed since interactive preparation.
        repository::upload::validate(input, &description)?;
        let key = input.artifact.archive_key();
        let content_type = if key.ends_with(".zip") {
            "application/zip"
        } else {
            "application/gzip"
        };
        if let Some(bar) = &bar {
            bar.set_message(format!("Uploading archive · {path}"));
        }
        storage_client
            .write(&key, archive, content_type)
            .await
            .map_err(RepositoryError::Publish)?;
        if let Some(bar) = &bar {
            bar.set_message(format!("Saving DESCRIPTION · {path}"));
        }
        storage_client
            .write(
                &input.artifact.description_key(),
                description,
                "text/plain; charset=utf-8",
            )
            .await
            .map_err(RepositoryError::Publish)?;
        Ok::<_, RepositoryError>(())
    }
    .await;
    match (&bar, &result) {
        (Some(bar), Ok(())) => bar.stop(format!("Uploaded · {path}")),
        (Some(bar), Err(_)) => bar.error(format!("Failed · {path}")),
        (None, Ok(())) => tracing::info!(artifact = %path, "uploaded package"),
        (None, Err(_)) => {}
    }
    result
}
