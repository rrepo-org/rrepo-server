use std::path::Path;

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

fn prepare(mut options: UploadArgs) -> Result<(Vec<Upload>, bool), Error> {
    if options.files.is_empty() {
        if !cli::interactive() {
            return Err(Error::InputRequired(
                "upload requires at least one local archive".into(),
            ));
        }
        cliclack::intro("Upload packages")?;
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
            options.files.push(path.into());
            if !cliclack::confirm("Add another archive?")
                .initial_value(false)
                .interact()?
            {
                break;
            }
        }
        if !options.force {
            options.force = cliclack::confirm("Allow replacing existing artifacts?")
                .initial_value(false)
                .interact()?;
        }
    }
    let mut inputs = Vec::new();
    for path in options.files {
        let mut requested = RequestedTarget {
            kind: options.kind,
            platform: options.platform.clone(),
            r_series: options.r_series.clone(),
        };
        loop {
            match repository::upload::prepare(path.clone(), &requested) {
                Ok(input) => {
                    inputs.push(input);
                    break;
                }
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
                        "r-series" => requested.r_series = Some(cliclack::input(label).interact()?),
                        _ => unreachable!("repository requested an unknown target field"),
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((inputs, options.force))
}
