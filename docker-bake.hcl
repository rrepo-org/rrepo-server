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
