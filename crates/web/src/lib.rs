//! Getting things from the web, as Python's `urllib` does it: proxies from the environment, the system's certificates,
//! and 30 seconds for each step. TLS is compiled in, so that no program has to be installed.

use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use ureq::tls::{parse_pem, Certificate, PemItem, RootCerts, TlsConfig};
use ureq::{Agent, Proxy};

const AGENT: &str = "Mozilla/5.0 (compatible; agent-task)";
/// For connecting, for the answer, and for each part of it.
pub const WAIT: Duration = Duration::from_secs(30);
const BUNDLES: [&str; 5] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

/// The type alone, in small letters. `text/plain` when none is said.
pub fn kind(said: &str) -> String {
    let kind = said.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if kind.matches('/').count() == 1 {
        kind
    } else {
        "text/plain".into()
    }
}

/// What the request takes from the caller's environment.
pub struct Settings {
    http: Option<String>,
    https: Option<String>,
    none: String,
    roots: RootCerts,
}

impl Settings {
    /// `var`: the caller's environment. A relative path in it is one of `within`.
    pub fn of(var: impl Fn(&str) -> Option<OsString>, within: &Path) -> Settings {
        let set = &var;
        // The small name counts before the large one, also when it is empty.
        let var = |small: &str| {
            set(small).or_else(|| set(&small.to_ascii_uppercase())).and_then(|value| value.into_string().ok()).unwrap_or_default()
        };
        let proxy = |name: &str| Some(var(name)).filter(|value| !value.is_empty());
        Settings { http: proxy("http_proxy"), https: proxy("https_proxy"), none: var("no_proxy"), roots: roots(set, within) }
    }

    fn proxy(&self, address: &str) -> std::result::Result<Option<Proxy>, String> {
        let uri: ureq::http::Uri = address.parse().map_err(|why| format!("{why}"))?;
        let found = if uri.scheme_str() == Some("https") { &self.https } else { &self.http };
        let Some(found) = found else { return Ok(None) };
        let host = uri.host().unwrap_or("").to_ascii_lowercase();
        let with_port = uri.authority().map_or("", |authority| authority.as_str()).to_ascii_lowercase();
        let passed_by = self.none.trim() == "*"
            || self.none.split(',').map(|name| name.trim().trim_start_matches('.').to_ascii_lowercase()).filter(|name| !name.is_empty()).any(|name| {
                [&host, &with_port].iter().any(|each| **each == name || each.ends_with(&format!(".{name}")))
            });
        if passed_by {
            return Ok(None);
        }
        let found = if found.contains("://") { found.clone() } else { format!("http://{found}") };
        Proxy::new(found.trim_end_matches('/')).map(Some).map_err(|why| why.to_string())
    }
}

/// The system's certificates, or those that `SSL_CERT_FILE` and `SSL_CERT_DIR` name; where there are none, the ones
/// compiled in.
fn roots(var: impl Fn(&str) -> Option<OsString>, within: &Path) -> RootCerts {
    let (file, folder) = (var("SSL_CERT_FILE"), var("SSL_CERT_DIR"));
    let mut files: Vec<PathBuf> = file.as_ref().map(|file| within.join(file)).into_iter().collect();
    if let Some(folder) = &folder {
        files.extend(fs::read_dir(within.join(folder)).into_iter().flatten().flatten().map(|entry| entry.path()));
    }
    if file.is_none() && folder.is_none() {
        files.extend(BUNDLES.iter().map(PathBuf::from).find(|bundle| bundle.is_file()));
    }
    let certificates: Vec<Certificate<'static>> = files
        .iter()
        .filter_map(|file| fs::read(file).ok())
        .flat_map(|text| parse_pem(&text).filter_map(|item| if let Ok(PemItem::Certificate(found)) = item { Some(found) } else { None }).collect::<Vec<_>>())
        .collect();
    if certificates.is_empty() {
        RootCerts::WebPki
    } else {
        RootCerts::new_with_certs(&certificates)
    }
}

/// `Location` as an address of its own.
fn onward(from: &str, to: &str) -> String {
    if to.contains("://") {
        return to.into();
    }
    let (scheme, rest) = from.split_once("://").unwrap_or(("http", from));
    if let Some(rest) = to.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if to.starts_with('/') {
        return format!("{scheme}://{host}{to}");
    }
    let path = rest[host.len()..].split(['?', '#']).next().unwrap_or("");
    let folder = &path[..path.rfind('/').map_or(0, |at| at + 1)];
    format!("{scheme}://{host}{}{to}", if folder.is_empty() { "/" } else { folder })
}

pub struct Answer {
    pub kind: String,
    /// It goes on where the caller left off, and does not begin anew.
    pub resumed: bool,
    pub body: Box<dyn Read>,
}

/// What this address gives, from byte `from` on where the server can.
// `ring` needs no cmake to build, unlike the provider that rustls would rather have.
#[allow(deprecated)]
pub fn open(settings: &Settings, mut address: String, from: u64) -> Result<Answer, String> {
    for _ in 0..=10 {
        let tls = TlsConfig::builder().root_certs(settings.roots.clone()).unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider())).build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .proxy(settings.proxy(&address)?)
            .user_agent(AGENT)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_resolve(Some(WAIT))
            .timeout_connect(Some(WAIT))
            .timeout_recv_response(Some(WAIT))
            .build()
            .into();
        let mut asked = agent.get(&address);
        if from > 0 {
            asked = asked.header("range", format!("bytes={from}-"));
        }
        let answer = asked.call().map_err(|why| why.to_string())?;
        let status = answer.status();
        let header = |name: &str| answer.headers().get(name).and_then(|value| value.to_str().ok()).map(String::from);
        if let (301 | 302 | 303 | 307 | 308, Some(to)) = (status.as_u16(), header("location")) {
            address = onward(&address, &to);
            if !address.starts_with("http://") && !address.starts_with("https://") {
                return Err(format!("unknown url type: '{address}'"));
            }
            continue;
        }
        if !status.is_success() {
            return Err(format!("HTTP Error {}: {}", status.as_u16(), status.canonical_reason().unwrap_or("")));
        }
        return Ok(Answer { kind: kind(&header("content-type").unwrap_or_default()), resumed: status.as_u16() == 206, body: Box::new(answer.into_body().into_reader()) });
    }
    Err("HTTP Error: too many redirects".into())
}

fn hex(hash: ring::digest::Digest) -> String {
    hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of these bytes, in small letters.
pub fn sha256(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes))
}

/// Puts what this address gives at `file`, whole and with this SHA-256, or not at all. What came before a break is kept
/// beside it, and the next call goes on from there. `each` hears how many bytes are there.
pub fn save(settings: &Settings, address: &str, file: &Path, size: u64, sha256: &str, mut each: impl FnMut(u64)) -> Result<(), String> {
    let part = file.with_extension("part");
    let told = |why: std::io::Error| format!("{}: {why}", part.display());
    let (mut hash, mut there, mut held) = (ring::digest::Context::new(&ring::digest::SHA256), 0u64, vec![0; 1 << 20]);
    let mut out = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part).map_err(told)?;
    loop {
        let read = out.read(&mut held).map_err(told)?;
        if read == 0 {
            break;
        }
        hash.update(&held[..read]);
        there += read as u64;
    }
    if there != size {
        let answer = open(settings, address.into(), if there < size { there } else { 0 })?;
        if !answer.resumed {
            out = fs::File::create(&part).map_err(told)?;
            (hash, there) = (ring::digest::Context::new(&ring::digest::SHA256), 0);
        }
        // One byte more than it should be is enough to know that it is another file.
        let mut body = answer.body.take(size + 1 - there);
        loop {
            let read = body.read(&mut held).map_err(|why| why.to_string())?;
            if read == 0 {
                break;
            }
            out.write_all(&held[..read]).map_err(told)?;
            hash.update(&held[..read]);
            there += read as u64;
            each(there);
        }
    }
    if there < size {
        return Err(format!("{address} ended after {there} of {size} bytes; the next call goes on from there"));
    }
    let found = hex(hash.finish());
    if there > size || found != sha256 {
        let _ = fs::remove_file(&part);
        return Err(format!("{address} is not the file it was: its SHA-256 is {found}, not {sha256}. Nothing of it was kept"));
    }
    out.sync_all().map_err(told)?;
    fs::rename(&part, file).map_err(told)
}
