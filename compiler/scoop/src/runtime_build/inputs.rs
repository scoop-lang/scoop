use super::*;
use scoop_protocol::HostPathCarrier;
use scoop_wire::sha256;

pub(super) struct Inputs {
    pub root: PathBuf,
    pub vendor: PathBuf,
    pub sources: Vec<PathBuf>,
    pub flags: Vec<String>,
    pub includes: Vec<PathBuf>,
    pub base_key: Digest256,
}

impl Inputs {
    pub fn read(request: &RuntimeBuildRequest<'_>) -> Result<Self, RuntimeBuildError> {
        let root = dunce::canonicalize(request.runtime_root).map_err(|cause| {
            error(
                scoop_source::DiagnosticCode::E2201,
                format!(
                    "runtime source root {}: {cause}",
                    request.runtime_root.display()
                ),
            )
        })?;
        let vendor = dunce::canonicalize(request.vendor_root).map_err(|cause| {
            error(
                scoop_source::DiagnosticCode::E2201,
                format!(
                    "vendor source root {}: {cause}",
                    request.vendor_root.display()
                ),
            )
        })?;
        let sources = request
            .target
            .runtime_build()
            .runtime_sources(request.profile_runtime.is_some())
            .into_iter()
            .map(|path| {
                path.strip_prefix("runtime/")
                    .map(|path| root.join(path))
                    .or_else(|| path.strip_prefix("vendor/").map(|path| vendor.join(path)))
                    .ok_or_else(|| {
                        error(
                            scoop_source::DiagnosticCode::ICE2201,
                            format!("invalid runtime source rule {path}"),
                        )
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut includes: Vec<_> = request
            .target
            .runtime_build()
            .include_directories()
            .iter()
            .map(|p| root.join(p))
            .collect();
        includes.push(vendor.join("ryu"));
        includes.push(vendor.join("libbacktrace"));
        if let Some(include) = scoop_toolchain::runtime_unwind_include(
            request.target.lir_target(),
            request.unwind_prefix,
        )
        .map_err(|cause| error(cause.code(), cause))?
        {
            includes.push(include);
        }
        let mut flags = request.target.runtime_build().runtime_c_flags();
        flags.extend(
            request
                .optimization
                .c_flags()
                .iter()
                .copied()
                .chain([if request.enable_gc_stress {
                    "-DSCOOP_ENABLE_GC_STRESS=1"
                } else {
                    "-DSCOOP_ENABLE_GC_STRESS=0"
                }])
                .chain([if request.enable_startup_stats {
                    "-DSCOOP_ENABLE_STARTUP_STATS=1"
                } else {
                    "-DSCOOP_ENABLE_STARTUP_STATS=0"
                }])
                .chain([if request.profile_runtime.is_some() {
                    "-DSCOOP_ENABLE_PROFILING=1"
                } else {
                    "-DSCOOP_ENABLE_PROFILING=0"
                }])
                .chain(
                    ["-funwind-tables", "-fasynchronous-unwind-tables"]
                        .into_iter()
                        .filter(|_| {
                            request.target.lir_target().exception_model()
                                != scoop_lir::TargetExceptionModelV1::Explicit
                        }),
                )
                .chain(["-fno-lto"])
                .map(str::to_owned),
        );
        let path = |p: &Path| {
            HostPathCarrier::from_path(p)
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))
        };
        let minimum_os = match request
            .target
            .c_bridge_toolchain()
            .profile()
            .contract()
            .platform()
        {
            scoop_lir::CBridgePlatformContractV1::Darwin { deployment, .. } => {
                Some(deployment.minimum_os().packed())
            }
            scoop_lir::CBridgePlatformContractV1::Linux { .. }
            | scoop_lir::CBridgePlatformContractV1::ClangSysroot { .. }
            | scoop_lir::CBridgePlatformContractV1::Windows { .. } => None,
        };
        let key = serde_json::to_vec(&(
            path(&root)?,
            path(&vendor)?,
            request.profile_runtime.map(path).transpose()?,
            sources
                .iter()
                .map(|p| path(p))
                .collect::<Result<Vec<_>, _>>()?,
            &flags,
            includes
                .iter()
                .map(|p| path(p))
                .collect::<Result<Vec<_>, _>>()?,
            encode(&request.target.lir_target().wire_id())
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
            minimum_os,
            encode(&scoop_lir::RuntimeAbiContract)
                .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?,
        ))
        .map_err(|cause| error(scoop_source::DiagnosticCode::ICE2201, cause))?;
        Ok(Self {
            root,
            vendor,
            sources,
            flags,
            includes,
            base_key: sha256(&key),
        })
    }
}
