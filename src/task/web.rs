//! Getting one thing from the web, as Python's `urllib` does it: proxies from the environment, the system's
//! certificates, and 30 seconds for each step. TLS is compiled in, so that no program has to be installed.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::time::Duration;
use ureq::tls::{parse_pem, Certificate, PemItem, RootCerts, TlsConfig};
use ureq::{Agent, Proxy};

use super::{Caller, Error, Result};

/// Bytes. No more than this is fetched.
pub const LIMIT: u64 = 30_000_000;
const AGENT: &str = "Mozilla/5.0 (compatible; agent-task)";
/// For connecting, for the answer, and for each part of it.
const WAIT: Duration = Duration::from_secs(30);
const BUNDLES: [&str; 5] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
];

fn fault<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Fault(why.to_string()))
}

/// `%20` and the like.
pub fn decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut found, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|hex| u8::from_str_radix(hex, 16).ok());
        found.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    found
}

/// As `base64.decodebytes`: what is no letter of it is passed over.
fn base64(text: &[u8]) -> Vec<u8> {
    let (mut found, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        held = (held << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            found.push((held >> bits) as u8);
        }
    }
    found
}

/// The type alone, in small letters. `text/plain` when none is said.
fn kind(said: &str) -> String {
    let kind = said.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if kind.matches('/').count() == 1 {
        kind
    } else {
        "text/plain".into()
    }
}

/// The kind and the bytes at this address, one byte more than `LIMIT` at most.
pub fn get(caller: &Caller, url: &str) -> Result<(String, Vec<u8>)> {
    if let Some(rest) = url.strip_prefix("data:") {
        let Some((about, data)) = rest.split_once(',') else { return fault("Bad data URL") };
        let data = decoded(data);
        return Ok((kind(about), if about.ends_with(";base64") { base64(&data) } else { data }));
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return fault(format!("unknown url type: '{url}'"));
    }
    let settings = Settings::of(caller);
    let (mut ticks, tick) = io::pipe()?;
    let address = url.to_string();
    let asked = std::thread::spawn(move || ask(&settings, address, tick));
    let mut waited = [ticks.as_raw_fd(), super::signal_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    let mut patience = -1; // Until the answer begins, each step has its own limit.
    loop {
        // A thread that is left behind ends with this process.
        super::stopped()?;
        match unsafe { libc::poll(waited.as_mut_ptr(), 2, patience) } {
            0 => return fault("timed out"),
            found if found > 0 && waited[0].revents != 0 => {
                if ticks.read(&mut [0; 64])? == 0 {
                    break;
                }
                patience = WAIT.as_millis() as i32;
            }
            _ => {}
        }
    }
    match asked.join() {
        Ok(answer) => answer.or_else(fault),
        Err(_) => fault("the request ended without an answer"),
    }
}

/// What the request takes from the caller's environment.
struct Settings {
    http: Option<String>,
    https: Option<String>,
    none: String,
    roots: RootCerts,
}

impl Settings {
    fn of(caller: &Caller) -> Settings {
        // The small name counts before the large one, also when it is empty.
        let var = |small: &str| {
            let value = match caller.var_os(small) {
                Some(value) => value.to_str().unwrap_or(""),
                None => caller.var(&small.to_ascii_uppercase()),
            };
            value.to_string()
        };
        let proxy = |name: &str| Some(var(name)).filter(|value| !value.is_empty());
        Settings { http: proxy("http_proxy"), https: proxy("https_proxy"), none: var("no_proxy"), roots: roots(caller) }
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
fn roots(caller: &Caller) -> RootCerts {
    let (file, folder) = (caller.var_os("SSL_CERT_FILE"), caller.var_os("SSL_CERT_DIR"));
    let mut files: Vec<std::path::PathBuf> = file.map(|file| caller.path(file)).into_iter().collect();
    if let Some(folder) = folder {
        files.extend(fs::read_dir(caller.path(folder)).into_iter().flatten().flatten().map(|entry| entry.path()));
    }
    if file.is_none() && folder.is_none() {
        files.extend(BUNDLES.iter().map(std::path::PathBuf::from).find(|bundle| bundle.is_file()));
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

// `ring` needs no cmake to build, unlike the provider that rustls would rather have.
#[allow(deprecated)]
/// In a thread of its own. Each byte written to `tick` says that something came.
fn ask(settings: &Settings, mut address: String, mut tick: io::PipeWriter) -> std::result::Result<(String, Vec<u8>), String> {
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
        let mut answer = agent.get(&address).call().map_err(|why| why.to_string())?;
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
        let kind = kind(&header("content-type").unwrap_or_default());
        let (mut data, mut part) = (Vec::new(), vec![0; 64 * 1024]);
        let mut body = answer.body_mut().as_reader().take(LIMIT + 1);
        loop {
            tick.write_all(b".").map_err(|why| why.to_string())?;
            match body.read(&mut part).map_err(|why| why.to_string())? {
                0 => return Ok((kind, data)),
                read => data.extend_from_slice(&part[..read]),
            }
        }
    }
    Err("HTTP Error: too many redirects".into())
}
