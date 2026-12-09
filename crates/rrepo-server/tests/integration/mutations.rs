use std::{collections::BTreeMap, io::Read, path::PathBuf, time::Duration};

use r_packages::Packages;
use rrepo_server::repository::lock::{self, WriteLock};
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt,
    core::{CmdWaitFor, ExecCommand},
    runners::AsyncRunner,
};
use tokio::{process::Command, time::timeout};

use crate::{
    data::{BINARIES, SOURCES},
    support::{Backend, Fixture, TestResult, fixture_bytes},
};

#[tokio::test]
async fn azure_uploads_source_and_binary_archives() -> TestResult {
    let fixture = Fixture::start(Backend::Azure).await?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for file in SOURCES
        .iter()
        .map(|row| row.0)
        .chain(BINARIES.iter().map(|row| row.0))
    {
        let path = root.join(file);
        let path = path.to_str().unwrap();
        let mut args = vec!["upload", path];
        if file.contains("/linux-") {
            args.extend(["--linux-distro", "noble"]);
        }
        run_local(&fixture, &args).await?;
    }
    let indexes = check_uploaded(&fixture).await?;
    check_indexes(&fixture, &indexes).await?;
    assert!(lock::owner(&fixture.storage_client).await?.is_none());
    Ok(())
}

#[tokio::test]
async fn azure_deletes_selected_package_versions() -> TestResult {
    let fixture = Fixture::start(Backend::Azure).await?;
    for &(file, digest, key, _) in SOURCES {
        fixture
            .storage_client
            .write(key, fixture_bytes(file, digest)?, "application/gzip")
            .await?;
    }
    let &(file, digest, _, binary_key, _, prefix) = BINARIES
        .iter()
        .find(|row| row.3.contains("/azidentity_1.2.0"))
        .unwrap();
    fixture
        .storage_client
        .write(
            binary_key,
            fixture_bytes(file, digest)?,
            "application/octet-stream",
        )
        .await?;
    fixture.rebuild(true, true).await?;
    let before = fixture.snapshot().await?;

    let selected = vec![
        ("isocurrencies".into(), "0.1.0".parse()?),
        ("azidentity".into(), "1.2.0".parse()?),
    ];
    assert_eq!(
        rrepo_server::repository::delete::select(&fixture.storage_client, &selected)
            .await?
            .len(),
        3
    );
    for (package, version) in selected {
        run_local(&fixture, &["delete", &package, version.as_ref()]).await?;
    }

    let after = fixture.snapshot().await?;
    for (key, etag) in &before {
        if key.contains("/isocurrencies_0.1.0") || key.contains("/azidentity_1.2.0") {
            assert!(!after.contains_key(key), "{key} survived deletion");
        } else if !key.contains("/PACKAGES") {
            assert_eq!(after.get(key), Some(etag), "{key} should not change");
        }
    }
    let indexes = BTreeMap::from([
        (
            "src/contrib".into(),
            vec![
                "sentry.sdk_0.1.1.tar.gz".into(),
                "azidentity_1.1.0.tar.gz".into(),
            ],
        ),
        (prefix.into(), Vec::new()),
    ]);
    check_indexes(&fixture, &indexes).await?;
    assert!(lock::owner(&fixture.storage_client).await?.is_none());
    Ok(())
}

#[tokio::test]
async fn azure_ci_image_uploads_and_deletes_packages() -> TestResult {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let build = Command::new("docker")
        .current_dir(crate_root.join("../.."))
        .args(["buildx", "bake", "ci", "--load"])
        .kill_on_drop(true)
        .output()
        .await?;
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let fixture = Fixture::start(Backend::Azure).await?;
    let cli = fixture
        .azure_image(GenericImage::new("rrepo-server", "dev-ci"))?
        .with_cmd(["sleep", "infinity"])
        .with_copy_to("/fixtures", crate_root.join("tests/fixtures"))
        .start()
        .await?;

    check_invalid_inputs(&fixture, &cli).await?;
    // Explicit uploads accept one archive, including in CI matrix jobs.
    let source = format!("/fixtures/{}", SOURCES[0].0);
    run_after_unlock(&fixture, &cli, &["upload", &source]).await?;
    for file in SOURCES.iter().skip(1).map(|row| row.0) {
        run(&cli, &["upload", &format!("/fixtures/{file}")], true).await?;
    }
    for file in BINARIES.iter().map(|row| row.0) {
        let path = format!("/fixtures/{file}");
        let mut args = vec!["upload", &path];
        if file.contains("/linux-") {
            args.extend(["--linux-distro", "noble"]);
        }
        run(&cli, &args, true).await?;
    }
    let mut indexes = check_uploaded(&fixture).await?;
    check_indexes(&fixture, &indexes).await?;
    check_replacement(&fixture, &cli).await?;
    check_indexes(&fixture, &indexes).await?;

    // Deleting a source-only package leaves every binary object/index untouched.
    let before = fixture.snapshot().await?;
    run_after_unlock(&fixture, &cli, &["delete", "isocurrencies", "0.1.0"]).await?;
    let after = fixture.snapshot().await?;
    for (key, etag) in &before {
        if key.starts_with("bin/") {
            assert_eq!(after.get(key), Some(etag), "{key}");
        }
    }
    assert!(!after.contains_key(SOURCES[1].2));
    assert!(!after.contains_key(SOURCES[1].3));
    indexes
        .get_mut("src/contrib")
        .unwrap()
        .retain(|file| file != "isocurrencies_0.1.0.tar.gz");
    check_indexes(&fixture, &indexes).await?;

    for version in ["1.2.0", "1.1.0"] {
        let before = fixture.snapshot().await?;
        run(&cli, &["delete", "azidentity", version], true).await?;
        let after = fixture.snapshot().await?;
        let removed = format!("/azidentity_{version}");
        assert!(before.keys().any(|key| key.contains(&removed)));
        for (key, etag) in &before {
            if key.contains(&removed) {
                assert!(!after.contains_key(key), "{key} survived deletion");
            } else if !key.contains("/PACKAGES") {
                assert_eq!(after.get(key), Some(etag), "{key}");
            }
        }
        for files in indexes.values_mut() {
            files.retain(|file| !file.starts_with(&format!("azidentity_{version}")));
        }
        // After the second deletion, R 4.6 binary indexes must be empty.
        check_indexes(&fixture, &indexes).await?;
        assert!(lock::owner(&fixture.storage_client).await?.is_none());
    }
    let before = fixture.snapshot().await?;
    run(&cli, &["delete", "azidentity", "1.2.0"], true).await?;
    assert_eq!(
        before,
        fixture.snapshot().await?,
        "absent version must be a no-op"
    );
    Ok(())
}

async fn run(
    cli: &ContainerAsync<GenericImage>,
    args: &[&str],
    success: bool,
) -> TestResult<String> {
    let mut command = vec!["rrepo-server"];
    command.extend_from_slice(args);
    let mut output = timeout(
        Duration::from_secs(90),
        cli.exec(ExecCommand::new(command).with_cmd_ready_condition(CmdWaitFor::exit())),
    )
    .await??;
    let stdout = String::from_utf8(output.stdout_to_vec().await?)?;
    let stderr = String::from_utf8(output.stderr_to_vec().await?)?;
    assert_eq!(
        output.exit_code().await? == Some(0),
        success,
        "{args:?}\n{stdout}\n{stderr}"
    );
    Ok(stderr)
}

async fn run_after_unlock(
    fixture: &Fixture,
    cli: &ContainerAsync<GenericImage>,
    args: &[&str],
) -> TestResult {
    let held = WriteLock::acquire(&fixture.storage_client).await?;
    let before = fixture.snapshot().await?;
    let mut command = vec!["rrepo-server"];
    command.extend_from_slice(args);
    let mut output = timeout(
        Duration::from_secs(90),
        cli.exec(ExecCommand::new(command).with_cmd_ready_condition(
            CmdWaitFor::message_on_stdout("waiting for repository writer lock"),
        )),
    )
    .await??;
    assert_eq!(output.exit_code().await?, None);
    assert_eq!(
        before,
        fixture.snapshot().await?,
        "waiting command must not publish"
    );
    held.release(&fixture.storage_client).await?;
    let stdout = timeout(Duration::from_secs(90), output.stdout_to_vec()).await??;
    let stderr = output.stderr_to_vec().await?;
    assert_eq!(
        output.exit_code().await?,
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    assert!(lock::owner(&fixture.storage_client).await?.is_none());
    Ok(())
}

async fn check_invalid_inputs(fixture: &Fixture, cli: &ContainerAsync<GenericImage>) -> TestResult {
    for args in [vec!["upload"], vec!["delete"], vec!["delete", "azidentity"]] {
        run(cli, &args, false).await?;
    }
    let linux = BINARIES
        .iter()
        .find(|row| row.0.contains("linux-") && row.0.contains("/4.6/"))
        .unwrap()
        .0;
    let path = format!("/fixtures/{linux}");
    for (flag, value) in [
        ("--kind", "source"),
        ("--r-series", "4.5"),
        ("--platform", "wrong-platform"),
    ] {
        let error = run(cli, &["upload", &path, flag, value], false).await?;
        assert!(error.contains(flag), "{error}");
    }
    // Even the old linux-<platform> directory must not supply the distro.
    let error = run(cli, &["upload", &path], false).await?;
    assert!(error.contains("linux-distro"), "{error}");
    for args in [
        vec!["upload", "--linux-distro", "noble"],
        vec!["upload", "--platform", "big-sur-arm64"],
        vec!["upload", "--kind", "source"],
        vec!["upload", "--r-series", "4.6"],
    ] {
        run(cli, &args, false).await?;
    }
    let source = format!("/fixtures/{}", SOURCES[1].0);
    let error = run(cli, &["upload", &source, &source], false).await?;
    assert!(error.contains("unexpected argument"), "{error}");
    // Extra files are rejected before publishing anything.
    let error = run(cli, &["upload", &source, "/fixtures/README.md"], false).await?;
    assert!(!error.is_empty());
    assert!(fixture.storage_client.list_keys("").await?.is_empty());
    Ok(())
}

async fn check_uploaded(fixture: &Fixture) -> TestResult<BTreeMap<String, Vec<String>>> {
    let mut indexes = BTreeMap::new();
    for &(file, digest, key, description_key) in SOURCES {
        let archive = fixture_bytes(file, digest)?;
        assert_eq!(fixture.read(key).await?, archive);
        let package = file.split_once('_').unwrap().0;
        assert_eq!(
            fixture.read(description_key).await?,
            r_archive::package_description(&archive, package)?
        );
        indexes
            .entry("src/contrib".into())
            .or_insert_with(Vec::new)
            .push(file.into());
    }
    for &(file, digest, description_digest, key, _, prefix) in BINARIES {
        let key = key.replace("linux/ubuntu-24.04-", "linux/noble-");
        let prefix = prefix.replace("linux/ubuntu-24.04-", "linux/noble-");
        assert_eq!(fixture.read(&key).await?, fixture_bytes(file, digest)?);
        let (directory, filename) = key.rsplit_once('/').unwrap();
        let stem = filename
            .strip_suffix(".tar.gz")
            .or_else(|| filename.strip_suffix(".tar.xz"))
            .or_else(|| filename.strip_suffix(".tgz"))
            .or_else(|| filename.strip_suffix(".zip"))
            .unwrap();
        assert_eq!(
            fixture
                .read(&format!("{directory}/{stem}.DESCRIPTION"))
                .await?,
            fixture_bytes(&format!("{file}.DESCRIPTION"), description_digest)?
        );
        indexes
            .entry(prefix)
            .or_insert_with(Vec::new)
            .push(filename.into());
    }
    assert_eq!(
        fixture.storage_client.list_keys("").await?.len(),
        2 * (SOURCES.len() + BINARIES.len() + indexes.len())
    );
    Ok(indexes)
}

async fn check_indexes(fixture: &Fixture, indexes: &BTreeMap<String, Vec<String>>) -> TestResult {
    for (prefix, expected) in indexes {
        let text = String::from_utf8(fixture.read(&format!("{prefix}/PACKAGES")).await?)?;
        let compressed = fixture.read(&format!("{prefix}/PACKAGES.gz")).await?;
        let mut decoded = String::new();
        flate2::read::GzDecoder::new(compressed.as_slice()).read_to_string(&mut decoded)?;
        assert_eq!(text, decoded, "{prefix}");
        let packages = Packages::parse(&text);
        assert!(packages.validate().is_empty(), "{prefix}");
        let mut actual: Vec<_> = packages
            .records()
            .map(|record| record.file().unwrap().as_str().to_owned())
            .collect();
        let mut expected = expected.clone();
        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected, "{prefix}");
    }
    Ok(())
}

async fn check_replacement(fixture: &Fixture, cli: &ContainerAsync<GenericImage>) -> TestResult {
    let (file, digest, key, description_key) = SOURCES[1];
    let path = format!("/fixtures/{file}");
    let description = fixture.read(description_key).await?;
    // Force must replace the bytes and sidecar, not just report success.
    fixture
        .storage_client
        .write(key, b"old archive".to_vec(), "application/gzip")
        .await?;
    fixture
        .storage_client
        .write(description_key, b"old description".to_vec(), "text/plain")
        .await?;
    let before = fixture.snapshot().await?;
    let error = run(cli, &["upload", &path], false).await?;
    assert!(error.contains("--force"), "{error}");
    assert_eq!(before, fixture.snapshot().await?);
    run(cli, &["upload", &path, "--force"], true).await?;
    assert_eq!(fixture.read(key).await?, fixture_bytes(file, digest)?);
    assert_eq!(fixture.read(description_key).await?, description);
    let after = fixture.snapshot().await?;
    for (object, etag) in &before {
        if object == key || object == description_key || object.starts_with("src/contrib/PACKAGES")
        {
            assert_ne!(
                after.get(object),
                Some(etag),
                "{object} was not republished"
            );
        } else {
            assert_eq!(after.get(object), Some(etag), "{object} should not change");
        }
    }
    assert!(lock::owner(&fixture.storage_client).await?.is_none());
    Ok(())
}

async fn run_local(fixture: &Fixture, args: &[&str]) -> TestResult {
    let output = timeout(
        Duration::from_secs(90),
        fixture.command().args(args).output(),
    )
    .await??;
    assert!(
        output.status.success(),
        "{args:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
