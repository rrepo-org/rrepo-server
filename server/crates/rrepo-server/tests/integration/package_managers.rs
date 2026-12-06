use std::{path::PathBuf, time::Duration};

use testcontainers::{
    GenericImage, ImageExt,
    core::{CmdWaitFor, ExecCommand},
    runners::AsyncRunner,
};
use tokio::process::Command;

use crate::{
    data::{BINARIES, SOURCES},
    support::{Backend, Fixture, TestResult, fixture_bytes},
};

#[tokio::test]
async fn renv_prefers_linux_binaries_and_falls_back_to_source() -> TestResult {
    let crate_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repository_root = crate_root.join("../../..");
    let build = Command::new("docker")
        .current_dir(repository_root)
        .args(["buildx", "bake", "runtime", "renv-client", "--load"])
        .kill_on_drop(true)
        .output()
        .await?;
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let fixture = Fixture::start(Backend::Azure).await?;
    for &(file, digest, key, _) in SOURCES {
        fixture
            .storage_client
            .write(key, fixture_bytes(file, digest)?, "application/gzip")
            .await?;
    }
    let mut expected_built = None;
    for &(file, digest, description_digest, key, _, _) in BINARIES {
        // The build component in R's custom binary type cannot contain a period.
        let key = key.replace("linux-ubuntu-24.04-x86_64", "linux-noble-x86_64");
        let content_type = if std::path::Path::new(file)
            .extension()
            .is_some_and(|ext| ext == "zip")
        {
            "application/zip"
        } else {
            "application/gzip"
        };
        fixture
            .storage_client
            .write(&key, fixture_bytes(file, digest)?, content_type)
            .await?;
        if key.contains("linux-noble-x86_64/4.6/azidentity/1.2.0/") {
            let bytes = fixture_bytes(&format!("{file}.DESCRIPTION"), description_digest)?;
            let description = r_description::Description::parse_utf8(&bytes)?;
            expected_built = description.built().map(|value| value.as_str().to_owned());
        }
    }
    assert_eq!(
        fixture.storage_client.list_keys("packages/").await?.len(),
        SOURCES.len() + BINARIES.len()
    );
    let network = format!("rrepo-renv-{}", uuid::Uuid::new_v4());
    let name = format!("{network}-server");
    let server = fixture.serve_container(&network, &name).await?;
    let mut rebuild = server
        .exec(
            ExecCommand::new(["/usr/local/bin/rrepo-server", "rebuild", "--full"])
                .with_cmd_ready_condition(CmdWaitFor::exit()),
        )
        .await?;
    let stdout = rebuild.stdout_to_vec().await?;
    let stderr = rebuild.stderr_to_vec().await?;
    assert_eq!(
        rebuild.exit_code().await?,
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );

    let client = GenericImage::new("rrepo-renv-client", "dev")
        .with_platform("linux/amd64")
        .with_network(network)
        .with_env_var("R_PLATFORM_PKGTYPE", "linux.binary.noble-x86_64")
        .with_env_var("RREPO_TEST_URL", format!("http://{name}:8080"))
        .with_env_var(
            "RREPO_EXPECTED_BUILT",
            expected_built.ok_or("missing Linux fixture")?,
        )
        .with_copy_to("/test/install.R", crate_root.join("tests/renv/install.R"))
        .start()
        .await?;
    let mut result = tokio::time::timeout(
        Duration::from_secs(300),
        client.exec(
            ExecCommand::new(["Rscript", "--vanilla", "/test/install.R"])
                .with_cmd_ready_condition(CmdWaitFor::exit()),
        ),
    )
    .await??;
    let stdout = String::from_utf8(result.stdout_to_vec().await?)?;
    let stderr = String::from_utf8(result.stderr_to_vec().await?)?;
    println!("{stdout}\n{stderr}");
    assert_eq!(result.exit_code().await?, Some(0), "{stdout}\n{stderr}");
    assert!(stdout.contains("RENV_END_TO_END_OK"));
    Ok(())
}
