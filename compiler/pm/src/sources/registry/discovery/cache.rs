use super::*;
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};
use ureq::http::HeaderMap;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct Policy {
    max_age: Option<u64>,
    no_cache: bool,
    no_store: bool,
    must_revalidate: bool,
    stale_if_error: Option<u64>,
}

impl Policy {
    fn parse(headers: &HeaderMap) -> Option<Self> {
        let mut policy = Self::default();
        if !headers.contains_key("cache-control") {
            return None;
        }
        for value in headers.get_all("cache-control") {
            let value = value.to_str().unwrap_or("no-cache");
            for directive in value.split(',').map(str::trim) {
                let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
                let seconds = || value.trim().trim_matches('"').parse::<u64>().unwrap_or(0);
                match name.trim().to_ascii_lowercase().as_str() {
                    "max-age" => {
                        policy.max_age = Some(if policy.max_age.is_some() {
                            0
                        } else {
                            seconds()
                        })
                    }
                    "stale-if-error" => policy.stale_if_error = Some(seconds()),
                    "no-cache" => policy.no_cache = true,
                    "no-store" => policy.no_store = true,
                    "must-revalidate" => policy.must_revalidate = true,
                    _ => continue,
                }
            }
        }
        Some(policy)
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Default, Serialize, Deserialize)]
struct Headers {
    policy: Policy,
    etag: Option<String>,
    modified: Option<String>,
    expires: Option<u64>,
    date: u64,
    received: u64,
    initial_age: u64,
}

impl Headers {
    fn merge(&mut self, headers: &HeaderMap, sent: u64, received: u64) {
        let get = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
        let date = |value: &str| httpdate::parse_http_date(value).ok().map(seconds);
        if let Some(policy) = Policy::parse(headers) {
            self.policy = policy;
        }
        if let Some(value) = get("etag") {
            self.etag = Some(value.into());
        }
        if let Some(value) = get("last-modified") {
            self.modified = Some(value.into());
        }
        if let Some(value) = get("expires") {
            self.expires = date(value);
        }
        self.date = get("date").and_then(date).unwrap_or(received);
        self.received = received;
        let age = get("age").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        self.initial_age = received
            .saturating_sub(self.date)
            .max(age.saturating_add(received.saturating_sub(sent)));
    }

    fn lifetime(&self) -> u64 {
        self.policy
            .max_age
            .unwrap_or_else(|| self.expires.unwrap_or(0).saturating_sub(self.date))
    }

    fn age(&self) -> u64 {
        self.initial_age
            .saturating_add(seconds(SystemTime::now()).saturating_sub(self.received))
    }

    fn stale(&self) -> bool {
        self.policy.no_cache || self.age() >= self.lifetime()
    }

    fn fallback(&self) -> bool {
        let policy = self.policy;
        !policy.no_cache
            && (!self.stale()
                || (!policy.must_revalidate
                    && policy
                        .stale_if_error
                        .is_none_or(|window| self.age().saturating_sub(self.lifetime()) < window)))
    }

    fn validator(&self) -> Option<(&'static str, &str)> {
        self.etag
            .as_deref()
            .map(|tag| ("If-None-Match", tag))
            .or_else(|| {
                self.modified
                    .as_deref()
                    .map(|date| ("If-Modified-Since", date))
            })
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot<T> {
    headers: Headers,
    data: T,
}

#[derive(Serialize)]
pub struct State {
    pub status: &'static str,
    pub stale: bool,
}

impl<T> Snapshot<T> {
    fn result(self, status: &'static str) -> (T, State) {
        (
            self.data,
            State {
                status,
                stale: self.headers.stale(),
            },
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Offline,
    Refresh,
}

pub struct Reader<'a> {
    pub registry: RegistryUrl,
    pub client: RegistryClient<'a>,
    pub mode: Mode,
}

impl Reader<'_> {
    pub fn directory(&self) -> PmResult<(Directory, State)> {
        self.load(CATALOG, Directory::validate)
    }

    pub fn detail(&self, coordinate: &ConeCoordinate) -> PmResult<(Detail, State)> {
        self.load(&detail_path(coordinate), |detail: &Detail| {
            detail.validate(coordinate)
        })
    }

    fn load<T: serde::de::DeserializeOwned + Serialize>(
        &self,
        key: &str,
        validate: impl FnOnce(&T) -> PmResult<()>,
    ) -> PmResult<(T, State)> {
        let cache = self.client.cache;
        let registry = &self.registry;
        let url = if registry.is_local() {
            cache.local_registry()?.join(key).display().to_string()
        } else {
            format!("{registry}{key}")
        };
        let parse = |bytes: &[u8]| {
            let value = serde_json::from_slice(bytes).map_err(|e| {
                invalid(format!(
                    "{url}: invalid discovery data ({e}), check registry reindex"
                ))
            })?;
            validate(&value)?;
            Ok::<_, PmError>(value)
        };
        if registry.is_local() {
            let path = cache.local_registry()?.join(key);
            let bytes = fs::read(&path).map_err(|e| PmError::io(&path, e))?;
            return Ok((
                parse(&bytes)?,
                State {
                    status: "local",
                    stale: false,
                },
            ));
        }
        let path = cache.registry(registry).join("discovery").join(key);
        let _lock = cache.lock("registry-discovery", url.as_bytes())?;
        let cached = read_json::<Snapshot<T>>(&path)?;
        if self.mode == Mode::Offline {
            return cached.map(|s| s.result("offline")).ok_or_else(|| {
                PmError::new(
                    scoop_source::DiagnosticCode::E2112,
                    format!("{url} is not cached; retry without --offline"),
                )
            });
        }
        if self.mode == Mode::Normal && cached.as_ref().is_some_and(|s| !s.headers.stale()) {
            return Ok(cached.expect("fresh snapshot").result("cached"));
        }
        let mut request = self.client.http.get(&url);
        let validator = cached.as_ref().and_then(|s| s.headers.validator());
        if let Some((name, value)) = validator {
            request = request.header(name, value);
        }
        if self.mode == Mode::Refresh {
            request = request.header("Cache-Control", "no-cache");
        }
        let sent = seconds(SystemTime::now());
        let mut response = match request.call() {
            Ok(response) => response,
            Err(e) => {
                let temporary = matches!(
                    e,
                    ureq::Error::StatusCode(408 | 429 | 500 | 502..=504)
                        | ureq::Error::Io(_)
                        | ureq::Error::Timeout(_)
                        | ureq::Error::HostNotFound
                        | ureq::Error::ConnectionFailed
                        | ureq::Error::BodyStalled
                        | ureq::Error::ConnectProxyFailed(_)
                );
                return failed(&url, cached, temporary, e);
            }
        };
        let received = seconds(SystemTime::now());
        let (mut snapshot, status) = match response.status().as_u16() {
            304 if validator.is_some() => (cached.expect("conditional request"), "revalidated"),
            200 => {
                let mut bytes = Vec::new();
                if let Err(e) = response.body_mut().as_reader().read_to_end(&mut bytes) {
                    return failed(&url, cached, true, e);
                }
                (
                    Snapshot {
                        headers: Headers::default(),
                        data: parse(&bytes)?,
                    },
                    "downloaded",
                )
            }
            status => {
                return failed(
                    &url,
                    cached,
                    false,
                    format!("unexpected HTTP status {status}"),
                );
            }
        };
        snapshot.headers.merge(response.headers(), sent, received);
        if snapshot.headers.policy.no_store {
            if let Err(e) = fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(PmError::io(&path, e));
            }
        } else {
            let bytes = serde_json::to_vec(&snapshot).map_err(|e| invalid(e.to_string()))?;
            atomic_write(&path, &bytes)?;
        }
        Ok(snapshot.result(status))
    }
}

fn failed<T>(
    url: &str,
    cached: Option<Snapshot<T>>,
    temporary: bool,
    reason: impl std::fmt::Display,
) -> PmResult<(T, State)> {
    let message = format!("cannot update {url}: {reason}");
    if temporary
        && let Some(snapshot) = cached
        && snapshot.headers.fallback()
    {
        eprintln!("warning: {message}; using cached snapshot");
        return Ok(snapshot.result("fallback"));
    }
    Err(PmError::new(scoop_source::DiagnosticCode::E2117, message))
}
