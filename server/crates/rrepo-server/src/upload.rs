use std::path::Path;

use cliclack_file_autocompletion::FileAutocompleteExt;
use rrepo_server::repository::{
    self,
    upload::{Hints, Upload},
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
        let mut hints = Hints {
            kind: options.kind.clone(),
            platform: options.platform.clone(),
            r_series: options.r_series.clone(),
        };
        loop {
            match repository::upload::prepare(path.clone(), &hints) {
                Ok(input) => {
                    inputs.push(input);
                    break;
                }
                Err(repository::Error::MissingHint { field, .. }) if cli::interactive() => {
                    let label = format!("{}: {field}", path.display());
                    let answer = match field {
                        "kind" => cliclack::select(label)
                            .item("source", "Source", "")
                            .item("windows", "Windows binary", "")
                            .item("macos", "macOS binary", "")
                            .item("linux", "Linux binary", "")
                            .interact()?
                            .to_owned(),
                        _ => cliclack::input(label).interact()?,
                    };
                    match field {
                        "kind" => hints.kind = Some(answer),
                        "platform" => hints.platform = Some(answer),
                        "r-series" => hints.r_series = Some(answer),
                        _ => unreachable!("repository requested an unknown target hint"),
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok((inputs, options.force))
}
