# Docker

Two images contain the same CLI and support Linux amd64/arm64:

| Image | Use |
| --- | --- |
| `ghcr.io/rrepo-org/rrepo-server:0.2.0` | Minimal, non-root runtime; starts `serve` by default |
| `ghcr.io/rrepo-org/rrepo-server:0.2.0-ci` | Ubuntu with Bash and apt; run `rrepo-server` explicitly in your job |

The CI image lets you install your own tools. Neither image includes R, Azure CLI,
or release tooling. Azure CLI authentication on your host is not automatically
available inside Docker; use an identity accessible inside the container, or
install and sign in to Azure CLI in a derived CI image. For local `az login` use,
the native binary is the simplest option.

For a deployment with an accessible managed identity, put the storage settings in
`storage.env` and run:

```sh
docker run --rm --env-file storage.env -p 8080:8080 \
  ghcr.io/rrepo-org/rrepo-server:0.2.0
```

To upload local archives, mount their directory. Interactive selection also needs
`-it` and a working directory containing those files:

```sh
docker run --rm -it --env-file storage.env \
  --mount "type=bind,source=$PWD/packages,target=/packages,readonly" \
  --workdir /packages \
  ghcr.io/rrepo-org/rrepo-server:0.2.0 upload
```

With Docker Desktop on Windows, use Linux containers and mount your Windows folder
at `/packages`; paths passed to the CLI are container paths. The runtime runs as
UID/GID 65532 and needs read access to mounted files.

