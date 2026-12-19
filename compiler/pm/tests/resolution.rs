#[path = "../src/sources/registry/tests/server.rs"]
mod server;

#[path = "resolution/artifact.rs"]
mod artifact;
#[path = "resolution/build_dependencies.rs"]
mod build_dependencies;
#[path = "resolution/deps.rs"]
mod deps;
#[path = "resolution/discovery.rs"]
mod discovery;
#[path = "resolution/git.rs"]
mod git;
#[path = "resolution/install.rs"]
mod install;
#[path = "resolution/metadata.rs"]
mod metadata;
#[path = "resolution/overlays.rs"]
mod overlays;
#[path = "resolution/prepare.rs"]
mod prepare;
#[path = "resolution/prepare_cache.rs"]
mod prepare_cache;
#[path = "resolution/progress.rs"]
mod progress;
#[path = "resolution/registry.rs"]
mod registry;
#[path = "resolution/support.rs"]
mod support;
#[path = "resolution/workspace.rs"]
mod workspace;
