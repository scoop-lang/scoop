use super::*;
use scoop_identity::{ConeCoordinate, RequestedConeKind};
use scoop_manifest::package::{RegistryUrl, format::parse_coordinate};
use scoop_pm::{
    cache::PackageCache,
    sources::registry::{
        RegistryClient,
        discovery::{self, Entry, Mode, Reader, Release},
    },
};
use serde_json::{Value, json};

#[derive(Args)]
struct Options {
    /// HTTP(S) base URL or local. Defaults to the project, user or official registry.
    #[arg(long)]
    registry: Option<RegistryUrl>,
    /// Shared package cache, also configurable with SCOOP_PACKAGE_CACHE_DIR.
    #[arg(long)]
    package_cache_dir: Option<PathBuf>,
    /// Read only local files, including historical snapshots.
    #[arg(long, conflicts_with = "refresh")]
    offline: bool,
    /// Check for updates even if the cached response is fresh.
    #[arg(long)]
    refresh: bool,
    /// Emit a schema 1 JSON object including snapshot status.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
pub(super) struct Search {
    #[command(flatten)]
    options: Options,
    /// Match all words against the coordinate, description, categories and keywords,
    /// or select one group:name:version.
    terms: Vec<String>,
    /// Require a matching category, ignoring case.
    #[arg(long)]
    category: Option<String>,
    /// Select a non-yanked version supporting this target triple.
    #[arg(long)]
    target: Option<String>,
}

#[derive(Args)]
pub(super) struct Info {
    #[command(flatten)]
    options: Options,
    /// Prefer the newest stable version. Exact versions may be yanked.
    #[arg(value_name = "GROUP:NAME[:VERSION]")]
    package: String,
}

impl Options {
    fn cache(&self) -> PmResult<(PackageCache, RegistryUrl)> {
        let cwd = std::env::current_dir().map_err(|e| PmError::io(std::path::Path::new("."), e))?;
        let cache = PackageCache::resolve(&cwd, self.package_cache_dir.as_deref())?;
        let registry = match &self.registry {
            Some(registry) => registry.clone(),
            None => discovery::registry(&cwd, &cache)?,
        };
        Ok((cache, registry))
    }

    fn reader<'a>(&self, cache: &'a PackageCache, registry: RegistryUrl) -> Reader<'a> {
        Reader {
            registry,
            client: RegistryClient::new(cache, None),
            mode: if self.offline {
                Mode::Offline
            } else if self.refresh {
                Mode::Refresh
            } else {
                Mode::Normal
            },
        }
    }
}

fn error(message: impl Into<String>) -> PmError {
    PmError::new(scoop_source::DiagnosticCode::E2120, message)
}

fn package_json(entry: &Entry, selected: &Release) -> Value {
    let mut versions: Vec<_> = entry.versions.iter().collect();
    versions.sort_by(|a, b| b.version.cmp(&a.version));
    json!({
        "coordinate": format!("{}:{}", entry.group, entry.name),
        "group": entry.group, "name": entry.name,
        "version": selected.version, "kind": kind(selected), "yanked": selected.yanked,
        "supported-targets": selected.supported_targets,
        "description": selected.summary.description,
        "keywords": selected.summary.keywords, "categories": selected.summary.categories,
        "versions": versions,
    })
}

fn kind(release: &Release) -> &'static str {
    match release.kind {
        RequestedConeKind::Library => "library",
        RequestedConeKind::Executable => "executable",
        RequestedConeKind::NativeApp => "native-app",
        RequestedConeKind::DynamicLibrary => "dynamic-library",
    }
}

fn targets(release: &Release) -> String {
    release
        .supported_targets
        .as_ref()
        .map_or_else(|| "all targets".into(), |v| v.join(", "))
}

fn summary(entry: &Entry, release: &Release) -> PmResult<()> {
    let yanked = if release.yanked { " (yanked)" } else { "" };
    let description = release.summary.description.as_deref().unwrap_or_default();
    print_line(format_args!(
        "{}:{}:{}{yanked}  [{} · {}]  {description}",
        entry.group,
        entry.name,
        release.version,
        kind(release),
        targets(release)
    ))
}

pub(super) fn search(args: Search) -> PmResult<()> {
    let target = args
        .target
        .as_deref()
        .map(scoop_toolchain::select_compilation_target)
        .transpose()
        .map_err(|e| PmError::new(e.code(), e.to_string()))?;
    let target = target.as_ref().map(|t| t.canonical_triple());
    let (cache, registry) = args.options.cache()?;
    let reader = args.options.reader(&cache, registry);
    let (directory, index) = reader.directory()?;
    let query = args.terms.join(" ").trim().to_lowercase();
    let category = args.category.map(|s| s.trim().to_lowercase());
    let exact = query
        .rsplit_once(':')
        .filter(|(key, _)| key.contains(':') && !query.contains(char::is_whitespace));
    let mut hits = Vec::new();
    for entry in &directory.packages {
        let coordinate = format!("{}:{}", entry.group, entry.name);
        let release = match exact {
            Some((key, version)) if key == coordinate => entry.versions.iter().find(|v| {
                v.available(target) && v.version.to_string().eq_ignore_ascii_case(version)
            }),
            Some(_) => continue,
            None => entry.recommended(target),
        };
        let Some(release) = release else { continue };
        let summary = &release.summary;
        if let Some(filter) = &category
            && !summary
                .categories
                .iter()
                .any(|c| c.trim().to_lowercase() == *filter)
        {
            continue;
        }
        let fields = std::iter::once(&coordinate)
            .chain(&summary.description)
            .chain(&summary.categories)
            .chain(&summary.keywords)
            .map(|s| s.to_lowercase())
            .collect::<Vec<_>>();
        if exact.is_some()
            || query
                .split_whitespace()
                .all(|word| fields.iter().any(|s| s.contains(word)))
        {
            let rank = if coordinate == query {
                0
            } else if entry.name == query {
                1
            } else {
                2
            };
            hits.push((rank, coordinate, entry, release));
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    if args.options.json {
        let packages: Vec<_> = hits
            .iter()
            .map(|(_, _, entry, release)| package_json(entry, release))
            .collect();
        let result =
            json!({"schema": 1, "registry": reader.registry, "index": index, "packages": packages});
        return print_line(format_args!("{result}"));
    }
    if hits.is_empty() {
        return print_line(format_args!("No matching packages"));
    }
    for (_, _, entry, release) in hits {
        summary(entry, release)?;
    }
    Ok(())
}

pub(super) fn info(args: Info) -> PmResult<()> {
    let exact = (args.package.matches(':').count() >= 2)
        .then(|| parse_coordinate(&args.package).map_err(error))
        .transpose()?;
    let key: DependencyCoordinateKey = match &exact {
        Some(c) => DependencyCoordinateKey::from_coordinate(c),
        None => args.package.parse().map_err(error)?,
    };
    let (cache, registry) = args.options.cache()?;
    let reader = args.options.reader(&cache, registry);
    let (directory, index) = reader.directory()?;
    let entry = directory
        .packages
        .iter()
        .find(|e| e.group == key.group() && e.name == key.name())
        .ok_or_else(|| error(format!("no package {key} in {}", reader.registry)))?;
    let selected = match exact {
        Some(c) => entry
            .versions
            .iter()
            .find(|v| v.version.to_string() == c.version())
            .ok_or_else(|| error(format!("no version {c} in {}", reader.registry)))?,
        None => entry.recommended(None).ok_or_else(|| {
            error(format!(
                "all versions of {key} are yanked; specify {key}:version"
            ))
        })?,
    };
    let coordinate = ConeCoordinate::new(&entry.group, &entry.name, &selected.version.to_string())
        .map_err(|e| error(e.to_string()))?;
    let (data, detail) = reader.detail(&coordinate)?;
    let metadata = data.metadata;
    if args.options.json {
        let result = json!({
            "schema": 1, "registry": reader.registry, "index": index, "detail": detail,
            "package": package_json(entry, selected), "metadata": metadata,
        });
        return print_line(format_args!("{result}"));
    }
    summary(entry, selected)?;
    let mut versions: Vec<_> = entry.versions.iter().collect();
    versions.sort_by(|a, b| b.version.cmp(&a.version));
    for release in versions {
        let yanked = if release.yanked { " (yanked)" } else { "" };
        print_line(format_args!(
            "  {}{yanked}  {}",
            release.version,
            targets(release)
        ))?;
    }
    for (key, terms) in [
        ("categories", &selected.summary.categories),
        ("keywords", &selected.summary.keywords),
    ] {
        if !terms.is_empty() {
            print_line(format_args!("{key}  {}", terms.join(", ")))?;
        }
    }
    for author in metadata.authors.iter().flatten() {
        let email = author
            .email
            .as_ref()
            .map_or(String::new(), |s| format!(" <{s}>"));
        let url = author
            .url
            .as_ref()
            .map_or(String::new(), |s| format!(" {s}"));
        print_line(format_args!("author  {}{email}{url}", author.name))?;
    }
    for key in ["license", "homepage", "repository", "documentation"] {
        if let Some(value) = metadata.text.get(key) {
            print_line(format_args!("{key}  {value}"))?;
        }
    }
    if let Some(text) = metadata.text.get("long-description") {
        print_line(format_args!("\n{text}"))?;
    }
    Ok(())
}
