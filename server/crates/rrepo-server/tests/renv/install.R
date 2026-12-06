base <- Sys.getenv("RREPO_TEST_URL")
expected_built <- Sys.getenv("RREPO_EXPECTED_BUILT")
stopifnot(nzchar(base), getRversion() >= "4.6.0")
stopifnot(as.character(packageVersion("renv")) == "1.3.1")
stopifnot(.Platform$pkgType == "linux.binary.noble-x86_64")
options(
  repos = c(Rrepo = base),
  pkgType = "both",
  renv.config.ppm.enabled = FALSE,
  renv.config.crandb.enabled = FALSE,
  install.packages.compile.from.source = "never"
)

source_url <- unname(contrib.url(base, "source"))
binary_url <- unname(contrib.url(base, "binary"))
stopifnot(source_url == paste0(base, "/src/contrib"))
stopifnot(binary_url == paste0(base, "/bin/linux/noble-x86_64/contrib/4.6"))
cat("Source path:", source_url, "\nBinary path:", binary_url, "\n")

read_index <- function(url) {
  file <- tempfile()
  download.file(paste0(url, "/PACKAGES"), file, quiet = TRUE)
  read.dcf(file)
}
source_index <- read_index(source_url)
binary_index <- read_index(binary_url)
stopifnot(nrow(source_index) == 4L, nrow(binary_index) == 2L)
stopifnot("isocurrencies" %in% source_index[, "Package"])
stopifnot(!"isocurrencies" %in% binary_index[, "Package"])
stopifnot("azidentity" %in% source_index[, "Package"])
stopifnot(all(binary_index[, "Package"] == "azidentity"))

# Both forms of this package must be downloadable from the same repository.
archives <- tempfile()
dir.create(archives)
source <- download.packages("azidentity", archives, repos = c(Rrepo = base), type = "source")
binary <- download.packages("azidentity", archives, repos = c(Rrepo = base), type = "binary")
stopifnot(nrow(source) == 1L, nrow(binary) == 1L, source[1, 2] != binary[1, 2])
description <- function(archive) {
  destination <- tempfile()
  dir.create(destination)
  untar(archive, files = "azidentity/DESCRIPTION", exdir = destination)
  read.dcf(file.path(destination, "azidentity/DESCRIPTION"))
}
stopifnot(!"Built" %in% colnames(description(source[1, 2])))
stopifnot(description(binary[1, 2])[1, "Built"] == expected_built)

project <- tempfile()
dir.create(project)
setwd(project)
library <- file.path(project, "library")
dir.create(library)
packages <- c("isocurrencies", "azidentity")
renv::install(packages, project = project, library = library,
              type = "both", dependencies = FALSE, prompt = FALSE)

check_installed <- function() {
  stopifnot(as.character(packageVersion("isocurrencies", lib.loc = library)) == "0.1.0")
  stopifnot(as.character(packageVersion("azidentity", lib.loc = library)) == "1.2.0")
  installed <- read.dcf(file.path(library, "azidentity/DESCRIPTION"))
  # A source compilation would replace Built; preserve the pinned binary's value.
  stopifnot(installed[1, "Built"] == expected_built)
  stopifnot(requireNamespace("isocurrencies", lib.loc = library, quietly = TRUE))
  stopifnot(requireNamespace("azidentity", lib.loc = library, quietly = TRUE))
}
check_installed()
renv::snapshot(project = project, library = library, packages = packages, prompt = FALSE)
unloadNamespace("isocurrencies")
unloadNamespace("azidentity")
unlink(library, recursive = TRUE)
dir.create(library)
renv::restore(project = project, library = library, prompt = FALSE)
check_installed()
cat("RENV_END_TO_END_OK: source fallback, binary preference, and restore\n")
