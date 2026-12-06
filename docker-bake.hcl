variable "IMAGE" {
  default = "rrepo-server"
}

variable "TAG" {
  default = "dev"
}

group "default" {
  targets = ["runtime", "ci"]
}

target "runtime" {
  context = "."
  dockerfile = "Dockerfile"
  target = "runtime"
  tags = ["${IMAGE}:${TAG}"]
}

target "ci" {
  context = "."
  dockerfile = "Dockerfile"
  target = "ci"
  tags = ["${IMAGE}:${TAG}-ci"]
}

# Explicit test target; not part of the two published images or the default group.
target "renv-client" {
  context = "server/crates/rrepo-server/tests/renv"
  dockerfile = "Dockerfile"
  platforms = ["linux/amd64"]
  tags = ["rrepo-renv-client:dev"]
}
