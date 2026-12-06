use std::path::{Path, PathBuf};

use cliclack_file_autocompletion::FileAutocompleteExt;
use rrepo_server::repository::{
    self,
    upload::{ArtifactKind, RequestedTarget, Upload},
};

use crate::{
    Error,
    cli::{self, Args, UploadArgs},
    connect,
};

pub(crate) async fn upload(args: &Args, options: UploadArgs) -> Result<(), Error> {
    args.validate()?;
    let (inputs, force) = tokio::task::spawn_blocking(move || prepare(options)).await??;
    let storage = connect(args).await?;
    let count = repository::upload::upload(&storage, &inputs, force).await?;
    tracing::info!(
        packages = count,
        "upload complete; affected indexes rebuilt"
    );
    Ok(())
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
    cliclack::intro("Upload packages")?;
    let mut paths = Vec::new();
    loop {
        let path: String = cliclack::input("Package archive")
            .file_autocomplete()
            .validate(|value: &String| {
                if Path::new(value).is_file() {
                    Ok(())
                } else {
                    Err("Choose an existing file")
                }
            })
            .interact()?;
        paths.push(path.into());
        if !cliclack::confirm("Add another archive?")
            .initial_value(false)
            .interact()?
        {
            break;
        }
    }
    if !force {
        force = cliclack::confirm("Allow replacing existing artifacts?")
            .initial_value(false)
            .interact()?;
    }
    Ok((paths, force))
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
                        requested.linux_distro =
                            Some(cliclack::input(label).placeholder("noble").interact()?);
                    }
                    "r-series" => requested.r_series = Some(cliclack::input(label).interact()?),
                    _ => unreachable!("repository requested an unknown target field"),
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
}
