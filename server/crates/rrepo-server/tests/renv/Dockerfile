FROM posit/r-base:4.6-noble

# Match the pinned Ubuntu x86_64 binary fixtures. This is a test client, not the CI image.
RUN Rscript --vanilla -e 'stopifnot(getRversion() >= "4.6.0", getRversion() < "4.7.0"); install.packages("https://cloud.r-project.org/src/contrib/renv_1.3.1.tar.gz", repos = NULL, type = "source"); stopifnot(as.character(packageVersion("renv")) == "1.3.1")'
ENV RENV_CONFIG_PAK_ENABLED=FALSE \
    RENV_CONFIG_CACHE_ENABLED=FALSE \
    RENV_CONFIG_AUTO_SNAPSHOT=FALSE
CMD ["sleep", "infinity"]
